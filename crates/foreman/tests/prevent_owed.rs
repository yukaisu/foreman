//! 每件工作結束了都要有「以後怎麼防」的答案，或還在沒答到的清單上：放棄、併進別件、跳過、核准統籌、沒有交接那格的表。
//!
//! 邊界：資料檔、巡查、寫入是真的；沒有工人，結果由測試直接送。併進別件那支的題目用真的派工單組（`flow_common`）。
//! 保護不到：工人請 AI 補一輪（`prevent_answer.rs`）；AI 答得有沒有道理。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod flow_common;
mod leftovers_common;
mod prevent_common;
mod store_common;

use flow_common::{Answer, flow, full};
use foreman::store::prevent_rows::{NOT_ASKED, Prevented, asked};
use foreman::store::said::Gave;
use foreman::store::writer::Writer;
use foreman::store::{Actor, Brief, JobId, Opening, PreventWrite, Read, ReopenAct, Reopening};
use foreman_core::decide::{Event, Status};
use leftovers_common::T;
use prevent_common::*;
use std::collections::BTreeMap;
use std::path::Path;
use store_common::{no_lesson, send};

/// 巡一輪，回這一輪開的補答。
fn ask(t: &mut T) -> Option<JobId> {
    let opened = t.ticks(1);
    assert!(opened.len() < 2, "一輪最多一件：{opened:?}");
    opened.first().copied()
}

/// 補答的那件交 `said`、做完。
fn told(t: &T, ask: JobId, said: Prevented) {
    let gave = Gave {
        prevent: Some(Box::new(said)),
        ..Gave::default()
    };
    t.pass(ask, gave).unwrap();
    assert_eq!(t.status(ask), Status::Done);
}

fn state(t: &T, job: JobId) -> Option<String> {
    (t.owed().into_iter().find(|o| o.job == job)).map(|o| o.state)
}

#[test]
fn dropped_is_asked_in_the_background() {
    let mut t = rig("dropped");
    let job = t.open(FLOW, "改存檔失敗的提示");
    t.drop_why(job, "方向錯了，做白工");
    // 按下去當下就是放棄，不用等 AI。
    assert_eq!(t.status(job), Status::Cancelled);
    assert_eq!(state(&t, job).as_deref(), Some("todo"));
    let ask_job = ask(&mut t).expect("沒開補答");
    assert_eq!(state(&t, job).as_deref(), Some("running"));
    assert_eq!(t.row(ask_job).came_from, Some(job));
    assert_eq!(ask(&mut t), None, "同時最多一件在跑");
    told(&t, ask_job, answers(vec![seen("沒先問就動手")]));
    // 答案記在被放棄的那件上，不是補答的那件。
    assert_eq!(t.answer(job).unwrap().how, "asked");
    assert_eq!(t.answer(ask_job), None);
    let item = &t.items()[0];
    assert_eq!(item.seen[0].job.as_ref().unwrap().0, job);
    assert_eq!(
        (t.owed(), ask(&mut t)),
        (Vec::new(), None),
        "補答自己不用再補答"
    );
}

#[test]
fn never_started_is_not_asked() {
    let mut t = rig("never");
    let job = t.open_as(FLOW, "先記著", Opening::Undecided);
    t.drop_why(job, "不做了");
    assert_eq!(t.answer(job).unwrap().how, "never");
    assert_eq!((t.owed(), ask(&mut t)), (Vec::new(), None), "不叫 AI");
    // 重新開啟、真的做了才放棄：那時就要問。
    let actor = Actor::Web {
        seen: t.row(job).version,
    };
    let Reopening::Done(back) = t.h.reopen(ReopenAct { job, actor }).unwrap() else {
        panic!("該接得回來");
    };
    assert_eq!((back.job, t.answer(job)), (job, None));
    store_common::bring_in_and_start(&t.h, job);
    t.drop_why(job, "還是不做");
    assert_eq!(state(&t, job).as_deref(), Some("todo"));
}

/// 補答接被補答那件的主線；認不出主線不會自己好，直接列進「沒補答到」、寫原因，不每 10 分鐘重試。
/// 補登主線後按〔再補答一次〕就開得出來。
#[test]
fn no_mainline_is_listed_not_retried() {
    let mut t = rig("no-mainline");
    let job = t.open(FLOW, "匯出的欄名寫錯");
    t.drop_why(job, "改用別的做法");
    let words = |s: &str| foreman::store::Words::new(s).unwrap();
    let line = |name: &str, projects: Vec<foreman::store::Words>| foreman::store::MainlineSet {
        name: words(name),
        projects,
        olds: Vec::new(),
    };
    // 登記了一條、專案沒對到：那件沒有主線，專案也找不到。
    t.h.set_mainline(line("丙線", Vec::new())).unwrap();
    assert_eq!(ask(&mut t), None, "認不出主線不該開");
    assert_eq!(state(&t, job).as_deref(), Some("failed"));
    let listed = t.reader().prevent_failed().unwrap();
    assert_eq!(listed[0].job, job);
    let why = listed[0].why.clone().unwrap();
    assert!(why.contains("無法辨識主線"), "{why}");
    t.now += 60 * 60 * 1000;
    assert_eq!(ask(&mut t), None, "過了一小時也不自己重試");
    // 補登專案那條、按〔再補答一次〕：開得出來，掛在那條。
    t.h.set_mainline(line("甲線", vec![words("foreman")]))
        .unwrap();
    t.act(PreventWrite::Again { job }).unwrap();
    let again = ask(&mut t).expect("補登主線後沒再問");
    assert_eq!(t.row(again).stream.as_deref(), Some("甲線"));
}

/// 補答帶被補答那件挑過的子專案（跟重開、剩下的事同一支 `subproject::inherited`，名單與統籌的判斷在 `mainline_ways.rs` 測）。
/// 拿掉 `prevent.rs` 的 `open_ask` 帶子專案那行會紅。
#[test]
fn the_ask_takes_the_picked_subproject() {
    let mut t = rig("sub");
    for (name, rest) in [
        ("alpha", None),
        ("beta", Some(foreman::store::SubRest::Plain)),
    ] {
        let words = |s: &str| foreman::store::Words::new(s).unwrap();
        let act = foreman::store::SubprojectSet {
            project: words("foreman"),
            name: words(name),
            scopes: Vec::new(),
            projects: Vec::new(),
            rest,
        };
        t.h.set_subproject(act).unwrap();
    }
    let job = t.open(FLOW, "匯出的欄名寫錯");
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let sql = "UPDATE jobs SET sub = 'alpha', version = version + 1 WHERE id = ?1";
    assert_eq!(conn.execute(sql, [job]).unwrap(), 1);
    t.drop_why(job, "改用別的做法");
    let ask_job = ask(&mut t).expect("沒開補答");
    let sub: Option<String> = conn
        .query_row("SELECT sub FROM jobs WHERE id = ?1", [ask_job], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(sub.as_deref(), Some("alpha"));
}

#[test]
fn failed_twice_stays_listed() {
    let mut t = rig("failed");
    let job = t.open(FLOW, "匯出的欄名寫錯");
    t.drop_why(job, "改用別的做法");
    let first = ask(&mut t).unwrap();
    // 工人請它補過一次還是不合格：那一格算不過。
    let fail = |t: &T, ask: JobId| {
        let reason = "請 AI 補過一次還是少了：以後怎麼防".to_string();
        send(
            &t.h,
            ask,
            Event::Failed {
                run: t.run(ask),
                reason,
            },
            Actor::Program,
        )
        .unwrap();
    };
    fail(&t, first);
    assert_eq!(
        t.status(first),
        Status::Cancelled,
        "補答那件自己收掉，不停在等你"
    );
    let listed = t.reader().prevent_failed().unwrap();
    assert_eq!(
        (listed[0].job, listed[0].title.as_str()),
        (job, "匯出的欄名寫錯")
    );
    assert!(listed[0].why.as_ref().unwrap().contains("以後怎麼防"));
    let home = foreman::web::data::home(&t.reader(), t.now).unwrap();
    let jobs = home["jobs"].as_array().unwrap();
    assert!(
        jobs.iter().all(|j| j["you"].is_null()),
        "不放進需要你處理：{}",
        home["jobs"]
    );
    assert_eq!(ask(&mut t), None, "失敗了不自己重試");
    // 〔再補答一次〕：真的再問一次；你把補答那件放棄，也回到這裡，不會永遠停在補答中。
    t.act(PreventWrite::Again { job }).unwrap();
    let again = ask(&mut t).expect("沒再問一次");
    t.drop_why(again, "不要補了");
    assert_eq!(state(&t, job).as_deref(), Some("failed"));
    // 〔無需補答〕才離開。
    t.act(PreventWrite::Waive { job }).unwrap();
    assert_eq!(
        (t.owed(), t.answer(job).unwrap().how.as_str()),
        (Vec::new(), "waived")
    );
    refused(t.act(PreventWrite::Waive { job }));
}

/// 誰要問：統籌核准結束、沒有交接那格的自訂表都在背景補問；不問的只有名單上那幾張與亂來那一輪。
#[test]
fn who_is_asked() {
    let mut t = rig("who");
    let lead = t.open(LEAD, "把匯出做齊");
    t.approve(lead);
    assert_eq!(t.status(lead), Status::Done);
    assert_eq!(state(&t, lead).as_deref(), Some("todo"), "統籌");
    let own = t.open(&gate_only("my-own"), "自己寫的表");
    t.approve(own);
    assert_eq!(
        state(&t, own).as_deref(),
        Some("todo"),
        "沒有交接那格的自訂表"
    );
    let redteam = gate_only("chaos").replace("format = 4\n", "format = 6\nredteam = true\n");
    for table in ["project-check", "upgrade", "prevent-ask"]
        .map(gate_only)
        .iter()
        .chain([&redteam])
    {
        let job = t.open(table, "程式自己開的");
        t.approve(job);
        assert_eq!((state(&t, job), t.answer(job)), (None, None), "{table}");
        let dropped = t.open(table, "程式自己開的");
        t.drop_why(dropped, "不用了");
        assert_eq!(state(&t, dropped), None, "{table}");
    }
    let first = ask(&mut t).unwrap();
    told(&t, first, no_lesson());
    let second = ask(&mut t).unwrap();
    told(&t, second, no_lesson());
    assert_eq!((t.owed(), ask(&mut t)), (Vec::new(), None));
}

/// 正式的每一份步驟表不是會問，就是在不問的名單上：之後多一份，這裡逼著想清楚。
#[test]
fn every_shipped_table_is_asked_or_listed() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let mut seen = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "toml") {
            continue;
        }
        let table = foreman_core::table::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let handoff = table
            .steps
            .iter()
            .any(|s| foreman::store::asks_here(&table, s));
        assert_eq!(
            asked(&table),
            !NOT_ASKED.contains(&table.name.as_str()) && !table.redteam,
            "{}",
            table.name
        );
        // 會問的，除了統籌都有交接那格當場問；補答那張自己問。
        if asked(&table) {
            assert_eq!(handoff, !table.leads(), "{}", table.name);
        }
        seen.push(table.name);
    }
    assert!(
        NOT_ASKED.iter().all(|n| seen.iter().any(|s| s == n)),
        "{seen:?}"
    );
}

/// 併進別件：五種各走一次，被併的那件不是跟著答了，就是改成自己補問。
#[test]
fn merged_job_is_never_lost() {
    // 接手那件還沒答：被併那件途中出過的事列進它的題目，由它一起答。
    let mut f = flow("prevent-merged", |o| {
        if o.step_name == "work" && o.entry == 1 && o.job == 1 {
            return Answer::failed("把匯出按鈕弄不見了", full(o));
        }
        Answer::passed(full(o))
    });
    let read = |_: &str| Ok("做一件事".to_string());
    let gone = f.open(FLOW, &read, &[], Brief::default());
    let into = f.open(FLOW, &read, &[], Brief::default());
    f.until_it_stops(gone);
    f.until_it_stops(into);
    let version = |f: &flow_common::Flow, job| f.row(job).version;
    store_common::move_to(
        &f.h,
        gone,
        foreman::store::Move::MergeInto { into },
        Actor::Cli {
            seen: version(&f, gone),
        },
    )
    .unwrap();
    assert_eq!(f.reader().prevent_with(into).unwrap(), [gone]);
    let run = f.status(into).run().unwrap();
    let seen = version(&f, into);
    send(&f.h, into, Event::Approve { run }, Actor::Cli { seen }).unwrap();
    f.until_it_stops(into);
    let asked = f.sys.asked.borrow();
    let (.., text) = asked.iter().rfind(|(s, ..)| s == "handoff").unwrap();
    assert!(text.contains("併進這件了"), "{text}");
    assert!(text.contains("把匯出按鈕弄不見了"), "{text}");
    // 上面那個假工人交的不帶涵蓋哪幾件（題目沒列到的樣子），真的工人會帶：兩種都在下面用資料檔驗。

    let t = rig("merged");
    let merged_into = |into: JobId| {
        let job = t.open(FLOW, "被併的");
        t.merge(job, into);
        job
    };
    // 題目列到的：一起答掉。
    let a = t.open(FLOW, "接手的");
    let with = merged_into(a);
    assert_eq!(state(&t, with).as_deref(), Some("with"));
    t.to_handoff(a);
    t.hand_over_lesson(
        a,
        Prevented {
            covers: vec![with],
            ..no_lesson()
        },
    );
    let said = t.answer(with).unwrap();
    assert_eq!((said.how.as_str(), said.with_job), ("with", Some(a)));
    // 已經結束的：另外補問。
    assert_eq!(state(&t, merged_into(a)).as_deref(), Some("todo"));
    // 已經答過、停在收尾的：另外補問。
    let b = t.open(FLOW, "停在收尾的");
    t.to_handoff(b);
    let gave = Gave {
        leftovers: Some(vec![leftovers_common::item("要你選", "you")]),
        prevent: Some(Box::new(no_lesson())),
        ..Gave::default()
    };
    t.pass(b, gave).unwrap();
    assert_ne!(t.status(b), Status::Done);
    assert_eq!(state(&t, merged_into(b)).as_deref(), Some("todo"));
    // 答的時候題目還沒列到它：另外補問。
    let c = t.open(FLOW, "正在答的");
    t.to_handoff(c);
    let late = merged_into(c);
    t.hand_over_lesson(c, no_lesson());
    assert_eq!(state(&t, late).as_deref(), Some("todo"));
    // 後來沒答就結束：接手的與跟著的各自補問；又併進第三件時跟著改跟第三件。
    let d = t.open(FLOW, "也放棄的");
    let left = merged_into(d);
    t.drop_why(d, "也不做了");
    assert_eq!(state(&t, d).as_deref(), Some("todo"));
    assert_eq!(state(&t, left).as_deref(), Some("todo"));
    let (e, third) = (t.open(FLOW, "又被併的"), t.open(FLOW, "第三件"));
    let moved = merged_into(e);
    t.merge(e, third);
    assert_eq!(t.reader().prevent_with(third).unwrap(), [e, moved]);
}

/// 用亂數走放棄、併進、跳過、核准統籌、正常做完、補答，每一步之後都查那條規矩。
#[test]
fn every_ended_job_has_an_answer_or_a_debt() {
    let mut t = rig("random");
    let mut rng = 20_261_228_u64;
    let mut below = move |n: usize| {
        rng = rng
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(rng >> 33).unwrap() % n
    };
    let mut jobs: Vec<JobId> = Vec::new();
    let mut asks = 0;
    // 一條讀的連線用到底、每步每件只讀一次：每讀一次就重開資料檔的話，這支要一分鐘。
    let reader = t.reader();
    let mut now: BTreeMap<JobId, Status> = BTreeMap::new();
    for step in 0..260 {
        let live: Vec<JobId> = (now.iter())
            .filter(|(_, s)| !matches!(s, Status::Done | Status::Cancelled))
            .map(|(j, _)| *j)
            .collect();
        let not_gone: Vec<JobId> = now
            .iter()
            .filter(|(_, s)| **s != Status::Cancelled)
            .map(|(j, _)| *j)
            .collect();
        let pick = |n: usize, of: &[JobId]| of.get(n % of.len().max(1)).copied();
        match below(10) {
            0 | 1 => jobs.push(t.open(FLOW, "一件")),
            2 => jobs.push(t.open(LEAD, "統籌")),
            3 => jobs.push(t.open_as(FLOW, "沒開始的", Opening::Undecided)),
            4 => {
                if let Some(job) = pick(below(99), &live)
                    && leftovers_open(&t, job) == 0
                {
                    t.drop_why(job, "不做了");
                }
            }
            5 | 6 => {
                // 併進做完的、停在收尾的、還在做的都有。
                let (from, into) = (pick(below(99), &live), pick(below(99), &not_gone));
                if let (Some(from), Some(into)) = (from, into)
                    && from != into
                    && leftovers_open(&t, from) == 0
                {
                    t.merge(from, into);
                }
            }
            7 | 8 => {
                if let Some(job) = pick(below(99), &live) {
                    forward(&t, job, below(4));
                }
            }
            _ => {
                if let Some(ask) = ask(&mut t) {
                    asks += 1;
                    if below(3) == 0 {
                        let reason = "還是少了".to_string();
                        let run = t.run(ask);
                        send(&t.h, ask, Event::Failed { run, reason }, Actor::Program).unwrap();
                    } else {
                        told(&t, ask, no_lesson());
                    }
                }
            }
        }
        for job in &jobs {
            let Some(Read::Ok(r)) = reader.job(*job).unwrap() else {
                panic!("工作 {job} 讀不出來")
            };
            now.insert(*job, r.row.job.status);
        }
        let owed = reader.prevent_owed().unwrap();
        for job in &jobs {
            let over = matches!(now[job], Status::Done | Status::Cancelled);
            let debt = owed.iter().find(|o| o.job == *job);
            let answered = reader.prevent_answer(*job).unwrap().is_some();
            assert!(
                !over || (answered != debt.is_some()),
                "第 {step} 步，工作 {job}：{debt:?}"
            );
            if let Some(with) = debt.and_then(|d| d.with_job) {
                assert_eq!(
                    reader.prevent_answer(with).unwrap(),
                    None,
                    "第 {step} 步：跟著的 {with} 已經答了"
                );
                let going = !matches!(now[&with], Status::Done | Status::Cancelled);
                assert!(going, "第 {step} 步：跟著的 {with} 已經結束");
            }
        }
        // 補答的那幾件自己不會再欠一次。
        assert!(owed.iter().all(|o| jobs.contains(&o.job)), "{owed:?}");
    }
    assert!(asks > 5, "亂數沒走到補答：{asks}");
}

fn leftovers_open(t: &T, job: JobId) -> usize {
    let all = t.reader().leftovers(job).unwrap();
    all.iter().filter(|l| l.state == "open").count()
}

/// 往前走一步；`how` 決定交接那格是答了、停在收尾，還是做不完再跳過。
fn forward(t: &T, job: JobId, how: usize) {
    let status = t.status(job);
    match status {
        Status::Pending => {
            store_common::bring_in_and_start(&t.h, job);
        }
        Status::WaitingChildren { .. } => t.approve(job),
        Status::Running { step: 2, .. } if how == 0 => {
            let gave = Gave {
                leftovers: Some(vec![leftovers_common::item("要你選", "you")]),
                prevent: Some(Box::new(no_lesson())),
                ..Gave::default()
            };
            t.pass(job, gave).unwrap();
        }
        Status::Running { step: 2, .. } => {
            let covers = t.reader().prevent_with(job).unwrap();
            t.hand_over_lesson(
                job,
                Prevented {
                    covers,
                    ..no_lesson()
                },
            );
        }
        Status::Running { .. } => t.pass(job, Gave::default()).unwrap(),
        Status::WaitingYou { step: 1, .. } => t.approve(job),
        Status::WaitingYou { .. } => {
            let open = t.reader().leftovers(job).unwrap();
            for l in open.iter().filter(|l| l.state == "open") {
                t.h.settle(foreman::store::SettleAct {
                    item: l.id,
                    how: foreman::store::SettleHow::Done {
                        how: said("做完了"),
                    },
                    said: None,
                    by: foreman::store::By::Cli,
                })
                .unwrap();
            }
        }
        _ => {}
    }
}

/// 升級舊資料檔：已經結束的工作一件都不補問；升級之後才結束的照樣要。
#[test]
fn upgrade_asks_nothing_about_ended_jobs() {
    let dir = store_common::temp_dir("prevent-upgrade");
    let db = dir.join("foreman.db");
    let mut conn = rusqlite::Connection::open(&db).unwrap();
    let steps = foreman::store::schema::MIGRATIONS;
    foreman::store::schema::migrate(&mut conn, &steps[..48]).unwrap();
    let sample = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/db/v048.sql");
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    conn.execute_batch(&std::fs::read_to_string(sample).unwrap())
        .unwrap();
    drop(conn);
    let w = Writer::open(&db, store_common::clock()).unwrap();
    let reader = foreman::store::read::Reader::open(&db).unwrap();
    let ended = |r: foreman::store::Read| {
        let row = store_common::readable(r).row;
        matches!(row.job.status, Status::Done | Status::Cancelled)
    };
    let all = reader.jobs().unwrap();
    assert!(
        all.into_iter().filter(|r| ended(r.clone())).count() >= 2,
        "樣本裡要有結束了的"
    );
    assert_eq!(reader.prevent_owed().unwrap(), []);
    assert_eq!(reader.prevent_to_ask().unwrap(), [] as [JobId; 0]);
    // 第 3 件停著等你，升級之後才放棄。
    let seen = store_common::readable(reader.job(3).unwrap().unwrap())
        .row
        .version;
    store_common::drop_job(&w.handle(), 3, "不做了", Actor::Cli { seen }).unwrap();
    assert_eq!(reader.prevent_to_ask().unwrap(), [3]);
}

/// `foreman run` 真的打開了補答：預設是關的，忘了打開的話背景補答永遠不會發生。
#[test]
fn a_running_foreman_asks_by_itself() {
    let t = rig("run");
    let job = t.open(&gate_only("my-own"), "自己寫的表");
    t.drop_why(job, "不做了");
    let (dir, db) = (t.dir.clone(), t.db.clone());
    drop(t);
    std::fs::create_dir_all(dir.join("tables")).unwrap();
    let mut run = std::process::Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["run", "--web-port", "0", "--every", "100", "--tables"])
        .arg(dir.join("tables"))
        .arg("--db")
        .arg(&db)
        .env("HOME", &dir)
        .env_remove("XDG_DATA_HOME")
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let began = std::time::Instant::now();
    let mut asked = false;
    // 秒數只防卡死：等控制程式巡到、開出補答工作
    while !asked && began.elapsed() < std::time::Duration::from_secs(60) {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let reader = foreman::store::read::Reader::open(&db);
        asked = reader.is_ok_and(|r| {
            r.prevent_owed()
                .is_ok_and(|o| o.iter().any(|o| o.ask_job.is_some()))
        });
    }
    run.kill().unwrap();
    run.wait().unwrap();
    assert!(asked, "60 秒還沒開補答");
}
