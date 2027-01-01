//! 子專案：分法照案例檔逐列比、登記先後無關；挑的子專案在寫入那一層守（名單外、指揮線、沒登記的專案不收）；
//! 沒挑的不存、照標題現算；登記不收的與改過來的；`list` 的件數不算指揮線與放棄的。
//!
//! 邊界：真的在暫存資料夾開資料檔，用 `Handle` 登記與開工作（直接送 `NewJob`，不經 `job new`），用 `Reader` 讀；
//! 專案、子專案、標題都是編的。
//! 保護不到：指令印的字與「要自己選」時 `job new` 不開（`cli_subproject.rs`、`cli_job.rs`）；
//! 網頁照同一份案例檔分的那一半（網頁自己的測試）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::writer::Handle;
use foreman::store::{
    Actor, Brief, NewJob, NoSubWhy, Opening, StoreError, Sub, SubHow, SubMoved, SubRest,
    SubprojectSet, Words,
};
use foreman_core::decide::{Event, Status};
use foreman_core::table::Value;
use std::collections::BTreeMap;
use std::path::Path;
use store_common::{drop_job, dump, new_job, open_writer, readable, send, snapshot_of, temp_dir};

const CASES: &str = include_str!("fixtures/subproject-cases.tsv");

/// 案例檔的規則都登記在這個專案底下。
const HOME: &str = "shop";

/// 指揮線的表：有開著的子工作格。
const LEAD: &str = r#"title = "統籌"
name = "lead-demo"
format = 12

[[step]]
id = "run"
kind = "children"
open = true
"#;

/// 也是指揮線，但開著的格子只在 `flag` 成立時才走：核准第一關就做完。
const LEAD_QUICK: &str = r#"title = "很快做完的統籌"
name = "lead-quick"
format = 12

[facts.flag]
type = "bool"
given = true

[[step]]
id = "ok"
kind = "gate"
title = "先看"

[[step]]
id = "run"
kind = "children"
open = true
when = [{ fact = "flag", op = "eq", value = true }]
"#;

fn w(s: &str) -> Words {
    Words::new(s).unwrap()
}

/// 登記一個子專案；`scopes`、`projects`、`rest` 照給的。
fn sub_set(
    project: &str,
    name: &str,
    scopes: &[&str],
    projects: &[&str],
    rest: Option<SubRest>,
) -> SubprojectSet {
    SubprojectSet {
        project: w(project),
        name: w(name),
        scopes: scopes.iter().map(|s| w(s)).collect(),
        projects: projects.iter().map(|p| w(p)).collect(),
        rest,
    }
}

/// 案例檔的一條規則（`子專案=scope:字` 這種）換成一次登記。
fn rule(text: &str) -> SubprojectSet {
    let (name, how) = text.split_once('=').expect(text);
    let one = |kind: &str| how.strip_prefix(kind).map(|w| [w]);
    if let Some(word) = one("scope:") {
        sub_set(HOME, name, &word, &[], None)
    } else if let Some(project) = one("project:") {
        sub_set(HOME, name, &[], &project, None)
    } else if how == "rest" {
        sub_set(HOME, name, &[], &[], Some(SubRest::Plain))
    } else if how == "rest-ask" {
        sub_set(HOME, name, &[], &[], Some(SubRest::Ask))
    } else {
        panic!("案例檔的規則看不懂：{text}");
    }
}

/// 分到的結果寫成案例檔預期那一欄的樣子。
fn said(sub: Option<Sub>) -> String {
    let Some(sub) = sub else {
        return "-".to_string();
    };
    let how = match sub.how {
        SubHow::Picked => "picked",
        SubHow::Rule => "rule",
        SubHow::Rest { ask: false } => "rest",
        SubHow::Rest { ask: true } => "ask",
    };
    format!("{}/{}:{how}", sub.project, sub.name)
}

/// 新開一份資料檔、照 `rules` 的順序登記，回案例那件分到哪。
fn sub_for_in(
    test: &str,
    rules: &[&str],
    project: &str,
    title: &str,
    picked: Option<&str>,
) -> String {
    let dir = temp_dir(test);
    let writer = open_writer(&dir);
    let h = writer.handle();
    for r in rules {
        h.set_subproject(rule(r))
            .unwrap_or_else(|e| panic!("{r}：{e}"));
    }
    let reader = Reader::open(&dir.join("foreman.db")).unwrap();
    said(reader.sub_for(project, title, picked).unwrap())
}

#[test]
fn every_case_in_the_file_lands_where_it_says() {
    let mut seen = 0;
    for (n, line) in CASES.lines().enumerate() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        let [rules, project, title, picked, want] = cols[..] else {
            panic!("第 {} 列不是五欄：{line}", n + 1);
        };
        let rules: Vec<&str> = rules.split(';').collect();
        let picked = (picked != "-").then_some(picked);
        let got = sub_for_in(&format!("sub-case-{n}"), &rules, project, title, picked);
        assert_eq!(got, want, "第 {} 列：{line}", n + 1);
        // 同一組規則換順序登記，結果一樣。
        let back: Vec<&str> = rules.iter().rev().copied().collect();
        let got = sub_for_in(&format!("sub-case-{n}-back"), &back, project, title, picked);
        assert_eq!(got, want, "第 {} 列換順序登記：{line}", n + 1);
        seen += 1;
    }
    assert!(seen >= 20, "案例檔只讀到 {seen} 列");
}

fn job_in(project: &str, title: &str, sub: Option<&str>) -> NewJob {
    NewJob {
        project: project.to_string(),
        brief: Brief {
            sub: sub.map(str::to_string),
            ..Brief::default()
        },
        ..new_job(title)
    }
}

fn lead_in(table: &str, project: &str, title: &str, sub: Option<&str>) -> NewJob {
    NewJob {
        snapshot: snapshot_of(table, "看底下的工作"),
        given: BTreeMap::from([("flag".to_string(), Value::Bool(false))]),
        opening: Opening::StartNow,
        ..job_in(project, title, sub)
    }
}

fn lead(project: &str, title: &str, sub: Option<&str>) -> NewJob {
    NewJob {
        given: BTreeMap::new(),
        ..lead_in(LEAD, project, title, sub)
    }
}

fn stored_sub(db: &Path, job: i64) -> Option<String> {
    let conn = rusqlite::Connection::open(db).unwrap();
    conn.query_row("SELECT sub FROM jobs WHERE id = ?1", [job], |r| r.get(0))
        .unwrap()
}

/// 直接送進控制程式的要求（不經 `job new`）：挑的不在名單上、指揮線帶了、專案沒登記子專案，都不收、什麼都沒寫；
/// 沒挑、標題又分不出來，就算是要自己選的專案也照開，存的是空的（程式、網頁開的不能卡住）。
#[test]
fn a_picked_sub_is_checked_where_jobs_are_written() {
    let dir = temp_dir("sub-checked");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let h = writer.handle();
    h.set_subproject(sub_set(HOME, "admin", &["admin"], &[], None))
        .unwrap();
    h.set_subproject(sub_set(HOME, "main", &[], &[], Some(SubRest::Ask)))
        .unwrap();
    h.set_subproject(sub_set(HOME, "prep", &[], &["tools"], None))
        .unwrap();

    let refused = |new: NewJob, why: NoSubWhy, project: &str| {
        let before = dump(&db);
        let got = h.open_job(new);
        match got {
            Err(StoreError::NoSub {
                why: got_why,
                project: got_project,
                ..
            }) => assert_eq!((got_why, got_project.as_str()), (why, project)),
            other => panic!("{why:?} 應該不收，拿到 {other:?}"),
        }
        assert_eq!(dump(&db), before, "{why:?} 不收卻寫了東西");
    };
    refused(
        job_in(HOME, "feat(admin): 改登入頁", Some("nope")),
        NoSubWhy::NotListed,
        HOME,
    );
    // 整個算 shop 的專案，名單看 shop 的；名單外照樣不收。
    refused(
        job_in("tools", "feat: 換工具", Some("nope")),
        NoSubWhy::NotListed,
        HOME,
    );
    refused(lead(HOME, "統籌", Some("admin")), NoSubWhy::Lead, HOME);
    refused(
        job_in("other", "feat: 別的", Some("admin")),
        NoSubWhy::NoneHere,
        "other",
    );
    let Err(StoreError::NoSub { all, .. }) = h.open_job(job_in(HOME, "x", Some("nope"))) else {
        panic!("名單外應該不收");
    };
    assert_eq!(all, ["admin", "main", "prep"]);

    // 沒挑、分不出來、是要自己選的專案：照開，存空的。
    let id = h.open_job(job_in(HOME, "feat: 改首頁", None)).unwrap();
    assert_eq!(stored_sub(&db, id), None);
    let reader = Reader::open(&db).unwrap();
    let got = said(reader.sub_of(id).unwrap());
    assert_eq!(got, "shop/main:ask");
    // 挑在名單上的存起來；整個算 shop 的專案也能挑 shop 的。
    let id = h
        .open_job(job_in(HOME, "feat: 改首頁", Some("admin")))
        .unwrap();
    assert_eq!(stored_sub(&db, id).as_deref(), Some("admin"));
    assert_eq!(said(reader.sub_of(id).unwrap()), "shop/admin:picked");
    let id = h
        .open_job(job_in("tools", "feat: 換工具", Some("admin")))
        .unwrap();
    assert_eq!(stored_sub(&db, id).as_deref(), Some("admin"));
    // 指揮線不帶就照開，分不到子專案。
    let id = h.open_job(lead(HOME, "feat(admin): 統籌", None)).unwrap();
    assert_eq!(reader.sub_of(id).unwrap(), None);
}

/// 照標題分的不存：同一個字改給別的子專案，舊工作跟著改、件數跟著變。
#[test]
fn a_job_sorted_by_its_title_follows_the_rules() {
    let dir = temp_dir("sub-follows");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let h = writer.handle();
    h.set_subproject(sub_set(HOME, "admin", &["admin"], &[], None))
        .unwrap();
    h.set_subproject(sub_set(HOME, "back", &["back"], &[], None))
        .unwrap();
    let id = h
        .open_job(job_in(HOME, "feat(admin): 改登入頁", None))
        .unwrap();
    assert_eq!(stored_sub(&db, id), None);
    let reader = Reader::open(&db).unwrap();
    let counts = || -> Vec<(String, i64)> {
        let rows = reader.subprojects().unwrap();
        rows.into_iter().map(|r| (r.name, r.jobs)).collect()
    };
    assert_eq!(said(reader.sub_of(id).unwrap()), "shop/admin:rule");
    assert_eq!(counts(), [("admin".into(), 1), ("back".into(), 0)]);

    let done = h
        .set_subproject(sub_set(HOME, "back", &["admin"], &[], None))
        .unwrap();
    let moved = SubMoved::Scope {
        word: "admin".to_string(),
        was: "admin".to_string(),
    };
    assert_eq!(done.moved, [moved]);
    assert_eq!(said(reader.sub_of(id).unwrap()), "shop/back:rule");
    assert_eq!(counts(), [("admin".into(), 0), ("back".into(), 1)]);
}

/// 登記不收的整筆不寫；字、「其他都算這個」、整個專案從別的子專案改過來的，各回一筆。
#[test]
fn registering_refuses_chains_and_says_what_moved() {
    let dir = temp_dir("sub-set");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let h = writer.handle();
    let done = h
        .set_subproject(sub_set(
            HOME,
            "admin",
            &["admin"],
            &["tools"],
            Some(SubRest::Plain),
        ))
        .unwrap();
    assert!(done.new);
    assert_eq!(done.moved, []);
    // 兩個專案都沒登記過、也沒有工作用過。
    assert_eq!(done.unheard, [HOME, "tools"]);
    h.set_subproject(sub_set("other", "kit", &["kit"], &[], None))
        .unwrap();
    h.set_subproject(sub_set("lab", "x", &[], &["far"], None))
        .unwrap();

    let refused = [
        // tools 整個算 shop 的，不能自己再分。
        sub_set("tools", "y", &["y"], &[], None),
        // other 自己登記了子專案，不能整個算 shop 的。
        sub_set(HOME, "admin", &[], &["other"], None),
        // lab 自己涵蓋了 far，不能再整個算 shop 的。
        sub_set(HOME, "admin", &[], &["lab"], None),
        // 成圈：shop 涵蓋 tools，tools 不能反過來涵蓋 shop。
        sub_set("tools", "y", &[], &[HOME], None),
        // shop 自己有子專案，不能整個算 lab 的。
        sub_set("lab", "x", &[], &[HOME], None),
        sub_set(HOME, "admin", &[], &[HOME], None),
        sub_set(HOME, "admin", &["ad*min"], &[], None),
        sub_set(HOME, "admin", &["ad**"], &[], None),
        sub_set(HOME, "admin", &["*"], &[], None),
        sub_set("不分專案", "admin", &["admin"], &[], None),
        sub_set(HOME, "admin", &[], &["不分專案"], None),
        // 前面的合、後面的不收：整筆不寫，新的子專案也不留下。
        sub_set(HOME, "new", &["fresh"], &[], None),
    ];
    let last = refused.len() - 1;
    for (i, act) in refused.into_iter().enumerate() {
        let act = if i == last {
            SubprojectSet {
                scopes: vec![w("fresh"), w("bad*x")],
                ..act
            }
        } else {
            act
        };
        let before = dump(&db);
        let got = h.set_subproject(act.clone());
        assert!(
            matches!(got, Err(StoreError::SubprojectRefused(_))),
            "{act:?} {got:?}"
        );
        assert_eq!(dump(&db), before, "{act:?} 不收卻寫了東西");
    }

    let done = h
        .set_subproject(sub_set(
            HOME,
            "back",
            &["admin", "back-*"],
            &[],
            Some(SubRest::Ask),
        ))
        .unwrap();
    assert!(done.new);
    assert_eq!(
        done.moved,
        [
            SubMoved::Scope {
                word: "admin".to_string(),
                was: "admin".to_string()
            },
            SubMoved::Rest {
                was: "admin".to_string()
            },
        ]
    );
    // 同一份再給一次是沒變，不算改過來。
    let before = dump(&db);
    let again = h
        .set_subproject(sub_set(HOME, "back", &["admin"], &[], Some(SubRest::Ask)))
        .unwrap();
    assert_eq!((again.new, again.moved), (false, vec![]));
    assert_eq!(dump(&db), before);

    let done = h
        .set_subproject(sub_set(HOME, "back", &[], &["tools"], None))
        .unwrap();
    assert_eq!(
        done.moved,
        [SubMoved::Project {
            project: "tools".to_string(),
            home: HOME.to_string(),
            was: "admin".to_string(),
        }]
    );
    // 整個專案改給別的專案的子專案。
    let done = h
        .set_subproject(sub_set("lab", "x", &[], &["tools"], None))
        .unwrap();
    assert_eq!(
        done.moved,
        [SubMoved::Project {
            project: "tools".to_string(),
            home: HOME.to_string(),
            was: "back".to_string(),
        }]
    );
    let reader = Reader::open(&db).unwrap();
    let got = reader.sub_for("tools", "feat(admin): x", None).unwrap();
    assert_eq!(said(got), "lab/x:rule");
}

/// 指揮線走完第一關就做完（開著的格子被跳過）。
fn finish_quick_lead(h: &Handle, db: &Path, id: i64) {
    let reader = Reader::open(db).unwrap();
    let status = readable(reader.job(id).unwrap().unwrap()).row.job.status;
    let run = status.run().expect("指揮線應該停在第一關");
    send(h, id, Event::Approve { run }, Actor::Program).unwrap();
    let status = readable(reader.job(id).unwrap().unwrap()).row.job.status;
    assert_eq!(status, Status::Done);
}

/// `list` 的件數跟逐件分的一樣：沒結束與做完的算，放棄的不算，指揮線不管做完沒有都不算。
#[test]
fn list_counts_open_and_done_jobs_but_not_leads_or_dropped() {
    let dir = temp_dir("sub-list");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let h = writer.handle();
    h.set_subproject(sub_set(HOME, "admin", &["admin"], &[], None))
        .unwrap();
    h.set_subproject(sub_set(HOME, "main", &[], &["tools"], Some(SubRest::Plain)))
        .unwrap();
    let open = |new: NewJob| h.open_job(new).unwrap();
    let a1 = open(job_in(HOME, "feat(admin): 一", None));
    open(job_in(HOME, "feat: 二", Some("admin")));
    open(job_in(HOME, "feat: 三", None));
    open(job_in("tools", "feat: 四", None));
    let dropped = open(job_in(HOME, "feat(admin): 不要了", None));
    drop_job(&h, dropped, "不要了", Actor::Program).unwrap();
    open(lead(HOME, "feat(admin): 還在統籌", None));
    let quick = open(lead_in(LEAD_QUICK, HOME, "feat(admin): 統籌完了", None));
    finish_quick_lead(&h, &db, quick);
    // 做完的一般工作照算：同一份表、不是指揮線的做完一件。
    let plain = NewJob {
        snapshot: snapshot_of(
            &(LEAD_QUICK.replace("lead-quick", "two-gates")).replace(
                "kind = \"children\"\nopen = true\n",
                "kind = \"gate\"\ntitle = \"再看\"\n",
            ),
            "x",
        ),
        ..lead_in(LEAD_QUICK, HOME, "feat(admin): 做完的", None)
    };
    let plain = open(plain);
    finish_quick_lead(&h, &db, plain);

    let reader = Reader::open(&db).unwrap();
    let rows = reader.subprojects().unwrap();
    let got: Vec<(&str, &str, i64)> = rows
        .iter()
        .map(|r| (r.project.as_str(), r.name.as_str(), r.jobs))
        .collect();
    assert_eq!(got, [(HOME, "admin", 3), (HOME, "main", 2)]);
    assert_eq!(rows[0].scopes, ["admin"]);
    assert_eq!(rows[1].projects, ["tools"]);
    assert_eq!(rows[1].rest, Some(SubRest::Plain));
    // 跟逐件分的對得上。
    let mut by_job = BTreeMap::new();
    for id in 1..=plain {
        let status = readable(reader.job(id).unwrap().unwrap()).row.job.status;
        if status == Status::Cancelled {
            continue;
        }
        if let Some(sub) = reader.sub_of(id).unwrap() {
            *by_job.entry(sub.name).or_insert(0) += 1;
        }
    }
    assert_eq!(
        by_job,
        BTreeMap::from([("admin".to_string(), 3), ("main".to_string(), 2)])
    );
    assert_eq!(said(reader.sub_of(a1).unwrap()), "shop/admin:rule");
}
