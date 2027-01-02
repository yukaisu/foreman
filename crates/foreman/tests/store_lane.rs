//! 新面板的〔新增工作〕與〔升級成子專案〕（`store/lane.rs`）：每種工作開成哪張步驟表、哪些不收、斷線重按不多開；
//! 升級後原本那件不變、上面多一件子專案，哪一步不過兩件都不留下。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒，步驟表用 `tables/` 那幾張正本。
//! 網頁怎麼送、回什麼在 `web_lane.rs`；收進子專案的規則本身在 `store_attach.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::notes::{NoteDone, NoteWrite};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{
    Actor, By, Changed, JobId, LANE_PURPOSE_MAX, LANE_SAME_MS, LANE_TABLES, LANE_TITLE_MAX,
    LaneNew, LaneWrap, MainlineSet, Move, Project, Publish, Readable, Shelf, StoreError, Words,
    risk,
};
use foreman_core::card::WORK_TYPES;
use foreman_core::decide::Status;
use foreman_core::place::Place;
use foreman_core::snapshot;
use foreman_core::table::Value;
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use store_common::{NOW, drop_job, dump, mark_checked, move_to, new_job, readable, temp_dir};

struct World {
    db: PathBuf,
    w: Writer,
    now: Arc<AtomicI64>,
}

impl World {
    /// 正本的步驟表都發布；`demo` 查過、改得了程式，`raw` 登記了還沒查。
    fn new(name: &str) -> World {
        let w = World::bare(name);
        for table in ["code-change", "small-fix", "topic", "report", "lead"] {
            w.publish(table);
        }
        w
    }

    fn bare(name: &str) -> World {
        let db = temp_dir(name).join("foreman.db");
        let now = Arc::new(AtomicI64::new(NOW));
        let at = Arc::clone(&now);
        let clock = Box::new(move || at.load(Ordering::SeqCst));
        let w = World {
            w: Writer::open(&db, clock).unwrap(),
            db,
            now,
        };
        w.register("demo");
        w.register("raw");
        mark_checked(&w.db, "demo");
        w
    }

    fn publish(&self, table: &str) {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
        let text = std::fs::read_to_string(dir.join(format!("{table}.toml"))).unwrap();
        let read = |rel: &str| foreman::cmd_table::read_under(&dir, rel);
        let (snapshot, _) = snapshot::freeze(&text, &read).unwrap();
        let p = Publish {
            snapshot,
            trial: false,
            why: Words::new("第一版").unwrap(),
        };
        self.w.handle().publish_table(p, By::Cli).unwrap();
    }

    fn register(&self, name: &str) {
        let project = Project {
            name: name.to_string(),
            path: format!("/work/{name}"),
            remote: Some("git@github.com:me/demo.git".to_string()),
            branch: "main".to_string(),
            checks: Some("checks.sh".to_string()),
            ui_paths: None,
            lessons: None,
            pick: None,
            pr_title: None,
            keep_running: None,
            only_you: None,
            merge_behind: false,
        };
        self.w.handle().set_project(project, By::Cli).unwrap();
    }

    fn open(&self, new: LaneNew) -> JobId {
        let o = self.w.handle().open_lane_job(new).unwrap();
        assert!(o.new);
        o.job
    }

    fn wrap(&self, job: JobId, title: &str) -> Result<JobId, StoreError> {
        let seen = self.job(job).row.version;
        let title = title.to_string();
        let act = LaneWrap { job, title, seen };
        self.w.handle().wrap_lane(act).map(|l| l.lane)
    }

    fn job(&self, id: JobId) -> Readable {
        readable(Reader::open(&self.db).unwrap().job(id).unwrap().unwrap())
    }

    fn table_of(&self, id: JobId) -> String {
        self.job(id).table.unwrap().name
    }

    fn sql(&self, sql: &str) {
        let conn = Connection::open(&self.db).unwrap();
        conn.execute_batch(sql).unwrap();
    }

    fn count(&self, sql: &str) -> i64 {
        let conn = Connection::open(&self.db).unwrap();
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    /// 不收、原因是這句、什麼都沒寫；句子給使用者看，不帶指令。
    fn refused<T: std::fmt::Debug>(&self, act: impl Fn() -> Result<T, StoreError>, want: &str) {
        let before = dump(&self.db);
        let Err(StoreError::LaneRefused(why)) = act() else {
            panic!("應該不收：{want}");
        };
        assert_eq!(why, want);
        assert!(!why.contains("foreman ") && !why.contains("--"), "{why}");
        assert_eq!(dump(&self.db), before, "「{want}」被拒卻寫了東西");
    }

    fn no_new(&self, new: LaneNew, want: &str) {
        self.refused(|| self.w.handle().open_lane_job(new.clone()), want);
    }

    fn no_new_from(&self, new: LaneNew, note: i64, want: &str) {
        let h = self.w.handle();
        self.refused(|| h.open_lane_job_from(new.clone(), Some(note)), want);
    }

    fn no_wrap(&self, job: JobId, title: &str, want: &str) {
        self.refused(|| self.wrap(job, title), want);
    }

    /// 登記一條主線，`projects` 屬於它。
    fn mainline(&self, name: &str, projects: &[&str]) {
        let act = MainlineSet {
            name: Words::new(name).unwrap(),
            projects: projects.iter().map(|p| Words::new(p).unwrap()).collect(),
            olds: Vec::new(),
        };
        self.w.handle().set_mainline(act).unwrap();
    }

    /// 認不出主線不開、什麼都沒寫；網頁照錯誤本身的字回（`web/press/reply.rs`）。
    fn no_line(&self, new: LaneNew, want: &str) {
        let before = dump(&self.db);
        let got = self.w.handle().open_lane_job(new);
        let Err(e @ StoreError::NoMainline { .. }) = got else {
            panic!("應該不收：{want}，卻是 {got:?}");
        };
        assert_eq!(e.to_string(), want);
        assert_eq!(dump(&self.db), before, "「{want}」被拒卻寫了東西");
    }

    fn stream(&self, job: JobId) -> Option<String> {
        self.job(job).row.stream
    }
}

fn new(work_type: &str) -> LaneNew {
    LaneNew {
        title: "書目頁加上封面".to_string(),
        purpose: "讀者認封面比認書名快".to_string(),
        project: "demo".to_string(),
        stream: None,
        work_type: work_type.to_string(),
        parent: None,
        start: true,
    }
}

/// 「不分專案（某條）」那幾項送來的。
fn unscoped(stream: Option<&str>) -> LaneNew {
    LaneNew {
        project: "不分專案".to_string(),
        stream: stream.map(str::to_string),
        ..new("topic")
    }
}

#[test]
fn every_work_type_has_a_table() {
    let codes = |all: &[(&'static str, &str)]| all.iter().map(|(c, _)| *c).collect::<Vec<_>>();
    assert_eq!(codes(LANE_TABLES), codes(WORK_TYPES));
}

/// 功能開發一定停下給使用者看計畫；`risk::cautious` 拿掉會開不成或跳過那關。
#[test]
fn each_type_opens_on_its_own_table() {
    let w = World::new("lane-types");
    for (code, table) in LANE_TABLES {
        let id = w.open(new(code));
        let r = w.job(id);
        assert_eq!(w.table_of(id), *table, "{code}");
        assert_eq!(r.row.work_type.as_deref(), Some(*code));
        assert_eq!(r.row.purpose.as_deref(), Some("讀者認封面比認書名快"));
        assert_eq!((r.row.place, r.row.started), (Place::ThisWeek, true));
        assert_ne!(r.row.job.status, Status::Pending, "{code} 沒有馬上開始");
        if *code == "feature" {
            assert_eq!(
                r.row.job.facts.get("risk"),
                Some(&Value::Str("high".into()))
            );
            assert_eq!(
                risk::will_stop(r.table.as_ref().unwrap(), &r.row.job),
                Some(true)
            );
        }
        let later = LaneNew {
            title: "先記著".to_string(),
            start: false,
            ..new(code)
        };
        let r = w.job(w.open(later));
        assert_eq!((r.row.place, r.row.started), (Place::Undecided, false));
        assert_eq!(r.row.job.status, Status::Pending, "{code} 不該動");
    }
}

/// 一列拿掉一道檢查會紅。
#[test]
fn what_cannot_be_opened_says_why() {
    let w = World::new("lane-no");
    let title = |t: &str| LaneNew {
        title: t.to_string(),
        ..new("fix")
    };
    let project = |p: &str, code: &str| LaneNew {
        project: p.to_string(),
        ..new(code)
    };
    w.no_new(title(" \n"), "請輸入工作名稱");
    let long = "字".repeat(LANE_TITLE_MAX + 1);
    w.no_new(title(&long), "工作名稱最多 100 個字，目前 101 個");
    w.open(title(&long[..LANE_TITLE_MAX * "字".len()]));
    let why = |n| LaneNew {
        purpose: "字".repeat(n),
        ..new("fix")
    };
    w.no_new(why(0), "請輸入目的");
    let long = "目的最多 2000 個字，目前 2001 個";
    w.no_new(why(LANE_PURPOSE_MAX + 1), long);
    w.no_new(new("chore"), "請選擇工作類型");
    let closes = "工作名稱含有「Fix #12」，合併時 GitHub 會關閉對應的 issue，請修改名稱";
    w.no_new(title("Fix #12 的封面"), closes);
    w.open(title("接著 #12 做封面"));
    w.no_new(project(" ", "fix"), "請選擇專案");
    let unknown = "專案「nope」尚未登記，無法建立修改程式的工作";
    w.no_new(project("nope", "fix"), unknown);
    w.no_new(project("raw", "feature"), "專案 raw 尚未檢查能否執行");
    // 不改程式的不受專案限制，標題也不會進提交訊息。
    w.open(project("raw", "measure"));
    w.open(project("不分專案", "document"));
    w.open(LaneNew {
        title: "Fix #12 該怎麼做".to_string(),
        ..new("topic")
    });

    let bare = World::bare("lane-no-table");
    let none = "「討論與選型」的步驟表尚未發布，目前無法建立";
    bare.no_new(new("topic"), none);
    let job = bare.w.handle().open_job(new_job("一件")).unwrap();
    bare.no_wrap(job, "改版", "指揮線的步驟表尚未發布，目前無法建立指揮線");
}

/// 斷線後重按不多開；真的要開第二件（改了字、過了 10 分鐘、前一件放棄了）照開。
#[test]
fn sending_the_same_again_gives_back_the_first() {
    let w = World::new("lane-same");
    let h = w.w.handle();
    let first = w.open(new("fix"));
    let changes = h.subscribe().unwrap();
    // 按的是另一顆也一樣，不替使用者改它。
    for start in [true, false] {
        let again = LaneNew {
            start,
            ..new("fix")
        };
        w.now.store(NOW + LANE_SAME_MS - 1, Ordering::SeqCst);
        let before = dump(&w.db);
        let o = h.open_lane_job(again).unwrap();
        assert_eq!((o.job, o.new), (first, false));
        assert_eq!(dump(&w.db), before);
    }
    assert_eq!(changes.try_iter().count(), 0);
    let mut others = vec![new("topic")];
    others.push(LaneNew {
        purpose: "別的原因".to_string(),
        ..new("fix")
    });
    others.push(LaneNew {
        title: "別的標題".to_string(),
        ..new("fix")
    });
    others.push(LaneNew {
        project: "不分專案".to_string(),
        ..new("topic")
    });
    for other in others {
        w.open(other);
    }
    drop_job(&h, first, "不做了", Actor::Program).unwrap();
    let second = w.open(new("fix"));
    w.now.store(NOW + 3 * LANE_SAME_MS, Ordering::SeqCst);
    assert_ne!(w.open(new("fix")), second);
}

/// 從記下的事開的（〔開成工作〕）：開好同一筆把那條記成開成它、發整頁的通知；那條已經不在清單上整筆不寫、
/// 不多開一件（同一條在兩個分頁各按一次）；10 分鐘內同樣內容重送回原本那件時，也記到那件，同一條重送照做了。
#[test]
fn opening_from_a_note_marks_it_and_a_gone_note_opens_nothing() {
    let w = World::new("lane-note");
    let h = w.w.handle();
    let note = |text: &str| {
        let add = NoteWrite::Add {
            text: text.to_string(),
            project: Some("demo".to_string()),
            by: By::Web,
        };
        match h.note(add).unwrap() {
            NoteDone::Done(id) => id,
            other => panic!("記「{text}」該收，回了 {other:?}"),
        }
    };
    let opened_as = |note: i64| {
        w.count(&format!(
            "SELECT COALESCE(MAX(job_id), 0) FROM notes WHERE id = {note} AND state = 'opened'"
        ))
    };
    let a = note("書目頁加上封面");
    let changes = h.subscribe().unwrap();
    let o = h.open_lane_job_from(new("fix"), Some(a)).unwrap();
    assert!(o.new);
    assert_eq!(opened_as(a), o.job);
    assert!(
        changes.try_iter().any(|c| c == Changed::Page),
        "清單少一條要發整頁的通知"
    );
    let other = LaneNew {
        title: "別的標題".to_string(),
        ..new("fix")
    };
    w.no_new_from(other, a, "這一條已經不在清單上了，沒有開");
    // 回應在路上斷掉、過了防連按的 5 秒再按：同一條、同樣內容回原本那件，照做了、不說「沒有開」。
    w.now.store(NOW + 11_000, Ordering::SeqCst);
    let resent = h.open_lane_job_from(new("fix"), Some(a)).unwrap();
    assert_eq!((resent.job, resent.new), (o.job, false));
    let b = note("書目頁的封面");
    let again = h.open_lane_job_from(new("fix"), Some(b)).unwrap();
    assert_eq!((again.job, again.new), (o.job, false));
    assert_eq!(opened_as(b), o.job, "重送回原本那件也要記到");
}

/// 開在子專案底下：掛上去、兩件都發通知。結束的、還沒開始的、不是子專案的不收。
#[test]
fn a_new_one_goes_under_the_lane_you_picked() {
    let w = World::new("lane-under");
    let h = w.w.handle();
    let lane = w.wrap(w.open(new("topic")), "首頁改版").unwrap();
    let under = |parent, title: &str| LaneNew {
        parent: Some(parent),
        title: title.to_string(),
        ..new("fix")
    };
    let above = w.job(lane).row.version;
    let changes = h.subscribe().unwrap();
    let kid = w.open(under(lane, "底下的"));
    assert_eq!(w.job(kid).row.parent.map(|(p, _)| p), Some(lane));
    let told: Vec<Changed> = changes.try_iter().collect();
    let changed = |job, version| Changed::Job { job, version };
    assert_eq!(told, [changed(kid, 1), changed(lane, above + 1)]);

    w.no_new(under(999, "二"), "所選指揮線已不存在，請重新選擇");
    let not = "「底下的」目前無法加入工作：尚未開始，或並非指揮線";
    w.no_new(under(kid, "二"), not);
    drop_job(&h, lane, "不做了", Actor::Program).unwrap();
    let ended = "指揮線「首頁改版」已結束，無法加入，請重新選擇或不指定";
    w.no_new(under(lane, "二"), ended);
}

/// 那件自己的樣子，不含版本號與掛在誰底下。
fn itself(w: &World, job: JobId) -> String {
    let sql = "SELECT json_array(state, place, place_since, started, waiting_since, not_before, title, fingerprint, \
         (SELECT json_group_array(json_array(run, step, started_at, ended_at)) FROM runs WHERE job_id = j.id), \
         (SELECT json_group_array(json_array(what, given, head, actor, at)) FROM grants WHERE job_id = j.id), \
         (SELECT json_group_array(json_array(job_id, waits_for)) FROM job_waits WHERE j.id IN (job_id, waits_for))) \
         FROM jobs j WHERE id = ?1";
    let conn = Connection::open(&w.db).unwrap();
    conn.query_row(sql, [job], |r| r.get(0)).unwrap()
}

/// 在跑的、排著的、停在關卡的、暫停的，升級後自己都不變；新的子專案沒有任何授權，停在關卡的不會被放過。
#[test]
fn wrapping_leaves_the_job_as_it_was() {
    let w = World::new("lane-wrap");
    let h = w.w.handle();
    let titled = |title: &str| LaneNew {
        title: title.to_string(),
        ..new("feature")
    };
    let running = w.open(titled("在跑"));
    let queued = h
        .open_job(foreman::store::NewJob {
            after: vec![running],
            stream: Words::new("主線"),
            ..store_common::started_walk_job("排著", true)
        })
        .unwrap();
    let gate = h.open_job(store_common::started_walk_job("停著", true));
    let gate = gate.unwrap();
    let paused = w.open(titled("暫停"));
    move_to(&h, paused, Move::To(Shelf::Paused), Actor::Program).unwrap();
    w.sql(&format!(
        "INSERT INTO grants (job_id, what, given, actor, at) VALUES ({running}, 'through', 1, 'web', 1)"
    ));
    let changes = h.subscribe().unwrap();
    for job in [running, queued, gate, paused] {
        let (before, old) = (itself(&w, job), w.job(job).row);
        let lane = w.wrap(job, "  首頁改版 ").unwrap();
        assert_eq!(itself(&w, job), before);
        let now = w.job(job).row;
        assert_eq!(now.version, old.version + 1);
        assert_eq!(now.parent.map(|(p, _)| p), Some(lane));
        let l = w.job(lane);
        assert!(l.table.unwrap().leads());
        assert_eq!(l.row.title, "首頁改版");
        assert_eq!(
            (l.row.project, l.row.stream, l.row.purpose),
            (old.project, old.stream, old.purpose)
        );
        assert_eq!((l.row.place, l.row.started), (Place::ThisWeek, true));
        let open = matches!(l.row.job.status, Status::WaitingChildren { open: true, .. });
        assert!(open, "{:?}", l.row.job.status);
        let grants = format!("SELECT count(*) FROM grants WHERE job_id = {lane}");
        assert_eq!(w.count(&grants), 0);
        let told: Vec<Changed> = changes.try_iter().collect();
        let changed = |job, version| Changed::Job { job, version };
        let want = [
            changed(lane, 1),
            changed(lane, l.row.version),
            changed(job, now.version),
        ];
        assert_eq!(told, want);
    }
}

/// 版本號對不上、寫到一半出錯：原本那件沒動，也沒有多一件空的子專案。
#[test]
fn wrapping_is_all_or_nothing() {
    let w = World::new("lane-atomic");
    let job = w.open(new("topic"));
    let seen = w.job(job).row.version + 1;
    let title = "改版".to_string();
    let before = dump(&w.db);
    let got = w.w.handle().wrap_lane(LaneWrap { job, title, seen });
    assert!(matches!(got, Err(StoreError::Stale { .. })), "{got:?}");
    assert_eq!(dump(&w.db), before);
    w.sql(
        "CREATE TRIGGER no_note BEFORE INSERT ON history \
         WHEN json_extract(NEW.note, '$.kind') = 'child_attached' \
         BEGIN SELECT RAISE(ABORT, '寫不進去'); END",
    );
    let before = dump(&w.db);
    let got = w.wrap(job, "改版");
    assert!(matches!(got, Err(StoreError::Db(_))), "{got:?}");
    assert_eq!(dump(&w.db), before);
}

#[test]
fn what_cannot_be_wrapped_says_why() {
    let w = World::new("lane-no-wrap");
    let h = w.w.handle();
    let job = w.open(new("topic"));
    w.no_wrap(job, "", "請輸入指揮線名稱");
    let long = "字".repeat(LANE_TITLE_MAX + 1);
    w.no_wrap(job, &long, "指揮線名稱最多 100 個字，目前 101 個");
    let lane = w.wrap(job, "首頁改版").unwrap();
    w.no_wrap(
        job,
        "再一層",
        "此工作已屬於「首頁改版」，無法放入新的指揮線",
    );
    w.no_wrap(lane, "再一層", "此工作本身即為指揮線");
    let ended = h.open_job(new_job("結束的")).unwrap();
    drop_job(&h, ended, "不做了", Actor::Program).unwrap();
    w.no_wrap(ended, "改版", "此工作已結束，無法放入新的指揮線");
}

/// 〔新增工作〕的選項：登記過的專案全列，不能改程式的寫原因；只列步驟表發布了的類型。
#[test]
fn the_form_lists_every_project_and_the_types_that_open() {
    let w = World::bare("lane-choices");
    #[expect(
        clippy::redundant_closure_for_method_calls,
        reason = "照建議寫 `Snap::new_job` 編不過，理由同 `Reader::accounts`"
    )]
    let choices = || {
        let r = Reader::open(&w.db).unwrap();
        r.one_read(|s| s.new_job()).unwrap()
    };
    assert_eq!(choices(), None);
    w.publish("report");
    let got = choices().unwrap();
    assert_eq!(got.types, ["measure", "document"]);
    w.publish("small-fix");
    let got = choices().unwrap();
    assert_eq!(got.types, ["fix", "measure", "document"]);
    let projects: Vec<(&str, Option<&str>)> = (got.projects.iter())
        .map(|p| (p.name.as_str(), p.why.as_deref()))
        .collect();
    let raw = "專案 raw 尚未檢查能否執行";
    assert_eq!(projects, [("demo", None), ("raw", Some(raw))]);
    let lines = |got: &foreman::store::LaneChoices| -> Vec<(String, Option<String>)> {
        (got.projects.iter())
            .map(|p| (p.name.clone(), p.line.clone()))
            .collect()
    };
    assert!(got.mainlines.is_empty());
    assert_eq!(lines(&got), [("demo".into(), None), ("raw".into(), None)]);

    // 登記之後只有沒對到的寫原因，字跟開的時候被拒的同一句。
    w.mainline("工具與流程", &["demo"]);
    w.mainline("書店", &[]);
    let got = choices().unwrap();
    assert_eq!(got.mainlines, ["工具與流程", "書店"]);
    let why = Some("專案「raw」尚未對應主線".to_string());
    assert_eq!(lines(&got), [("demo".into(), None), ("raw".into(), why)]);
    assert_eq!(
        got.projects[1].why.as_deref(),
        Some(raw),
        "why 照舊只講改不改得了程式"
    );
}

/// 登記主線之後：「不分專案」要帶一條登記過的，一般專案、子專案底下照它們的；認不出的不開、什麼都沒寫。
#[test]
fn an_unscoped_job_goes_on_the_mainline_picked() {
    let w = World::new("lane-mainline");
    w.mainline("工具與流程", &["demo"]);
    w.mainline("書店", &[]);
    let job = w.open(unscoped(Some("書店")));
    assert_eq!(w.stream(job).as_deref(), Some("書店"));
    w.no_line(
        LaneNew {
            title: "沒帶".to_string(),
            ..unscoped(None)
        },
        "無法判斷「不分專案」所屬的主線",
    );
    w.no_line(
        LaneNew {
            title: "只有空白".to_string(),
            ..unscoped(Some("  "))
        },
        "無法判斷「不分專案」所屬的主線",
    );
    w.no_line(unscoped(Some("名單外")), "找不到名為「名單外」的主線");
    let mapped = w.open(new("topic"));
    assert_eq!(w.stream(mapped).as_deref(), Some("工具與流程"));
    let raw = LaneNew {
        project: "raw".to_string(),
        ..new("measure")
    };
    w.no_line(raw.clone(), "專案「raw」尚未對應主線");

    // 子專案掛著「書店」：底下的跟著它，專案沒對到也開得出來。
    let lane = w.wrap(job, "店內改版").unwrap();
    assert_eq!(w.stream(lane).as_deref(), Some("書店"));
    let kid = w.open(LaneNew {
        parent: Some(lane),
        ..raw.clone()
    });
    assert_eq!(w.stream(kid).as_deref(), Some("書店"));
    // 選的子專案不在了：說子專案，不叫人去改專案。
    let gone = LaneNew {
        title: "指揮線不在了".to_string(),
        parent: Some(99_999),
        ..raw
    };
    w.no_new(gone, "所選指揮線已不存在，請重新選擇");

    // 主線名由指令登記，只有表情符號、標點的也收。
    w.mainline("🎯", &[]);
    let odd = w.open(LaneNew {
        title: "表情符號主線".to_string(),
        ..unscoped(Some("🎯"))
    });
    assert_eq!(w.stream(odd).as_deref(), Some("🎯"));
}

/// 登記主線之後重按：比的是會存的那條，選一般專案、子專案底下照樣回原本那件；換一條主線是另一件。
#[test]
fn sending_the_same_again_with_mainlines() {
    let w = World::new("lane-same-mainline");
    w.mainline("工具與流程", &["demo"]);
    w.mainline("書店", &[]);
    let h = w.w.handle();
    let again = |new: LaneNew, want: JobId| {
        let o = h.open_lane_job(new).unwrap();
        assert_eq!((o.job, o.new), (want, false));
    };
    let plain = w.open(new("topic"));
    again(new("topic"), plain);
    let first = w.open(unscoped(Some("書店")));
    again(unscoped(Some("書店")), first);
    let other = w.open(unscoped(Some("工具與流程")));
    assert_ne!(other, first);
    let lane = w.wrap(plain, "首頁改版").unwrap();
    let under = LaneNew {
        title: "底下的".to_string(),
        parent: Some(lane),
        ..new("fix")
    };
    let kid = w.open(under.clone());
    again(under, kid);
}

/// 標題、專案、子專案名字只收一行、看得見的字；前後空白去掉。「為什麼要做」可以好幾行。
#[test]
fn names_are_one_line_of_visible_words() {
    let w = World::new("lane-words");
    let title = |t: &str| LaneNew {
        title: t.to_string(),
        ..new("topic")
    };
    let project = |p: &str| LaneNew {
        project: p.to_string(),
        ..new("topic")
    };
    for bad in ["封面\u{200b}頁", "封面\n頁"] {
        let why = |what: &str| format!("{what}須為單行，且不可包含不可見字元");
        w.no_new(title(bad), &why("工作名稱"));
        w.no_new(project(bad), &why("專案"));
    }
    w.no_new(title("\u{200b}"), "請輸入工作名稱");
    // 一條都沒登記時主線照送來的存，所以一樣只收一行看得見的字；只有空白當沒給。
    for bad in ["書店\u{200b}線", "書店\n線"] {
        let line = LaneNew {
            stream: Some(bad.to_string()),
            ..new("topic")
        };
        w.no_new(line, "主線須為單行，且不可包含不可見字元");
    }
    let blank = LaneNew {
        title: "主線空白".to_string(),
        stream: Some(" \u{3000}".to_string()),
        ..new("topic")
    };
    let job = w.open(blank);
    assert_eq!(w.stream(job), None);
    let kept = LaneNew {
        title: "\u{a0}封面 ".to_string(),
        purpose: "第一行\n第二行".to_string(),
        ..project(" demo\u{2003}")
    };
    let job = w.open(kept.clone());
    let row = w.job(job).row;
    assert_eq!((row.title.as_str(), row.project.as_str()), ("封面", "demo"));
    assert_eq!(row.purpose.as_deref(), Some("第一行\n第二行"));
    let again = w.w.handle().open_lane_job(kept).unwrap();
    assert_eq!((again.job, again.new), (job, false), "空白不同也是同一件");
    let name = "指揮線名稱須為單行，且不可包含不可見字元";
    w.no_wrap(job, "改\u{200b}版", name);
}

/// 剛開過一樣的，這次改選了子專案：不另開也不假裝放進去了，說明原本那件在哪。這次沒選的照舊回原本那件。
#[test]
fn the_same_again_into_another_lane_says_it_is_not_there() {
    let w = World::new("lane-same-under");
    let lane = |title: &str| {
        let topic = LaneNew {
            title: format!("{title}的第一件"),
            ..new("topic")
        };
        w.wrap(w.open(topic), title).unwrap()
    };
    let (one, two) = (lane("首頁改版"), lane("書目改版"));
    let under = |parent| LaneNew {
        parent,
        ..new("fix")
    };
    let no = |job| {
        format!(
            "已有剛建立的相同工作 {job}，但不屬於所選指揮線，因此未重複建立；如需另建，請修改工作名稱"
        )
    };
    let alone = w.open(under(None));
    w.no_new(under(Some(one)), &no(alone));
    drop_job(&w.w.handle(), alone, "不做了", Actor::Program).unwrap();
    let kid = w.open(under(Some(one)));
    w.no_new(under(Some(two)), &no(kid));
    for parent in [Some(one), None] {
        let o = w.w.handle().open_lane_job(under(parent)).unwrap();
        assert_eq!((o.job, o.new), (kid, false));
    }
}
