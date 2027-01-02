//! 子專案：分法照案例檔逐列比、登記先後無關；挑的子專案在寫入那一層守（名單外、指揮線、沒登記的專案不收）；
//! 沒挑的不存、照標題現算；登記不收的與改過來的；`list` 的件數不算指揮線與放棄的；網頁整包每件的子專案與頂層名單，
//! 件數跟 `list` 對得上；事後改子專案（`Edit::Sub`）收與不收的幾種、歷史多一筆。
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
    Actor, Brief, Edit, EditAct, NewJob, NoSubWhy, Opening, StoreError, Sub, SubHow, SubMoved,
    SubRest, SubprojectSet, Words,
};
use foreman_core::decide::{Event, Note, Refusal, Status};
use foreman_core::table::Value;
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::path::Path;
use store_common::{
    NOW, drop_job, dump, new_job, open_writer, readable, send, snapshot_of, temp_dir,
};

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

/// 做完一件不是指揮線的（兩道關卡，核准第一道就做完）。
fn done_plain(h: &Handle, db: &Path, title: &str) -> i64 {
    let plain = NewJob {
        snapshot: snapshot_of(
            &(LEAD_QUICK.replace("lead-quick", "two-gates")).replace(
                "kind = \"children\"\nopen = true\n",
                "kind = \"gate\"\ntitle = \"再看\"\n",
            ),
            "x",
        ),
        ..lead_in(LEAD_QUICK, HOME, title, None)
    };
    let id = h.open_job(plain).unwrap();
    finish_quick_lead(h, db, id);
    id
}

/// 網頁整包裡編號 `id` 那件的 `sub`。
fn sub_in(home: &Json, id: i64) -> Json {
    let jobs = home["jobs"].as_array().unwrap();
    let job = jobs.iter().find(|j| j["id"] == id);
    job.unwrap_or_else(|| panic!("整包裡沒有工作 {id}"))["sub"].clone()
}

/// 網頁整包：每件帶分到的子專案（挑的、照規則、其他都算這個、整個算進來的專案），指揮線（沒結束、做完的）與沒登記的
/// 專案是 null，挑過的 `auto` 寫改回照標題會分到哪；頂層名單照登記先後。每個子專案沒結束加做完（不含放棄的）
/// 等於 `list` 的件數：面板按鈕上的數字跟 `subproject list` 對得上。
#[test]
fn the_snapshot_carries_each_jobs_sub_and_matches_list() {
    let dir = temp_dir("sub-snapshot");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let h = writer.handle();
    h.set_subproject(sub_set(HOME, "admin", &["admin"], &[], None))
        .unwrap();
    h.set_subproject(sub_set(HOME, "main", &[], &["tools"], Some(SubRest::Plain)))
        .unwrap();
    let open = |new: NewJob| h.open_job(new).unwrap();
    let rule_job = open(job_in(HOME, "feat(admin): 一", None));
    let picked = open(job_in(HOME, "feat: 二", Some("admin")));
    let rest = open(job_in(HOME, "feat: 三", None));
    let covered = open(job_in("tools", "feat: 四", None));
    let dropped = open(job_in(HOME, "feat(admin): 不要了", None));
    drop_job(&h, dropped, "不要了", Actor::Program).unwrap();
    let lead_open = open(lead(HOME, "feat(admin): 還在統籌", None));
    let lead_done = open(lead_in(LEAD_QUICK, HOME, "feat(admin): 統籌完了", None));
    finish_quick_lead(&h, &db, lead_done);
    let done = done_plain(&h, &db, "feat(admin): 做完的");
    let other = open(job_in("other", "feat(admin): 別的專案", None));

    let reader = Reader::open(&db).unwrap();
    let home = foreman::web::data::home(&reader, NOW).unwrap();
    let sub = |project: &str, name: &str, picked: bool, auto: &str| json!({"project": project, "name": name, "picked": picked, "auto": auto});
    assert_eq!(sub_in(&home, rule_job), sub(HOME, "admin", false, "admin"));
    assert_eq!(sub_in(&home, picked), sub(HOME, "admin", true, "main"));
    assert_eq!(sub_in(&home, rest), sub(HOME, "main", false, "main"));
    assert_eq!(sub_in(&home, covered), sub(HOME, "main", false, "main"));
    assert_eq!(sub_in(&home, done), sub(HOME, "admin", false, "admin"));
    assert_eq!(sub_in(&home, dropped), sub(HOME, "admin", false, "admin"));
    for id in [lead_open, lead_done, other] {
        assert_eq!(sub_in(&home, id), Json::Null, "工作 {id} 不該有子專案");
    }
    assert_eq!(
        home["subprojects"],
        json!([{"project": HOME, "covers": [{"project": "tools", "name": "main"}], "names": [
            {"name": "admin", "scopes": ["admin"], "rest": 0},
            {"name": "main", "scopes": [], "rest": 1},
        ]}])
    );

    let mut counted: BTreeMap<String, i64> = BTreeMap::new();
    for job in home["jobs"].as_array().unwrap() {
        let name = job["sub"]["name"].as_str();
        if let Some(name) = name.filter(|_| job["place"] != "dropped") {
            *counted.entry(name.to_string()).or_default() += 1;
        }
    }
    let listed: BTreeMap<String, i64> = (reader.subprojects().unwrap().into_iter())
        .map(|r| (r.name, r.jobs))
        .collect();
    assert_eq!(counted, listed);
    assert_eq!(
        listed,
        BTreeMap::from([("admin".into(), 3), ("main".into(), 2)])
    );

    // 〔改子專案〕（B103）只給沒結束、不是指揮線、專案登記過子專案的（整個算進來的也算）。
    let has = |id: i64| {
        let jobs = home["jobs"].as_array().unwrap();
        let job = jobs.iter().find(|j| j["id"] == id).unwrap();
        !job["buttons"]["B103"].is_null()
    };
    for (id, want) in [
        (rest, true),
        (covered, true),
        (lead_open, false),
        (done, false),
        (dropped, false),
        (other, false),
    ] {
        assert_eq!(has(id), want, "工作 {id} 的 B103");
    }
    // 按下去：帶了名字照改，件數跟著變；之後沒帶 `sub` 這一欄不當成改回，挑過的留著、什麼都不寫。
    let body = |input: Json| {
        let version = readable(reader.job(rest).unwrap().unwrap()).row.version;
        json!({"format": 4, "button": "B103", "action": "sub_set", "job": rest, "version": version,
               "check": null, "input": input})
    };
    let (reply, _) = foreman::web::press::once(&db, &h, &body(json!({"sub": "admin"})), NOW);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(said(reader.sub_of(rest).unwrap()), "shop/admin:picked");
    let before = dump(&db);
    let (reply, _) = foreman::web::press::once(&db, &h, &body(json!({})), NOW);
    assert_eq!(reply["ok"], false, "{reply}");
    assert_eq!(reply["reason"], "failed", "{reply}");
    assert_eq!(dump(&db), before, "沒帶 sub 卻寫了東西");
    assert_eq!(said(reader.sub_of(rest).unwrap()), "shop/admin:picked");
    let listed: BTreeMap<String, i64> = (reader.subprojects().unwrap().into_iter())
        .map(|r| (r.name, r.jobs))
        .collect();
    assert_eq!(
        listed,
        BTreeMap::from([("admin".into(), 4), ("main".into(), 1)])
    );
}

/// 事後改子專案：名單內的（含整個算進來的專案挑那個專案的名字）、改回照標題算照收，歷史多一筆；名單外、指揮線、
/// 結束的、跟存著的一樣的不收、什麼都沒寫。比的是存著的，不是照標題分到的：分到 main 的挑成 main 照收。
#[test]
fn changing_a_sub_checks_the_list_and_keeps_history() {
    let dir = temp_dir("sub-edit");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let h = writer.handle();
    h.set_subproject(sub_set(HOME, "admin", &["admin"], &[], None))
        .unwrap();
    h.set_subproject(sub_set(HOME, "main", &[], &["tools"], Some(SubRest::Plain)))
        .unwrap();
    let job = h.open_job(job_in(HOME, "feat: 改首頁", None)).unwrap();
    let tools = h.open_job(job_in("tools", "feat: 換工具", None)).unwrap();
    let lead_id = h.open_job(lead(HOME, "統籌", None)).unwrap();
    let done = done_plain(&h, &db, "feat: 做完的");
    let reader = Reader::open(&db).unwrap();
    let version = |id| readable(reader.job(id).unwrap().unwrap()).row.version;
    let edit = |id, to: Option<&str>| {
        let mut act = EditAct::new(
            id,
            Edit::Sub(to.map(str::to_string)),
            Actor::Cli { seen: version(id) },
        );
        act.why = Some(w("分錯了"));
        h.edit_job(act)
    };
    let refused = |id, to: Option<&str>, want: &str| {
        let before = dump(&db);
        let got = edit(id, to);
        let said = match &got {
            Err(StoreError::Refused(Refusal::NotNow)) => "not_now",
            Err(StoreError::Refused(Refusal::Finished)) => "finished",
            Err(StoreError::NoSub {
                why: NoSubWhy::NotListed,
                ..
            }) => "not_listed",
            other => panic!("工作 {id} 改成 {to:?} 應該不收（{want}），拿到 {other:?}"),
        };
        assert_eq!(said, want, "工作 {id} 改成 {to:?}");
        assert_eq!(dump(&db), before, "工作 {id} 改成 {to:?} 不收卻寫了東西");
    };
    let last = |id| reader.history(id).unwrap().pop().unwrap().note;
    let changed = |from: Option<&str>, to: Option<&str>| Note::SubChanged {
        from: from.map(str::to_string),
        to: to.map(str::to_string),
        why: Some("分錯了".to_string()),
        editor: false,
    };

    refused(job, Some("nope"), "not_listed");
    refused(job, None, "not_now");
    // 照標題分到 main、沒挑過：挑成 main 照收，之後分法改了它才不會跟著跑。
    let before = version(job);
    edit(job, Some("main")).unwrap();
    assert_eq!(version(job), before + 1);
    assert_eq!(stored_sub(&db, job).as_deref(), Some("main"));
    assert_eq!(last(job), changed(None, Some("main")));
    assert_eq!(said(reader.sub_of(job).unwrap()), "shop/main:picked");
    refused(job, Some("main"), "not_now");
    edit(job, Some("admin")).unwrap();
    assert_eq!(said(reader.sub_of(job).unwrap()), "shop/admin:picked");
    // 別的寫入（改標題、改類型）走同一句 UPDATE，不能把挑過的清掉。
    let other = |e: Edit| h.edit_job(EditAct::new(job, e, Actor::Cli { seen: version(job) }));
    other(Edit::Title(w("feat: 改首頁的字"))).unwrap();
    other(Edit::Type("fix".to_string())).unwrap();
    assert_eq!(stored_sub(&db, job).as_deref(), Some("admin"));
    // 改回照標題算：存空的、照標題重算。
    edit(job, None).unwrap();
    assert_eq!(stored_sub(&db, job), None);
    assert_eq!(last(job), changed(Some("admin"), None));
    assert_eq!(said(reader.sub_of(job).unwrap()), "shop/main:rest");
    // 整個算進 shop 的專案挑 shop 名單上的名字照收。
    edit(tools, Some("admin")).unwrap();
    assert_eq!(said(reader.sub_of(tools).unwrap()), "shop/admin:picked");
    refused(lead_id, Some("admin"), "not_now");
    refused(done, Some("main"), "finished");
    let home = foreman::web::data::home(&reader, NOW).unwrap();
    assert_eq!(
        sub_in(&home, tools),
        json!({"project": HOME, "name": "admin", "picked": true, "auto": "main"})
    );
}
