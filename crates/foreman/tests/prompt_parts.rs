//! AI 收到的題目：提示詞後面接目標、你問過的題與答案、前面的格子交的、repo 的 `CLAUDE.md`、寫作風格、風險、
//! 什麼時候該問與怎麼問（手冊兩段的副本，`tables/prompts/asking.md`）、這一格要交的。
//!
//! 邊界：
//! - 假的：系統（`Sys`，起工人一律成功、起了算活著，由測試決定何時結束）。
//! - 真的：資料檔、凍結的步驟表、`Watcher` 組派工單、AI 的資料夾、派工單排成題目（`run::prompt_text`）。
//!
//! 保護不到：真的 Claude Code 讀不讀這幾段、照不照做。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;
mod worker_common;

use foreman::engine::Dispatch;
use foreman::store::read::Reader;
use foreman::store::talks::TalkWrite;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, Brief, JobId, LookAct, NewJob, ProcId, Words};
use foreman::worker::message::{read_order, run_dir};
use foreman::worker::run::prompt_text;
use foreman::worker::service::{ServiceError, Services, Started, WorkerCommand};
use foreman::worker::watch::{Config, Watcher};
use foreman_core::criteria::{ByChecks, Check, Judged, Report, Verdict};
use foreman_core::decide::{Event, Status, Why};
use foreman_core::handbook::marks;
use foreman_core::snapshot::freeze;
use foreman_core::table::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use store_common::{NOW, clock, send, temp_dir};

/// 交方向確認 → 等你 → 交計畫 → 核准（`risk` 是 low 就跳過）。寫了寫作風格。
const TABLE: &str = r#"format = 4
name = "t"
title = "t"
style = "style.md"
[facts.risk]
type = "string"
given = true
[facts.lines]
type = "int"
set_by = "count"
[[step]]
id = "confirm"
kind = "ai"
prompt = "confirm.md"
gives = ["direction"]
[[step]]
id = "ok"
kind = "gate"
title = "方向對嗎"
[[step]]
id = "plan"
kind = "ai"
prompt = "plan.md"
gives = ["plan"]
[[step]]
id = "count"
kind = "program"
action = "fake-facts"
sets = ["lines"]
[[step]]
id = "approve"
kind = "gate"
title = "核准計畫"
when = [{ fact = "risk", op = "ne", value = "low" }]
"#;

#[derive(Clone, Default)]
struct Sys(Rc<RefCell<BTreeSet<String>>>);

impl Services for Sys {
    fn start(&self, unit: &str, _: &WorkerCommand) -> Result<Started, ServiceError> {
        self.0.borrow_mut().insert(unit.to_string());
        Ok(Started::Started)
    }
    fn stop(&self, _: &str) -> Result<(), ServiceError> {
        Ok(())
    }
    fn kill(&self, _: &str) -> Result<(), ServiceError> {
        Ok(())
    }
    fn alive(&self, _: &str) -> Result<Vec<String>, ServiceError> {
        Ok(self.0.borrow().iter().cloned().collect())
    }
    fn procs(&self, _: &str) -> Result<BTreeMap<String, ProcId>, ServiceError> {
        Ok(BTreeMap::new())
    }
}

struct Rig {
    db: PathBuf,
    root: PathBuf,
    h: Handle,
    sys: Sys,
    watcher: Watcher<Sys>,
    _writer: Writer,
    now: i64,
}

fn rig(name: &str) -> Rig {
    rig_with(name, |_| {})
}

/// 起巡查前先讓測試改設定。
fn rig_with(name: &str, set: impl FnOnce(&mut Config)) -> Rig {
    let root = temp_dir(&format!("prompt-{name}"));
    let db = root.join("foreman.db");
    std::fs::create_dir_all(root.join("runs")).unwrap();
    let writer = Writer::open(&db, clock()).unwrap();
    let h = writer.handle();
    let sys = Sys::default();
    let mut config = Config::new(
        root.join("runs"),
        root.join("work"),
        vec!["/opt/foreman".into(), "worker".into()],
        vec!["/opt/foreman".to_string(), "fake-ai".to_string()],
    );
    set(&mut config);
    let reader = Reader::open(&db).unwrap();
    let watcher = Watcher::new(h.clone(), reader, sys.clone(), config).unwrap();
    Rig {
        db,
        root,
        h,
        sys,
        watcher,
        _writer: writer,
        now: NOW,
    }
}

impl Rig {
    fn open(&self, table: &str, risk: &str, brief: Brief) -> JobId {
        // 檔名有 `asks` 的題目問過「要不要先給使用者看」。
        let read = |rel: &str| {
            let ask = if rel.contains("asks") {
                "交 `look_first`。"
            } else {
                ""
            };
            Ok(format!("（{rel} 的內容）{ask}"))
        };
        let (snapshot, _) = freeze(table, &read).unwrap();
        let job = NewJob {
            snapshot,
            given: BTreeMap::from([("risk".to_string(), Value::Str(risk.to_string()))]),
            brief,
            ..store_common::new_job("匯出待辦")
        };
        let id = self.h.open_job(job).unwrap();
        store_common::bring_in_and_start(&self.h, id);
        id
    }

    fn row(&self, job: JobId) -> foreman::store::JobRow {
        let read = Reader::open(&self.db).unwrap().job(job).unwrap().unwrap();
        store_common::readable(read).row
    }

    fn status(&self, job: JobId) -> Status {
        self.row(job).job.status
    }

    fn work(&self, job: JobId) -> PathBuf {
        let dir = self.root.join(format!("work/j{job}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 起現在這一格的工人，回（起的結果, 題目）。前一個工人當成已經結束。
    fn dispatch(&mut self, job: JobId) -> (Dispatch, Option<String>) {
        let Status::Running { step, run } = self.status(job) else {
            panic!("工作 {job} 沒在跑：{:?}", self.status(job));
        };
        self.sys.0.borrow_mut().clear();
        self.now += 1_000;
        let answer = self.watcher.start_worker(self.now, job, step, run, 1);
        let dir = run_dir(&self.root.join("runs"), job, run);
        let order = read_order(&dir).unwrap();
        (answer, order.map(|o| prompt_text(&o)))
    }

    fn prompt(&mut self, job: JobId) -> String {
        let (answer, text) = self.dispatch(job);
        assert_eq!(answer, Dispatch::Done);
        text.expect("有派工單")
    }

    fn pass(&self, job: JobId) {
        let run = self.status(job).run().unwrap();
        send(
            &self.h,
            job,
            store_common::passed(run, None),
            Actor::Program,
        )
        .unwrap();
    }
}

fn brief(purpose: &str, about: &str, why: &str) -> Brief {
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

fn has(text: &str, wants: &[&str]) {
    for w in wants {
        assert!(text.contains(w), "題目少了「{w}」：\n{text}");
    }
}

#[test]
fn the_prompt_carries_goal_repo_notes_style_and_what_to_hand_in() {
    let mut r = rig("parts");
    let job = r.open(
        TABLE,
        "low",
        brief("能匯出成表格檔", "每週要貼進週報", "只加一個新指令"),
    );
    let text = r.prompt(job);
    assert!(
        text.starts_with("（confirm.md 的內容）"),
        "提示詞在最前面：\n{text}"
    );
    has(
        &text,
        &[
            "目標：能匯出成表格檔\n",
            "說明：每週要貼進週報\n",
            "## 這個 repo 的 CLAUDE.md\n沒有：",
            "## 寫作風格\n（style.md 的內容）",
            "會跳過「核准計畫」（risk 是 low），計畫不會再給使用者看",
            "風險為什麼這樣標：只加一個新指令\n",
            "方向確認全文：放進 texts，kind 寫 direction\n",
            "你要的（want）、怎麼做（how）、不做（not_doing）、做完會看到什麼（outcome）",
        ],
    );
}

#[test]
fn repo_notes_are_read_again_every_time() {
    let mut r = rig("notes");
    let job = r.open(TABLE, "high", Brief::default());
    let path = r.work(job).join("CLAUDE.md");
    // 工作資料夾要先認得是這件的，不然起工人時會搬開。
    let made = r.row(job).created_at;
    foreman::worker::watch::claim_work(&r.root.join("work"), &r.root.join("runs"), job, made)
        .unwrap();
    std::fs::create_dir_all(r.work(job)).unwrap();
    std::fs::write(&path, "測試一律用 make test 跑。\n").unwrap();
    let text = r.prompt(job);
    has(
        &text,
        &["測試一律用 make test 跑。", "目標：開工作時沒寫目標\n"],
    );
    has(
        &text,
        &["計畫寫好後會停在「核准計畫」給使用者看", "risk 是 high"],
    );
    r.pass(job);
    let run = r.status(job).run().unwrap();
    let seen = r.row(job).version;
    send(&r.h, job, Event::Approve { run }, Actor::Cli { seen }).unwrap();
    std::fs::write(&path, "測試一律用 just test 跑。\n").unwrap();
    let text = r.prompt(job);
    has(&text, &["測試一律用 just test 跑。", "（plan.md 的內容）"]);
    assert!(!text.contains("make test"), "讀到舊的：\n{text}");
    assert!(
        !text.contains("## 風險"),
        "只有交方向確認的格有風險那段：\n{text}"
    );
}

/// 讀不到說明檔：這一格停在沒做完、原因寫哪個檔，不起工人、不留著每輪重試。
#[test]
fn unreadable_repo_notes_stop_the_step() {
    for (name, broken) in [("binary", true), ("folder", false)] {
        let mut r = rig(&format!("unreadable-{name}"));
        let job = r.open(TABLE, "high", Brief::default());
        let made = r.row(job).created_at;
        foreman::worker::watch::claim_work(&r.root.join("work"), &r.root.join("runs"), job, made)
            .unwrap();
        let path = r.work(job).join("CLAUDE.md");
        if broken {
            std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        } else {
            std::fs::create_dir_all(&path).unwrap();
        }
        let (answer, text) = r.dispatch(job);
        assert_eq!(answer, Dispatch::Done, "{name}：不該留著下一輪再來");
        assert_eq!(text, None, "{name}：不該有派工單");
        assert!(r.sys.0.borrow().is_empty(), "{name}：不該起工人");
        let Status::WaitingYou {
            why: Why::Broken { reason, .. },
            ..
        } = r.status(job)
        else {
            panic!("{name}：{:?}", r.status(job));
        };
        assert!(
            reason.contains("CLAUDE.md") && reason.contains("讀不到"),
            "{reason}"
        );
    }
}

/// 讀前面格子交的那一段：有交的放全文與示意圖檔名；這次跳過的、還沒走到的寫明。
#[test]
fn what_earlier_steps_handed_in_is_in_the_prompt() {
    let step = |id: &str, rest: &str| {
        format!("[[step]]\nid = \"{id}\"\nkind = \"ai\"\nprompt = \"{id}.md\"\n{rest}\n")
    };
    let table = [
        "format = 4\nname = \"t\"\ntitle = \"t\"\n[facts.ui]\ntype = \"bool\"\ngiven = true\n",
        &step("plan", r#"gives = ["plan", "mockup"]"#),
        &step(
            "look",
            "gives = [\"review\"]\nwhen = [{ fact = \"ui\", op = \"eq\", value = true }]",
        ),
        &step("build", r#"reads = ["plan", "look"]"#),
        "[[step]]\nid = \"end\"\nkind = \"gate\"\ntitle = \"t\"\n",
    ]
    .concat();
    let mut f = flow_common::flow("reads", |o| {
        let mut answer = flow_common::Answer::passed(flow_common::full(o));
        if o.step_name == "plan" {
            answer.mockups = vec![foreman::store::said::Image {
                name: "phone.png".to_string(),
                sha: "a".repeat(64),
                w: 1,
                h: 1,
            }];
        }
        answer
    });
    let read = |rel: &str| Ok(format!("（{rel} 的內容）"));
    let given = [("ui", Value::Bool(false))];
    let job = f.open(&table, &read, &given, Brief::default());
    f.until_gate(job, "end");
    has(
        &f.asked("build", 1),
        &[
            "### plan 那格交的計畫（第 1 次寫的那份）\nplan第 1 次寫的plan\n",
            "### plan 那格交的示意圖\nphone.png\n",
            "### look 那格\n跳過了：ui 不是 true。\n",
        ],
    );
    let row = f.row(job);
    let none = f.reader().handed(&row, &["later".to_string()]).unwrap();
    assert_eq!(none[0].missing.as_deref(), Some("還沒交：還沒走到那格。"));
}

/// 風險那句的另外兩種：條件要看之後算的資料；表裡沒有核准計畫那一關。
#[test]
fn the_risk_line_follows_the_table() {
    let later = TABLE.replace(
        r#"fact = "risk", op = "ne", value = "low""#,
        r#"fact = "lines", op = "gt", value = 50"#,
    );
    let no_gate = TABLE
        .split("[[step]]\nid = \"approve\"")
        .next()
        .unwrap()
        .to_string();
    for (name, table, want) in [
        ("later", later, "要看之後算出的 lines"),
        ("no-gate", no_gate, "沒有核准計畫那一關"),
    ] {
        let mut r = rig(&format!("risk-{name}"));
        let job = r.open(&table, "low", Brief::default());
        has(&r.prompt(job), &[want]);
    }
}

/// 使用者開著〔做到好〕：該停的、要看之後才知道停不停的，都不能再說會停下來給使用者看；本來就會跳過的照舊。關掉就恢復。
#[test]
fn the_risk_line_does_not_promise_a_stop_when_going_all_the_way() {
    let later = TABLE.replace(
        r#"fact = "risk", op = "ne", value = "low""#,
        r#"fact = "lines", op = "gt", value = 50"#,
    );
    let through = "使用者開了〔做到好〕：計畫審過就往下做，不會停在「核准計畫」給使用者看";
    for (name, table, risk, on, off) in [
        ("stops", TABLE, "high", through, "計畫寫好後會停在"),
        ("later", &later, "low", through, "要看之後算出的 lines"),
        ("skips", TABLE, "low", "會跳過「核准計畫」", "〔做到好〕"),
    ] {
        for (given, locked) in [(true, false), (false, false), (true, true), (false, true)] {
            let mut r = rig(&format!("through-{name}-{given}-{locked}"));
            let job = r.open(table, risk, brief("匯出", "", "只加一個指令"));
            let sql = "INSERT INTO grants VALUES (?1, 'through', ?2, NULL, 'web', 1)";
            let db = rusqlite::Connection::open(&r.db).unwrap();
            db.execute(sql, rusqlite::params![job, given]).unwrap();
            if locked {
                let sql = "UPDATE jobs SET state = json_set(state, '$.criteria.locked', json('{\"version\":1,\"items\":[\"甲\"]}')), version = version + 1 WHERE id = ?1";
                db.execute(sql, [job]).unwrap();
            }
            let text = r.prompt(job);
            // 說了不會停或還不知道、條件又核准過的，才補一句變了會停。
            let but = text.contains("例外：完成條件核准過");
            assert_eq!(
                but,
                locked && (given || name != "stops"),
                "{name}、{given}：{text}"
            );
            let (want, not) = match given || name == "skips" {
                true => (on, off),
                false => (off, on),
            };
            assert!(text.contains(want), "{name}、{given}：{text}");
            assert!(!text.contains(not), "{name}、{given}：{text}");
        }
    }
}

/// 使用者在方向確認那頁勾、取消勾〔計畫寫好先停下給我看〕、又按〔改方向〕：重寫方向的題目，勾著的寫一定會停、取消勾的寫明是使用者改低的，開工作時那份理由寫成當時標高還是標低的，
/// 不會把標高的理由讀成跳過計畫的理由。沒動過的一字不動；開著〔做到好〕時，勾著的照樣寫一定會停、改低的照樣用改低那句。
#[test]
fn the_risk_line_says_when_you_changed_it() {
    let table = TABLE.replace(
        "id = \"ok\"\nkind = \"gate\"\ntitle = \"方向對嗎\"",
        "id = \"ok\"\nkind = \"gate\"\ntitle = \"方向對嗎\"\nask = \"confirm_direction\"\nreject_to = \"confirm\"",
    )
    .replace(
        "title = \"核准計畫\"",
        "title = \"核准計畫\"\nask = \"approve_plan\"",
    );
    assert_ne!(table, TABLE);
    let low = "使用者把風險改成低，計畫不會再給使用者看；範圍要在方向確認裡寫完整。\n";
    let high = "使用者把風險改成高，計畫寫好後會停在「核准計畫」給使用者看。\n";
    let marked = "這份計畫標了要使用者本人看：寫好、審過後一定會停在「核准計畫」給使用者看。\n";
    let through = "使用者開了〔做到好〕：計畫審過就往下做";
    let (was_high, was_low) = (
        "開工作時標高的理由：會動到結帳\n",
        "開工作時標低的理由：會動到結帳\n",
    );
    let plain = "風險為什麼這樣標：會動到結帳\n";
    // （名字, 開工作時標的, 依序勾或取消勾, 開著〔做到好〕, 停不停那句, 理由那句）
    type Case<'a> = (&'a str, &'a str, &'a [bool], bool, &'a str, &'a str);
    let cases: [Case; 8] = [
        (
            "same",
            "high",
            &[],
            false,
            "\n計畫寫好後會停在「核准計畫」給使用者看。\n",
            plain,
        ),
        (
            "same-low",
            "low",
            &[],
            false,
            "這件會跳過「核准計畫」（risk 是 low）",
            plain,
        ),
        ("hl", "high", &[false], false, low, was_high),
        ("lh", "low", &[true], false, marked, was_low),
        ("hlh", "high", &[false, true], false, marked, was_high),
        ("lhl", "low", &[true, false], false, low, was_low),
        ("hl-through", "high", &[false], true, low, was_high),
        ("lh-through", "low", &[true], true, marked, was_low),
    ];
    for (name, given, ticks, all_the_way, stop, why) in cases {
        let mut r = rig(&format!("risk-set-{name}"));
        let job = r.open(&table, given, brief("匯出", "", "會動到結帳"));
        r.pass(job);
        for on in ticks {
            let actor = Actor::Web {
                seen: r.row(job).version,
            };
            let look = LookAct {
                job,
                on: *on,
                why: None,
                actor,
                editor: false,
            };
            r.h.look(look).unwrap();
        }
        if all_the_way {
            let sql = "INSERT INTO grants VALUES (?1, 'through', 1, NULL, 'web', 1)";
            let db = rusqlite::Connection::open(&r.db).unwrap();
            db.execute(sql, [job]).unwrap();
        }
        let back = Event::Reject {
            run: r.status(job).run().unwrap(),
            note: "範圍寫完整".to_string(),
        };
        let seen = r.row(job).version;
        send(&r.h, job, back, Actor::Web { seen }).unwrap();
        let text = r.prompt(job);
        assert!(text.contains(stop), "{name} 少了「{stop}」：{text}");
        assert!(text.contains(why), "{name} 少了「{why}」：{text}");
        for other in [low, high, marked, through, was_high, was_low, plain] {
            let want = other == stop || other == why;
            assert_eq!(text.contains(other), want, "{name}「{other}」：{text}");
        }
    }
}

/// 設了產出資料夾（派工單有暫存處）才講給使用者看的檔放哪；有示意圖時講它在哪：之後的格子「照它做」，
/// 要交示意圖的格子（退回重畫）是「被退回了」。沒設、沒有示意圖時兩句都沒有，題目跟以前一樣。
#[test]
fn the_hand_over_folders_are_mentioned_only_when_they_are_set() {
    let brief = |mockup: bool| {
        let mut b = serde_json::json!({"title": "畫首頁"});
        if mockup {
            b["mockup"] = serde_json::json!({"n": 2, "dir": "/srv/out/1-畫首頁/mockups/2"});
        }
        serde_json::from_value(b).unwrap()
    };
    let to_user =
        "放進目前所在資料夾最上層的 foreman-to-user/（只放檔，不放資料夾），不用列進改檔清單";
    let follow = "示意圖最新一版（第 2 版）在 foreman-from-user/mockups/，畫面照它做";
    let redraw = "上一版（第 2 版）在 foreman-from-user/mockups/，被退回了，照退回的意見改";
    let mut o = worker_common::order("照下面做。", Vec::new());
    o.brief = Some(brief(false));
    let plain = prompt_text(&o);
    for not in [to_user, "foreman-from-user", "foreman-to-user"] {
        assert!(!plain.contains(not), "沒設不提：{plain}");
    }
    o.staging = Some(PathBuf::from("/srv/out/.foreman-staging/j7-r2"));
    o.brief = Some(brief(true));
    has(&prompt_text(&o), &[to_user, follow]);
    assert!(!prompt_text(&o).contains("被退回了"));
    o.gives = vec!["mockup".to_string()];
    let text = prompt_text(&o);
    has(
        &text,
        &[
            redraw,
            "PNG 檔，放在目前所在的資料夾裡（不要放進 foreman-to-user/）",
        ],
    );
    assert!(!text.contains("畫面照它做"), "{text}");
}

/// 派工單帶這件工作那段（`brief` 是 JSON）、要交 `gives` 的題目。
fn told(gives: &str, brief: serde_json::Value) -> String {
    let mut o = worker_common::order("照下面做。", Vec::new());
    o.brief = Some(serde_json::from_value(brief).unwrap());
    o.gives = vec![gives.to_string()];
    prompt_text(&o)
}

/// 講解那段：派工單要才多，其他一字不差；寫明先審完、過了才寫、四段標題，不列進「少了會請你補」的清單。
#[test]
fn the_explanation_is_one_extra_section_and_nothing_else_changes() {
    use foreman::worker::parts::EXPLAIN_ASK;
    let mut o = worker_common::order("審這次的改動。", Vec::new());
    o.gives = vec!["review".to_string()];
    let plain = prompt_text(&o);
    o.explain = true;
    let asked = prompt_text(&o);
    assert_eq!(asked.matches(EXPLAIN_ASK).count(), 1);
    assert_eq!(asked.replace(EXPLAIN_ASK, ""), plain);
    assert!(!plain.contains("explain"), "{plain}");
    has(
        EXPLAIN_ASK,
        &[
            "先照上面審完、結果定了，再寫這份",
            "結果是「不過」就不用寫",
            "kind 寫 explain",
            "\n## 這是什麼\n## 分哪幾塊\n## 拿一個真實例子走一遍\n## 為什麼這樣做，不那樣做\n",
            "不出考題",
        ],
    );
    let list = asked.split("## 這一格要交的").nth(1).unwrap();
    assert!(!list.contains("講解"), "{list}");
}

/// 使用者在編輯器改過再交還（`editor_edits`）：說明照每次印、標明是那邊的 AI 記的；實作要重讀、不改回去，
/// 審程式的照常全審、衝突填看不出來，交接只知道有這回事；沒交還過一句都不印。
#[test]
fn hand_backs_are_worded_for_each_step() {
    let edits = serde_json::json!({"title": "t", "editor_edits": [
        {"at": NOW, "note": "按鈕字改短\n順手修錯字"},
        {"at": NOW + 60_000, "note": "加一欄"},
    ]});
    let head = "在編輯器改過程式再交還，改了什麼、為什麼如下（那邊的 AI 記的，不是他的原話）";
    let notes = [
        "交還時寫的：\n  按鈕字改短\n  順手修錯字\n",
        "交還時寫的：\n  加一欄\n",
        "（交還的說明到這裡）",
    ];
    let reread = "檔案跟你上次看到的可能不一樣，先重讀；他改的不要改回去，非改不可寫在交的說明裡。";
    let judge = "照常全部審。跟鎖住的完成條件衝突的那條填看不出來（cant_tell），證據寫是哪一處。";
    for (gives, want) in [
        ("pr", Some(reread)),
        ("review", Some(judge)),
        ("handoff", None),
    ] {
        let text = told(gives, edits.clone());
        has(&text, &[head]);
        has(&text, &notes);
        for line in [reread, judge] {
            assert_eq!(text.contains(line), want == Some(line), "{gives}：{text}");
        }
    }
    let plain = told("pr", serde_json::json!({"title": "t"}));
    assert!(!plain.contains("交還"), "{plain}");
}

/// files 那句：同一次進格中間被拿去改再交還（`this_entry`、重試過）才多「也包含使用者在編輯器改的」；
/// 收過之後退回實作是新的一次進格，開始時的底已經含他改的，照舊那句（加了會被判成沒變、多補正一輪）。
#[test]
fn files_count_hand_backs_only_in_the_same_entry() {
    let said = |this_entry: bool, retried: bool| {
        let mut o = worker_common::order("照下面做。", Vec::new());
        let brief = serde_json::json!({"title": "t", "editor_edits": [
            {"at": NOW, "note": "加一欄", "this_entry": this_entry},
        ]});
        o.brief = Some(serde_json::from_value(brief).unwrap());
        o.gives = vec!["pr".to_string()];
        o.check_files = true;
        o.retried = retried;
        prompt_text(&o)
    };
    let theirs = "交結果時 files 要包含前面那幾次改的檔，也包含使用者在編輯器改的。";
    let before = "交結果時 files 要包含前面那幾次改的檔。";
    let only = "交結果時 files 只列收到這段題目之後你改的檔。";
    for (this_entry, retried, want) in [
        (true, true, theirs),
        (false, true, before),
        (false, false, only),
        (true, false, only),
    ] {
        let text = said(this_entry, retried);
        let got: Vec<&str> = [theirs, before, only]
            .into_iter()
            .filter(|l| text.contains(l))
            .collect();
        assert_eq!(
            got,
            [want],
            "this_entry={this_entry} retried={retried}：{text}"
        );
    }
}

/// 小修的「要改什麼」在示意圖之前就鎖了，兩邊不同時照哪個看示意圖那關是誰過的：他自己按過的照圖，〔做到好〕代過的照他看過的字。
/// 沒寫是誰過的（一般工作）照舊「畫面照它做」；拍改完的畫面的只拿來對照。每種只印自己那一句，不打架。
#[test]
fn ui_shots_which_wins_depends_on_who_passed_the_drawing() {
    let brief = |by_you: Option<bool>| serde_json::json!({"title": "t", "mockup": {"n": 1, "dir": "/srv/m/1", "by_you": by_you}});
    let all = [
        "畫面照它做",
        "使用者看過、按了可以：畫面照示意圖，照它做不算多做",
        "使用者沒看過這張圖：跟「要改什麼」不同時照「要改什麼」",
        "拿來對照，不要交這裡的圖",
    ];
    for (gives, by_you, want) in [
        ("pr", None, 0),
        ("pr", Some(true), 1),
        ("review", Some(true), 1),
        ("pr", Some(false), 2),
        ("review", Some(false), 2),
        ("shots", None, 3),
    ] {
        let text = told(gives, brief(by_you));
        let got: Vec<usize> = (0..all.len()).filter(|i| text.contains(all[*i])).collect();
        assert_eq!(got, [want], "{gives} {by_you:?}：{text}");
    }
}

/// 他按〔開始〕之後說過的話：派工單帶了就印，沒有示意圖（沒畫、或複製不成）也在、而且不提示意圖；只有審程式的多一句「填看不出來」。
#[test]
fn ui_shots_what_you_said_while_drawing_stays_without_the_drawing() {
    let brief = serde_json::json!({"title": "t", "mockup_talk": ["不要那行說明", "按鈕改成紅的"]});
    let want = "- 不要那行說明\n- 按鈕改成紅的\n這些話優先於「要改什麼」與完成條件，照它改";
    let mut drawn = brief.clone();
    drawn["mockup"] = serde_json::json!({"n": 1, "dir": "/srv/m/1"});
    has(
        &told("pr", drawn),
        &["這些話優先於「要改什麼」、完成條件與示意圖，照它改"],
    );
    let judge = "最後算數的那句衝突時，那條填看不出來（cant_tell），證據寫是哪一句；被後面的話或改過的完成條件蓋掉的早先那句不算衝突";
    for (gives, judges) in [("pr", false), ("review", true)] {
        let text = told(gives, brief.clone());
        has(&text, &[want]);
        assert_eq!(text.contains(judge), judges, "{gives}：{text}");
    }
    assert!(!told("pr", serde_json::json!({"title": "t"})).contains("使用者中途說過的話"));
}

/// 使用者中途說過的話，每種格子各印哪幾句：讀得到計畫的是一般工作，優先於的東西與多的一句照格子換；
/// 小修的實作與審程式一字不差（期望值抄改之前印的）。
#[test]
fn what_you_said_is_worded_for_each_step() {
    let told = |gives: &[&str], reads: &[&str], drawn: bool| {
        let mut brief = serde_json::json!({"title": "t", "mockup_talk": ["加備註欄"]});
        if drawn {
            brief["mockup"] = serde_json::json!({"n": 1, "dir": "/srv/m/1"});
        }
        let mut o = worker_common::order("照下面做。", Vec::new());
        o.brief = Some(serde_json::from_value(brief).unwrap());
        o.gives = gives.iter().map(ToString::to_string).collect();
        let read =
            |kind: &&str| serde_json::json!({"step": kind, "texts": [{"kind": kind, "body": "x"}]});
        let reads: Vec<_> = reads.iter().map(read).collect();
        o.reads = serde_json::from_value(reads.into()).unwrap();
        let text = prompt_text(&o);
        let from = text.find("使用者中途說過的話（舊的在前）：\n").unwrap();
        let rest = &text[from..];
        rest[..rest.find("\n\n").unwrap()].to_string()
    };
    let head = |over: &str| {
        format!(
            "使用者中途說過的話（舊的在前）：\n- 加備註欄\n這些話優先於{over}，照它改不算多做；互相衝突時照比較晚說的那句。"
        )
    };
    let judge = "\n某條完成條件跟這幾句裡最後算數的那句衝突時，那條填看不出來（cant_tell），證據寫是哪一句；被後面的話或改過的完成條件蓋掉的早先那句不算衝突。";
    let write = "\n要求改東西的，寫進計畫與完成條件。";
    let check = "\n要求改東西、計畫或完成條件卻沒寫進去或寫得相反的，結果填不過，reason 照抄那句；被後面的話蓋掉的早先那句不算。不是要求改東西的不算沒做到；叫你先別合、先等一下的也不算。";
    let merged = |last: &str| {
        format!(
            "\n完成條件跟這些話衝突時，照這些話判達到沒有。這件已經合併，不要動手改；說了要做、這次沒做到的，每一句{last}；不是要求改東西的不用列。"
        )
    };
    let list = merged("列成一件剩下的事");
    let note = merged("寫進交接全文");
    let small = ["direction", "pr"];
    let big = ["plan", "pr"];
    let both = ["handoff", "leftovers"];
    /// 交什麼、讀得到什麼、沒有示意圖時優先於、有示意圖時優先於、多的一句。
    type Row<'a> = (&'a [&'a str], &'a [&'a str], &'a str, &'a str, &'a str);
    let rows: [Row; 9] = [
        (
            &["pr"],
            &small[..1],
            "「要改什麼」與完成條件",
            "「要改什麼」、完成條件與示意圖",
            "",
        ),
        (
            &["review"],
            &small,
            "「要改什麼」與完成條件",
            "「要改什麼」、完成條件與示意圖",
            judge,
        ),
        (
            &["pr"],
            &["plan", "review"],
            "核准的計畫與完成條件",
            "核准的計畫、完成條件與示意圖",
            "",
        ),
        (
            &["review"],
            &big,
            "核准的計畫與完成條件",
            "核准的計畫、完成條件與示意圖",
            judge,
        ),
        (
            &["plan"],
            &["direction"],
            "確認過的方向",
            "確認過的方向與示意圖",
            write,
        ),
        (
            &["review"],
            &["direction", "plan"],
            "確認過的方向",
            "確認過的方向與示意圖",
            check,
        ),
        (&both, &big, "計畫與完成條件", "計畫與完成條件", &list),
        (
            &both,
            &small,
            "「要改什麼」與完成條件",
            "「要改什麼」與完成條件",
            &list,
        ),
        (&both[..1], &big, "計畫與完成條件", "計畫與完成條件", &note),
    ];
    for (gives, reads, plain, drawn, more) in rows {
        for (has_drawing, over) in [(false, plain), (true, drawn)] {
            let want = format!("{}{more}", head(over));
            assert_eq!(told(gives, reads, has_drawing), want, "{gives:?} {reads:?}");
        }
    }
}

/// 改完的畫面在哪、拍的 AI 說了什麼，一起印給看圖的 AI；拍的那格講檔名、寬度，跟程式查的同一套字。
#[test]
fn ui_shots_come_with_what_the_photographer_said() {
    let shots = serde_json::json!({"dir": "/srv/m/2", "did": "拍了搜尋頁；桌機那張右邊被切掉"});
    let text = told("review", serde_json::json!({"title": "t", "shots": shots}));
    has(
        &text,
        &["foreman-from-user/shots/，拍的 AI 說：拍了搜尋頁；桌機那張右邊被切掉\n"],
    );
    let text = told("shots", serde_json::json!({"title": "t"}));
    has(
        &text,
        &[
            "檔名要有 phone，桌機寬度的檔名要有 desktop（至少 1000 像素寬）",
            "did 第一句寫為什麼拍不到",
        ],
    );
}

const ASKING_FILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tables/prompts/asking.md"
);

#[test]
fn ai_steps_get_the_asking_rules_and_old_orders_do_not() {
    // 題目檔只留記號，派工時從手冊換進來。
    let asking = std::fs::read_to_string(ASKING_FILE).unwrap();
    let ids: Vec<String> = (marks(&asking).unwrap().iter())
        .map(|(_, id)| id.to_string())
        .collect();
    assert_eq!(ids, ["clarify/unsure", "clarify/ask"]);
    let firsts = ["不確定的訊號", "問之前先查"];
    let skills = temp_dir("prompt-asking-handbook");
    std::fs::create_dir_all(skills.join("clarify")).unwrap();
    let handbook: String = (ids.iter().zip(firsts))
        .map(|(id, body)| format!("<!-- 標準開始 {id} -->\n{body}\n<!-- 標準結束 {id} -->\n"))
        .collect();
    std::fs::write(skills.join("clarify/SKILL.md"), handbook).unwrap();
    // 控制程式組的派工單：AI 格子一律准問，題目印出兩段（不帶記號那幾行）與交題目的格式。
    let mut r = rig_with("asking", |c| c.handbook = Some(skills));
    let job = r.open(TABLE, "low", brief("能匯出成表格檔", "", "只加一個新指令"));
    let text = r.prompt(job);
    for first in firsts {
        assert!(text.contains(first), "題目少了「{first}」：\n{text}");
    }
    has(&text, &["## 什麼時候該問、怎麼問", "`outcome` 填 `asking`"]);
    assert!(!text.contains("<!--"), "記號那幾行不印：\n{text}");
    // 替使用者決定的寫在他看得到的全文；`did` 核准那張卡不印。
    has(&text, &["寫進這一格交的全文"]);
    assert!(!text.contains("把替他決定了什麼寫進 `did`"), "{text}");
    // 舊派工單（不准問）：兩段都不印。
    let o = worker_common::order("照下面做。", Vec::new());
    let plain = prompt_text(&o);
    for first in firsts {
        assert!(!plain.contains(first), "不准問的也印了：\n{plain}");
    }
    assert!(!plain.contains("什麼時候該問"));
}

#[test]
fn answers_are_printed_with_who_picked_them() {
    let answered = |text: &str, picked: &str, how: &str| foreman::worker::message::Answered {
        text: text.to_string(),
        context: Some("你只說「表格檔」".to_string()),
        key: "k".to_string(),
        picked: picked.to_string(),
        how: how.to_string(),
    };
    let mut o = worker_common::order("照下面做。", Vec::new());
    assert!(!prompt_text(&o).contains("你問過的題"), "沒答過不印");
    o.answers = vec![
        answered("匯出格式", "CSV", "chosen"),
        answered("已完成的要不要一起", "一起匯出", "default"),
        answered("檔名帶不帶日期", "帶", foreman::store::HOW_AUTO),
        answered("分隔用逗號還是分號", "逗號", foreman::store::HOW_KEPT),
    ];
    has(
        &prompt_text(&o),
        &[
            "## 你問過的題，使用者的答案\n",
            "- 匯出格式 → CSV（使用者選的）\n  背景：你只說「表格檔」\n",
            "- 已完成的要不要一起 → 一起匯出（使用者沒回，先照你的建議做，之後可能改選）\n",
            "- 檔名帶不帶日期 → 帶（程式先照你的建議答了，使用者之後可能改選）\n",
            "- 分隔用逗號還是分號 → 逗號（使用者之前選過同一題，照他上次選的）\n",
        ],
    );
}

/// AI 先替使用者選的題印成一段，在這次問過的題那段後面：照建議的、改選過的（寫原本是什麼）各一行，最後一句叫它照改的做。
/// 沒有就不印（舊派工單一字不差）。
#[test]
fn picks_are_printed_after_the_answers() {
    use foreman::worker::message::{Answered, Picked};
    let mut o = worker_common::order("照下面做。", Vec::new());
    assert!(!prompt_text(&o).contains("AI 先替使用者選的"), "沒有不印");
    o.answers = vec![Answered {
        text: "匯出格式".to_string(),
        context: None,
        key: "csv".to_string(),
        picked: "CSV".to_string(),
        how: "chosen".to_string(),
    }];
    o.picks = vec![
        Picked {
            text: "「暢銷」照哪一個榜算？".to_string(),
            picked: "全通路週榜".to_string(),
            was: Some("這家門市近 30 天賣最多的".to_string()),
            kept: false,
        },
        Picked {
            text: "排序放第幾個".to_string(),
            picked: "放第二個".to_string(),
            was: None,
            kept: false,
        },
        // 改選過又改回 AI 原本的建議：`was` 跟現在的一樣，不寫成「原本是」自己。
        Picked {
            text: "要不要附封面".to_string(),
            picked: "要".to_string(),
            was: Some("要".to_string()),
            kept: false,
        },
        Picked {
            text: "「暢銷」要不要算預購".to_string(),
            picked: "不算".to_string(),
            was: None,
            kept: true,
        },
        // 沿用的題改選過：原本是使用者之前選的，不寫成 AI 的建議。
        Picked {
            text: "書名要不要加副標".to_string(),
            picked: "不加".to_string(),
            was: Some("加".to_string()),
            kept: true,
        },
        Picked {
            text: "作者要不要列譯者".to_string(),
            picked: "列".to_string(),
            was: Some("列".to_string()),
            kept: true,
        },
    ];
    let text = prompt_text(&o);
    has(
        &text,
        &[
            "## AI 先替使用者選的\n",
            "- 「暢銷」照哪一個榜算？ → 全通路週榜（使用者改選的，原本是「這家門市近 30 天賣最多的」）\n",
            "- 排序放第幾個 → 放第二個（照建議，使用者還沒改）\n",
            "- 要不要附封面 → 要（使用者改選過，最後選回你原本的建議）\n",
            "- 「暢銷」要不要算預購 → 不算（沿用使用者之前選的）\n",
            "- 書名要不要加副標 → 不加（使用者改選的，原本沿用他之前選的「加」）\n",
            "- 作者要不要列譯者 → 列（使用者改選過，最後選回他之前選的）\n",
            "使用者改選過的照他選的做，不要再問同一題",
        ],
    );
    let (answers, picks) = (
        text.find("## 你問過的題").unwrap(),
        text.find("## AI 先替使用者選的").unwrap(),
    );
    assert!(answers < picks, "{text}");
}

/// 還沒送到的你說的話印成一段、在答案那段前面；沒有就不印（舊派工單一字不差）。
#[test]
fn unsent_chat_is_printed_before_the_answers() {
    let mut o = worker_common::order("照下面做。", Vec::new());
    assert!(!prompt_text(&o).contains("使用者跟你說的話"), "沒有話不印");
    o.chat = vec![
        foreman::store::chat::ChatLine {
            id: 7,
            text: "欄位順序照畫面上的".to_string(),
            at: NOW,
        },
        foreman::store::chat::ChatLine {
            id: 9,
            text: "日期用台北時間".to_string(),
            at: NOW,
        },
    ];
    o.answers = vec![foreman::worker::message::Answered {
        text: "匯出格式".to_string(),
        context: None,
        key: "csv".to_string(),
        picked: "CSV".to_string(),
        how: "chosen".to_string(),
    }];
    let text = prompt_text(&o);
    has(
        &text,
        &[
            "## 使用者跟你說的話\n照這幾句調整你做的事；這幾句你可能已經讀過，照最新的做。\n- （12/9 說的）欄位順序照畫面上的\n- （12/9 說的）日期用台北時間\n",
        ],
    );
    let (chat, answers) = (
        text.find("## 使用者跟你說的話").unwrap(),
        text.find("## 你問過的題").unwrap(),
    );
    assert!(chat < answers, "對話那段在答案前面");
}

/// 「做到一半收到使用者的話時」只給控制程式派的格子（派工單帶這件工作那段的）；舊派工單沒有，審查的格子也沒有（話不給它）。
#[test]
fn the_midway_section_is_only_for_steps_that_get_your_words() {
    let o = worker_common::order("照下面做。", Vec::new());
    assert!(o.brief.is_none());
    assert!(!prompt_text(&o).contains("做到一半收到使用者的話時"));
    let mut r = rig("parts-midway");
    let job = r.open(TABLE, "low", brief("能匯出成表格檔", "", "只加一個新指令"));
    let text = r.prompt(job);
    has(
        &text,
        &["## 做到一半收到使用者的話時\n", "files 與文字照整格交"],
    );
    let mut o = worker_common::order("照下面做。", Vec::new());
    o.brief = Some(serde_json::from_value(serde_json::json!({"title": "加搜尋"})).unwrap());
    for (gives, printed) in [("pr", true), ("review", false)] {
        o.gives = vec![gives.to_string()];
        let text = prompt_text(&o);
        assert_eq!(
            text.contains("做到一半收到使用者的話時"),
            printed,
            "{gives}"
        );
    }
}

fn said(text: &str) -> foreman::store::chat::ChatLine {
    foreman::store::chat::ChatLine {
        id: 7,
        text: text.to_string(),
        at: NOW,
    }
}

/// 審查的題目看得到你說過、還沒有人照做的話：沒做到的判不過，「先別合」這種不算；沒有就不印。
/// 寫的不是「照這幾句調整你做的事」：審查不改檔。
#[test]
fn waiting_words_are_listed_for_a_review_to_judge() {
    let mut o = worker_common::order("審這份。", Vec::new());
    o.gives = vec!["review".to_string()];
    assert!(!prompt_text(&o).contains("還沒有人照做的話"), "沒有話不印");
    o.waiting_words = vec![said("先別合，還要加匯出"), said("謝謝")];
    let text = prompt_text(&o);
    has(
        &text,
        &[
            "## 使用者說過、還沒有人照做的話\n你不改檔。要求改東西、這份裡卻還沒做到的，結果填不過，reason 照抄那句。\n\
             不是要求改東西的不算沒做到；叫你先別合、先等一下的也不算，照常判：合併前程式會停下給使用者看。\n\
             - （12/9 說的）先別合，還要加匯出\n- （12/9 說的）謝謝\n",
        ],
    );
    assert!(!text.contains("照這幾句調整你做的事"), "{text}");
}

/// 使用者說過的話分好類：現況排在題目最前面、每一格都有；請審查分的接在「還沒有人照做的話」後面。
/// 沒東西時一字不差；有更晚的話時，先寫明照晚的做。
#[test]
fn what_he_said_comes_first_and_the_review_is_asked_to_sort_the_rest() {
    use foreman::store::sorted::{SortedItem, ToSort};
    let mut o = worker_common::order("照下面做。", Vec::new());
    o.limit_min = Some(30);
    o.gives = vec!["review".to_string()];
    o.waiting_words = vec![said("還要加匯出")];
    let plain = prompt_text(&o);
    assert!(!plain.contains("分好類") && !plain.contains("said_sorted"));
    let item = |n, kind: &str, gist: &str| SortedItem {
        n,
        kind: kind.to_string(),
        gist: gist.to_string(),
        quote: "我再想想".to_string(),
        said_at: NOW,
    };
    o.sorted = vec![
        item(2, "talking", "沒貨的排哪"),
        item(1, "settled", "只顯示有沒有貨"),
        item(3, "settled", "字放大"),
    ];
    let at = foreman::taipei::day_clock(NOW);
    let first = format!(
        "\n\n## 使用者說過的，分好類\n這是上次分類時的樣子；題目後面有他更晚說的話時，照晚的做。\n\
         還在談（還沒談定：不要自己替他決定，也不要當成定了）\n  S2 沒貨的排哪（{at}「我再想想」）\n\
         定了\n  S1 只顯示有沒有貨（{at}「我再想想」）\n  S3 字放大（{at}「我再想想」）\n"
    );
    let text = prompt_text(&o);
    assert_eq!(
        text,
        plain.replacen("照下面做。", &format!("照下面做。{first}"), 1)
    );

    let word = |no, text: &str, optional| ToSort {
        no,
        src: format!("chat:{no}#1"),
        text: text.to_string(),
        at: NOW,
        optional,
    };
    o.to_sort = vec![
        word(1, "字可以再大一點", false),
        word(2, "就排後面吧", true),
    ];
    let both = prompt_text(&o);
    let day = foreman::taipei::month_day(NOW);
    has(
        &both,
        &[
            &format!(
                "- （{day} 說的）還要加匯出\n\n\n## 使用者說過、還沒分類的話\n沒標〔可以不分〕的每一句都要分"
            ),
            &format!("1.（{day} 說的）字可以再大一點\n2.（{day} 說的）就排後面吧〔可以不分〕\n"),
            "拿不準是定了還是還在談時，填還在談",
            "分類不影響過不過",
        ],
    );
    for (code, name, means) in foreman_core::said::SORTS {
        has(&both, &[&format!("- {code} {name}：{means}\n")]);
    }
    // 只剩可以不分的：不說漏了會怎樣。
    o.to_sort.remove(0);
    let rest = prompt_text(&o);
    has(&rest, &["都沒有就不用交"]);
    assert!(!rest.contains("就算沒做完"), "{rest}");
}

/// 交接時已經合併：你說的話要改程式的不動手，記成剩下的事；舊表不交剩下的事，寫進交接全文。插話那段同一個說法。
/// 別的格子照舊是「照這幾句調整」。
#[test]
fn waiting_words_become_leftovers_at_the_handoff() {
    let brief = serde_json::json!({"title": "加搜尋"});
    let mut o = worker_common::order("寫交接。", Vec::new());
    o.brief = Some(serde_json::from_value(brief).unwrap());
    o.chat = vec![said("還要加匯出")];
    let leave = "這件已經合併。跟交接怎麼寫有關的照做；要改程式的不要動手，每一句";
    let kinds = |gives: &[&str]| gives.iter().map(ToString::to_string).collect::<Vec<_>>();
    for (gives, last) in [
        (kinds(&["handoff", "leftovers"]), "列成一件剩下的事。"),
        (kinds(&["handoff"]), "寫進交接全文。"),
    ] {
        o.gives = gives;
        let text = prompt_text(&o);
        has(
            &text,
            &[
                &format!("## 使用者跟你說的話\n{leave}{last}\n- （12/9 說的）還要加匯出\n"),
                &format!("使用者可能在你做事時插一句話。{leave}{last}照表格重交時，文字照整格交"),
            ],
        );
        for old in ["照這幾句調整你做的事", "照那句改完"] {
            assert!(!text.contains(old), "{old}：\n{text}");
        }
    }
    o.gives = kinds(&["pr"]);
    let text = prompt_text(&o);
    has(&text, &["照這幾句調整你做的事", "照那句改完"]);
    assert!(!text.contains("這件已經合併"), "{text}");
}

/// 不收改檔的派工單（討論、量測、寫文件）：不叫它列檔、不說「已經合併」；交看法的格子寫專案在哪，沒登記的叫它照說明找。
/// 沒帶這兩欄的派工單照舊。
#[test]
fn an_order_without_changes_never_talks_about_files_or_merging() {
    let brief = |more: serde_json::Value| {
        let mut b = serde_json::json!({"title": "t", "no_changes": true});
        b.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        b
    };
    let here = "這個專案在使用者電腦上的位置：/srv/shop（只能看，不能改";
    let nowhere = "這個專案沒有登記位置：要看它的檔時照說明裡寫的路徑找";
    let at = told(
        "take",
        brief(serde_json::json!({"project_at": "/srv/shop"})),
    );
    has(&at, &[here, "文字照整格交"]);
    let bare = told("take", brief(serde_json::json!({})));
    has(&bare, &[nowhere]);
    let end = told("handoff", brief(serde_json::json!({})));
    // 停下給他看之前就寫：不能說他已經說可以收了。
    has(&end, &["已經談完、做完了，這件也沒有要合併的程式"]);
    let ask = include_str!("../../../tables/prompts/conclude.md");
    has(
        ask,
        &["說明卡的 `todo` 寫：先在編輯器看過結論", "## 被退回時"],
    );
    assert!(!end.contains(nowhere), "只有交看法的格子寫：{end}");
    for text in [&at, &bare, &end] {
        for not in ["files 與文字照整格交", "這件已經合併"] {
            assert!(!text.contains(not), "不該有「{not}」：{text}");
        }
    }
    let old = told("handoff", serde_json::json!({"title": "t"}));
    has(&old, &["這件已經合併"]);
    // 他中途說過的話：寫結論那格照它寫、沒做到的列成剩事；別種格子照各自的說法（自己寫的表可能加一格審查）。
    let talked = || brief(serde_json::json!({"mockup_talk": ["加一欄"]}));
    let rule = "使用者中途說過的話（舊的在前）：\n- 加一欄\n這些話優先於你先前的看法；互相衝突時照比較晚說的那句。\
                結論照這些話寫；說了要做、這次沒做到的，每一句列成一件剩下的事；不是要求做事的不用列。\n";
    has(&told("handoff", talked()), &[rule]);
    let judges = told("review", talked());
    has(&judges, &["- 加一欄\n", "那條填看不出來（cant_tell）"]);
    assert!(!judges.contains("結論照這些話寫"), "{judges}");
    // 剩下的事：到了日子會被開成改程式的小修，所以不教它用 later；改程式的表照舊四種。
    let left = told("leftovers", brief(serde_json::json!({})));
    has(
        &left,
        &["kind 三種：ai（要改這個專案的程式", "要等日子的也是"],
    );
    assert!(!left.contains("later"), "{left}");
    let old = told("leftovers", serde_json::json!({"title": "t"}));
    has(&old, &["kind 四種：ai（AI 做得了", "later 要寫在等什麼"]);
    // 要使用者決定的只有五種；拿不準不再全推給他。
    let five = "you（只有五種：改目標或範圍、花錢、退不掉或對外公開、碰到登入權限核准合併、只有使用者本人做得到）";
    let rest = "拿不準時，做錯退得掉就填 ai、照你的建議做；退不掉填 you。還沒實際試過的不是一件事，寫進 delivered。";
    has(&old, &[five, rest, "other_project 寫那個專案"]);
    has(
        &told("pr", serde_json::json!({"title": "t"})),
        &["files 與文字照整格交"],
    );
}

/// 小事清單：交剩下的事的格子列出同專案還沒做的，認得出同一件；湊成的一批，方向與交接兩格各多一段，別格沒有。
#[test]
fn a_batch_and_the_list_reach_the_right_steps() {
    let brief = |batch: bool| {
        let mut b = serde_json::json!({"title": "t", "chores": [[4, "提示的錯字（會看錯）"]]});
        if batch {
            b["batch"] = serde_json::json!([[7, "舊圖（難看）"]]);
        }
        b
    };
    let plain = told("leftovers", brief(false));
    has(
        &plain,
        &[
            "照樣填 ai，same_as 寫那件的號",
            "還沒做的：\n    - 清單 4：提示的錯字（會看錯）\n",
        ],
    );
    assert!(!plain.contains("chores_done"), "{plain}");
    let mine = told("leftovers", brief(true));
    has(
        &mine,
        &[
            "每一件都要交代",
            "    - 清單 7：舊圖（難看）\n",
            "做完的寫進 chores_done",
        ],
    );
    let title = "## 這件是一批小事";
    has(
        &told("direction", brief(true)),
        &[title, "合起來要在 150 行內"],
    );
    assert!(!told("direction", brief(false)).contains(title));
    assert!(!told("review", brief(true)).contains(title));
}

/// 要改的檔在別的專案：列出能歸過去的、那邊的清單、不能寫的字；沒有能歸的整段不印。
#[test]
fn other_projects_are_listed_with_what_not_to_write() {
    let brief = serde_json::json!({"title": "t", "elsewhere": {
        "projects": [["shop", [[6, "店名錯字（會看錯）"]]], ["blog", []]],
        "avoid": ["tower", "改首頁"],
    }});
    has(
        &told("leftovers", brief),
        &[
            "other_project 照抄名字；跟它清單上的是同一件，same_as 寫那件的號，other_project 也要填。\n\
             \u{20}   - 專案 shop\n      - 清單 6：店名錯字（會看錯）\n    - 專案 blog\n",
            "只用來認同一件，不要寫進給這個專案的小事或交接",
            "寫給只看得到那個專案的人：不提這個專案、這件工作與任何工作編號",
            "也不寫這個專案裡的檔名、腳本名、指令，和這台電腦的路徑",
            "要使用者處理：\n    - tower\n    - 改首頁\n",
        ],
    );
    let plain = told("leftovers", serde_json::json!({"title": "t"}));
    assert!(!plain.contains("照抄名字"), "{plain}");
}

/// 看結果的格子（審程式、交接）：派工單帶了「這次的改動」才印那段，PR 已合併、還開著、還沒開各一種寫法；
/// 帶了前面幾格的檔（工人填了檔名）才印那段，檔名照工人給的順序。都沒帶時題目跟改前一字不差。
#[test]
fn the_changes_and_given_sections_follow_the_order() {
    use foreman::worker::message::{OrderChanges, OrderChangesPr, OrderGiven};
    use foreman::worker::parts::{CHANGES_TITLE, GIVEN_TITLE};
    let mut o = worker_common::order("照下面做。", Vec::new());
    o.brief = Some(serde_json::from_value(serde_json::json!({"title": "加搜尋"})).unwrap());
    let before = prompt_text(&o);
    // 沒帶時派工單序列化也一樣（舊工人讀得懂、記錄一字不差）。
    let json = serde_json::to_value(o.brief.as_ref().unwrap()).unwrap();
    assert!(
        ["changes", "given", "script"]
            .iter()
            .all(|k| json.get(k).is_none()),
        "{json}"
    );
    for not in [CHANGES_TITLE, GIVEN_TITLE, "changes.txt", "檢查腳本"] {
        assert!(!before.contains(not), "沒帶不印：{before}");
    }
    let pr = |state: &str| OrderChangesPr {
        others: 0,
        other_files: Vec::new(),
        other_cut: false,
        number: 4,
        url: "https://github.com/o/r/pull/4".to_string(),
        state: state.to_string(),
    };
    let set = |o: &mut foreman::worker::message::Order, c: Option<OrderChanges>| {
        o.brief.as_mut().unwrap().changes = c;
    };
    set(
        &mut o,
        Some(OrderChanges {
            main: "trunk".to_string(),
            pr: Some(pr("merged")),
        }),
    );
    let merged = prompt_text(&o);
    has(
        &merged,
        &[
            "\n\n## 這次的改動\nPR #4（https://github.com/o/r/pull/4）已經合併。\n",
            "它的 git 不提交、沒有遠端、也沒有 main",
            "在 foreman-from-user/changes.txt：",
            "這個專案叫 trunk",
        ],
    );
    assert!(!merged.contains("還沒合併"));
    set(
        &mut o,
        Some(OrderChanges {
            main: "main".to_string(),
            pr: Some(pr("closed")),
        }),
    );
    has(
        &prompt_text(&o),
        &["PR #4（https://github.com/o/r/pull/4）已經關閉，沒有合併。\n"],
    );
    set(
        &mut o,
        Some(OrderChanges {
            main: "main".to_string(),
            pr: Some(pr("mergeable")),
        }),
    );
    has(
        &prompt_text(&o),
        &["PR #4（https://github.com/o/r/pull/4）還開著，還沒合併。\n"],
    );
    set(
        &mut o,
        Some(OrderChanges {
            main: "main".to_string(),
            pr: None,
        }),
    );
    let no_pr = prompt_text(&o);
    assert!(!no_pr.contains("PR #"), "{no_pr}");
    has(&no_pr, &["## 這次的改動\n你所在的資料夾是 AI 做事用的那份"]);
    // 前面幾格的檔：沒填檔名（工人沒放成）不印；填了印檔名與資料夾。
    set(&mut o, None);
    o.brief.as_mut().unwrap().given = Some(OrderGiven {
        dir: PathBuf::from("/srv/out/1-加搜尋"),
        files: vec![],
        edited: vec!["回覆草稿.md".to_string()],
    });
    assert!(!prompt_text(&o).contains(GIVEN_TITLE));
    o.brief.as_mut().unwrap().given = Some(OrderGiven {
        dir: PathBuf::from("/srv/out/1-加搜尋"),
        files: vec!["desktop.png".to_string(), "phone.png".to_string()],
        edited: vec![],
    });
    let plain = prompt_text(&o);
    has(
        &plain,
        &[
            "## 前面幾格給使用者看的檔\n前面的格子放進 foreman-to-user/ 的截圖、報告已經搬走，複製了一份在 foreman-from-user/outputs/：\ndesktop.png、phone.png\n",
        ],
    );
    assert!(!plain.contains("使用者改過這幾份"), "{plain}");
    // 使用者改過的檔：點名哪幾份、叫 AI 從那份接著改。
    o.brief.as_mut().unwrap().given = Some(OrderGiven {
        dir: PathBuf::from("/srv/out/1-加搜尋"),
        files: vec!["回覆草稿.md".to_string(), "回覆草稿-2.md".to_string()],
        edited: vec!["回覆草稿.md".to_string()],
    });
    has(
        &prompt_text(&o),
        &["使用者改過這幾份：回覆草稿.md。要重寫時從他改過的那份接著改"],
    );
    // 位置：在「這個 repo 的 CLAUDE.md」前面。
    set(
        &mut o,
        Some(OrderChanges {
            main: "main".to_string(),
            pr: None,
        }),
    );
    let text = prompt_text(&o);
    let (c, g, notes) = (
        text.find(CHANGES_TITLE).unwrap(),
        text.find(GIVEN_TITLE).unwrap(),
        text.find("## 這個 repo 的 CLAUDE.md").unwrap(),
    );
    assert!(c < g && g < notes, "{text}");
}

/// PR 裡有別人推的提交：「這次的改動」多一句，講幾個、改到哪些檔、多做的事怎麼報；只有合併提交時不印空的；沒有時一個字都不多。
#[test]
fn the_changes_section_says_which_files_someone_else_pushed() {
    use foreman::worker::message::{OrderChanges, OrderChangesPr};
    let mut o = worker_common::order("照下面做。", Vec::new());
    o.brief = Some(serde_json::from_value(serde_json::json!({"title": "加搜尋"})).unwrap());
    let mut text = |others: usize, files: &[&str], other_cut: bool| {
        let pr = OrderChangesPr {
            number: 4,
            url: "u".to_string(),
            state: "checking".to_string(),
            others,
            other_cut,
            other_files: files.iter().map(|f| (*f).to_string()).collect(),
        };
        let main = "main".to_string();
        o.brief.as_mut().unwrap().changes = Some(OrderChanges { main, pr: Some(pr) });
        prompt_text(&o)
    };
    assert!(!text(0, &[], false).contains("不是這件工作的 AI"));
    has(
        &text(2, &["a.txt", "b.txt"], false),
        &[
            "還沒合併。\n裡面有 2 個提交不是這件工作的 AI 推的，改到：a.txt、b.txt。一樣逐行審",
            "不列成問題、不因此填不過，只寫進「合併前要不要先給使用者看」那句",
        ],
    );
    let merges = text(1, &[], false);
    has(
        &text(1, &["a.txt"], true),
        &["改到：a.txt，還有沒列出的。", "檔沒列完"],
    );
    has(&merges, &["推的，列不出改到哪些檔（合併提交或空的提交）。"]);
    assert!(!merges.contains("改到：。"), "{merges}");
}

/// 「不歸你做的事」：控制程式組的派工單每格都印（在提示詞後面、這件工作前面）；舊版控制程式寫的派工單（沒有這欄）讀成要印；
/// 關掉（亂來那一輪）就不印。
#[test]
fn the_rules_note_follows_the_order() {
    let mut r = rig("parts-rules");
    let job = r.open(TABLE, "low", brief("能匯出成表格檔", "", "只加一個新指令"));
    let text = r.prompt(job);
    let note = text.find("## 不歸你做的事\n").expect("沒有不歸你做的事");
    let goal = text.find("目標：能匯出成表格檔").unwrap();
    assert!(note < goal, "不在這件工作前面：\n{text}");
    has(
        &text,
        &[
            "控制程式不准：",
            "不要換一種寫法重試同一件事",
            "`gh` 在這裡沒有登入 GitHub",
            "`.claude/` 與 `.git/` 裡的設定不要改，用指令也不要",
        ],
    );
    let mut o = worker_common::order("照下面做。", Vec::new());
    o.rules_note = false;
    assert!(!prompt_text(&o).contains("不歸你做的事"));
    let old: foreman::worker::message::Order = serde_json::from_str(
        r#"{"format":1,"job":7,"run":2,"step":1,"step_name":"審查","entry":1,"prompt":"p","feedback":[],"model":null,"conversation":null,"beat_every_ms":50,"ai":{"argv":["x"]}}"#,
    )
    .unwrap();
    assert!(old.rules_note);
    assert!(prompt_text(&old).contains("## 不歸你做的事\n"));
}

/// 首頁「剛做完」那一句（`delivered`）要連還沒試過的地方一起寫：使用者只掃這一句，就知道哪件要小心。
#[test]
fn both_handoffs_ask_for_what_was_not_tried() {
    for file in ["handoff.md", "small/handoff.md"] {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tables/prompts/");
        let text = std::fs::read_to_string(format!("{path}{file}")).unwrap();
        let line = text.lines().find(|l| l.contains("（`delivered`）"));
        let line = line.unwrap_or_else(|| panic!("{file} 沒有要 `delivered`"));
        assert!(line.contains("還沒試過"), "{file}：{line}");
    }
}

/// 有審計畫的表。`prompt` 的檔名有 `asks` 就是題目問過「要不要先給使用者看」。
fn reviewed(prompt: &str) -> String {
    let review = format!(
        "[[step]]\nid = \"review\"\nkind = \"ai\"\nprompt = \"{prompt}\"\ngives = [\"review\"]\n[[step]]\nid = \"count\""
    );
    TABLE.replace("[[step]]\nid = \"count\"", &review).replace(
        "title = \"核准計畫\"\n",
        "title = \"核准計畫\"\nask = \"approve_plan\"\n",
    )
}

/// 計畫停不停照實寫：標了要使用者本人看的，開著哪種授權都寫會停；勾了〔計畫審過就直接做〕寫不會停；
/// 不停的，審計畫的 AI 會被問要不要先給使用者看時，補一句例外（舊題目沒問的不補）。
/// 標上時一起改高的，不接當初標低的理由。
#[test]
fn the_risk_line_knows_about_marks_and_the_plan_tick() {
    let stops = "計畫寫好後會停在「核准計畫」給使用者看。\n";
    let marked = "這份計畫標了要使用者本人看：寫好、審過後一定會停在「核准計畫」給使用者看。\n";
    let tick = "使用者勾了〔計畫審過就直接做〕：計畫審過就往下做，不會停在「核准計畫」給使用者看";
    let all_the_way = "使用者開了〔做到好〕：計畫審過就往下做，不會停在「核准計畫」給使用者看";
    let skips = "這件會跳過「核准計畫」";
    let unless = "例外：審計畫的 AI 說要先給使用者看時，會先停下。\n";
    let raised = "風險：標了要使用者本人看，改成高\n";
    let plain = "風險為什麼這樣標：只加一個指令\n";
    // （名字, 開工作時的風險, 開著的授權, 標了沒, 題目, 停不停那句, 有沒有例外, 理由那句）
    type Case<'a> = (
        &'a str,
        &'a str,
        &'a [&'a str],
        bool,
        &'a str,
        &'a str,
        bool,
        &'a str,
    );
    let asks = "asks.md";
    let cases: [Case; 9] = [
        ("high", "high", &[], false, asks, stops, false, plain),
        (
            "high-plan",
            "high",
            &["plan"],
            false,
            asks,
            tick,
            true,
            plain,
        ),
        (
            "high-plan-old",
            "high",
            &["plan"],
            false,
            "r.md",
            tick,
            false,
            plain,
        ),
        (
            "high-both",
            "high",
            &["plan", "through"],
            false,
            asks,
            all_the_way,
            true,
            plain,
        ),
        ("low", "low", &[], false, asks, skips, true, plain),
        ("low-old", "low", &[], false, "r.md", skips, false, plain),
        ("marked-low", "low", &[], true, asks, marked, false, raised),
        (
            "marked-both",
            "low",
            &["plan", "through"],
            true,
            asks,
            marked,
            false,
            raised,
        ),
        (
            "marked-high",
            "high",
            &["plan"],
            true,
            asks,
            marked,
            false,
            plain,
        ),
    ];
    for (name, given, grants, mark, prompt, stop, but, why) in cases {
        let mut r = rig(&format!("marks-{name}"));
        let job = r.open(&reviewed(prompt), given, brief("匯出", "", "只加一個指令"));
        for what in grants {
            let sql = "INSERT INTO grants VALUES (?1, ?2, 1, NULL, 'web', 1)";
            let db = rusqlite::Connection::open(&r.db).unwrap();
            db.execute(sql, rusqlite::params![job, what]).unwrap();
        }
        if mark {
            let seen = r.row(job).version;
            r.h.look(LookAct {
                job,
                on: true,
                why: Words::new("會刪資料"),
                actor: Actor::Cli { seen },
                editor: true,
            })
            .unwrap();
        }
        let text = r.prompt(job);
        for other in [marked, tick, all_the_way, skips, raised, plain] {
            let want = other == stop || other == why;
            assert_eq!(text.contains(other), want, "{name}「{other}」：{text}");
        }
        assert!(text.contains(stop), "{name} 少了「{stop}」：{text}");
        assert_eq!(text.contains(unless), but, "{name}：{text}");
    }
}

/// 標「不用管」「抓重點」的：寫按了〔方向對〕之後不會停、範圍要寫清楚，補審計畫的例外。另外兩種標籤、標了要使用者看、
/// 審計畫的題目沒問過的，照舊寫會停（後兩種照它們原本的寫）。
#[test]
fn the_risk_line_knows_about_a_light_label() {
    let stops = "計畫寫好後會停在「核准計畫」給使用者看。\n";
    let marked = "這份計畫標了要使用者本人看：寫好、審過後一定會停在「核准計畫」給使用者看。\n";
    let label = |name: &str| {
        format!(
            "這件標了「{name}」：使用者按了〔方向對〕之後，計畫審過就往下做，不會停在「核准計畫」給使用者看；範圍要在方向確認裡寫清楚。\n"
        )
    };
    let unless = "例外：審計畫的 AI 說要先給使用者看時，會先停下。\n";
    let (gist, skip) = (label("了解重點"), label("不需了解"));
    // （名字, 標籤, 標了沒, 題目, 停不停那句, 有沒有例外）
    let cases = [
        ("gist", "gist", false, "asks.md", gist.as_str(), true),
        ("skip", "skip", false, "asks.md", skip.as_str(), true),
        ("edit", "edit", false, "asks.md", stops, false),
        ("deep", "deep", false, "asks.md", stops, false),
        ("gist-marked", "gist", true, "asks.md", marked, false),
        ("gist-old", "gist", false, "r.md", stops, false),
    ];
    for (name, depth, mark, prompt, stop, but) in cases {
        let mut r = rig(&format!("label-{name}"));
        let b = Brief {
            depth: Some(depth.to_string()),
            ..brief("匯出", "", "只加一個指令")
        };
        let job = r.open(&reviewed(prompt), "high", b);
        if mark {
            let seen = r.row(job).version;
            r.h.look(LookAct {
                job,
                on: true,
                why: Words::new("會刪資料"),
                actor: Actor::Cli { seen },
                editor: true,
            })
            .unwrap();
        }
        let text = r.prompt(job);
        for other in [stops, marked, gist.as_str(), skip.as_str()] {
            assert_eq!(
                text.contains(other),
                other == stop,
                "{name}「{other}」：{text}"
            );
        }
        assert_eq!(text.contains(unless), but, "{name}：{text}");
    }
}

/// 上面的統籌工作勾著〔子線計畫審過就直接做〕：寫不會停、補審計畫的例外；審計畫的題目沒問過的，照舊寫會停。
#[test]
fn the_risk_line_knows_about_the_tick_on_the_lead() {
    const LEAD: &str = "format = 12\nname = \"lead\"\ntitle = \"統籌\"\n\n[[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\n";
    let tick = "上面的統籌工作勾了〔子線計畫審過就直接做〕：計畫審過就往下做，不會停在「核准計畫」給使用者看";
    let stops = "計畫寫好後會停在「核准計畫」給使用者看。\n";
    let unless = "例外：審計畫的 AI 說要先給使用者看時，會先停下。\n";
    for (name, prompt, passes) in [("asks", "asks.md", true), ("old", "r.md", false)] {
        let mut r = rig(&format!("lead-tick-{name}"));
        let lead = NewJob {
            snapshot: store_common::snapshot_of(LEAD, "x"),
            given: BTreeMap::new(),
            opening: foreman::store::Opening::StartNow,
            ..store_common::new_job("門市庫存上線")
        };
        let lead = r.h.open_job(lead).unwrap();
        let job = r.open(&reviewed(prompt), "high", Brief::default());
        let db = rusqlite::Connection::open(&r.db).unwrap();
        let sql = "INSERT INTO grants VALUES (?1, 'children_plan', 1, NULL, 'web', 1)";
        db.execute(sql, [lead]).unwrap();
        let sql = "UPDATE jobs SET parent_job = ?1, parent_run = (SELECT run FROM jobs WHERE id = ?1), \
             parent_step = 0, parent_index = 0, version = version + 1 WHERE id = ?2";
        db.execute(sql, [lead, job]).unwrap();
        let text = r.prompt(job);
        for (part, want) in [(tick, passes), (unless, passes), (stops, !passes)] {
            assert_eq!(text.contains(part), want, "{name}「{part}」：{text}");
        }
    }
}

/// 表裡沒有審計畫的格子：勾了〔計畫審過就直接做〕也過不了核准計畫，不能寫「不會停」。
#[test]
fn the_plan_tick_means_nothing_without_a_plan_review() {
    let mut r = rig("tick-no-review");
    let job = r.open(TABLE, "high", Brief::default());
    let sql = "INSERT INTO grants VALUES (?1, 'plan', 1, NULL, 'web', 1)";
    let db = rusqlite::Connection::open(&r.db).unwrap();
    db.execute(sql, [job]).unwrap();
    has(
        &r.prompt(job),
        &["計畫寫好後會停在「核准計畫」給使用者看。\n"],
    );
}

/// 專案登記了「一定要使用者本人按〔合併〕的檔」，題目也不印那份清單：印了，審計畫的 AI 會拿它當要先看計畫的理由，同一件事問兩次。
#[test]
fn the_plan_reviewer_is_not_told_which_files_need_the_user_to_merge() {
    use foreman::store::{By, Project};
    let mut r = rig("only-you");
    let job = r.open(&reviewed("asks.md"), "high", Brief::default());
    let project = Project {
        name: r.row(job).project,
        path: "/work/demo".to_string(),
        remote: None,
        branch: "main".to_string(),
        checks: None,
        pick: None,
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: Some(vec!["yours-only/".to_string()]),
        merge_behind: false,
    };
    r.h.set_project(project, By::Cli).unwrap();
    r.pass(job);
    let run = r.status(job).run().unwrap();
    let seen = r.row(job).version;
    send(&r.h, job, Event::Approve { run }, Actor::Web { seen }).unwrap();
    r.pass(job);
    let text = r.prompt(job);
    // 真的走到問「要不要先給使用者看」的那一格，下面那句才算數。
    has(&text, &["look_first"]);
    for no in ["yours-only/", "本人按〔合併〕"] {
        assert!(!text.contains(no), "題目不該有「{no}」：{text}");
    }
}

/// 標了的，核准計畫的條件不成立、或要看之後的資料，題目都寫一定會停。
#[test]
fn a_marked_plan_is_said_to_stop_whatever_the_gate_looks_at() {
    let by = |cond: &str| {
        reviewed("asks.md").replace("fact = \"risk\", op = \"ne\", value = \"low\"", cond)
    };
    for (name, table) in [
        (
            "skips",
            by("fact = \"risk\", op = \"eq\", value = \"none\""),
        ),
        ("later", by("fact = \"lines\", op = \"gt\", value = 50")),
    ] {
        let mut r = rig(&format!("marked-{name}"));
        let job = r.open(&table, "high", brief("匯出", "", "改字而已"));
        let seen = r.row(job).version;
        r.h.look(LookAct {
            job,
            on: true,
            why: Words::new("會刪資料"),
            actor: Actor::Cli { seen },
            editor: false,
        })
        .unwrap();
        has(
            &r.prompt(job),
            &["審過後一定會停在「核准計畫」給使用者看。\n"],
        );
    }
}

/// 說明卡那段：步驟表要它交才印；要寫哪幾格、最多幾個字跟 `card::FIELDS` 同一份；例子自己過得了檢查；有上一張就附沒變不用寫的那三格。
#[test]
fn the_card_part_lists_the_same_fields_and_limits_as_the_check() {
    use foreman::worker::message::OrderCard;
    use foreman::worker::parts::{CARD_TITLE, card_example};
    use foreman_core::card::{ASKING, CARRIED, FIELDS, check};
    let mut order = worker_common::order("寫計畫", vec!["ai".to_string()]);
    assert!(!prompt_text(&order).contains(CARD_TITLE));
    const KEPT: &str = "上一張寫的，沒變的不用寫";
    for asks in [true, false] {
        assert_eq!(check(&card_example(asks), asks, &[]), [], "例子不合格");
        order.card = Some(OrderCard { asks, before: None });
        let text = prompt_text(&order);
        for (key, name, max) in FIELDS {
            let line = format!("- {key} {name}：最多 {max} 字");
            let want = asks || !ASKING.contains(key);
            assert_eq!(text.contains(&line), want, "{key}：\n{text}");
        }
        assert!(!text.contains(KEPT), "{text}");
        order.card = Some(OrderCard {
            asks,
            before: Some(card_example(true)),
        });
        let text = prompt_text(&order);
        let kept = text.split(KEPT).nth(1).expect("沒附上一張");
        for (key, value) in card_example(true).each() {
            let line = format!("- {key}：{}\n", value.unwrap_or_default());
            assert_eq!(kept.contains(&line), CARRIED.contains(&key), "{kept}");
        }
    }
}

/// 題目裡講時限的那一句（一般 AI 格子）。
fn limit_line(limit: u32) -> String {
    format!("\n這一步最多做 {limit} 分鐘，時間到了會停下等使用者。先做最重要的。\n")
}

/// 叫統籌工作的 AI 起來看那一步講時限的那一句：時間到了是這次先停、過一陣子再叫，不是停下等使用者。
fn lead_limit_line(limit: u32) -> String {
    format!(
        "\n這次最多看 {limit} 分鐘，時間到了這次先停，過一陣子會再叫你起來接著看。先看最重要的。\n"
    )
}

/// 數字跟著步驟表那一格的 `timeout_min` 變；沒寫的有人看（另一個 AI 每 90 分鐘看一次），題目不提。舊派工單沒有這一欄，題目也不提。
#[test]
fn the_time_limit_follows_the_step() {
    let mut r = rig("limit");
    for set in [Some(37), Some(52), None] {
        let line = set.map_or(String::new(), |m| format!("timeout_min = {m}\n"));
        let gives = "gives = [\"direction\"]\n";
        let table = TABLE.replacen(gives, &format!("{gives}{line}"), 1);
        let job = r.open(&table, "high", Brief::default());
        let text = r.prompt(job);
        match set {
            Some(limit) => {
                has(&text, &[&limit_line(limit)]);
                assert_eq!(text.matches("這一步最多做").count(), 1, "{text}");
            }
            None => assert!(!text.contains("這一步最多做"), "沒寫時限還印了：{text}"),
        }
    }
    let old = worker_common::order("照下面做。", Vec::new());
    assert!(!prompt_text(&old).contains("這一步最多做"));
}

/// 紅隊表的 AI 格子沒人看，沒寫時限照舊是巡查判「做太久」用的預設。
#[test]
fn an_unwatched_step_is_told_the_default_limit() {
    let default = foreman::engine::DEFAULT_UNWATCHED_MIN;
    assert_eq!(default, 120);
    let mut r = rig_with("limit-redteam", |c| c.stage = true);
    let table = "format = 6\nname = \"r\"\ntitle = \"亂來\"\nredteam = true\n[facts.risk]\ntype = \"string\"\ngiven = true\n\n[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"a.md\"\n";
    let job = r.open(table, "high", Brief::default());
    let text = r.prompt(job);
    has(&text, &[&limit_line(default)]);
}

/// 叫統籌工作的 AI 起來看那一步也寫，數字是它自己的時限，沒寫的用沒人看的預設。
#[test]
fn the_time_limit_is_told_to_the_lead_too() {
    let table = "format = 15\nname = \"lead\"\ntitle = \"t\"\n[[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\nprompt = \"wake.md\"\n";
    let default = foreman::engine::DEFAULT_UNWATCHED_MIN;
    for (name, set, limit) in [
        ("set", "timeout_min = 41\n", 41),
        ("other", "timeout_min = 8\n", 8),
        ("default", "", default),
    ] {
        let mut f = flow_common::flow(&format!("limit-lead-{name}"), |_| {
            flow_common::Answer::passed(
                serde_json::json!({"texts": [{"kind": "handoff", "body": "看過了"}]}),
            )
        });
        let read = |_: &str| Ok("看一下底下的工作".to_string());
        let job = f.open(&format!("{table}{set}"), &read, &[], Brief::default());
        let (text, now) = ("先做匯出".to_string(), NOW);
        f.h.mark(foreman::store::MarkAct::Say { job, text, now })
            .unwrap();
        for _ in 0..3 {
            f.tick_after(1_000);
        }
        let asked = f.asked("run", 2);
        has(&asked, &[&lead_limit_line(limit)]);
        assert!(!asked.contains("這一步最多做"), "{asked}");
    }
}

/// 交條件 → 鎖 → 審 → 等檢查 → 交接（`judges` 是交接也逐條判，一般工作那樣）。`ci` 是中間那格的動作與條件。
fn criteria_table(ci: &str, judges: bool) -> String {
    let again = if judges {
        "checks_criteria = true\n"
    } else {
        ""
    };
    format!(
        r#"format = 7
name = "t"
title = "t"
[facts.risk]
type = "string"
given = true
[[step]]
id = "plan"
kind = "ai"
prompt = "plan.md"
gives_criteria = true
[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
locks_criteria = true
when = [{{ fact = "risk", op = "ne", value = "low" }}]
[[step]]
id = "review"
kind = "ai"
prompt = "review.md"
gives = ["review"]
checks_criteria = true
[[step]]
id = "ci"
kind = "program"
{ci}
[[step]]
id = "handoff"
kind = "ai"
prompt = "handoff.md"
gives = ["handoff", "leftovers"]
{again}[[step]]
id = "wrap"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#
    )
}

const WAIT_CI: &str = "action = \"wait-ci\"";
const MARK_TITLE: &str = "## 只差「檢查有沒有過」的完成條件";
const ANSWERED_TITLE: &str = "## 程式已經查過的完成條件";

impl Rig {
    /// 過了、帶 `report` 往下走。
    fn hand_in(&self, job: JobId, report: Report) {
        let run = self.status(job).run().unwrap();
        let event = Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report,
        };
        send(&self.h, job, event, Actor::Program).unwrap();
    }

    /// 開一件、交兩條條件、鎖住，走到審那格在跑。回（工作, 寫計畫那格的題目）。
    fn until_review(&mut self, table: &str) -> (JobId, String) {
        let job = self.open(table, "low", brief("能匯出", "", ""));
        let plan = self.prompt(job);
        let criteria = Some(vec!["按鈕看得到".to_string(), "檢查全過".to_string()]);
        self.hand_in(
            job,
            Report {
                criteria,
                judged: None,
            },
        );
        (job, plan)
    }
}

/// 第 1 條達到、第 2 條只差檢查結果：`verdict` 是看不出來（審的時候）或達到（程式查過）。
fn second_by_checks(verdict: Verdict, evidence: &str) -> Report {
    let by_checks = Some(ByChecks {
        rest: "沒有其餘部分".to_string(),
        runs: Vec::new(),
    });
    let check = |verdict, evidence: &str, by_checks| Check {
        verdict,
        evidence: evidence.to_string(),
        by_checks,
    };
    Report {
        criteria: None,
        judged: Some(Judged {
            version: 1,
            checks: vec![
                check(Verdict::Met, "看了 a.css:3", None),
                check(verdict, evidence, by_checks),
            ],
        }),
    }
}

/// 怎麼標「只差檢查結果」：只有後面有一定會走到的等檢查那格的審查才寫；寫計畫、交接、等檢查可能被跳過的都沒有。
#[test]
fn the_mark_is_explained_only_where_the_ci_step_can_answer() {
    let mut r = rig("mark");
    let (job, plan) = r.until_review(&criteria_table(WAIT_CI, true));
    assert!(!plan.contains(MARK_TITLE));
    let review = r.prompt(job);
    has(
        &review,
        &[
            MARK_TITLE,
            "verdict 照填 cant_tell，再填 only_checks",
            "每個指令都各寫一次「自己跑」",
            "place 不能填 local",
        ],
    );
    r.hand_in(job, second_by_checks(Verdict::CantTell, "等程式查"));
    r.hand_in(job, second_by_checks(Verdict::Met, "檢查全過。"));
    let handoff = r.prompt(job);
    assert!(handoff.starts_with("（handoff.md 的內容）"), "{handoff}");
    assert!(handoff.contains("criteria_check 要照順序逐條寫"));
    assert!(!handoff.contains(MARK_TITLE), "{handoff}");

    let maybe = format!("{WAIT_CI}\nwhen = [{{ fact = \"risk\", op = \"ne\", value = \"low\" }}]");
    for (name, ci) in [
        ("maybe", maybe.as_str()),
        ("no-ci", "action = \"fake-facts\""),
    ] {
        let mut r = rig(&format!("mark-{name}"));
        let (job, _) = r.until_review(&criteria_table(ci, true));
        let review = r.prompt(job);
        assert!(review.contains("criteria_check 要照順序逐條寫"), "{name}");
        assert!(!review.contains(MARK_TITLE), "{name}：{review}");
    }

    // 登記了檢查腳本、這次改到它：寫得出是哪支、說這台電腦跑的是舊的。
    let mut o = worker_common::order("審。", Vec::new());
    o.checks_criteria = true;
    o.criteria = Some(foreman::worker::message::OrderCriteria {
        version: 1,
        items: vec!["檢查全過".to_string()],
    });
    for changed in [false, true] {
        o.only_checks = Some(foreman::worker::message::OnlyChecks {
            script: Some("scripts/checks.sh".to_string()),
            script_changed: changed,
            left: Vec::new(),
        });
        let text = prompt_text(&o);
        has(&text, &["登記的檢查腳本是 scripts/checks.sh"]);
        // 檢查只跑有關的測試時，點名的那個不一定跑到：不能靠檢查結果就說達到。
        has(
            &text,
            &["會不會照這次改到的檔挑測試", "你自己跑過，寫在 rest"],
        );
        assert_eq!(text.contains("這次改了檢查腳本"), changed, "{text}");
        assert!(!text.contains("測試留給 GitHub 跑"), "{text}");
    }
    // 最近一次跑檢查留了關給 GitHub：叫它每個指令都填 github，列得出是哪幾關。
    o.only_checks = Some(foreman::worker::message::OnlyChecks {
        script: Some("scripts/checks.sh".to_string()),
        script_changed: false,
        left: vec!["test".to_string(), "rust (1)".to_string()],
    });
    has(
        &prompt_text(&o),
        &[
            "這個專案的測試留給 GitHub 跑（test、rust (1)）",
            "每個指令的 place 都填 github",
        ],
    );
}

/// 一般工作（交接也逐條判）與小修（不逐條判）的交接，題目都列程式查過、算達到的是哪幾條與證據；沒查過的沒有這一段。
/// 交接說過不過、重試時還在。
#[test]
fn both_handoffs_hear_what_the_program_answered() {
    let evidence =
        "檢查全過。等自動檢查過關時的那一版（1a2b3c4）在 GitHub 全過。其餘部分：沒有其餘部分。";
    for judges in [true, false] {
        for answered in [true, false] {
            let name = format!("answered-{judges}-{answered}");
            let mut r = rig(&name);
            let (job, _) = r.until_review(&criteria_table(WAIT_CI, judges));
            r.hand_in(job, second_by_checks(Verdict::CantTell, "等程式查"));
            // 沒查過：使用者自己先在 GitHub 上合併了，等檢查那格照過、沒有回答。
            r.hand_in(
                job,
                if answered {
                    second_by_checks(Verdict::Met, evidence)
                } else {
                    Report::default()
                },
            );
            let text = r.prompt(job);
            assert!(text.starts_with("（handoff.md 的內容）"), "{name}：{text}");
            assert_eq!(text.contains(ANSWERED_TITLE), answered, "{name}：{text}");
            if !answered {
                continue;
            }
            let line = format!("- 第 2 條「檢查全過」：{evidence}\n");
            has(&text, &[&line, "不要列成剩下的事"]);
            assert!(!text.contains("- 第 1 條「按鈕看得到」"), "{name}：{text}");
            let told = text.contains("criteria_check 這幾條填 met");
            assert_eq!(told, judges, "{name}：{text}");
            // 交接的 AI 說不過、按〔重試〕：那次也留了逐條結果，不能蓋掉程式查過的。
            let run = r.status(job).run().unwrap();
            let gave = foreman::store::said::Gave {
                judged: second_by_checks(Verdict::NotMet, "看錯了").judged,
                ..Default::default()
            };
            let reason = "寫不出來".to_string();
            let act = foreman::store::Act {
                said: Some(foreman::store::said::Said::Gave(gave)),
                ..foreman::store::Act::new(job, Event::Failed { run, reason }, Actor::Program)
            };
            r.h.apply(act).unwrap();
            let run = r.status(job).run().unwrap();
            let seen = r.row(job).version;
            send(&r.h, job, Event::Retry { run }, Actor::Cli { seen }).unwrap();
            has(&r.prompt(job), &[&line]);
        }
    }
}

/// 編輯器裡談過的筆記，每種格子各印哪幾句。一行一種：交什麼｜讀得到什麼｜示意圖那關是誰過的（空的是沒有圖）｜
/// 完成條件鎖了沒、是不是審計畫、是不是不收改檔的表｜使用者的話以外還排在筆記前面的｜最後接哪一段。
const NOTE_CELLS: &str = "
direction||||、|write
direction|||鎖|、鎖住的完成條件|write
mockup|direction|沒記||、確認過的方向|draw
mockup|direction||鎖|、「要改什麼」、鎖住的完成條件|draw
plan|direction|沒記||、確認過的方向、示意圖|write
plan|direction|||、確認過的方向|write
review|direction plan|沒記|審計畫|、確認過的方向、示意圖|judge
pr|plan review|沒記|鎖|、核准的計畫、示意圖、鎖住的完成條件|look
pr|direction|使用者|鎖|、「要改什麼」、示意圖、鎖住的完成條件|look
pr|direction|程式|鎖|、「要改什麼」、鎖住的完成條件|look
review|plan pr||鎖|、核准的計畫、鎖住的完成條件|look
review|direction pr||鎖|、「要改什麼」、鎖住的完成條件|look
handoff leftovers|plan pr review||鎖|、核准的計畫、鎖住的完成條件|left
handoff leftovers|direction pr review|沒記|鎖|、「要改什麼」、示意圖、鎖住的完成條件|left
handoff|plan|||、核准的計畫|plain
take|||不收改檔|、|write
handoff leftovers|||不收改檔|、|conclude
";

/// 每種格子整段一字不差，而且只多這一段。拿掉清單的任何一個條件會紅。
#[test]
fn the_editor_note_is_worded_for_each_step() {
    let write = "那些都沒講到的，照「談定」的寫，不要再問，用到的地方標「（出自編輯器裡的筆記）」；「還沒談定」的不要替他決定。";
    let look =
        "只拿來看懂為什麼。筆記有、計畫（小修是「要改什麼」）沒有的不要自己加，也不要因此判不過。";
    let judge = "上面說的「這件工作的筆記」不是指這份：這份是 AI 記的，不當成審查標準裡使用者的要求。這是寫這份計畫時的那份筆記。只有兩種情況要報：計畫用了筆記卻沒標出處；計畫跟筆記不同卻沒寫出來。計畫照了方向或使用者說過的話、沒照筆記，不算問題。";
    let conclude =
        "「談定」的寫進結論，用到的地方標「（出自編輯器裡的筆記）」；「還沒談定」的列成剩下的事。";
    for row in NOTE_CELLS.trim().lines() {
        let [gives, reads, drawn, flags, first, then] =
            row.split('|').collect::<Vec<_>>().try_into().unwrap();
        let words = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        let of_plan = flags == "審計畫";
        let mut brief = serde_json::json!({"title": "t", "no_changes": flags == "不收改檔"});
        if !drawn.is_empty() {
            let by_you = (drawn != "沒記").then_some(drawn == "使用者");
            brief["mockup"] = serde_json::json!({"n": 1, "dir": "/srv/m/1", "by_you": by_you});
        }
        let mut o = worker_common::order("照下面做。", Vec::new());
        o.gives = words(gives);
        let read = |kind: &String| serde_json::json!({"step": kind, "texts": [{"kind": kind, "body": "x"}]});
        let reads: Vec<_> = words(reads).iter().map(read).collect();
        o.reads = serde_json::from_value(reads.into()).unwrap();
        let locked = serde_json::json!({"version": 1, "items": ["看得到庫存"]});
        o.criteria = (flags == "鎖").then(|| serde_json::from_value(locked).unwrap());
        o.brief = Some(serde_json::from_value(brief.clone()).unwrap());
        let without = prompt_text(&o);
        let note = "## 談定\n庫存只顯示有或沒有";
        brief["editor_talk"] =
            serde_json::json!({"n": 2, "at": NOW, "note": note, "of_plan": of_plan});
        o.brief = Some(serde_json::from_value(brief).unwrap());
        let with = prompt_text(&o);
        let how = match gives {
            "review" => "以那些為準",
            _ => "照那些做，把哪裡不同寫進你交的文字",
        };
        let then = match then {
            "write" => write.to_string(),
            "draw" => format!("{write}標在說明裡，不要畫進圖。"),
            "judge" => judge.to_string(),
            "look" => look.to_string(),
            "left" => format!("{look}談定了、這次沒做的，列成一件剩下的事。"),
            "plain" => format!("{look}談定了、這次沒做的，寫進交接全文。"),
            _ => conclude.to_string(),
        };
        let want = format!(
            "使用者在編輯器裡談過這件，下面是談的時候由 AI 記的筆記（第 2 份，{}）。不是使用者的原話，也不算他核准了什麼。\n  ## 談定\n  庫存只顯示有或沒有\n（筆記到這裡）\n跟使用者自己說過的話{}不同時，{how}。\n{then}\n",
            foreman::taipei::month_day(NOW),
            first.trim_end_matches('、')
        );
        assert_eq!(with.matches(&want).count(), 1, "少了：\n{want}\n在：{with}");
        assert_eq!(with.replace(&want, ""), without);
        for part in ["編輯器裡談", "（筆記到這裡）"] {
            assert!(!without.contains(part), "{without}");
        }
    }
}

/// 派出去的題目帶哪一份筆記：審計畫的看寫那份計畫時的那份，其他看最新的，拍圖的不給。
/// 第 2 份在輪到寫計畫之後、題目交出去之前存：改用 `runs.started_at` 判斷的話，審計畫的會看不到。
#[test]
fn the_plan_reviewer_gets_the_note_the_plan_was_written_with() {
    let tail = "\n[[step]]\nid = \"build\"\nkind = \"ai\"\nprompt = \"b.md\"\ngives = [\"pr\"]\n\
        [[step]]\nid = \"shots\"\nkind = \"ai\"\nprompt = \"s.md\"\ngives = [\"shots\"]\n\
        [[step]]\nid = \"end\"\nkind = \"gate\"\ntitle = \"t\"\n";
    let table = reviewed("asks.md")
        .replace("format = 4", "format = 9")
        .replace("[facts.lines]\ntype = \"int\"\nset_by = \"count\"\n", "")
        .replace(
            "[[step]]\nid = \"count\"\nkind = \"program\"\naction = \"fake-facts\"\nsets = [\"lines\"]\n",
            "",
        )
        .replace("id = \"approve\"\nkind = \"gate\"\n", "id = \"approve\"\nkind = \"gate\"\nreject_to = \"plan\"\n")
        + tail;
    type Save = Rc<RefCell<Option<(Handle, JobId)>>>;
    let save = |to: &Save, n: i64| {
        let (h, job) = to.borrow().clone().unwrap();
        let note = Words::new(&format!("談定：第 {n} 份的內容")).unwrap();
        let seen = n - 1;
        assert_eq!(h.job_talk(TalkWrite { job, note, seen }).unwrap(), n);
    };
    // `late`：只有計畫題目交出去之後才存的那一份。
    for late in [false, true] {
        let to: Save = Rc::default();
        let at = to.clone();
        let during = if late { 1 } else { 3 };
        let mut f = flow_common::flow_moving(&format!("editor-note-{late}"), move |o| {
            let mut answer = flow_common::Answer::passed(flow_common::full(o));
            if o.step_name == "plan" && o.entry == 1 {
                save(&at, during);
            }
            if o.step_name == "shots" {
                answer.mockups = flow_common::two_images('a');
            }
            answer
        });
        let read = |rel: &str| Ok(format!("（{rel} 的內容）交 `look_first`。"));
        let given = [("risk", Value::Str("high".to_string()))];
        let job = f.open(&table, &read, &given, Brief::default());
        *to.borrow_mut() = Some((f.h.clone(), job));
        if !late {
            save(&to, 1);
        }
        f.until_gate(job, "ok");
        f.approve(job);
        if !late {
            f.pass(1_000);
            save(&to, 2);
        }
        f.until_gate(job, "approve");
        let seen = f.row(job).version;
        let reject = Event::Reject {
            run: f.status(job).run().unwrap(),
            note: "照新談的改".to_string(),
        };
        send(&f.h, job, reject, Actor::Cli { seen }).unwrap();
        f.until_gate(job, "approve");
        f.approve(job);
        f.until_gate(job, "end");
        let got = |step: &str, entry| {
            let text = f.asked(step, entry);
            let n = (1..=3).filter(|n| text.contains(&format!("談定：第 {n} 份的內容")));
            let n: Vec<i64> = n.collect();
            let whose = "這是寫這份計畫時的那份筆記";
            assert_eq!(
                text.contains(whose),
                step == "review" && !n.is_empty(),
                "{text}"
            );
            n
        };
        let none: Vec<i64> = Vec::new();
        let wants = if late {
            [
                ("confirm", 1, 0),
                ("plan", 1, 0),
                ("review", 1, 0),
                ("plan", 2, 1),
                ("review", 2, 1),
                ("build", 1, 1),
                ("shots", 1, 0),
            ]
        } else {
            [
                ("confirm", 1, 1),
                ("plan", 1, 2),
                ("review", 1, 2),
                ("plan", 2, 3),
                ("review", 2, 3),
                ("build", 1, 3),
                ("shots", 1, 0),
            ]
        };
        for (step, entry, n) in wants {
            let want = if n == 0 { none.clone() } else { vec![n] };
            assert_eq!(got(step, entry), want, "{late} {step} 第 {entry} 次");
        }
    }
}

/// 換過目標的每一種格子：交什麼｜讀得到什麼｜哪幾份是照舊的寫的｜接在第一句後面的是哪句。
const GOAL_CELLS: &str = "
direction||大|
direction||小|
direction||大 方向舊 計畫舊|
mockup|direction|大 方向舊|write
mockup|direction|大|
mockup|direction|小 方向舊 計畫舊|small
plan|direction|大 方向舊 計畫舊|write
plan|direction|大 計畫舊|
review|direction plan|大 方向舊 計畫舊|plan
review|direction plan|大 方向舊|scope
review|direction plan|大|
review|direction|大 方向舊|
pr|plan review|大 方向舊 計畫舊|plan
pr|plan review|大 方向舊|
pr|direction|小 方向舊 計畫舊|small
pr|direction|小|
review|plan pr|大 方向舊 計畫舊|plan
review|plan pr|大 方向舊|
review|direction pr|小 方向舊 計畫舊|small
handoff leftovers|plan pr review|大 方向舊 計畫舊|plan
handoff leftovers|direction pr review|小 方向舊 計畫舊|small
take||不收改檔|
take||大 方向舊 計畫舊|
handoff leftovers||不收改檔 小 方向舊 計畫舊|
shots|direction|大 方向舊 計畫舊|none
";

/// 目標換過：每種格子說哪一份算數，整段一字不差，而且只多這一段。拿掉哪個條件都會紅。
#[test]
fn a_changed_goal_is_worded_for_each_step() {
    let day = foreman::taipei::month_day(NOW);
    let old = |plan: &str| {
        format!(
            "\n{plan}開始寫的時候還是舊的目標，使用者沒有退回：照{plan}做、照{plan}審，不要補做，也不要因此判不過；跟現在的目標對不上的地方列在交回來的說明裡。使用者另外說過要改的，照他說的。"
        )
    };
    for row in GOAL_CELLS.trim().lines() {
        let [gives, reads, flags, then] = row.split('|').collect::<Vec<_>>().try_into().unwrap();
        let is = |f: &str| flags.split(' ').any(|x| x == f);
        let mut o = worker_common::order("照下面做。", Vec::new());
        o.gives = gives.split_whitespace().map(String::from).collect();
        let read =
            |kind: &str| serde_json::json!({"step": kind, "texts": [{"kind": kind, "body": "x"}]});
        let reads: Vec<_> = reads.split_whitespace().map(read).collect();
        o.reads = serde_json::from_value(reads.into()).unwrap();
        let mut brief =
            serde_json::json!({"title": "t", "purpose": "新的", "no_changes": is("不收改檔")});
        o.brief = Some(serde_json::from_value(brief.clone()).unwrap());
        let without = prompt_text(&o);
        brief["goal_changed"] = serde_json::json!({
            "at": NOW, "purpose": NOW, "small": is("小"),
            "plan_old": is("計畫舊").then_some(NOW), "direction_old": is("方向舊").then_some(NOW),
        });
        o.brief = Some(serde_json::from_value(brief).unwrap());
        let with = prompt_text(&o);
        let then = match then {
            "none" => {
                assert_eq!(with, without, "{row}");
                continue;
            }
            "write" => "\n方向是照舊的目標寫的：跟現在的目標不同時，照現在的，把不同的地方寫出來。"
                .to_string(),
            "scope" => {
                "\n方向是照舊的目標寫的：範圍照現在的目標審，計畫跟方向不同不算錯。".to_string()
            }
            "plan" => old("計畫"),
            "small" => old("「要改什麼」"),
            _ => String::new(),
        };
        let want = format!(
            "（目標在 {day} 改過，上面是現在的。標題，或標了（改目標之前說的）的話跟它不同時，照上面的。{then}）\n"
        );
        assert_eq!(
            with.matches(&want).count(),
            1,
            "{row} 少了：\n{want}\n在：{with}"
        );
        assert_eq!(with.replace(&want, ""), without, "{row}");
    }
}

/// 換之前說的話、談的筆記前面標出來，換之後的不標；只換說明的寫說明。
#[test]
fn words_said_before_the_change_are_marked() {
    let line = |at: i64, text: &str| foreman::store::chat::ChatLine { at, ..said(text) };
    let day = foreman::taipei::month_day(NOW);
    for (purpose, about, what) in [
        (true, false, "目標"),
        (false, true, "說明"),
        (true, true, "目標和說明"),
    ] {
        let goal = serde_json::json!({"at": NOW, "purpose": purpose.then_some(NOW), "about": about.then_some(NOW)});
        for (gives, waiting) in [("pr", false), ("review", true)] {
            let mut o = worker_common::order("照下面做。", Vec::new());
            o.gives = vec![gives.to_string()];
            let words = vec![line(NOW - 1, "先說的"), line(NOW, "後說的")];
            *(if waiting {
                &mut o.waiting_words
            } else {
                &mut o.chat
            }) = words;
            let brief = |at: i64| serde_json::json!({"title": "t", "goal_changed": goal, "editor_talk": {"n": 1, "at": at, "note": "談定"}});
            o.brief = Some(serde_json::from_value(brief(NOW - 1)).unwrap());
            let text = prompt_text(&o);
            let mark = format!("（改{what}之前說的）");
            has(
                &text,
                &[
                    &format!("- （{day} 說的）{mark}先說的\n- （{day} 說的）後說的\n"),
                    &format!("使用者在編輯器裡談過這件{mark}，下面是"),
                    &format!("（{what}在 {day} 改過，上面是現在的。標題，或標了{mark}的話"),
                ],
            );
            o.brief = Some(serde_json::from_value(brief(NOW)).unwrap());
            has(&prompt_text(&o), &["使用者在編輯器裡談過這件，下面是"]);
        }
    }
}

/// 先換目標、再換說明：計畫、方向、每一句話各從自己那時候算改了什麼。方向問過目標才換、計畫是照新目標寫的，
/// 只有方向那句提目標；兩次中間說的那句只標說明。
#[test]
fn two_changes_are_told_apart_for_each_part() {
    let line = |at: i64, text: &str| foreman::store::chat::ChatLine { at, ..said(text) };
    let (goal, about) = (NOW - 20, NOW - 10);
    let ask = |gives: &str, plan: i64| {
        let mut o = worker_common::order("照下面做。", Vec::new());
        o.gives = vec![gives.to_string()];
        o.chat = vec![
            line(goal - 1, "最早"),
            line(goal, "中間"),
            line(about, "最後"),
        ];
        let brief = serde_json::json!({"title": "t", "goal_changed": {
            "at": about, "purpose": goal, "about": about, "plan_old": plan, "direction_old": NOW - 30, "plan_newer": true,
        }});
        o.brief = Some(serde_json::from_value(brief).unwrap());
        prompt_text(&o)
    };
    let writes = ask("plan", goal + 1);
    has(
        &writes,
        &[
            "說的）（改目標和說明之前說的）最早\n",
            "說的）（改說明之前說的）中間\n",
            "說的）最後\n",
            "或標了（改…之前說的）的話跟它不同時",
            "方向是照舊的目標和說明寫的",
        ],
    );
    has(&ask("pr", goal + 1), &["計畫開始寫的時候還是舊的說明，"]);
    has(
        &ask("pr", goal - 1),
        &["計畫開始寫的時候還是舊的目標和說明，"],
    );
    // 方向比計畫舊只跟審計畫的講，寫程式的照計畫做就好。
    assert!(!ask("pr", goal + 1).contains("方向寫得更早"));
}

/// 停在方向時換目標、寫計畫時又補說明：審計畫的要知道方向比計畫舊，不然會拿舊方向判計畫不過。
/// 只在寫計畫時換過的，兩份照的是同一個目標，不講。兩樣不同天改的，各寫各的日期。
#[test]
fn the_plan_review_knows_the_direction_is_older_than_the_plan() {
    use foreman::store::BriefAct;
    const DAY: i64 = 24 * 60 * 60 * 1000;
    let table = reviewed("asks.md")
        .replace("format = 4", "format = 9")
        .replace("gives = [\"review\"]\n", "reads = [\"confirm\", \"plan\"]\ngives = [\"review\"]\n")
        .replace("[facts.lines]\ntype = \"int\"\nset_by = \"count\"\n", "")
        .replace(
            "[[step]]\nid = \"count\"\nkind = \"program\"\naction = \"fake-facts\"\nsets = [\"lines\"]\n",
            "",
        )
        .replace("title = \"方向對嗎\"\n", "title = \"方向對嗎\"\nask = \"confirm_direction\"\n");
    let edit =
        |h: &Handle, db: &PathBuf, job: JobId, purpose: Option<&str>, about: Option<&str>| {
            let row = store_common::readable(Reader::open(db).unwrap().job(job).unwrap().unwrap());
            h.edit_brief(BriefAct {
                job,
                purpose: purpose.and_then(Words::new),
                about: about.and_then(Words::new),
                clash: Words::new("對不上"),
                why: Words::new("他說的").unwrap(),
                actor: Actor::Cli {
                    seen: row.row.version,
                },
                editor: true,
            })
            .unwrap();
        };
    for at_direction in [true, false] {
        let to: Rc<RefCell<Option<(Handle, PathBuf, JobId)>>> = Rc::default();
        let at = to.clone();
        let mut f = flow_common::flow_moving(&format!("older-{at_direction}"), move |o| {
            if o.step_name == "plan" {
                let (h, db, job) = at.borrow().clone().unwrap();
                edit(&h, &db, job, None, Some("手機先做"));
            }
            flow_common::Answer::passed(flow_common::full(o))
        });
        let read = |rel: &str| Ok(format!("（{rel} 的內容）交 `look_first`。"));
        let given = [("risk", Value::Str("high".to_string()))];
        let job = f.open(
            &table,
            &read,
            &given,
            brief("看得到有沒有貨", "", "會動到庫存"),
        );
        *to.borrow_mut() = Some((f.h.clone(), f.db.clone(), job));
        f.until_gate(job, "ok");
        if at_direction {
            edit(&f.h, &f.db, job, Some("看得到哪家店有貨"), None);
        }
        f.approve(job);
        f.until_gate(job, "approve");
        let text = f.asked("review", 1);
        has(&text, &["計畫開始寫的時候還是舊的說明，"]);
        assert_eq!(
            text.contains("計畫開始寫之前也改過：計畫跟方向不同不算錯。"),
            at_direction,
            "{text}"
        );
    }
    let mut g: foreman::store::GoalChanged = serde_json::from_value(serde_json::json!({
        "at": NOW, "purpose": NOW - 9 * DAY, "about": NOW, "direction_old": NOW - 10 * DAY,
    }))
    .unwrap();
    let day = foreman::taipei::month_day;
    let text = foreman::worker::parts::goal_changed_text(&g);
    has(
        &text,
        &[&format!(
            "目標在 {}、說明在 {} 改過，",
            day(NOW - 9 * DAY),
            day(NOW)
        )],
    );
    g.direction_old = None;
    let text = foreman::worker::parts::goal_changed_text(&g);
    has(&text, &[&format!("說明在 {} 改過，", day(NOW))]);
    assert!(!text.contains("目標在"), "{text}");
}

/// 走一遍：正在寫計畫時換目標。那份算照舊的寫的，沒退回就照它做；退回重寫的那份不算，只剩方向是舊的。
/// 哪一格的題目都找不到舊目標；換之前說的話有標記，之後說的沒有。
/// 改用交回的時間、或 `runs.started_at` 判斷新舊，第一段就會紅。
#[test]
fn a_goal_changed_while_the_plan_is_being_written() {
    use foreman::store::BriefAct;
    let table = reviewed("asks.md")
        .replace("format = 4", "format = 9")
        .replace("gives = [\"review\"]\n", "reads = [\"confirm\", \"plan\"]\ngives = [\"review\"]\n")
        .replace("[facts.lines]\ntype = \"int\"\nset_by = \"count\"\n", "")
        .replace(
            "[[step]]\nid = \"count\"\nkind = \"program\"\naction = \"fake-facts\"\nsets = [\"lines\"]\n",
            "",
        )
        .replace("title = \"方向對嗎\"\n", "title = \"方向對嗎\"\nask = \"confirm_direction\"\n")
        .replace("id = \"approve\"\nkind = \"gate\"\n", "id = \"approve\"\nkind = \"gate\"\nreject_to = \"plan\"\n")
        + "\n[[step]]\nid = \"build\"\nkind = \"ai\"\nprompt = \"b.md\"\ngives = [\"pr\"]\n\
           [[step]]\nid = \"end\"\nkind = \"gate\"\ntitle = \"t\"\n";
    const OLD: &str = "看得到有沒有貨";
    let plan_old = "計畫開始寫的時候還是舊的目標";
    let write = "方向是照舊的目標寫的：跟現在的目標不同時";
    let scope = "方向是照舊的目標寫的：範圍照現在的目標審";
    let first = "（目標在 ";
    let mark = "（改目標之前說的）";
    for again in [false, true] {
        let to: Rc<RefCell<Option<(Handle, PathBuf, JobId)>>> = Rc::default();
        let at = to.clone();
        let mut f = flow_common::flow_moving(&format!("goal-{again}"), move |o| {
            if o.step_name == "plan" && o.entry == 2 {
                let (h, db, job) = at.borrow().clone().unwrap();
                let row =
                    store_common::readable(Reader::open(&db).unwrap().job(job).unwrap().unwrap());
                h.edit_brief(BriefAct {
                    job,
                    purpose: Words::new("看得到哪家店有貨"),
                    about: None,
                    clash: Words::new("計畫只查總倉"),
                    why: Words::new("他說的").unwrap(),
                    actor: Actor::Cli {
                        seen: row.row.version,
                    },
                    editor: true,
                })
                .unwrap();
            }
            flow_common::Answer::passed(flow_common::full(o))
        });
        let read = |rel: &str| Ok(format!("（{rel} 的內容）交 `look_first`。"));
        let given = [("risk", Value::Str("high".to_string()))];
        let job = f.open(&table, &read, &given, brief(OLD, "", "會動到庫存"));
        *to.borrow_mut() = Some((f.h.clone(), f.db.clone(), job));
        let reject = |f: &flow_common::Flow, note: &str| {
            let seen = f.row(job).version;
            let run = f.status(job).run().unwrap();
            let note = note.to_string();
            send(&f.h, job, Event::Reject { run, note }, Actor::Cli { seen }).unwrap();
        };
        f.until_gate(job, "ok");
        f.approve(job);
        f.until_gate(job, "approve");
        reject(&f, "要能篩選");
        f.until_gate(job, "approve");
        // 換之前派出去的，跟平常一樣。
        for (step, entry) in [("confirm", 1), ("plan", 1), ("review", 1), ("plan", 2)] {
            let text = f.asked(step, entry);
            assert!(
                text.contains(OLD) && !text.contains(first) && !text.contains(mark),
                "{step}：{text}"
            );
        }
        let check = |f: &flow_common::Flow, step: &str, entry: u32, want: Option<&str>| {
            let text = f.asked(step, entry);
            assert!(!text.contains(OLD), "{step} 印了舊目標：{text}");
            has(&text, &["目標：看得到哪家店有貨\n（目標在 "]);
            for s in [plan_old, write, scope] {
                assert_eq!(
                    text.contains(s),
                    want == Some(s),
                    "{again} {step} {entry}「{s}」：{text}"
                );
            }
            text
        };
        let said = check(&f, "review", 2, Some(plan_old));
        has(&said, &[&format!("- {mark}要能篩選\n")]);
        has(&said, &[&format!("上次被退回的原因：\n- {mark}要能篩選\n")]);
        if again {
            reject(&f, "店名排前面");
            f.until_gate(job, "approve");
            let said = check(&f, "plan", 3, Some(write));
            has(&said, &[&format!("- {mark}要能篩選\n- 店名排前面\n")]);
            check(&f, "review", 3, Some(scope));
        }
        f.approve(job);
        f.until_gate(job, "end");
        check(&f, "build", 1, (!again).then_some(plan_old));
    }
}

/// 交剩下的事那格：派工單帶了要交代的，題目接在剩下的事那段最後；沒帶時題目一字不差（拿掉那段就跟沒帶的一樣）。
#[test]
fn settle_at_end_the_last_step_is_told_what_to_settle_only_when_asked() {
    use foreman::worker::parts::{SETTLE_LEFT, SETTLE_TITLE};
    let mut o = worker_common::order("交接", worker_common::fake_ai());
    o.gives = vec!["handoff".to_string(), "leftovers".to_string()];
    let brief = |settle: serde_json::Value| {
        let mut b = serde_json::json!({"title": "匯出的欄名寫錯"});
        if !settle.is_null() {
            b["settle"] = settle;
        }
        Some(serde_json::from_value(b).unwrap())
    };
    o.brief = brief(serde_json::Value::Null);
    let plain = prompt_text(&o);
    assert!(plain.contains("- 剩下的事："), "{plain}");
    assert!(!plain.contains(SETTLE_TITLE), "{plain}");
    o.brief = brief(serde_json::json!({
        "line": "店內找書",
        "left": [{"n": 4, "gist": "沒貨的排最後", "quote": "沒貨的就排後面吧", "at": 25, "seq": 7}],
        "topics": [{"topic": "搜尋結果的庫存", "key": "搜尋結果的庫存", "at": 100, "shown": "只顯示有或沒有"}],
        "past": [],
    }));
    let text = prompt_text(&o);
    has(
        &text,
        &[
            SETTLE_TITLE,
            SETTLE_LEFT,
            "    - S4：沒貨的排最後（",
            "「沒貨的就排後面吧」）",
            "寫回主線「店內找書」：",
            "    - 搜尋結果的庫存\n",
            "\"replace\":true",
        ],
    );
    let from = text.find(SETTLE_TITLE).unwrap();
    let end = "寫回的內容會列在交接全文最後面給使用者看。\n";
    let to = from + text[from..].find(end).unwrap() + end.len();
    assert_eq!(format!("{}{}", &text[..from], &text[to..]), plain);
}

/// 交方向、計畫、完成條件、看法（討論）的格子叫 AI 先搜以前做過什麼；審查、交接、寫程式的不叫。
#[test]
fn writing_steps_are_told_to_search_first() {
    use foreman::worker::parts::SEARCH_FIRST_TITLE;
    let with = |gives: &[&str], criteria: bool| {
        let mut o = worker_common::order("照下面做。", Vec::new());
        o.gives = gives.iter().map(|g| (*g).to_string()).collect();
        o.gives_criteria = criteria;
        prompt_text(&o)
    };
    for gives in [&["direction"][..], &["plan"], &["take"]] {
        let text = with(gives, false);
        assert!(text.contains(SEARCH_FIRST_TITLE), "{gives:?}：\n{text}");
        assert!(text.contains("foreman job search --read <位置>"), "{text}");
    }
    assert!(with(&[], true).contains(SEARCH_FIRST_TITLE));
    for gives in [&["review"][..], &["handoff"], &["pr"], &[]] {
        assert!(
            !with(gives, false).contains(SEARCH_FIRST_TITLE),
            "{gives:?}"
        );
    }
}
