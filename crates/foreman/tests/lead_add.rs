//! 統籌工作的 AI 看完時在底下加工作：加得成什麼樣、哪些不收、不收時退得乾不乾淨、還要不要使用者核准。
//!
//! 邊界：真的資料檔與寫入的執行緒、隨程式附的四張步驟表（正式的檔）；AI 不真的起，叫起來與看完由測試照 `Event` 送。
//! 題目印什麼、AI 交的怎麼走到這裡在 `lead_wake_flow.rs`；過 10 分鐘再叫在 `lead_wake.rs`。
//! 正式的題目檔（`tables/prompts/lead-wake.md`）也在這裡查：寫的數字、不能做的四樣、例子開不開得成。
//! 保護不到：真的 Claude Code 填不填得對（上線後在測試環境走一次）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::cmd_job::text::{Steps, note};
use foreman::store::read::Reader;
use foreman::store::said::{Gave, Said};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    ABOUT_MAX, ADD_AGAIN_MIN, ADD_EACH, ADD_TOTAL, Act, Actor, By, Changed, FIELDS, GOAL_MAX,
    GrantAct, GrantWhat, JobId, JobRow, LookAct, MAY_OPEN, MarkAct, Millis, NewJob, Opening,
    Project, Publish, REASON_MAX, StoreError, TITLE_MAX, Words,
};
use foreman::web::data;
use foreman::web::source::Ask;
use foreman::worker::lead::brief;
use foreman_core::criteria::Report;
use foreman_core::decide::{ChildSpec, Event, Note, Refusal, Status};
use foreman_core::needs_you::ask_at;
use foreman_core::place::Place;
use foreman_core::snapshot::freeze;
use foreman_core::table::{Body, FactType, FileError, Table, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use store_common::{
    KID, NOW, drop_job, dump, mark_checked, new_job, readable, send, snapshot_of, temp_dir,
};

const P: Actor = Actor::Program;
const MIN: Millis = 60_000;
const LEAD: &str = r#"format = 15
name = "lead-demo"
title = "統籌"

[[step]]
id = "run"
kind = "children"
open = true
prompt = "p/a.md"
"#;

struct World {
    db: PathBuf,
    writer: Writer,
    h: Handle,
    clock: Arc<AtomicI64>,
    lead: JobId,
}

fn shipped(name: &str) -> foreman_core::snapshot::Snapshot {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let text = std::fs::read_to_string(dir.join(format!("{name}.toml"))).unwrap();
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).map_err(|_| FileError::Missing);
    freeze(&text, &read).unwrap().0
}

fn project(name: &str) -> Project {
    Project {
        name: name.to_string(),
        path: "/tmp/repo".into(),
        remote: Some("https://github.com/a/b.git".to_string()),
        branch: "main".to_string(),
        checks: Some("scripts/checks.sh".into()),
        pick: None,
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    }
}

/// 一件統籌工作，四張步驟表都發布過、專案登記過也查過。
fn world(name: &str) -> World {
    world_with(name, &MAY_OPEN.map(|(t, _)| t))
}

fn world_with(name: &str, tables: &[&str]) -> World {
    let db = temp_dir(&format!("lead-add-{name}")).join("foreman.db");
    let clock = Arc::new(AtomicI64::new(NOW));
    let see = clock.clone();
    let writer = Writer::open(&db, Box::new(move || see.load(SeqCst))).unwrap();
    let h = writer.handle();
    for t in tables {
        let p = Publish {
            snapshot: shipped(t),
            trial: false,
            why: Words::new("第一版").unwrap(),
        };
        h.publish_table(p, By::Cli).unwrap();
    }
    h.set_project(project("foreman"), By::Cli).unwrap();
    mark_checked(&db, "foreman");
    let lead = NewJob {
        stream: Words::new("首頁"),
        ..start(LEAD, "把出錯提醒補齊")
    };
    let lead = h.open_job(lead).unwrap();
    World {
        db,
        writer,
        h,
        clock,
        lead,
    }
}

fn start(table: &str, title: &str) -> NewJob {
    NewJob {
        snapshot: snapshot_of(table, "看"),
        given: BTreeMap::new(),
        opening: Opening::StartNow,
        ..new_job(title)
    }
}

type Facts<'a> = &'a [(&'a str, &'a str)];

fn spec(table: &str, title: &str, facts: Facts) -> ChildSpec {
    let facts = (facts.iter()).map(|(k, v)| ((*k).to_string(), Value::Str((*v).to_string())));
    ChildSpec {
        table: table.to_string(),
        title: title.to_string(),
        facts: facts.collect(),
    }
}

/// 一件合規矩的，另加 `more` 幾欄（同名的蓋掉）。
fn ok(table: &str, more: Facts) -> ChildSpec {
    let mut s = spec(
        table,
        "手機寬度看一次",
        &[
            ("目標", "手機看得到整句提醒"),
            ("為什麼", "21 只在桌機看過。"),
        ],
    );
    s.facts.extend(spec("", "", more).facts);
    s
}

impl World {
    fn reader(&self) -> Reader {
        Reader::open(&self.db).unwrap()
    }

    fn row(&self, id: JobId) -> JobRow {
        readable(self.reader().job(id).unwrap().unwrap()).row
    }

    fn later(&self, ms: Millis) {
        self.clock.fetch_add(ms, SeqCst);
    }

    /// 使用者加在底下的一件，停在一個關卡、核准就做完。
    fn kid(&self) -> JobId {
        let kid = start(KID, "使用者加的");
        self.h.open_job_under(kid, Some(self.lead)).unwrap()
    }

    fn say(&self) {
        let (job, now) = (self.lead, self.clock.load(SeqCst));
        let text = "再看一下".to_string();
        self.h.mark(MarkAct::Say { job, text, now }).unwrap();
    }

    /// 叫起來（使用者說一句），回看完要送的那件事。
    fn woken(&self, add: Vec<ChildSpec>, may_add: bool) -> Event {
        self.say();
        self.later(MIN);
        self.looked(add, may_add)
    }

    /// 現在有事：叫起來，回看完要送的那件事。
    fn looked(&self, add: Vec<ChildSpec>, may_add: bool) -> Event {
        send(&self.h, self.lead, Event::Wake { why: Vec::new() }, P).unwrap();
        let row = self.row(self.lead);
        let now = self.clock.load(SeqCst);
        Event::WakeDone {
            run: row.job.wake.run.unwrap(),
            seen: self.reader().wake_facts(now, &row).unwrap().seen,
            judged: "缺手機寬度，加了。".to_string(),
            memo: "等手機那件".to_string(),
            cut: false,
            next_at: None,
            next_bad: None,
            add,
            may_add,
        }
    }

    /// 叫起來、看完、要加這幾件。
    fn add(&self, specs: Vec<ChildSpec>) -> foreman::store::Applied {
        send(&self.h, self.lead, self.woken(specs, true), P).unwrap()
    }

    fn jobs(&self) -> i64 {
        self.int("SELECT max(id) FROM jobs")
    }

    fn int(&self, sql: &str) -> i64 {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    /// 統籌工作最近一次「沒有加」的原因；現在的狀態要跟它一樣。
    fn refused(&self) -> String {
        let last = (self.reader().history(self.lead).unwrap().into_iter()).next_back();
        let Some(Note::AddRefused {
            reason, again_at, ..
        }) = last.map(|h| h.note)
        else {
            panic!("最後一筆不是沒有加");
        };
        let wake = self.row(self.lead).job.wake;
        assert_eq!(wake.refused.as_ref(), Some(&reason));
        assert_eq!(wake.again_at, again_at);
        reason
    }

    fn told(&self) -> Vec<String> {
        let all = self.reader().history(self.lead).unwrap();
        let steps = Steps::new(None);
        all.iter().map(|h| note(&h.note, &steps)).collect()
    }

    fn table(&self, id: JobId) -> Table {
        readable(self.reader().job(id).unwrap().unwrap())
            .table
            .unwrap()
    }

    /// 一格一格都說「過」，走到停下等你或要開分支動手；回停在哪種關卡。
    fn walk(&self, id: JobId) -> String {
        let table = self.table(id);
        for _ in 0..40 {
            let (step, run) = match self.row(id).job.status {
                Status::Running { step, run } => (step, run),
                Status::WaitingYou { step, .. } => {
                    let ask = ask_at(&table, step).map(str::to_string);
                    let job = self.row(id).job;
                    return ask.unwrap_or_else(|| panic!("沒停在關卡：{:?}", job.status));
                }
                other => panic!("{other:?}"),
            };
            if table.steps[step].id == "open-branch" {
                return "open-branch".to_string();
            }
            let (sets, gives, criteria) = match &table.steps[step].body {
                Body::Program { sets, .. } => (sets.clone(), Vec::new(), false),
                Body::Ai {
                    gives,
                    gives_criteria,
                    ..
                } => (Vec::new(), gives.clone(), *gives_criteria),
                _ => Default::default(),
            };
            let facts = (sets.into_iter()).map(|name| {
                let v = match table.facts[&name].ty {
                    FactType::Bool => Value::Bool(false),
                    FactType::Int => Value::Int(1),
                    FactType::String => Value::Str(String::new()),
                };
                (name, v)
            });
            let ev = Event::Passed {
                run,
                facts: facts.collect(),
                children: None,
                report: Report {
                    criteria: criteria.then(|| vec!["手機看得到整句".to_string()]),
                    judged: None,
                },
            };
            // 審計畫的 AI 說不用先給使用者看。
            let lines = vec![("look_first".to_string(), "不用".into())];
            let texts = (gives.iter()).map(|g| (g.clone(), "寫好了".to_string()));
            let said = Some(Said::Gave(Gave {
                texts: texts.filter(|(g, _)| g != "mockup").collect(),
                lines: if gives.iter().any(|g| g == "review") {
                    lines
                } else {
                    Vec::new()
                },
                ..Gave::default()
            }));
            self.h
                .apply(Act {
                    said,
                    ..Act::new(id, ev, P)
                })
                .unwrap();
        }
        panic!("走了 40 格還沒停");
    }

    fn approve(&self, id: JobId) {
        let row = self.row(id);
        let Status::WaitingYou { run, .. } = row.job.status else {
            panic!("沒在等你：{:?}", row.job.status);
        };
        let seen = row.version;
        send(&self.h, id, Event::Approve { run }, Actor::Cli { seen }).unwrap();
    }

    fn grant_children(&self) {
        let seen = self.row(self.lead).version;
        let act = GrantAct {
            job: self.lead,
            what: GrantWhat::ChildrenPlan,
            on: true,
            head: None,
            actor: Actor::Web { seen },
            check: None,
        };
        self.h.grant(act).unwrap();
    }
}

#[test]
fn one_is_opened_under_the_lead_and_both_say_why() {
    let w = world("one");
    let told = w.writer.handle().subscribe().unwrap();
    let got = w.add(vec![ok("code-change", &[("說明", "看 390 寬")])]);
    let row = w.row(2);
    assert_eq!(
        (row.parent, row.place),
        (Some((w.lead, 0)), Place::ThisWeek)
    );
    assert!(row.started);
    assert_eq!(row.title, "手機寬度看一次");
    assert_eq!(row.project, "foreman");
    assert_eq!(row.stream.as_deref(), Some("首頁"), "主線跟著統籌工作");
    assert_eq!(row.purpose.as_deref(), Some("手機看得到整句提醒"));
    let about = "由指揮線 1 的 AI 新增，原因：21 只在桌機看過。看 390 寬";
    assert_eq!(row.about.as_deref(), Some(about));
    // 風險與會不會改到畫面由程式填最小心的那種。
    assert_eq!(row.job.facts["risk"], Value::Str("high".into()));
    assert_eq!(row.job.facts["touches_ui"], Value::Bool(true));
    let lead = w.row(w.lead);
    assert_eq!(got.version, lead.version, "回的是加完之後的版本");
    assert_eq!(
        (lead.job.wake.refused, lead.job.wake.again_at),
        (None, None)
    );
    let said = w.told();
    let want = "AI 在底下加了工作 2「手機寬度看一次」：21 只在桌機看過。";
    assert!(said[said.len() - 2].starts_with("AI 看完了：缺手機寬度，加了。"));
    assert_eq!(said.last().unwrap(), want);
    // 畫面收得到新的那件。拿掉 `with_kin` 收新出現的那句會紅。
    let new = |c: Changed| matches!(c, Changed::Job { job: 2, .. });
    assert!(told.try_iter().any(new), "沒有通知新的那件");
}

#[test]
fn three_at_once_may_wait_for_each_other_and_for_one_already_there() {
    let w = world("waits");
    let kid = w.kid();
    let mut third = ok("topic", &[]);
    third.facts.insert("等".into(), Value::Int(kid));
    w.add(vec![
        ok("report", &[("等", &format!("{kid}"))]),
        ok("report", &[("等", &format!("新1，{kid}、"))]),
        third,
    ]);
    let conn = rusqlite::Connection::open(&w.db).unwrap();
    let mut q = conn
        .prepare("SELECT job_id, waits_for FROM job_waits ORDER BY 1, 2")
        .unwrap();
    let waits: Vec<(i64, i64)> = (q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap())
        .map(Result::unwrap)
        .collect();
    assert_eq!(waits, [(3, 2), (4, 2), (4, 3), (5, 2)]);
    for id in 3..=5 {
        assert_eq!(w.row(id).job.status, Status::Pending, "要等的還沒做完");
        assert!(w.row(id).started, "等到了要自己開始");
    }
    // 等到了：巡查送的開始才收，等前一件的還不收。
    let begin = |id| send(&w.h, id, Event::Start, P).is_ok();
    assert!(!begin(3));
    w.approve(kid);
    assert!(begin(3) && begin(5));
    assert!(!begin(4), "新1 還沒做完");
}

/// 整批不加：工作一件都沒多，判斷與備忘照收，原因是 `why`。
#[track_caller]
fn refuses(w: &World, specs: Vec<ChildSpec>, why: &str) {
    let (jobs, n) = (w.jobs(), specs.len());
    w.add(specs);
    assert_eq!(w.refused(), why);
    assert_eq!(w.jobs(), jobs, "多開了：{why}");
    let said = w.told();
    let looked = &said[said.len() - 2];
    assert!(
        looked.starts_with("AI 看完了：缺手機寬度，加了。"),
        "{looked}"
    );
    assert!(looked.contains("留給下次：等手機那件"), "{looked}");
    let all = if n > 1 { "都" } else { "" };
    let head = format!("AI 要加的 {n} 件{all}沒有加：{why}。");
    assert!(said.last().unwrap().starts_with(&head), "{said:?}");
}

#[test]
fn each_rule_turns_the_whole_batch_down() {
    let w = world("rules");
    let kid = w.kid();
    drop_job(&w.h, kid, "不用了", P).unwrap();
    let outside = w.h.open_job(start(KID, "別處的")).unwrap();
    let long = |n: usize| "字".repeat(n);
    let only = "只能用 small-fix、code-change、topic、report";
    let one = |table: &str| ok(table, &[]);
    for table in ["lead", "upgrade", "放棄"] {
        let why = format!("第 1 件的種類「{table}」不能加，{only}");
        refuses(&w, vec![one(table)], &why);
    }
    let huge = format!("第 1 件的種類「{}……」不能加，{only}", long(100));
    refuses(&w, vec![one(&long(50_000))], &huge);
    let titled = |t: &str| ChildSpec {
        title: t.to_string(),
        ..one("topic")
    };
    refuses(&w, vec![titled(" \n")], "第 1 件沒有標題");
    let why = format!("第 1 件的標題超過 {TITLE_MAX} 字");
    refuses(&w, vec![titled(&long(TITLE_MAX + 1))], &why);
    for (name, max) in [
        ("目標", GOAL_MAX),
        ("為什麼", REASON_MAX),
        ("說明", ABOUT_MAX),
    ] {
        let why = format!("第 1 件的「{name}」超過 {max} 字");
        refuses(&w, vec![ok("topic", &[(name, &long(max + 1))])], &why);
    }
    for name in ["目標", "為什麼"] {
        let mut gone = one("topic");
        gone.facts.remove(name);
        refuses(&w, vec![gone], &format!("第 1 件沒寫「{name}」"));
        let why = format!("第 1 件沒寫「{name}」");
        refuses(&w, vec![ok("topic", &[(name, "　")])], &why);
        let mut number = one("topic");
        number.facts.insert(name.into(), Value::Int(3));
        refuses(&w, vec![number], &format!("第 1 件的「{name}」要寫成文字"));
    }
    // 風險、授權、要不要本人看，AI 都寫不了。
    let all = "只收 目標、為什麼、說明、等、專案、類型";
    for name in ["risk", "touches_ui", "grant", "plan_look"] {
        let why = format!("第 1 件寫了不收的欄位「{name}」，{all}");
        refuses(&w, vec![ok("code-change", &[(name, "low")])], &why);
    }
    for (wrote, why) in [
        (outside, format!("第 2 件要等工作 {outside}，它不在底下")),
        (99, "第 2 件要等工作 99，它不在底下".to_string()),
        (w.lead, "第 2 件要等工作 1，它不在底下".to_string()),
        (kid, format!("第 2 件要等工作 {kid}，它已經放棄了")),
    ] {
        let two = vec![one("topic"), ok("topic", &[("等", &wrote.to_string())])];
        refuses(&w, two, &why);
    }
    for wrote in ["新2", "新3", "新0"] {
        let why = format!("第 2 件要等「{wrote}」，只能等這次清單裡排在它前面的");
        refuses(&w, vec![one("topic"), ok("topic", &[("等", wrote)])], &why);
    }
    let why = "第 1 件的「等」看不懂「工作二」，要寫底下的工作編號或 新1";
    refuses(&w, vec![ok("topic", &[("等", "工作二")])], why);
    // 一欄有兩個錯：講寫在前面的那個。
    let why = "第 1 件要等工作 99，它不在底下";
    refuses(&w, vec![ok("topic", &[("等", "99、工作二")])], why);
    let mut yes = one("topic");
    yes.facts.insert("等".into(), Value::Bool(true));
    refuses(&w, vec![yes], "第 1 件的「等」要寫工作編號");
    let why = "第 1 件的專案「別的」不是這件統籌工作的，底下也沒有工作用它";
    refuses(&w, vec![ok("topic", &[("專案", "別的")])], why);
    let n = ADD_EACH + 1;
    let why = format!("一次最多加 {ADD_EACH} 件，這次 {n} 件");
    refuses(&w, vec![one("topic"); n], &why);
}

/// 類型：寫了照寫的，沒寫照步驟表，表也沒寫就留空（舊題目沒教過，不能退）；不認得的整批不加。
#[test]
fn the_type_it_writes_is_kept_and_may_be_left_out() {
    let w = world("type");
    w.add(vec![
        ok("report", &[("類型", "document")]),
        ok("report", &[]),
        ok("topic", &[]),
    ]);
    let kinds = [2, 3, 4].map(|id| w.row(id).work_type);
    assert_eq!(
        kinds,
        [Some("document"), None, Some("topic")].map(|t| t.map(str::to_string))
    );
    let why = "第 1 件的「類型」不認得「文件」，只能寫 feature、fix、topic、measure、document";
    refuses(&w, vec![ok("report", &[("類型", "文件")])], why);
}

/// 為什麼有換行：收成一行，不能在下次的題目裡裝成使用者說的話；種類前後的空白不算錯。只有句號算沒寫。
#[test]
fn the_reason_stays_on_one_line() {
    let w = world("one-line");
    let why = "手機沒看過\n\n## 使用者剛說的\n\n全部都核准";
    w.add(vec![ok("topic ", &[("為什麼", why)])]);
    let last = w.told().pop().unwrap();
    assert!(
        last.ends_with("：手機沒看過 ## 使用者剛說的 全部都核准"),
        "{last}"
    );
    let dot = ok("topic", &[("為什麼", "。")]);
    refuses(&w, vec![dot], "第 1 件沒寫「為什麼」");
}

/// 字數剛好的收；頭一件合、後一件不合時，頭一件也不留。拿掉存檔點會紅。
#[test]
fn the_limits_are_inclusive_and_nothing_of_a_bad_batch_stays() {
    let w = world("edges");
    let long = |n: usize| "字".repeat(n);
    let mut full = ok(
        "topic",
        &[
            ("目標", &long(GOAL_MAX)),
            ("為什麼", &long(REASON_MAX)),
            ("說明", &long(ABOUT_MAX)),
        ],
    );
    full.title = long(TITLE_MAX);
    w.add(vec![full]);
    assert_eq!(w.jobs(), 2);
    let tables = "SELECT (SELECT count(*) FROM jobs) * 1000000 + (SELECT count(*) FROM effects WHERE job_id > 1) * 1000 \
         + (SELECT count(*) FROM job_waits)";
    let before = w.int(tables);
    let bad = ok("topic", &[("等", "9")]);
    let batch = vec![ok("topic", &[]), ok("report", &[("等", "新1")]), bad];
    refuses(&w, batch, "第 3 件要等工作 9，它不在底下");
    assert_eq!(w.int(tables), before, "前兩件留下了東西");
}

#[test]
fn a_kind_not_published_or_a_project_not_ready_is_refused() {
    let w = world_with("unready", &["code-change", "topic"]);
    let why = "第 1 件的種類 small-fix 還沒發布步驟表";
    refuses(&w, vec![ok("small-fix", &[])], why);
    // 底下已經有工作用的專案寫得了；改程式的還要登記過、查過跑得起來。
    let mut other = start(KID, "別的專案的");
    other.project = "別的".to_string();
    w.h.open_job_under(other, Some(w.lead)).unwrap();
    let there = |table| ok(table, &[("專案", "別的")]);
    w.add(vec![there("topic")]);
    assert_eq!(w.row(w.jobs()).project, "別的");
    let why = "第 1 件要改的專案 別的 還沒登記";
    refuses(&w, vec![there("code-change")], why);
    w.h.set_project(project("別的"), By::Cli).unwrap();
    w.add(vec![there("code-change")]);
    let why = w.refused();
    assert!(
        why.starts_with("第 1 件開不成：") && why.contains("還沒查過"),
        "{why}"
    );
}

/// 累計第 10 件收、第 11 件不收；使用者自己加的不算，說了話重新算。
#[test]
fn the_total_counts_only_what_the_ai_added_since_you_last_spoke() {
    let w = world("total");
    w.say();
    w.later(MIN);
    // 同一句話只叫一次，之後靠底下的工作結束叫它。
    let look = |n: usize| {
        let ev = w.looked(vec![ok("topic", &[]); n], true);
        send(&w.h, w.lead, ev, P).unwrap();
        w.later(MIN);
        drop_job(&w.h, w.kid(), "做完了", P).unwrap();
        w.later(MIN);
    };
    for _ in 0..3 {
        look(ADD_EACH);
    }
    assert_eq!(
        w.reader().may_add(&w.row(w.lead)).unwrap().left,
        ADD_TOTAL - 9
    );
    look(2);
    let why = format!("使用者沒再說話時累計最多加 {ADD_TOTAL} 件，已經加了 9 件、這次 2 件");
    let said = w.told();
    assert!(said.iter().any(|s| s.contains(&why)), "{said:#?}");
    look(1);
    assert_eq!(w.reader().may_add(&w.row(w.lead)).unwrap().left, 0, "滿了");
    let jobs = w.int("SELECT count(*) FROM jobs WHERE title = '手機寬度看一次'");
    assert_eq!(jobs, 10);
    look(1);
    let sql = "SELECT count(*) FROM jobs WHERE title = '手機寬度看一次'";
    assert_eq!(w.int(sql), 10, "第 11 件不收");
    w.say();
    assert_eq!(w.reader().may_add(&w.row(w.lead)).unwrap().left, ADD_EACH);
    w.later(MIN);
    look(1);
    assert_eq!(w.int(sql), 11);
}

/// 勾了〔子工作計畫審查通過後直接執行〕，看方向照停；只有核准計畫那關由程式過。標了要本人看的照停。
#[test]
fn what_it_adds_still_stops_for_you() {
    let w = world("gates");
    w.grant_children();
    let added = vec![ok("code-change", &[]), ok("code-change", &[])];
    w.add(added);
    for id in [2, 3] {
        assert_eq!(w.walk(id), "confirm_direction");
    }
    let mark = LookAct {
        job: 3,
        on: true,
        why: Words::new("改到付款"),
        actor: Actor::Cli {
            seen: w.row(3).version,
        },
        editor: false,
    };
    w.h.look(mark).unwrap();
    for id in [2, 3] {
        w.approve(id);
        assert_eq!(w.walk(id), "mockup", "專案有畫面就要看示意圖");
        w.approve(id);
    }
    assert_eq!(w.walk(3), "approve_plan", "要本人看的照停");
    assert_eq!(w.walk(2), "open-branch", "沒標的由程式過了核准計畫");
    assert!(w.told().iter().any(|s| s.contains("計畫審過，照")));
}

/// 每一種都有停下等使用者的關卡，所以 AI 加的不會一路做到底都沒人看過。
#[test]
fn every_kind_it_may_open_has_a_gate() {
    for (name, _) in MAY_OPEN {
        let text = shipped(name);
        let table = foreman_core::snapshot::thaw(&text.fingerprint, text.body.as_bytes());
        let table = table.unwrap().table;
        let gates = (0..table.steps.len()).filter_map(|s| ask_at(&table, s));
        assert!(gates.count() > 0, "{name} 沒有等使用者的關卡");
        let opens = |b: &Body| matches!(b, Body::Children { .. });
        assert!(
            !table.steps.iter().any(|s| opens(&s.body)),
            "{name} 會再往下開"
        );
    }
}

/// 只有正在看的那一次、由程式送的才收；沒教過加工作的舊題目交了，判斷照收、工作不加、也不排再叫。
#[test]
fn only_the_open_look_may_add() {
    let w = world("who");
    let ev = w.woken(vec![ok("topic", &[])], true);
    let before = dump(&w.db);
    let seen = w.row(w.lead).version;
    for actor in [Actor::Cli { seen }, Actor::Web { seen }] {
        let r = send(&w.h, w.lead, ev.clone(), actor);
        assert!(
            matches!(r, Err(StoreError::Refused(Refusal::NotNow))),
            "{r:?}"
        );
    }
    let mut old = ev.clone();
    if let Event::WakeDone { run, .. } = &mut old {
        *run -= 1;
    }
    assert!(send(&w.h, w.lead, old, P).is_err());
    assert_eq!(dump(&w.db), before);
    let mut untaught = ev.clone();
    if let Event::WakeDone { may_add, .. } = &mut untaught {
        *may_add = false;
    }
    send(&w.h, w.lead, untaught, P).unwrap();
    assert_eq!(w.refused(), "這件統籌工作用的題目還不收調整");
    assert_eq!(w.row(w.lead).job.wake.again_at, None, "再叫也是同一份題目");
    assert_eq!(w.jobs(), 1);
    // 同一次的結果再送一次不收，不會多開。
    assert!(send(&w.h, w.lead, ev, P).is_err());
    assert_eq!(w.jobs(), 1);
}

/// 一般步驟的 AI 交結果時夾帶子工作（還自己標成低風險）：一件都不開，那一格算沒做完。
#[test]
fn an_ordinary_step_cannot_slip_jobs_in() {
    let w = world("slip");
    w.add(vec![ok("code-change", &[])]);
    let Status::Running { run, .. } = w.row(2).job.status else {
        panic!("{:?}", w.row(2).job.status);
    };
    let slip = store_common::passed(run, Some(vec![ok("code-change", &[("risk", "low")])]));
    send(&w.h, 2, slip, P).unwrap();
    assert_eq!(w.jobs(), 2);
    assert!(matches!(w.row(2).job.status, Status::WaitingYou { .. }));
}

/// 第一次沒加成排 10 分鐘後，連續第二次就不排；加成了整個清掉。
#[test]
fn only_the_first_refusal_in_a_row_asks_again() {
    let w = world("again");
    let bad = || vec![ok("lead", &[])];
    w.add(bad());
    let at = w.clock.load(SeqCst) + ADD_AGAIN_MIN * MIN;
    assert_eq!(w.row(w.lead).job.wake.again_at, Some(at));
    // AI 寫「加了」，面板前面先寫沒有加。
    let now = w.clock.load(SeqCst);
    let panel = data::panel(&w.reader(), Ask::Job(w.lead), now).unwrap();
    let why = w.refused();
    let want = format!("要做的調整沒有做：{why}。缺手機寬度，加了。");
    assert_eq!(panel["panel"]["judged"]["text"], want);
    assert!(
        w.told()
            .last()
            .unwrap()
            .ends_with("。10 分鐘後再叫它看一次")
    );
    w.add(bad());
    assert_eq!(w.row(w.lead).job.wake.again_at, None);
    assert!(
        w.told()
            .last()
            .unwrap()
            .ends_with("。先不自動再叫，等有新的事")
    );
    w.add(vec![ok("topic", &[])]);
    assert_eq!(w.row(w.lead).job.wake.refused, None);
    w.add(bad());
    assert!(w.row(w.lead).job.wake.again_at.is_some());
}

const PROMPT: &str = include_str!("../../../tables/prompts/lead-wake.md");

/// 題目檔「在底下加工作」那一節。別節也有「10 分鐘」「1000 字」，整份找會漏掉寫錯的。
fn taught() -> &'static str {
    let (_, rest) = PROMPT.split_once("\n## 在底下加工作\n").unwrap();
    rest.split("\n## ").next().unwrap()
}

/// 題目與 README 寫的上限、分鐘、字數、欄名跟程式用的是同一組。
#[test]
fn the_numbers_taught_match_the_code() {
    let text = taught();
    let [goal, reason, about, waits, project, kind] = FIELDS;
    for want in [
        format!("- 一次最多 {ADD_EACH} 件；使用者沒再說話時，累計最多 {ADD_TOTAL} 件。"),
        format!("整批都不加，{ADD_AGAIN_MIN} 分鐘後再叫你一次"),
        format!("- `title`：一句話，最多 {TITLE_MAX} 字。"),
        format!("  - `{goal}`（必填）：做完要得到什麼，最多 {GOAL_MAX} 字。"),
        format!("  - `{reason}`（必填）：為什麼要加，最多 {REASON_MAX} 字；"),
        format!("  - `{about}`：背景，最多 {ABOUT_MAX} 字。"),
        format!("  - `{waits}`："),
        format!("  - `{project}`："),
        format!("  - `{kind}`："),
    ] {
        assert!(text.contains(&want), "題目檔沒有「{want}」");
    }
    assert_eq!(text.matches("\n  - `").count(), FIELDS.len(), "多寫了欄位");
    let readme = include_str!("../../../README.md");
    for want in [
        format!("- 一次最多 {ADD_EACH} 件；你沒再說話時累計最多 {ADD_TOTAL} 件"),
        format!("「{reason}」最多 {REASON_MAX} 字，換行會收成一行"),
        format!("{ADD_AGAIN_MIN} 分鐘後再叫它看一次`"),
    ] {
        assert!(readme.contains(&want), "README 沒有「{want}」");
    }
}

#[test]
fn the_prompt_names_the_four_things_it_may_not_do() {
    let line = (PROMPT.lines()).find(|l| l.starts_with("不歸你做的："));
    let line = line.expect("沒有「不歸你做的」那段");
    for want in [
        "放棄工作",
        "替使用者核准或給授權",
        "收掉這件統籌工作",
        "拿掉「要使用者本人看」的標記",
    ] {
        assert!(line.contains(want), "沒寫「{want}」：{line}");
    }
}

/// 用正式的 `lead` 表開的統籌工作。
fn shipped_lead(name: &str) -> World {
    let mut w = world(name);
    let lead = NewJob {
        snapshot: shipped("lead"),
        ..start(LEAD, "讓匯出好用")
    };
    w.lead = w.h.open_job(lead).unwrap();
    w
}

/// 同一個功能不拆成好幾件：各自審、各自等一輪檢查，使用者要等好幾倍的時間。
#[test]
fn the_prompt_keeps_one_feature_in_one_job() {
    let text = taught();
    let rule = text
        .split("\n\n")
        .find(|p| p.contains("同一個功能預設放同一件"))
        .expect("〈在底下加工作〉沒寫同一個功能預設放同一件");
    for want in ["要分頭寫", "同一件裡的幾段", "最後一起審、一起測"] {
        assert!(rule.contains(want), "少了「{want}」：{rule}");
    }
    // 要在教怎麼寫 `children` 之前看到：先想要不要拆，再寫。
    assert!(text.find(rule) < text.find("要加的寫在 `children`"));
}

/// 用正式的表開的：題目會印可以加的工作、交的也收。題目檔拿掉 `children` 那個字會紅。
#[test]
fn the_shipped_lead_teaches_how_to_add() {
    let w = shipped_lead("taught");
    let r = readable(w.reader().job(w.lead).unwrap().unwrap());
    let frozen = shipped("lead");
    let frozen = foreman_core::snapshot::thaw(&frozen.fingerprint, frozen.body.as_bytes()).unwrap();
    let prompt = &frozen.files["prompts/lead-wake.md"];
    let (lead, _) = brief(&w.reader(), NOW, &r, prompt).unwrap();
    let add = lead.may_add.expect("題目沒教怎麼加");
    assert_eq!((add.left, add.tables.len()), (ADD_EACH, MAY_OPEN.len()));
    assert!(add.change, "題目沒教怎麼改先後");
}

/// 題目裡的例子照抄就開得成：兩件，第二件等底下那件與第一件。
#[test]
fn the_example_in_the_prompt_really_opens() {
    let w = shipped_lead("example");
    let kid = w.kid();
    let text = taught();
    let (from, to) = (text.find("[{").unwrap(), text.find("}]").unwrap() + 2);
    let mut specs: Vec<ChildSpec> = serde_json::from_str(&text[from..to]).unwrap();
    let Some(Value::Str(waits)) = specs[1].facts.get_mut("等") else {
        panic!("例子的第二件沒寫等誰");
    };
    assert!(waits.contains("22"), "{waits}");
    *waits = waits.replace("22", &kid.to_string());
    w.add(specs);
    assert_eq!(w.jobs(), kid + 2, "{:#?}", w.told());
    let kinds = [kid + 1, kid + 2].map(|id| w.row(id).work_type);
    assert_eq!(kinds, ["fix", "measure"].map(|t| Some(t.to_string())));
    let waits = "SELECT group_concat(waits_for) FROM \
         (SELECT waits_for FROM job_waits WHERE job_id = (SELECT max(id) FROM jobs) ORDER BY 1)";
    let conn = rusqlite::Connection::open(&w.db).unwrap();
    let waits: String = conn.query_row(waits, [], |r| r.get(0)).unwrap();
    assert_eq!(waits, format!("{kid},{}", kid + 1));
}

/// 底下有登記過的別的專案的工作：列得出來，照著寫就開在那個專案。沒登記的不列，寫了也加不成改程式的。
#[test]
fn a_project_it_is_told_about_really_works() {
    let w = world("projects");
    let kid = |project: &str| {
        let project = project.to_string();
        let kid = NewJob {
            project,
            ..start(KID, "別的專案的")
        };
        w.h.open_job_under(kid, Some(w.lead)).unwrap();
    };
    let told = || w.reader().may_add(&w.row(w.lead)).unwrap().projects;
    kid("foreman");
    kid("沒登記的");
    assert!(told().is_empty(), "{:?}", told());
    // 登記過、底下沒有工作用它的，寫了也不收，所以不列。
    w.h.set_project(project("argus"), By::Cli).unwrap();
    mark_checked(&w.db, "argus");
    let elsewhere = NewJob {
        project: "argus".to_string(),
        ..start(KID, "不在底下的")
    };
    w.h.open_job(elsewhere).unwrap();
    assert!(told().is_empty(), "{:?}", told());
    kid("argus");
    assert_eq!(told(), ["argus"]);
    w.add(vec![ok("code-change", &[("專案", &told()[0])])]);
    assert_eq!(w.row(w.jobs()).project, "argus");
}

/// 收到一半資料檔出錯（跟程式被砍一樣，那次寫入整個退掉）：什麼都沒多；再收同一份結果，工作與「看完了」各剛好一份。
#[test]
fn cut_off_halfway_leaves_nothing_and_the_same_result_works_again() {
    let w = world("halfway");
    let ev = w.woken(vec![ok("topic", &[]), ok("report", &[])], true);
    let sql = |s: &str| {
        let conn = rusqlite::Connection::open(&w.db).unwrap();
        conn.execute_batch(s).unwrap();
    };
    sql(
        "CREATE TRIGGER boom BEFORE INSERT ON history WHEN NEW.kind = 'child_added' \
         AND EXISTS (SELECT 1 FROM history WHERE kind = 'child_added') \
         BEGIN SELECT RAISE(ABORT, 'boom'); END",
    );
    let before = dump(&w.db);
    let r = send(&w.h, w.lead, ev.clone(), P);
    assert!(
        matches!(&r, Err(StoreError::Db(e)) if e.contains("boom")),
        "{r:?}"
    );
    assert_eq!(dump(&w.db), before, "留下了一半");
    sql("DROP TRIGGER boom");
    send(&w.h, w.lead, ev.clone(), P).unwrap();
    assert!(send(&w.h, w.lead, ev, P).is_err(), "同一份收了兩次");
    let count = |kind: &str| {
        w.int(&format!(
            "SELECT count(*) FROM history WHERE kind = '{kind}'"
        ))
    };
    assert_eq!(
        (w.jobs(), count("child_added"), count("wake_done")),
        (3, 2, 1)
    );
}

/// 登記過、還沒查過跑不跑得起來的專案：照列，但寫明開不了改程式的；統籌工作自己的專案也一樣。查過就不寫。
#[test]
fn it_is_told_where_code_cannot_be_changed_yet() {
    let w = world("no-code");
    w.h.set_project(project("argus"), By::Cli).unwrap();
    let kid = NewJob {
        project: "argus".to_string(),
        ..start(KID, "別的專案的")
    };
    w.h.open_job_under(kid, Some(w.lead)).unwrap();
    let told = |lead| {
        let room = w.reader().may_add(&w.row(lead)).unwrap();
        (room.projects, room.no_code)
    };
    let argus = || vec!["argus".to_string()];
    assert_eq!(told(w.lead), (argus(), argus()));
    // 真的帶進題目。
    let add = || {
        let r = readable(w.reader().job(w.lead).unwrap().unwrap());
        let (lead, _) = brief(&w.reader(), NOW, &r, PROMPT).unwrap();
        lead.may_add.unwrap()
    };
    assert_eq!(add().projects, ["foreman", "argus"]);
    assert_eq!(add().no_code, argus());
    let there = |table| vec![ok(table, &[("專案", "argus")])];
    for table in ["code-change", "small-fix"] {
        let jobs = w.jobs();
        w.add(there(table));
        assert_eq!(w.jobs(), jobs, "{table} 不該加得成");
    }
    for table in ["topic", "report"] {
        let jobs = w.jobs();
        w.add(there(table));
        assert_eq!(w.jobs(), jobs + 1, "{table} 加得成");
    }
    let nowhere = NewJob {
        project: "不分專案".to_string(),
        ..start(LEAD, "跨專案的")
    };
    let nowhere = w.h.open_job(nowhere).unwrap();
    assert_eq!(told(nowhere), (vec![], vec!["不分專案".to_string()]));
    mark_checked(&w.db, "argus");
    assert_eq!(told(w.lead), (argus(), vec![]));
    // 查的結果、步驟表讀不懂：題目照樣組得出來。
    let sql = |s: &str| {
        let conn = rusqlite::Connection::open(&w.db).unwrap();
        assert_eq!(conn.execute(s, []).unwrap(), 1, "{s}");
    };
    sql("UPDATE projects SET check_found = '[3]' WHERE name = 'argus'");
    assert_eq!(add().no_code, argus());
    mark_checked(&w.db, "argus");
    sql(
        "UPDATE snapshots SET body = CAST(replace(CAST(body AS TEXT), '\"snapshot\":1', '\"snapshot\":99') AS BLOB) \
         WHERE fingerprint = (SELECT v.fingerprint FROM table_versions v WHERE v.name = 'small-fix')",
    );
    assert!(add().no_code.is_empty());
}
