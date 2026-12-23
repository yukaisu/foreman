//! 「AI 做得了」的剩事由巡查自己開成小修：開幾件、接幾層、開不成時怎麼辦、砍在開的前後。
//!
//! 邊界：資料檔、巡查、`job show` 是真的；沒有工人（`NoHand`），開出來的工作停在第一格「在跑」，要它往下走時由測試直接送結果。
//! 用假 AI 從頭走到停下的在檔尾那幾支（`flow`）。指令登記與拿回來在 `leftovers_settle.rs`。
//! 保護不到：真的 AI 分得對不對、寫得出能不能自己做（`claude_real.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod flow_common;
mod store_common;

use engine_common::{Crash, DyingStore, Point, log_path, tables_dir};
use flow_common::{Answer, Flow, flow, full};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Engine, NoHand, Report};
use foreman::store::read::Reader;
use foreman::store::said::{Gave, Said, SaidLeftover, SaidOption, SaidQuestion, StartCheck};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Act, Actor, Brief, By, Check, JobId, LeftoverDone, LeftoverWrite, Move, NewJob, Opening,
    Project, Publish, SettleAct, SettleHow, Shelf, TakeBackAct, Words,
};
use foreman_core::criteria;
use foreman_core::decide::{Event, Note, Status, Why};
use foreman_core::place::Place;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use store_common::{
    NOW, drop_job, dump, mark_checked, move_to, open_writer, passed, readable, snapshot_of,
    temp_dir,
};

/// 交接交剩下的事 → 收尾。
const WRAP: &str = r#"format = 7
name = "wrap"
title = "收尾"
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

/// 小修的縮小版：寫要改什麼 → 等你按〔開始〕→ 做完交剩下的事 → 收尾。
const SMALL: &str = r#"format = 8
name = "small-fix"
title = "小修"
[[step]]
id = "brief"
kind = "ai"
prompt = "p/a.md"
gives = ["direction"]
[[step]]
id = "start-ok"
kind = "gate"
title = "開始"
ask = "confirm_start"
reject_to = "brief"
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

const MINUTE: i64 = 60_000;

fn project() -> Project {
    Project {
        name: "foreman".to_string(),
        path: "/work/foreman".to_string(),
        remote: None,
        branch: "main".to_string(),
        checks: None,
        ui_paths: None,
        pick: None,
    }
}

/// 設成自動開的小修不用等人按〔開始〕。沒有指令或要求打得開，測試直接寫資料檔。
fn auto_on(db: &std::path::Path) {
    let conn = rusqlite::Connection::open(db).unwrap();
    let sql = "UPDATE projects SET auto_start = 1 WHERE name = 'foreman'";
    assert_eq!(conn.execute(sql, []).unwrap(), 1);
}

fn words(s: &str) -> Words {
    Words::new(s).unwrap()
}

struct T {
    dir: PathBuf,
    db: PathBuf,
    h: Handle,
    _w: Writer,
    now: i64,
    engine: Engine<DyingStore, NoHand, AppendLog>,
}

fn engine(
    dir: &std::path::Path,
    h: &Handle,
    at: Option<(Point, usize)>,
) -> Engine<DyingStore, NoHand, AppendLog> {
    let db = dir.join("foreman.db");
    let store = DyingStore {
        inner: h.clone(),
        crash: Crash::armed(at),
    };
    let log = AppendLog::new(log_path(&db));
    Engine::new(
        store,
        Reader::open(&db).unwrap(),
        NoHand,
        log,
        tables_dir(&db),
    )
}

/// 小修的表還沒發布。
fn bare(name: &str) -> T {
    let dir = temp_dir(&format!("auto-{name}"));
    let w = open_writer(&dir);
    let h = w.handle();
    T {
        db: dir.join("foreman.db"),
        engine: engine(&dir, &h, None),
        dir,
        h,
        _w: w,
        now: NOW,
    }
}

fn t(name: &str) -> T {
    let t = bare(name);
    t.publish(SMALL);
    t
}

impl T {
    fn publish(&self, table: &str) {
        let publish = Publish {
            snapshot: snapshot_of(table, "做一件事"),
            trial: false,
            why: words("改版"),
        };
        self.h.publish_table(publish, By::Cli).unwrap();
    }

    /// 開一件照 `WRAP` 走的、交 `list`（內容, 種類），停在收尾。
    fn wrapped(&self, list: &[(&str, &str)]) -> JobId {
        self.wrapped_in("foreman", list)
    }

    fn wrapped_in(&self, project: &str, list: &[(&str, &str)]) -> JobId {
        let new = NewJob {
            project: project.to_string(),
            snapshot: snapshot_of(WRAP, "做一件事"),
            given: BTreeMap::new(),
            opening: Opening::StartNow,
            stream: Words::new("首頁"),
            ..store_common::new_job("改存檔失敗的提示")
        };
        let job = self.h.open_job(new).unwrap();
        self.give(job, 1, list);
        job
    }

    /// 第 `run` 次執行說過了、交 `list`。
    fn give(&self, job: JobId, run: u64, list: &[(&str, &str)]) {
        let leftovers = list.iter().map(|(what, kind)| SaidLeftover {
            what: what.to_string(),
            why: "會看錯".to_string(),
            kind: kind.to_string(),
            kind_why: "早就改過了".to_string(),
            advice: "照畫面改".to_string(),
            drop_as: (*kind == "drop").then(|| "stale".to_string()),
            by_job: None,
        });
        let gave = Gave {
            leftovers: Some(leftovers.collect()),
            ..Gave::default()
        };
        let act = Act::new(job, passed(run, None), Actor::Program);
        let said = Some(Said::Gave(gave));
        self.h.apply(Act { said, ..act }).unwrap();
    }

    /// 巡 `n` 輪，一輪一秒；回自動開出來的。
    fn ticks(&mut self, n: usize) -> Vec<JobId> {
        let mut opened = Vec::new();
        for _ in 0..n {
            opened.extend(self.tick_after(1_000).opened);
        }
        opened
    }

    fn tick_after(&mut self, ms: i64) -> Report {
        self.now += ms;
        let report = self.engine.tick(self.now).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        report
    }

    fn reader(&self) -> Reader {
        Reader::open(&self.db).unwrap()
    }

    fn row(&self, job: JobId) -> foreman::store::JobRow {
        readable(self.reader().job(job).unwrap().unwrap()).row
    }

    fn status(&self, job: JobId) -> Status {
        self.row(job).job.status
    }

    fn at_start(&self, job: JobId) -> bool {
        let gate = Why::Gate;
        matches!(self.status(job), Status::WaitingYou { step: 1, why, .. } if why == gate)
    }

    /// 第一格寫好要改什麼，停在〔開始〕。
    fn written(&self, job: JobId) {
        let gave = Gave {
            texts: vec![("direction".to_string(), "把提示改對".to_string())],
            ..Gave::default()
        };
        let act = Act::new(job, passed(1, None), Actor::Program);
        let said = Some(Said::Gave(gave));
        self.h.apply(Act { said, ..act }).unwrap();
        assert!(self.at_start(job), "{:?}", self.status(job));
    }

    /// 替使用者在網頁按〔開始〕：帶著看到的是哪一份。
    fn start(&self, job: JobId) {
        let row = self.row(job);
        let Status::WaitingYou { run, .. } = row.job.status else {
            panic!("沒停在〔開始〕：{:?}", row.job.status);
        };
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let sql = "SELECT sha FROM texts WHERE job_id = ?1 AND kind = 'direction'";
        let sha: String = conn.query_row(sql, [job], |r| r.get(0)).unwrap();
        let seen = row.version;
        let act = Act::new(job, Event::Approve { run }, Actor::Web { seen });
        let check = Some(Check::Texts(vec![("direction".to_string(), Some(sha))]));
        self.h.apply(Act { check, ..act }).unwrap();
    }

    /// 開出來的小修走到收尾：寫好要改什麼、按〔開始〕、做完交 `list`。
    fn finish(&self, job: JobId, list: &[(&str, &str)]) {
        self.written(job);
        self.start(job);
        let Status::Running { run, .. } = self.status(job) else {
            panic!("按完開始該在跑：{:?}", self.status(job));
        };
        self.give(job, run, list);
    }

    fn shows(&self, job: JobId, want: &[&str]) -> String {
        let said = show(&self.db, job);
        for w in want {
            assert!(said.contains(w), "少了「{w}」：\n{said}");
        }
        said
    }
}

fn show(db: &std::path::Path, job: JobId) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["job", "show", &job.to_string(), "--db"])
        .arg(db)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// 只開「AI 做得了」的；新工作帶著原本那件的專案、主線與為什麼；其他種類、拿回來的都不開。
#[test]
fn only_what_ai_can_do_is_opened_with_its_story() {
    let mut t = t("story");
    let list = [
        ("示意圖", "you"),
        ("另一頁的提示\n也寫錯", "ai"),
        ("等新版", "later"),
        ("舊文案", "drop"),
    ];
    let from = t.wrapped(&list);
    assert_eq!(t.ticks(4), [2]);
    let row = t.row(2);
    let (title, project) = (row.title.as_str(), row.project.as_str());
    assert_eq!((title, project), ("另一頁的提示 也寫錯", "foreman"));
    assert_eq!(row.stream.as_deref(), Some("首頁"));
    assert_eq!(row.purpose.as_deref(), Some("另一頁的提示\n也寫錯"));
    let about = "工作 1「改存檔失敗的提示」合併後剩下的。為什麼要處理：會看錯。建議：照畫面改";
    assert_eq!(row.about.as_deref(), Some(about));
    assert!(matches!(row.job.status, Status::Running { step: 0, .. }));
    assert_eq!((row.place, row.started), (Place::ThisWeek, true));
    let want = [
        "還有 2 件剩下的事沒處理",
        "  2 變成工作：另一頁的提示 也寫錯（工作 2「另一頁的提示 也寫錯」）",
    ];
    t.shows(from, &want);

    // 開出來的那件放棄了、又拿回來：放回清單留給使用者，不會又被自動開走（寫入那一刻也自己查）。
    let seen = t.row(2).version;
    drop_job(&t.h, 2, "不做", Actor::Cli { seen }).unwrap();
    let act = TakeBackAct {
        item: 2,
        why: words("還是要改"),
        by: By::Cli,
    };
    t.h.take_back(act).unwrap();
    t.shows(from, &["  2 AI 做得了", "拿回來了：還是要改"]);
    assert!(t.ticks(3).is_empty());
    let done = t.h.leftover(LeftoverWrite::Open { item: 2 }).unwrap();
    assert_eq!(done, LeftoverDone::NotNow);
}

/// 登記過、開成工作就算處理：是最後一件時，原本那件同一筆結束。
#[test]
fn opening_the_last_one_ends_the_job_it_came_from() {
    let mut t = t("last");
    let from = t.wrapped(&[("提示", "ai")]);
    assert_eq!(t.ticks(1), [2]);
    assert_eq!(t.status(from), Status::Done);
}

/// 同時最多三件在跑；滿了巡查什麼都不寫。停下等你、問了你一題、放棄、移到以後，都讓出名額。
#[test]
fn at_most_three_run_and_whatever_stops_frees_a_slot() {
    type Free = fn(&T, JobId);
    let ways: [(&str, Free); 4] = [
        ("wait", |t, job| t.written(job)),
        ("ask", |t, job| {
            let option = |key: &str| SaidOption {
                key: key.to_string(),
                text: key.to_string(),
                outcome: key.to_string(),
                recommended: key == "a",
            };
            let question = SaidQuestion {
                text: "哪一個".to_string(),
                context: None,
                options: vec![option("a"), option("b")],
                default: "a".to_string(),
                due_hours: 168,
                undoable: false,
            };
            let gave = Gave {
                lines: vec![("asks".to_string(), serde_json::json!("要問你"))],
                questions: vec![question],
                ..Gave::default()
            };
            let asked = Event::Asked { run: 1, count: 1 };
            let act = Act::new(job, asked, Actor::Program);
            let said = Some(Said::Gave(gave));
            t.h.apply(Act { said, ..act }).unwrap();
            assert!(matches!(t.status(job), Status::Running { .. }));
        }),
        ("drop", |t, job| {
            let seen = t.row(job).version;
            drop_job(&t.h, job, "不做", Actor::Cli { seen }).unwrap();
        }),
        ("later", |t, job| {
            let seen = t.row(job).version;
            move_to(&t.h, job, Move::To(Shelf::Later), Actor::Cli { seen }).unwrap();
        }),
    ];
    for (name, free) in ways {
        let mut t = t(&format!("slots-{name}"));
        let from = t.wrapped(&[("甲", "ai"), ("乙", "ai"), ("丙", "ai"), ("丁", "ai")]);
        // 一輪開一件。
        assert_eq!([t.ticks(1), t.ticks(1), t.ticks(1)], [[2], [3], [4]]);
        assert!(t.ticks(2).is_empty(), "{name}");
        t.shows(from, &["在排隊：自動開的已經有 3 件在做"]);
        let before = dump(&t.db);
        assert!(t.ticks(3).is_empty(), "{name}");
        // 列出來之後才滿、才被處理掉的：寫入那一刻自己再查一次。
        for item in [4, 1] {
            let done = t.h.leftover(LeftoverWrite::Open { item }).unwrap();
            assert_eq!(done, LeftoverDone::NotNow, "{name}");
        }
        assert_eq!(dump(&t.db), before, "{name}：名額滿了還寫東西");

        free(&t, 3);
        assert_eq!(t.ticks(3), [5], "{name}");
        assert_eq!(t.status(from), Status::Done);
    }
}

/// 使用者或編輯器裡的 AI 登記成「變成哪件工作」的，不占程式的名額。
#[test]
fn jobs_people_registered_do_not_take_a_slot() {
    let mut t = t("people");
    let from = t.wrapped(&[
        ("甲", "you"),
        ("乙", "ai"),
        ("丙", "ai"),
        ("丁", "ai"),
        ("戊", "ai"),
    ]);
    let other = NewJob {
        snapshot: snapshot_of(WRAP, "做一件事"),
        given: BTreeMap::new(),
        opening: Opening::StartNow,
        ..store_common::new_job("別件")
    };
    let id = t.h.open_job(other).unwrap();
    let settle = SettleAct {
        item: 1,
        how: SettleHow::Job { id },
        said: None,
        by: By::Cli,
    };
    t.h.settle(settle).unwrap();
    assert_eq!(t.ticks(6), [3, 4, 5]);
    t.shows(from, &["在排隊"]);
}

/// 自動接著做兩層：第三層剩下的留給你看。人登記的不算一層。名額滿著時存的，也當場寫明，不印成在排隊。
#[test]
fn the_third_layer_is_left_to_you() {
    let mut t = t("layers");
    let list = [("下一頁", "ai")];
    t.wrapped(&list);
    assert_eq!(t.ticks(2), [2]);
    t.finish(2, &list);
    assert_eq!(t.ticks(2), [3], "第一層做完剩的還會開");
    // 先把名額占滿，第二層那件才交。
    t.wrapped(&[("甲", "ai"), ("乙", "ai")]);
    assert_eq!(t.ticks(3), [5, 6]);
    t.finish(3, &[("再下一頁", "ai"), ("要你選", "you")]);
    let note = "已經是自動接著做的第 2 層，交給你看";
    let said = t.shows(3, &[note, "AI 做得了：再下一頁"]);
    assert!(!said.contains("在排隊"), "{said}");
    let seen = t.row(5).version;
    drop_job(&t.h, 5, "不做", Actor::Cli { seen }).unwrap();
    assert!(t.ticks(3).is_empty(), "第二層剩的不再開");

    // 寫入那一刻也自己查一次層數，不靠存的時候標過。
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let sql = "UPDATE leftovers SET yours = 0, note = NULL WHERE job_id = 3";
    assert_eq!(conn.execute(sql, []).unwrap(), 2);
    assert!(t.ticks(3).is_empty());
    t.shows(3, &[note]);

    // 人登記的那件：它剩下的從頭算。
    let by_hand = t.wrapped(&list);
    let settle = |item, how| SettleAct {
        item,
        how,
        said: None,
        by: By::Cli,
    };
    let item = t.reader().leftovers(3).unwrap()[1].id;
    t.h.settle(settle(item, SettleHow::Job { id: by_hand }))
        .unwrap();
    assert_eq!(t.ticks(3).len(), 1, "人接過手的不算自動接著做");
}

/// 小修流程沒發布：不開、寫明原因，十分鐘試一次；發布之後自己補開。重開程式馬上再試。
#[test]
fn an_unpublished_flow_waits_and_recovers() {
    for restart in [false, true] {
        let mut t = bare(&format!("unpublished-{restart}"));
        let from = t.wrapped(&[("提示", "ai")]);
        assert!(t.ticks(2).is_empty());
        t.shows(
            from,
            &["還沒自動開：小修的步驟表（small-fix）還沒發布", "還有 1 件"],
        );
        t.publish(SMALL);
        if restart {
            t.engine = engine(&t.dir, &t.h, None);
            assert_eq!(t.ticks(1), [2]);
        } else {
            assert!(t.tick_after(9 * MINUTE).opened.is_empty(), "還沒到十分鐘");
            assert_eq!(t.tick_after(MINUTE).opened, [2]);
            let row = &t.reader().leftovers(from).unwrap()[0];
            assert_eq!(row.note, None, "開成了，舊的原因要清掉");
        }
        assert_eq!(t.status(from), Status::Done);
    }
}

/// 專案還沒查過能不能跑：不開、寫明原因，也不擋後面別的專案的；查過就補開。
#[test]
fn a_project_not_checked_yet_waits() {
    let mut t = bare("unchecked");
    let open = "[[step]]\nid = \"open\"\nkind = \"program\"\naction = \"open-workspace\"\n";
    t.publish(&SMALL.replacen("[[step]]\n", &format!("{open}[[step]]\n"), 1));
    t.h.set_project(project(), By::Cli).unwrap();
    let from = t.wrapped(&[("提示", "ai")]);
    t.wrapped_in("別的專案", &[("文案", "ai")]);
    assert_eq!(t.ticks(2), [3]);
    t.shows(from, &["還沒自動開：", "還沒查過跑不跑得起來"]);
    mark_checked(&t.db, "foreman");
    assert_eq!(t.tick_after(10 * MINUTE).opened, [4]);
}

/// 原本那件移出本週：不開、寫明要怎樣才會開；放回來按開始就開。
#[test]
fn it_waits_until_the_job_is_back_this_week() {
    let mut t = t("shelf");
    let from = t.wrapped(&[("提示", "ai")]);
    move_to(&t.h, from, Move::To(Shelf::Later), Actor::Program).unwrap();
    assert!(t.ticks(2).is_empty());
    t.shows(from, &["工作 1 放回本週、按開始之後才會開"]);
    move_to(&t.h, from, Move::To(Shelf::ThisWeek), Actor::Program).unwrap();
    assert!(t.ticks(2).is_empty(), "還沒按開始");
    move_to(&t.h, from, Move::Start, Actor::Program).unwrap();
    assert_eq!(t.ticks(1), [2]);
}

/// 砍在開的前後，重開都只有一件。
#[test]
fn a_kill_around_opening_still_opens_exactly_one() {
    for (point, before) in [(Point::BeforeLeftover, 0), (Point::AfterLeftover, 1)] {
        let mut t = t(&format!("kill-{point:?}"));
        let from = t.wrapped(&[("提示", "ai")]);
        t.engine = engine(&t.dir, &t.h, Some((point, 1)));
        t.now += 1_000;
        let report = t.engine.tick(t.now);
        assert!(report.is_err() || !report.unwrap().errors.is_empty());
        let made = |t: &T| t.reader().leftovers(from).unwrap()[0].became_job.is_some();
        assert_eq!(made(&t), before == 1, "{point:?}");
        t.engine = engine(&t.dir, &t.h, None);
        assert_eq!(t.ticks(4).len(), 1 - before, "{point:?}");
        assert!(made(&t) && t.reader().job(3).unwrap().is_none());
        assert_eq!(t.status(from), Status::Done);
    }
}

// ---- 動手前再看一次、不等你按〔開始〕 ----

/// 小修的縮小版，另外交完成條件、按〔開始〕時鎖住（停著等你時改得了條件）。
fn small_with_criteria() -> String {
    SMALL
        .replacen(
            "[\"direction\"]\n",
            "[\"direction\"]\ngives_criteria = true\n",
            1,
        )
        .replacen(
            "reject_to = \"brief\"\n",
            "reject_to = \"brief\"\nlocks_criteria = true\n",
            1,
        )
}

impl T {
    /// 開好一件自動開的小修，停在寫要改什麼；專案登記過、`auto_start` 是 `on`。
    fn opened(name: &str, on: bool) -> (T, JobId) {
        let mut t = bare(name);
        t.publish(&small_with_criteria());
        t.h.set_project(project(), By::Cli).unwrap();
        if on {
            auto_on(&t.db);
        }
        t.wrapped(&[("提示", "ai")]);
        assert_eq!(t.ticks(1), [2]);
        (t, 2)
    }

    /// 寫要改什麼那格的第 `run` 次執行說過了；`go` 是能不能自己做（`None` 是沒交）。
    fn checked(&self, job: JobId, run: u64, go: Option<bool>) {
        let gave = Gave {
            texts: vec![("direction".to_string(), "把提示改對".to_string())],
            start_check: go.map(|go| StartCheck {
                go,
                why: "要使用者選".to_string(),
            }),
            ..Gave::default()
        };
        let report = criteria::Report {
            criteria: Some(vec!["提示是對的".to_string()]),
            judged: None,
        };
        let event = Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report,
        };
        let said = Some(Said::Gave(gave));
        let act = Act::new(job, event, Actor::Program);
        self.h.apply(Act { said, ..act }).unwrap();
    }

    fn sql(&self, sql: &str) {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        assert_eq!(conn.execute(sql, []).unwrap(), 1, "{sql}");
    }

    fn auto_started(&self, job: JobId) -> bool {
        let all = self.reader().history(job).unwrap();
        (all.iter()).any(|h| h.note == Note::AutoStarted { step: 1 })
    }
}

/// 專案設了、AI 說能自己做：走到〔開始〕那一筆就過。其他每一種少一樣都停下等你。
#[test]
fn it_starts_by_itself_only_when_everything_agrees() {
    type Twist = fn(&T);
    let none: Twist = |_| {};
    let cases: [(&str, bool, Option<bool>, Twist, bool); 7] = [
        ("all", true, Some(true), none, true),
        ("project-off", false, Some(true), none, false),
        ("ai-says-no", true, Some(false), none, false),
        ("ai-silent", true, None, none, false),
        // 人登記成這件的，不算程式開的。
        (
            "by-hand",
            true,
            Some(true),
            |t| t.sql("UPDATE leftovers SET actor = 'cli', go = 1"),
            false,
        ),
        // 專案換過位置：設定跟著關掉。
        (
            "moved",
            true,
            Some(true),
            |t| {
                let path = "/work/other".to_string();
                t.h.set_project(Project { path, ..project() }, By::Cli)
                    .unwrap();
            },
            false,
        ),
        // 位置沒變、遠端換成別的 repo：小修改的是遠端那個，一樣關掉。
        (
            "other-remote",
            true,
            Some(true),
            |t| {
                let remote = Some("https://example.com/other.git".to_string());
                t.h.set_project(
                    Project {
                        remote,
                        ..project()
                    },
                    By::Cli,
                )
                .unwrap();
            },
            false,
        ),
    ];
    for (name, on, go, twist, passes) in cases {
        let (t, job) = T::opened(&format!("start-{name}"), on);
        twist(&t);
        t.checked(job, 1, go);
        assert_eq!(t.at_start(job), !passes, "{name}：{:?}", t.status(job));
        assert_eq!(t.auto_started(job), passes, "{name}");
        if passes {
            assert!(matches!(t.status(job), Status::Running { step: 2, .. }));
            t.shows(job, &["開始", "由程式過了：AI 看過說能自己做"]);
        }
        if go == Some(false) {
            for id in [1, job] {
                t.shows(id, &["AI 看過，說不該自己做：要使用者選"]);
            }
        }
    }
}

/// 不等你的只有〔開始〕：同一件做完之後第一次走到〔合併〕、改太多那關、一般關卡，都停下等你。
#[test]
fn no_other_gate_is_passed_for_you() {
    for ask in ["ask = \"merge\"", "ask = \"over_size\"", ""] {
        let mut t = bare(&format!("other-gate-{}", ask.len()));
        let gate = format!("[[step]]\nid = \"next\"\nkind = \"gate\"\ntitle = \"再看\"\n{ask}\n");
        let wrap = "[[step]]\nid = \"wrap-up\"";
        t.publish(&small_with_criteria().replacen(wrap, &format!("{gate}{wrap}"), 1));
        t.h.set_project(project(), By::Cli).unwrap();
        auto_on(&t.db);
        t.wrapped(&[("提示", "ai")]);
        assert_eq!(t.ticks(1), [2]);
        t.checked(2, 1, Some(true));
        let Status::Running { step: 2, run, .. } = t.status(2) else {
            panic!("{ask}：該自己開工：{:?}", t.status(2));
        };
        t.give(2, run, &[]);
        let status = t.status(2);
        let why = Why::Gate;
        assert!(
            matches!(&status, Status::WaitingYou { step: 3, why: w, .. } if *w == why),
            "{ask}：{status:?}"
        );
    }
}

/// 停下等你之後：專案才設定、有人改了怎樣算做完、你按過〔改方向〕，都不會自己過。
#[test]
fn once_it_waits_for_you_only_you_can_start_it() {
    let (t, job) = T::opened("start-later", false);
    t.checked(job, 1, Some(true));
    assert!(t.at_start(job));
    auto_on(&t.db);
    let seen = t.row(job).version;
    let edit = Event::SetCriteria {
        items: vec!["提示跟畫面一樣".to_string()],
        why: "漏寫".to_string(),
    };
    store_common::send(&t.h, job, edit, Actor::Cli { seen }).unwrap();
    assert!(t.at_start(job), "改條件不能讓它開工：{:?}", t.status(job));

    let Status::WaitingYou { run, .. } = t.status(job) else {
        panic!("{:?}", t.status(job));
    };
    let seen = t.row(job).version;
    let note = "改另一頁".to_string();
    store_common::send(&t.h, job, Event::Reject { run, note }, Actor::Web { seen }).unwrap();
    let Status::Running { step: 0, run, .. } = t.status(job) else {
        panic!("該回去重寫：{:?}", t.status(job));
    };
    t.checked(job, run, Some(true));
    assert!(t.at_start(job), "改過方向的要等你：{:?}", t.status(job));
    assert!(!t.auto_started(job));
}

/// 只有第一個 AI 格說的算：做完那格順手填了，不會改掉動手前的結論。
#[test]
fn a_later_step_cannot_change_the_check() {
    let (t, job) = T::opened("start-kept", true);
    t.checked(job, 1, Some(false));
    t.start(job);
    let Status::Running { run, .. } = t.status(job) else {
        panic!("{:?}", t.status(job));
    };
    let gave = Gave {
        leftovers: Some(Vec::new()),
        start_check: Some(StartCheck {
            go: true,
            why: "做完了".to_string(),
        }),
        ..Gave::default()
    };
    let act = Act::new(job, passed(run, None), Actor::Program);
    let said = Some(Said::Gave(gave));
    t.h.apply(Act { said, ..act }).unwrap();
    assert_eq!(t.status(job), Status::Done);
    t.shows(1, &["AI 看過，說不該自己做：要使用者選"]);
}

/// 真的派工單、題目、收結果（AI 是測試的函式）：只有自動開的那件、第一個 AI 格被要求先看；
/// 設了的一路做到底，沒設的、AI 說不行的停在〔開始〕。使用者自己開的小修，設了也停。
#[test]
fn the_ai_is_asked_first_and_the_job_runs_or_waits() {
    const ASK: &str = "## 先看這件是不是真的能自己做";
    for (name, on, go) in [
        ("on", true, true),
        ("off", false, true),
        ("no", true, false),
    ] {
        let mut f: Flow = flow(&format!("auto-{name}"), move |o| {
            let mut form = full(o);
            if o.check_first {
                form["start_check"] = serde_json::json!({"go": go, "why": "看過了"});
            }
            if o.job == 1 && o.step_name == "handoff" {
                form["leftovers"] = serde_json::json!([{"what": "提示", "why": "寫錯", "kind": "ai",
                    "kind_why": "改字", "advice": "照畫面"}]);
            }
            Answer::passed(form)
        });
        let publish = Publish {
            snapshot: snapshot_of(SMALL, "做一件事"),
            trial: false,
            why: words("改版"),
        };
        f.h.publish_table(publish, By::Cli).unwrap();
        f.h.set_project(project(), By::Cli).unwrap();
        if on {
            auto_on(&f.db);
        }
        let read = |_: &str| Ok("做一件事".to_string());
        f.open(WRAP, &read, &[], Brief::default());
        f.until_it_stops(1);
        f.tick_after(1_000);
        let end = f.until_it_stops(2);
        assert_eq!(end == Status::Done, on && go, "{name}：{end:?}");
        if end != Status::Done {
            f.until_gate(2, "start-ok");
        }
        // 每一格的題目：只有自動開的那件的 brief 有這一段。
        let steps: Vec<(String, bool)> = (f.sys.asked.borrow().iter())
            .map(|(s, _, text)| (s.clone(), text.contains(ASK)))
            .collect();
        let mut want = vec![("handoff".to_string(), false), ("brief".to_string(), true)];
        want.extend((end == Status::Done).then(|| ("handoff".to_string(), false)));
        assert_eq!(steps, want, "{name}");
        assert!(
            f.asked("brief", 1)
                .contains("短句「你要的」（want）和「要改什麼」全文的第一句都先寫這個原因")
        );

        let mine = f.open(SMALL, &read, &[], Brief::default());
        f.until_gate(mine, "start-ok");
        let (_, _, text) = f.sys.asked.borrow().last().unwrap().clone();
        assert!(!text.contains(ASK), "使用者自己開的不用先看");
    }
}
