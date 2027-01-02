//! 每一條會開出工作的路，開出來的有沒有掛對主線與子專案：主線從別件長出來的跟著那件，其他的看專案，看不出來的不開；
//! 子專案從別件長出來的帶那件挑過的，新的是指揮線就不帶。
//! 拿掉 `writer.rs` 的 `write_job` 裡叫 `settle` 那行，或哪一條路自己帶主線、帶子專案（`subproject::inherited`）的那行，這裡會紅。
//!
//! 邊界：資料檔、寫入的執行緒、巡查是真的；沒有工人，AI 交的由測試直接送（起手在 `leftovers_common`）。主線的名字是編的。
//! 另外三條路要起執行檔或走完整件改版，跟著那邊的場景：登記專案後的查專案在 `cli_project.rs`，從舊看板搬在 `cli_board.rs`，
//! 改版補判在 `job_upgrade.rs`。名單怎麼登記、一件新工作照名單該掛哪條在 `mainline.rs`。
//! `src/` 裡多一處開工作的程式，`store_single_writer.rs` 的清單會紅，照它說的回這裡補一條。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod leftovers_common;
mod store_common;

use foreman::digest::Brief;
use foreman::store::said::{Gave, Said, StartCheck};
use foreman::store::{
    Act, Actor, By, JobId, LaneNew, LaneWrap, MainlineSet, MarkAct, NewChild, NewJob, OpenChildren,
    OpenDigest, Opened, Opening, Publish, ReopenAct, Reopening, StoreError, SubRest, SubprojectSet,
    TakeBackAct, UpgradeOpening,
};
use foreman_core::decide::{ChildSpec, Event, Note, Status};
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::{FileError, Value};
use leftovers_common::{MINUTE, SMALL, T, bare, due, project, words};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::Path;
use store_common::{
    KID, WALK, drop_job, mark_checked, new_child, new_job, passed, send, snapshot_of,
    started_walk_job, to_children,
};

/// 統籌用的表，縮小版：停在開著的子工作格。
const LEAD: &str = r#"format = 15
name = "lead-demo"
title = "統籌"

[[step]]
id = "run"
kind = "children"
open = true
prompt = "p/a.md"
"#;

fn shipped(name: &str) -> Snapshot {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let text = std::fs::read_to_string(dir.join(format!("{name}.toml"))).unwrap();
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).map_err(|_| FileError::Missing);
    freeze(&text, &read).unwrap().0
}

/// 起手：小修、討論、統籌的表都發布，專案 foreman 登記過也查過。
fn stage(name: &str) -> T {
    let t = bare(&format!("line-{name}"));
    t.publish(SMALL);
    for table in ["topic", "lead"] {
        put(&t, shipped(table)).unwrap();
    }
    t.h.set_project(project(), By::Cli).unwrap();
    mark_checked(&t.db, "foreman");
    t
}

fn put(t: &T, snapshot: Snapshot) -> Result<UpgradeOpening, StoreError> {
    let why = words("改版");
    let trial = false;
    let p = Publish {
        snapshot,
        trial,
        why,
    };
    t.h.publish_table(p, By::Cli).map(|p| p.upgrade)
}

fn sql(t: &T, sql: &str) {
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    conn.execute_batch(sql).unwrap();
}

thread_local! {
    /// 這一次走法裡 `says` 改過的那件（上面那件）；`walk` 一開頭清掉，`picks` 靠它找那件。
    static ABOVE: Cell<Option<JobId>> = const { Cell::new(None) };
}

/// 把那件的主線改成這樣，不經過檢查：名單登記之前開的，寫什麼都有。順手記下是哪件，給 `picks` 用。
fn says(t: &T, job: JobId, stream: Option<&str>) {
    ABOVE.set(Some(job));
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let sql = "UPDATE jobs SET stream = ?1, version = version + 1 WHERE id = ?2";
    assert_eq!(conn.execute(sql, (stream, job)).unwrap(), 1);
}

/// 把上面那件挑的子專案改成這樣，不經過檢查（同 `says`）：名單改過之前挑的，寫什麼都有。
/// 這一次走法沒叫過 `says` 就失敗，不去改上一次資料檔裡同編號的另一件。
fn picks(t: &T, sub: &str) {
    let job = ABOVE.get().expect("這條路沒記下上面那件");
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let sql = "UPDATE jobs SET sub = ?1, version = version + 1 WHERE id = ?2";
    assert_eq!(conn.execute(sql, (sub, job)).unwrap(), 1);
}

/// 開出來那件存的子專案（挑過的才有）。
fn sub_of(t: &T, job: JobId) -> Option<String> {
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let sql = "SELECT sub FROM jobs WHERE id = ?1";
    conn.query_row(sql, [job], |r| r.get(0)).unwrap()
}

fn stream_of(t: &T, job: JobId) -> Option<String> {
    t.row(job).stream
}

fn small(table: &str, title: &str) -> NewJob {
    NewJob {
        snapshot: snapshot_of(table, "看"),
        given: BTreeMap::new(),
        opening: Opening::StartNow,
        ..new_job(title)
    }
}

/// 開成的那件，或沒開成的原因。
type Got = Result<JobId, String>;
/// 一條路：上面（原本）那件的主線寫 `above`，備好之後叫 `ready` 登記名單，再開工作。
type Way = fn(&mut T, above: Option<&str>, ready: &dyn Fn(&T)) -> Got;

fn plain(e: StoreError) -> String {
    assert!(matches!(e, StoreError::NoMainline { .. }), "{e:?}");
    e.to_string()
}

fn by_command(t: &mut T, _: Option<&str>, ready: &dyn Fn(&T)) -> Got {
    ready(t);
    t.h.open_job(new_job("新的")).map_err(plain)
}

fn under_a_lead(t: &mut T, above: Option<&str>, ready: &dyn Fn(&T)) -> Got {
    let lead = t.h.open_job(small(LEAD, "統籌")).unwrap();
    says(t, lead, above);
    ready(t);
    t.h.open_job_under(small(KID, "底下的"), Some(lead))
        .map_err(plain)
}

fn added_by_the_lead_ai(t: &mut T, above: Option<&str>, ready: &dyn Fn(&T)) -> Got {
    let lead = t.h.open_job(small(LEAD, "統籌")).unwrap();
    says(t, lead, above);
    ready(t);
    let (text, now) = ("看一下".to_string(), t.now);
    let job = lead;
    t.h.mark(MarkAct::Say { job, text, now }).unwrap();
    t.now += MINUTE;
    t.clock.set(t.now);
    send(&t.h, lead, Event::Wake { why: Vec::new() }, Actor::Program).unwrap();
    let row = t.row(lead);
    let facts = [("目標", "看得到整句"), ("為什麼", "只在桌機看過。")];
    let facts = facts.map(|(k, v)| (k.to_string(), Value::Str(v.to_string())));
    let done = Event::WakeDone {
        run: row.job.wake.run.unwrap(),
        seen: t.reader().wake_facts(t.now, &row).unwrap().seen,
        judged: "缺一件，加了。".to_string(),
        memo: String::new(),
        cut: false,
        next_at: None,
        next_bad: None,
        add: vec![ChildSpec {
            table: "topic".to_string(),
            title: "手機寬度看一次".to_string(),
            facts: BTreeMap::from(facts),
        }],
        may_add: true,
    };
    send(&t.h, lead, done, Actor::Program).unwrap();
    match t.reader().history(lead).unwrap().pop().unwrap().note {
        Note::ChildAdded { job, .. } => Ok(job),
        Note::AddRefused { reason, .. } => Err(reason),
        other => panic!("{other:?}"),
    }
}

fn split_from_a_big_one(t: &mut T, above: Option<&str>, ready: &dyn Fn(&T)) -> Got {
    let (parent, run, effect) = to_children(&t.h, &t.db, "大工作");
    says(t, parent, above);
    ready(t);
    let children = vec![new_child("子一"), new_child("子二")];
    let act = OpenChildren {
        effect,
        parent,
        run,
        children,
    };
    match t.h.open_children(act).map_err(plain)? {
        Opened::Opened(kids) => {
            let lines: Vec<_> = kids.iter().map(|id| t.row(*id).stream).collect();
            assert_eq!(lines[0], lines[1]);
            Ok(kids[0])
        }
        other => panic!("{other:?}"),
    }
}

fn from_the_page(t: &mut T, _: Option<&str>, ready: &dyn Fn(&T)) -> Got {
    ready(t);
    let new = LaneNew {
        title: "書目頁加上封面".to_string(),
        purpose: "讀者認封面比較快".to_string(),
        project: "foreman".to_string(),
        stream: None,
        work_type: "topic".to_string(),
        parent: None,
        start: false,
    };
    t.h.open_lane_job(new).map(|o| o.job).map_err(plain)
}

fn wrapped_in_a_lane(t: &mut T, above: Option<&str>, ready: &dyn Fn(&T)) -> Got {
    let job = t.h.open_job(new_job("原本那件")).unwrap();
    says(t, job, above);
    ready(t);
    let act = LaneWrap {
        job,
        title: "改版".to_string(),
        seen: t.row(job).version,
    };
    t.h.wrap_lane(act).map(|l| l.lane).map_err(plain)
}

fn from_the_digest(t: &mut T, _: Option<&str>, ready: &dyn Fn(&T)) -> Got {
    ready(t);
    let act = OpenDigest {
        date: "2026-12-09".to_string(),
        key: "a".to_string(),
        url: String::new(),
        brief: Brief {
            title: "某工具可以直接裝外掛".to_string(),
            purpose: "看用不用得上".to_string(),
            about: "新版可以用網址裝".to_string(),
            quote: "一句話：新版可以用網址裝".to_string(),
        },
        gather: false,
    };
    t.h.open_digest(act).map(|o| o.unwrap().job).map_err(plain)
}

fn an_upgrade(t: &mut T, _: Option<&str>, ready: &dyn Fn(&T)) -> Got {
    put(t, snapshot_of(WALK, "做一件事")).unwrap();
    t.h.open_job(started_walk_job("舊的", true)).unwrap();
    put(t, shipped("upgrade")).unwrap();
    ready(t);
    match put(t, snapshot_of(WALK, "改過的")).map_err(plain)? {
        UpgradeOpening::Opened { job, .. } => Ok(job),
        other => panic!("{other:?}"),
    }
}

/// 巡查四輪；沒開成就回清單上寫的原因。
fn patrol(t: &mut T, why: &str) -> Got {
    match t.ticks(4)[..] {
        [job] => Ok(job),
        [] => Err(t.column(why).pop().expect("沒開成，也沒寫原因")),
        ref many => panic!("{many:?}"),
    }
}

fn a_batch_of_small_ones(t: &mut T, above: Option<&str>, ready: &dyn Fn(&T)) -> Got {
    let from = t.wrapped(&[("甲", "ai"), ("乙", "ai"), ("丙", "ai")]);
    says(t, from, above);
    ready(t);
    patrol(t, "SELECT note FROM chores WHERE note IS NOT NULL")
}

fn a_leftover_when_due(t: &mut T, above: Option<&str>, ready: &dyn Fn(&T)) -> Got {
    let over = t.wrapped(&[]);
    let from = t.left(vec![due("改店名", over)]);
    says(t, from, above);
    ready(t);
    patrol(t, "SELECT note FROM leftovers WHERE note IS NOT NULL")
}

/// 原本那件結束了，把劃掉的一件拿回來：另開一件小修。
fn a_leftover_taken_back(t: &mut T, above: Option<&str>, ready: &dyn Fn(&T)) -> Got {
    let from = t.wrapped(&[("錯字", "drop")]);
    assert_eq!(t.status(from), Status::Done);
    says(t, from, above);
    ready(t);
    let act = TakeBackAct {
        item: 1,
        why: words("還沒改"),
        by: By::Web,
    };
    match t.h.take_back(act) {
        Ok(back) => Ok(back.opened.unwrap()),
        Err(StoreError::BadLeftover { detail, .. }) => Err(detail),
        Err(e) => panic!("{e:?}"),
    }
}

/// 到了那天 AI 看過、說還沒到：另開一件排到下一個日子。
fn a_leftover_not_yet_due(t: &mut T, above: Option<&str>, ready: &dyn Fn(&T)) -> Got {
    let from = t.soon(&["改店名"]);
    let first = t.ticks(2)[0];
    assert!(first > from);
    // 排下一件時跟著的是原本那件，不是到期開出來的這件。
    says(t, from, above);
    ready(t);
    let gave = Gave {
        texts: vec![("direction".to_string(), "改店名".to_string())],
        start_check: Some(StartCheck {
            go: false,
            why: "還是舊的".to_string(),
            look_on: Some(foreman::taipei::date(t.now + 3 * 24 * 60 * MINUTE)),
        }),
        ..Gave::default()
    };
    let said = Some(Said::Gave(gave));
    let act = Act::new(first, passed(t.run(first), None), Actor::Program);
    t.h.apply(Act { said, ..act }).unwrap();
    match t.status(first) {
        Status::Cancelled => Ok(first + 1),
        // 沒排成就停在〔開始〕等人。
        _ => {
            assert!(t.at_start(first));
            Err(t.column("SELECT note FROM leftovers").pop().unwrap())
        }
    }
}

fn opened_again(t: &mut T, above: Option<&str>, ready: &dyn Fn(&T)) -> Got {
    put(t, snapshot_of(WALK, "做一件事")).unwrap();
    let job = t.h.open_job(started_walk_job("放棄的", true)).unwrap();
    says(t, job, above);
    drop_job(&t.h, job, "先不做", Actor::Program).unwrap();
    ready(t);
    let seen = t.row(job).version;
    let actor = Actor::Web { seen };
    match t.h.reopen(ReopenAct { job, actor }).unwrap() {
        Reopening::Done(d) => Ok(d.job),
        Reopening::Refused(why) => Err(why),
    }
}

/// 從別件長出來的：跟著那件。
const FROM_ANOTHER: [(&str, Way); 8] = [
    ("加在統籌底下", under_a_lead),
    ("統籌的 AI 加的", added_by_the_lead_ai),
    ("大工作拆的", split_from_a_big_one),
    ("升級成子專案", wrapped_in_a_lane),
    ("剩下的事時候到了", a_leftover_when_due),
    ("剩下的事拿回來", a_leftover_taken_back),
    ("剩下的事還沒到", a_leftover_not_yet_due),
    ("放棄的重新開啟", opened_again),
];
/// 其他的：看專案。小事湊成的一批來自好幾件，不跟著哪一件。
const BY_PROJECT: [(&str, Way); 5] = [
    ("指令開的", by_command),
    ("網頁新增", from_the_page),
    ("每日整理", from_the_digest),
    ("改版", an_upgrade),
    ("小事湊成一批", a_batch_of_small_ones),
];

fn register(t: &T, name: &str, projects: &[&str]) {
    let act = MainlineSet {
        name: words(name),
        projects: projects.iter().map(|p| words(p)).collect(),
        olds: Vec::new(),
    };
    t.h.set_mainline(act).unwrap();
}

/// 走一次，回開出來那件用 `read` 讀到的（主線或子專案）或沒開的原因；沒開的一件都不能多。
fn walk<R>(
    n: usize,
    what: &str,
    way: Way,
    above: Option<&str>,
    ready: &dyn Fn(&T),
    read: &dyn Fn(&T, JobId) -> R,
) -> Result<R, String> {
    ABOVE.set(None);
    let mut t = stage(&format!("{n}"));
    let before = std::cell::Cell::new(0);
    let count = |t: &T| t.reader().jobs().unwrap().len();
    let got = way(&mut t, above, &|t| {
        ready(t);
        before.set(count(t));
    });
    match got {
        Ok(job) => {
            assert!(count(&t) > before.get(), "{what}：說開好了，卻沒有多一件");
            Ok(read(&t, job))
        }
        Err(why) => {
            assert_eq!(count(&t), before.get(), "{what}：說沒開，卻多了一件");
            Err(why)
        }
    }
}

fn line(name: &str) -> Result<Option<String>, String> {
    Ok(Some(name.to_string()))
}

#[test]
fn what_grows_from_another_job_follows_it() {
    for (n, (what, way)) in FROM_ANOTHER.into_iter().enumerate() {
        // 跟著那件，不是看專案。
        let ready = |t: &T| {
            register(t, "工具線", &["foreman"]);
            register(t, "書店線", &[]);
        };
        let got = walk(n, what, way, Some("書店線"), &ready, &stream_of);
        assert_eq!(got, line("書店線"), "{what}");
        // 那件寫的不在名單上：當沒寫、看專案，不卡死。
        let ready = |t: &T| register(t, "工具線", &["foreman"]);
        let got = walk(n, what, way, Some("很久以前的"), &ready, &stream_of);
        assert_eq!(got, line("工具線"), "{what}");
    }
}

#[test]
fn the_rest_take_the_line_of_their_project() {
    for (n, (what, way)) in BY_PROJECT.into_iter().enumerate() {
        let ready = |t: &T| {
            register(t, "工具線", &["foreman"]);
            register(t, "書店線", &[]);
        };
        let got = walk(20 + n, what, way, Some("書店線"), &ready, &stream_of);
        assert_eq!(got, line("工具線"), "{what}");
    }
}

/// 看不出來就不開，而且講得出原因。原因都會到網頁上，那裡下不了指令，所以不附。
#[test]
fn none_opens_when_no_line_can_be_told() {
    for (n, (what, way)) in FROM_ANOTHER.into_iter().chain(BY_PROJECT).enumerate() {
        let ready = |t: &T| register(t, "書店線", &[]);
        let got = walk(40 + n, what, way, None, &ready, &stream_of);
        let why = got.expect_err(what);
        assert!(why.contains("專案「foreman」尚未對應主線"), "{what}：{why}");
        assert!(!why.contains("mainline set"), "{what}：{why}");
    }
}

/// 清單上寫著沒開成的原因：網頁只有原因，`job show`、`small list` 另外接怎麼補。不是主線的原因不接。
#[test]
fn only_the_commands_say_how_to_fix_what_could_not_open() {
    let mut t = stage("notes");
    let from = t.wrapped(&[("甲", "ai"), ("乙", "ai"), ("丙", "ai")]);
    let over = t.wrapped(&[]);
    let left = t.left(vec![due("改店名", over)]);
    sql(&t, "UPDATE jobs SET stream = NULL, version = version + 1");
    register(&t, "書店線", &[]);
    assert!(t.ticks(6).is_empty());

    let page = foreman::web::data::home(&t.reader(), t.now)
        .unwrap()
        .to_string();
    let why = "專案「foreman」尚未對應主線";
    for said in ["尚未自動建立", "尚未建立批次"] {
        assert!(page.contains(&format!("{said}：{why}")), "{said}\n{page}");
    }
    assert!(!page.contains("foreman mainline"), "{page}");

    let small = || {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["small", "list", "--db"])
            .arg(&t.db)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let db = t.db.display();
    let fix = format!("{why}，先 foreman mainline set <主線> --project foreman --db {db}");
    t.shows(left, &[&format!("尚未自動建立：{fix}")]);
    assert_eq!(small().matches(&fix).count(), 3, "{}", small());
    let shown = t.shows(from, &[]);
    assert!(!shown.contains("mainline set"), "{shown}");

    // 「不分專案」對不到主線，沒有指令可以補。
    let none = "尚未建立批次：無法判斷「不分專案」所屬的主線";
    sql(
        &t,
        &format!("UPDATE chores SET project = '不分專案', note = '{none}'"),
    );
    let said = small();
    assert!(said.contains("無法判斷「不分專案」所屬的主線"), "{said}");
    assert!(!said.contains("mainline set"), "{said}");
}

/// 換日子時另外那件開不成：AI 說的與程式說的分兩行，兩件工作都是；開不成的原因附怎麼補。
#[test]
fn why_it_was_not_put_off_is_not_the_words_of_the_ai() {
    let mut t = stage("two-voices");
    let mut asked = 0;
    let why = a_leftover_not_yet_due(&mut t, None, &|t| register(t, "書店線", &[]));
    assert!(why.is_err());
    let db = t.db.display().to_string();
    for job in 1..=t.reader().jobs().unwrap().len() {
        let shown = t.shows(job as JobId, &[]);
        if !shown.contains("AI 看過") {
            continue;
        }
        asked += 1;
        let lines: Vec<&str> = shown.lines().map(str::trim).collect();
        let at = lines.iter().position(|l| l.starts_with("AI 看過")).unwrap();
        assert_eq!(lines[at], "AI 看過，說不該自己做：還是舊的");
        let not_made = "沒有另外排一件：專案「foreman」尚未對應主線，先 foreman mainline set <主線> --project foreman --db ";
        assert_eq!(lines[at + 1], format!("{not_made}{db}"));
    }
    assert_eq!(asked, 2, "來源那件與變成的那件都要印");
}

/// 一條都沒登記過：照舊什麼都收。跟著原本那件的照樣跟、加在統籌底下的照舊要自己寫。
#[test]
fn with_no_list_everything_opens_as_before() {
    for (n, (what, way)) in FROM_ANOTHER.into_iter().enumerate() {
        let got = walk(60 + n, what, way, Some("隨便寫的"), &|_| (), &stream_of);
        let want = match what {
            "加在統籌底下" => Ok(None),
            _ => line("隨便寫的"),
        };
        assert_eq!(got, want, "{what}");
    }
    for (n, (what, way)) in BY_PROJECT.into_iter().enumerate() {
        let got = walk(80 + n, what, way, Some("隨便寫的"), &|_| (), &stream_of);
        assert_eq!(got, Ok(None), "{what}");
    }
}

/// 沒開成的不會丟：專案對好主線之後，巡查自己再試。
#[test]
fn what_could_not_open_does_once_the_project_has_a_line() {
    let mut t = stage("later");
    let over = t.wrapped(&[]);
    t.left(vec![due("改店名", over)]);
    sql(&t, "UPDATE jobs SET stream = NULL, version = version + 1");
    register(&t, "書店線", &[]);
    assert!(t.ticks(3).is_empty());
    register(&t, "書店線", &["foreman"]);
    // 開不成的隔十分鐘再試。
    let opened = t.tick_after(10 * MINUTE).opened;
    assert_eq!(opened.len(), 1);
    assert_eq!(t.row(opened[0]).stream.as_deref(), Some("書店線"));
}

/// 專案 foreman 登記子專案 `alpha`、`beta`（標題都沒對到的算 `beta`）。
fn subprojects(t: &T) {
    for (name, rest) in [("alpha", None), ("beta", Some(SubRest::Plain))] {
        let act = SubprojectSet {
            project: words("foreman"),
            name: words(name),
            scopes: Vec::new(),
            projects: Vec::new(),
            rest,
        };
        t.h.set_subproject(act).unwrap();
    }
}

/// 從別件長出來的帶那件挑過的子專案；上面是指揮線（加在統籌底下、統籌的 AI 加的）、新開的是指揮線（升級成子專案）不帶。
/// 那件沒挑過、挑的不在名單上、專案沒登記子專案，照樣開得出來、存空的（照自己的標題現算）。
/// 以後 `FROM_ANOTHER` 多一條開法，預設就要帶，忘了帶這裡紅。
#[test]
fn a_picked_subproject_follows_what_grows_from_it() {
    let alpha = || Some("alpha".to_string());
    for (n, (what, way)) in FROM_ANOTHER.into_iter().enumerate() {
        let want = match what {
            "加在統籌底下" | "統籌的 AI 加的" | "升級成子專案" => None,
            _ => alpha(),
        };
        let listed = |picked: Option<&'static str>| {
            move |t: &T| {
                register(t, "工具線", &["foreman"]);
                subprojects(t);
                if let Some(sub) = picked {
                    picks(t, sub);
                }
            }
        };
        let got = walk(100 + n, what, way, None, &listed(Some("alpha")), &sub_of);
        assert_eq!(got, Ok(want), "{what}：挑過的");
        let got = walk(110 + n, what, way, None, &listed(None), &sub_of);
        assert_eq!(got, Ok(None), "{what}：沒挑過的");
        let got = walk(120 + n, what, way, None, &listed(Some("gone")), &sub_of);
        assert_eq!(got, Ok(None), "{what}：挑的不在名單上");
        let unlisted = |t: &T| {
            register(t, "工具線", &["foreman"]);
            picks(t, "alpha");
        };
        let got = walk(130 + n, what, way, None, &unlisted, &sub_of);
        assert_eq!(got, Ok(None), "{what}：專案沒登記子專案");
    }
}

/// 大工作拆的一批裡有一件用統籌的表：那件不帶、照樣開得出來，同一批其他的照帶。
#[test]
fn a_lead_split_from_a_big_one_takes_no_subproject() {
    let t = stage("lead-split");
    register(&t, "工具線", &["foreman"]);
    subprojects(&t);
    let (parent, run, effect) = to_children(&t.h, &t.db, "大工作");
    says(&t, parent, None);
    picks(&t, "alpha");
    let lead = NewChild {
        title: words("統籌的子工作"),
        snapshot: snapshot_of(LEAD, "看"),
        given: BTreeMap::new(),
    };
    let act = OpenChildren {
        effect,
        parent,
        run,
        children: vec![lead, new_child("一般的子工作")],
    };
    let Opened::Opened(kids) = t.h.open_children(act).unwrap() else {
        panic!("子工作沒開成");
    };
    let subs: Vec<_> = kids.iter().map(|id| sub_of(&t, *id)).collect();
    assert_eq!(subs, [None, Some("alpha".to_string())]);
}
