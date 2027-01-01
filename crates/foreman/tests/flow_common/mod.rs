//! 照一份步驟表真的走：資料檔、凍結、巡查、派工單、題目、收結果都是真的，AI 換成測試給的一個函式
//! （看派工單、回這一格交什麼）。起工人就是當場寫好結果檔，所以不等真時間。
//! 背景做的程式格子（跑檢查這類）起的是正式的 `foreman program`，在同一支程式裡當場跑完。
//!
//! 保護不到：工人程式本身（少交補正、量示意圖在 tests/said_texts.rs 用真的工人走）。
#![allow(dead_code)]

use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::store::chat::Heard;
use foreman::store::read::Reader;
use foreman::store::said::Image;
use foreman::store::writer::{Clock, Handle, Writer};
use foreman::store::{Actor, Brief, JobId, JobRow, NewJob, ProcId, Words};
use foreman::worker::message::{
    FORMAT, FilesSaid, Finish, FormSaid, HeardFile, Order, Outcome, SaidCheck, SaidSorted,
    read_order, write_finish, write_heard,
};
use foreman::worker::parts::TO_SORT_TITLE;
use foreman::worker::run::prompt_text;
use foreman::worker::service::{ServiceError, Services, Started, WorkerCommand};
use foreman::worker::watch::{Config, Watcher};
use foreman_core::criteria::Verdict;
use foreman_core::decide::{Event, Status, Why};
use foreman_core::said::CASUAL;
use foreman_core::snapshot::freeze;
use foreman_core::table::{FileError, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use super::store_common::{self, NOW, clock, send, temp_dir};

/// AI 這一格交的。
#[derive(Debug, Clone)]
pub struct Answer {
    pub outcome: Outcome,
    pub form: serde_json::Value,
    pub did: &'static str,
    pub mockups: Vec<Image>,
    /// 交的完成條件（派工單要它交時）。
    pub criteria: Option<Vec<String>>,
    /// 逐條判時每條都填這個（派工單要它判時）；沒給就不交逐條判。
    pub verdict: Option<Verdict>,
}

impl Answer {
    /// 說「過」，交 `form`（`FormSaid` 的長相）。
    pub fn passed(form: serde_json::Value) -> Answer {
        Answer {
            outcome: Outcome::Passed { children: None },
            form,
            did: "照題目做完了",
            mockups: Vec::new(),
            criteria: None,
            verdict: None,
        }
    }

    /// 停下來問你，題目在 `form` 的 `questions`。
    pub fn asking(form: serde_json::Value) -> Answer {
        Answer {
            outcome: Outcome::Asking,
            did: "做到一半，有兩件事要問",
            ..Answer::passed(form)
        }
    }

    pub fn failed(reason: &str, form: serde_json::Value) -> Answer {
        Answer {
            outcome: Outcome::Failed {
                reason: reason.to_string(),
            },
            ..Answer::passed(form)
        }
    }
}

/// 派工單要什麼就交什麼，內容是「<格子名>第 <幾> 次寫的<種類>」，都查得過；剩下的事交空的。
pub fn full(order: &Order) -> serde_json::Value {
    let body = |what: &str| format!("{}第 {} 次寫的{what}", order.step_name, order.entry);
    let texts: Vec<_> = (order.gives.iter())
        .filter(|g| !matches!(g.as_str(), "mockup" | "shots" | "leftovers"))
        .map(|g| serde_json::json!({"kind": g, "body": body(g)}))
        .collect();
    let summary: BTreeMap<&str, serde_json::Value> = (order.lines.iter())
        .map(|l| match l.as_str() {
            "how" => (l.as_str(), serde_json::json!([body("how")])),
            l => (l, body(l).into()),
        })
        .collect();
    let mut form = serde_json::json!({"texts": texts, "summary": summary});
    if order.gives.iter().any(|g| g == "review") {
        form["summary"]["look_first"] = "不用".into();
    }
    // 小修寫「要改什麼」那格：預設不用先畫示意圖。
    if order.prompt.contains("mockup_first") {
        form["summary"]["mockup_first"] = "不用".into();
    }
    if order.gives.iter().any(|g| g == "leftovers") {
        form["leftovers"] = serde_json::json!([]);
    }
    form
}

/// 工人量過的兩張圖（`c` 是指紋用的字）：手機與桌機。
pub fn two_images(c: char) -> Vec<Image> {
    let one = |name: &str, w| Image {
        name: name.to_string(),
        sha: c.to_string().repeat(64),
        w,
        h: 900,
    };
    vec![one("phone.png", 390), one("desktop.png", 1280)]
}

type Ai = Rc<RefCell<dyn FnMut(&Order) -> Answer>>;

/// 逐條判：派工單帶的每一條都抄原文、填同一個判定。
fn judged(order: &Order, verdict: Option<Verdict>) -> Option<Vec<SaidCheck>> {
    let locked = order.criteria.as_ref().filter(|_| order.checks_criteria)?;
    let verdict = verdict?;
    Some(
        (locked.items.iter())
            .map(|quote| SaidCheck {
                quote: quote.clone(),
                verdict,
                evidence: "看過了".to_string(),
                only_checks: None,
            })
            .collect(),
    )
}

#[derive(Clone)]
pub struct FakeSystem {
    ai: Ai,
    /// 每次起工人收到的（格子名, 第幾次進格, 題目）。
    pub asked: Rc<RefCell<Vec<(String, u32, String)>>>,
    /// AI 讀到的你說的話（`chat` 編號），一次讀到記一筆：派工單帶的跟題目一起讀到（扮演工人寫 `heard.json`，
    /// 跟結果檔同一刻寫好，巡查收結果那輪要先讀它）。
    pub heard: Rc<RefCell<Vec<i64>>>,
    /// 起來之後沒交結果就不見的工人（格子名, 第幾次進格）；不見過一次就拿掉。
    pub vanish: Rc<RefCell<Vec<(String, u32)>>>,
    /// 接下來幾次起的時候系統回錯（沒起來）。
    pub refuse: Rc<Cell<u32>>,
    /// 開著時起來的工人一直在做：不交結果，系統也列得出它（`units`），收掉或砍掉才不見。
    pub hang: Rc<Cell<bool>>,
    pub units: Rc<RefCell<Vec<String>>>,
}

impl FakeSystem {
    pub fn new(ai: impl FnMut(&Order) -> Answer + 'static) -> FakeSystem {
        FakeSystem {
            ai: Rc::new(RefCell::new(ai)),
            asked: Rc::default(),
            heard: Rc::default(),
            vanish: Rc::default(),
            refuse: Rc::default(),
            hang: Rc::default(),
            units: Rc::default(),
        }
    }
}

impl Services for FakeSystem {
    fn start(&self, unit: &str, cmd: &WorkerCommand) -> Result<Started, ServiceError> {
        if self.refuse.get() > 0 {
            self.refuse.set(self.refuse.get() - 1);
            return Err(ServiceError("測試：起不來".to_string()));
        }
        let dir = PathBuf::from(cmd.argv.last().unwrap());
        // 背景做的程式格子：當場跑正式的 `foreman program` 做事那段（同一支程式裡叫），結果檔寫好才回。
        if dir
            .join(foreman::engine::program::message::ORDER_FILE)
            .exists()
        {
            foreman::cmd_program::work(&dir);
            return Ok(Started::Started);
        }
        let order = read_order(&dir).unwrap().unwrap();
        self.asked
            .borrow_mut()
            .push((order.step_name.clone(), order.entry, prompt_text(&order)));
        if self.hang.get() {
            self.units.borrow_mut().push(unit.to_string());
            return Ok(Started::Started);
        }
        if !order.chat.is_empty() {
            let heard: Vec<Heard> = (order.chat.iter())
                .map(|c| Heard { id: c.id, at: NOW })
                .collect();
            self.heard.borrow_mut().extend(heard.iter().map(|h| h.id));
            let file = HeardFile {
                format: FORMAT,
                prompt_at: Some(NOW),
                heard,
            };
            write_heard(&dir, &file).unwrap();
        }
        let answer = (self.ai.borrow_mut())(&order);
        let mut vanish = self.vanish.borrow_mut();
        let gone = (vanish.iter()).position(|(s, e)| *s == order.step_name && *e == order.entry);
        if let Some(at) = gone {
            vanish.remove(at);
            return Ok(Started::Started);
        }
        let (mut form, bad) = FormSaid::read(Some(&answer.form));
        assert!(bad.is_empty(), "測試給的表格不合格：{bad:?}");
        // 請它分類的那幾句，測試沒寫怎麼分的一律填隨口（同假 AI）；過不過都一樣。
        let words: Vec<usize> = (order.to_sort.iter())
            .filter(|s| !s.optional)
            .map(|s| s.no)
            .collect();
        if form.said_sorted.is_none() && !words.is_empty() {
            form.said_sorted = Some(vec![SaidSorted {
                words,
                kind: CASUAL.to_string(),
                gist: None,
                change: None,
                change_row: None,
            }]);
        }
        let finish = Finish {
            no_model_rules: false,
            model: None,
            model_asked: None,
            format: FORMAT,
            run: Some(order.run),
            outcome: answer.outcome,
            conversation_id: None,
            ai_error: None,
            api_key_source: None,
            result_line_at: None,
            files_said: Some(FilesSaid {
                did: answer.did.to_string(),
                files: Vec::new(),
                bulk_dirs: Vec::new(),
            }),
            files_check: None,
            criteria_said: answer.criteria,
            criteria_check: judged(&order, answer.verdict),
            criteria_version: (order.criteria.as_ref())
                .filter(|_| answer.verdict.is_some())
                .map(|c| c.version),
            quote_first_gaps: Vec::new(),
            account: None,
            form: Some(form),
            mockup_files: answer.mockups,
            to_user: Vec::new(),
            prevent: order
                .prevent
                .as_ref()
                .map(|_| super::store_common::no_lesson()),
            compactions: 0,
            quota: None,
            changed: None,
            compared: false,
            again: Vec::new(),
            unreadable: false,
        };
        write_finish(&dir, &finish).unwrap();
        Ok(Started::Started)
    }
    fn stop(&self, unit: &str) -> Result<(), ServiceError> {
        self.units.borrow_mut().retain(|u| u != unit);
        Ok(())
    }
    fn kill(&self, unit: &str) -> Result<(), ServiceError> {
        self.stop(unit)
    }
    fn alive(&self, _: &str) -> Result<Vec<String>, ServiceError> {
        Ok(self.units.borrow().clone())
    }
    fn procs(&self, _: &str) -> Result<BTreeMap<String, ProcId>, ServiceError> {
        let one = |u: &String| (u.clone(), ProcId { pid: 1, started: 1 });
        Ok(self.units.borrow().iter().map(one).collect())
    }
}

pub struct Flow {
    pub root: PathBuf,
    pub db: PathBuf,
    pub h: Handle,
    pub sys: FakeSystem,
    engine: Engine<Handle, Watcher<FakeSystem>, AppendLog>,
    now: i64,
    /// 寫入那邊看的時間：只有 `flow_moving` 起的會跟著 `now` 走，其他的固定在 `NOW`、不看它。
    time: Arc<AtomicI64>,
    _writer: Writer,
}

pub fn flow(name: &str, ai: impl FnMut(&Order) -> Answer + 'static) -> Flow {
    flow_with(name, ai, |_| {})
}

/// 同 `flow`，寫入那邊的時間跟著巡查走：等日期、10 秒後送出這類看時間的才用。
pub fn flow_moving(name: &str, ai: impl FnMut(&Order) -> Answer + 'static) -> Flow {
    let time = Arc::new(AtomicI64::new(NOW));
    let at = Arc::clone(&time);
    let clock = Box::new(move || at.load(Ordering::SeqCst));
    build(name, ai, |_| {}, clock, time)
}

/// 同 `flow`，起巡查前先讓測試改設定。
pub fn flow_with(
    name: &str,
    ai: impl FnMut(&Order) -> Answer + 'static,
    set: impl FnOnce(&mut Config),
) -> Flow {
    build(name, ai, set, clock(), Arc::default())
}

fn build(
    name: &str,
    ai: impl FnMut(&Order) -> Answer + 'static,
    set: impl FnOnce(&mut Config),
    clock: Clock,
    time: Arc<AtomicI64>,
) -> Flow {
    let root = temp_dir(&format!("flow-{name}"));
    let db = root.join("foreman.db");
    std::fs::create_dir_all(root.join("runs")).unwrap();
    let writer = Writer::open(&db, clock).unwrap();
    let h = writer.handle();
    let sys = FakeSystem::new(ai);
    let config = Config::new(
        root.join("runs"),
        root.join("work"),
        vec!["/opt/foreman".into(), "worker".into()],
        vec!["/opt/foreman".to_string(), "fake-ai".to_string()],
    );
    let mut config = config;
    // 編輯器那關讀的登記資料夾：放暫存資料夾（不在就當成沒開著），不讀這台機器真的登記。
    config.editor_sessions = Some(root.join("sessions"));
    set(&mut config);
    let reader = || Reader::open(&db).unwrap();
    let watcher = Watcher::new(h.clone(), reader(), sys.clone(), config).unwrap();
    let engine = Engine::new(
        h.clone(),
        reader(),
        watcher,
        AppendLog::new(root.join("outside.log")),
        root.join("tables"),
    );
    Flow {
        root,
        db,
        h,
        sys,
        engine,
        now: NOW,
        time,
        _writer: writer,
    }
}

pub fn brief(purpose: &str, about: &str, why: &str) -> Brief {
    Brief {
        purpose: Words::new(purpose),
        about: Words::new(about),
        risk_why: Words::new(why),
        issue: None,
        know: None,
        depth: None,
        work_type: None,
        came_from: None,
        sub: None,
        due: None,
    }
}

impl Flow {
    /// 開一件、移到本週、按開始。`read` 讀表裡寫的檔。
    pub fn open(
        &self,
        table: &str,
        read: &dyn Fn(&str) -> Result<String, FileError>,
        given: &[(&str, Value)],
        brief: Brief,
    ) -> JobId {
        let (snapshot, _) = freeze(table, read).unwrap();
        let job = NewJob {
            snapshot,
            given: (given.iter())
                .map(|(k, v)| ((*k).to_string(), v.clone()))
                .collect(),
            brief,
            ..store_common::new_job("匯出待辦")
        };
        let id = self.h.open_job(job).unwrap();
        store_common::bring_in_and_start(&self.h, id);
        id
    }

    /// 巡查與網頁共用的起 AI 前那幾關（被擋的原因、頁頂提醒）。
    pub fn gate(&self) -> foreman::worker::gate::Gate {
        self.engine.hand().config().gate.clone()
    }

    pub fn reader(&self) -> Reader {
        Reader::open(&self.db).unwrap()
    }

    pub fn row(&self, job: JobId) -> JobRow {
        store_common::readable(self.reader().job(job).unwrap().unwrap()).row
    }

    pub fn status(&self, job: JobId) -> Status {
        self.row(job).job.status
    }

    /// 一輪一輪巡查到停下等你或結束，回那時的狀態。
    pub fn until_it_stops(&mut self, job: JobId) -> Status {
        for _ in 0..200 {
            let now = self.status(job);
            if !matches!(now, Status::Running { .. }) {
                return now;
            }
            self.pass(1_000);
            let report = self.engine.tick(self.now).unwrap();
            assert!(report.errors.is_empty(), "{:?}", report.errors);
        }
        panic!("走了 200 輪還沒停：{:?}", self.status(job));
    }

    /// 時間往前撥 `ms` 再巡一輪（巡查有錯就失敗）。等你答題時工作一直在跑，`until_it_stops` 用不上。
    pub fn tick_after(&mut self, ms: i64) {
        let errors = self.tick_errors(ms);
        assert!(errors.is_empty(), "{errors:?}");
    }

    /// 同 `tick_after`，那一輪該有錯時用：回印出來的錯。
    pub fn tick_errors(&mut self, ms: i64) -> Vec<String> {
        self.pass(ms);
        self.engine.tick(self.now).unwrap().errors
    }

    /// 時間往前撥，不巡。
    pub fn pass(&mut self, ms: i64) {
        self.now += ms;
        self.time.store(self.now, Ordering::SeqCst);
    }

    pub fn now(&self) -> i64 {
        self.now
    }

    /// 走到停在第 `gate` 這一關。
    pub fn until_gate(&mut self, job: JobId, gate: &str) {
        let status = self.until_it_stops(job);
        let Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        } = status
        else {
            panic!("該停在關卡 {gate}：{status:?}");
        };
        assert_eq!(self.step_name(job, step), gate);
    }

    pub fn step_name(&self, job: JobId, step: usize) -> String {
        let read = store_common::readable(self.reader().job(job).unwrap().unwrap());
        read.table.unwrap().steps[step].id.clone()
    }

    pub fn approve(&self, job: JobId) {
        let Status::WaitingYou { run, .. } = self.status(job) else {
            panic!("沒在等你：{:?}", self.status(job));
        };
        let seen = self.row(job).version;
        send(&self.h, job, Event::Approve { run }, Actor::Cli { seen }).unwrap();
    }

    /// 停在沒做完、不過時的原因。
    pub fn stopped_because(&mut self, job: JobId) -> String {
        match self.until_it_stops(job) {
            Status::WaitingYou {
                why: Why::Failed { reason } | Why::Broken { reason, .. },
                ..
            } => reason,
            other => panic!("該停在不過或沒做完：{other:?}"),
        }
    }

    /// 某一格第 `entry` 次進格收到的題目。
    pub fn asked(&self, step: &str, entry: u32) -> String {
        (self.sys.asked.borrow().iter())
            .find(|(s, e, _)| s == step && *e == entry)
            .map(|(_, _, text)| text.clone())
            .unwrap_or_else(|| panic!("沒叫過 {step} 第 {entry} 次"))
    }

    pub fn times(&self, step: &str) -> usize {
        (self.sys.asked.borrow().iter())
            .filter(|(s, _, _)| s == step)
            .count()
    }

    /// 直接查資料檔，每列接成一行、欄用 `|` 隔開。
    pub fn sql(&self, sql: &str) -> Vec<String> {
        query(&self.db, sql)
    }
}

pub fn query(db: &Path, sql: &str) -> Vec<String> {
    use rusqlite::types::Value as V;
    let conn = rusqlite::Connection::open(db).unwrap();
    let mut stmt = conn.prepare(sql).unwrap();
    let n = stmt.column_count();
    stmt.query_map([], |r| {
        (0..n)
            .map(|i| {
                Ok(match r.get::<_, V>(i)? {
                    V::Null => "空".to_string(),
                    V::Integer(n) => n.to_string(),
                    V::Text(t) => t,
                    other => format!("{other:?}"),
                })
            })
            .collect::<Result<Vec<_>, _>>()
            .map(|c| c.join("|"))
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

/// 題目拿掉「還沒分類的話」那段：那段一定再印一次原話，要數別處印了幾次時用。
pub fn without_sorting(text: &str) -> String {
    let Some((before, rest)) = text.split_once(TO_SORT_TITLE) else {
        return text.to_string();
    };
    let (_, after) = rest.split_once("過不過照原本的規矩判。\n").unwrap();
    format!("{before}{after}")
}
