//! 人按的按鈕在寫入那一筆交易裡比「你看到的是哪一份」、改風險的規則在寫入函式裡：從資料檔那層直接送，
//! 不經網頁的判斷，也要擋得住。
//!
//! - 比對值：版本號一樣、只有指紋不同也回畫面過期、資料檔不變（拿掉 `apply_in` 的比對會紅）。
//! - 合併：PR 推了新的一版回畫面過期；收下時同一筆記下你同意的那一版（拿掉寫 `approved_head` 那句會紅）。
//! - 懂多少、要懂到多深跟去處同一筆寫；去處被拒時也不寫。
//! - 改風險：只在方向確認那一關、人送的、表宣告了風險、改了真的會讓計畫停或不停；改回低只准撤回人自己改的高。
//!
//! 邊界：真的資料檔與寫入的執行緒；網頁那層怎麼組 `check` 見 `web_press_table.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::{
    Act, Actor, Check, Grasp, JobId, Move, MoveAct, Read, RiskAct, Shelf, StoreError,
};
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Note, Refusal};
use foreman_core::table::Value as Fact;
use serde_json::json;
use std::collections::BTreeMap;
use web_store::{DIR_RISK, World};

fn version(w: &World, id: JobId) -> i64 {
    match w.reader.job(id).unwrap().unwrap() {
        Read::Ok(r) => r.row.version,
        Read::Unreadable(u) => u.version,
    }
}

fn web(w: &World, id: JobId) -> Actor {
    Actor::Web {
        seen: version(w, id),
    }
}

fn approve(w: &World, id: JobId, check: Check) -> Result<i64, StoreError> {
    let act = Act {
        check: Some(check),
        ..Act::new(id, Event::Approve { run: w.run(id) }, web(w, id))
    };
    w.h.apply(act).map(|a| a.version)
}

fn is_stale(r: &Result<i64, StoreError>) -> bool {
    matches!(r, Err(StoreError::Stale { .. }))
}

/// 這件給網頁看的那份文字的指紋。
fn sha(w: &World, id: JobId, kind: &str) -> Option<String> {
    w.sql
        .query_row(
            "SELECT sha FROM texts WHERE job_id = ?1 AND kind = ?2 ORDER BY run DESC, entry DESC LIMIT 1",
            rusqlite::params![id, kind],
            |r| r.get(0),
        )
        .ok()
}

fn risk(w: &World, id: JobId) -> Option<String> {
    match w.reader.job(id).unwrap().unwrap() {
        Read::Ok(r) => match r.row.job.facts.get("risk") {
            Some(Fact::Str(s)) => Some(s.clone()),
            _ => None,
        },
        Read::Unreadable(_) => None,
    }
}

fn set_risk(w: &World, id: JobId, raise: bool, actor: Actor) -> Result<i64, StoreError> {
    w.h.set_risk(RiskAct {
        job: id,
        raise,
        actor,
    })
    .map(|a| a.version)
}

fn not_now(r: Result<i64, StoreError>, what: &str) {
    assert!(
        matches!(r, Err(StoreError::Refused(Refusal::NotNow))),
        "{what}：{r:?}"
    );
}

/// 計畫只差指紋（版本號一樣）：回畫面過期、什麼都不寫；對得上才收。
#[test]
fn approving_an_older_plan_is_stale_even_with_the_same_version() {
    let w = World::full("press-check-plan");
    let id = w.ids["approve_plan"];
    let before = version(&w, id);
    let (plan, review) = (sha(&w, id, "plan"), sha(&w, id, "review"));
    assert!(plan.is_some() && review.is_some());
    let old = Check::Texts(vec![
        ("plan".to_string(), Some("f".repeat(64))),
        ("review".to_string(), review.clone()),
    ]);
    assert!(is_stale(&approve(&w, id, old)), "計畫指紋不同要擋");
    // 畫面那時還沒有審查（null），現在有了：也是沒看過的那份。
    let no_review = Check::Texts(vec![
        ("plan".to_string(), plan.clone()),
        ("review".to_string(), None),
    ]);
    assert!(
        is_stale(&approve(&w, id, no_review)),
        "畫面沒有審查、現在有了要擋"
    );
    assert_eq!(version(&w, id), before, "被擋的不能寫");
    let same = Check::Texts(vec![
        ("plan".to_string(), plan),
        ("review".to_string(), review),
    ]);
    assert_eq!(approve(&w, id, same).unwrap(), before + 1);
}

/// 示意圖：AI 交了第 2 版，你同意的是第 1 版 → 畫面過期。
#[test]
fn accepting_an_older_mockup_is_stale() {
    let w = World::full("press-check-mockup");
    let id = w.ids["mockup"];
    let before = version(&w, id);
    let sha = "0".repeat(64);
    w.put(
        "mockups",
        json!({"job_id": id, "n": 2, "run": 1, "images": "[]", "sha": "1".repeat(64), "at": 1}),
    );
    let old = Check::Mockup {
        n: 1,
        sha: sha.clone(),
    };
    assert!(is_stale(&approve(&w, id, old)), "第 1 版要擋");
    assert_eq!(version(&w, id), before);
    let same_n = Check::Mockup {
        n: 2,
        sha: "2".repeat(64),
    };
    assert!(
        is_stale(&approve(&w, id, same_n)),
        "第幾版對、整版指紋不同也要擋"
    );
    let new = Check::Mockup {
        n: 2,
        sha: "1".repeat(64),
    };
    assert_eq!(approve(&w, id, new).unwrap(), before + 1);
}

/// PR 推了新的一版：照舊的那版按〔合併〕回畫面過期、沒記下同意；照現在那版按，同一筆記下它。
#[test]
fn merge_is_bound_to_the_head_you_saw() {
    let w = World::full("press-check-merge");
    let id = w.ids["merge"];
    let before = version(&w, id);
    let approved = || -> (Option<String>, Option<i64>) {
        w.sql
            .query_row(
                "SELECT approved_head, approved_at FROM prs WHERE job_id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    };
    w.exec("UPDATE prs SET head = 'd4e5f6' WHERE job_id = ?1", [id]);
    let saw = |head: &str| Check::Pr {
        number: 58,
        head: Some(head.to_string()),
        approve: true,
    };
    assert!(
        is_stale(&approve(&w, id, saw("a1b2c3"))),
        "推了新的一版要擋"
    );
    let wrong_pr = Check::Pr {
        number: 57,
        head: Some("d4e5f6".to_string()),
        approve: true,
    };
    assert!(is_stale(&approve(&w, id, wrong_pr)), "PR 號不同要擋");
    assert_eq!(approved(), (None, None), "被擋的不能記成同意");
    assert_eq!(version(&w, id), before);
    assert_eq!(approve(&w, id, saw("d4e5f6")).unwrap(), before + 1);
    let (head, at) = approved();
    assert_eq!(
        head.as_deref(),
        Some("d4e5f6"),
        "同意的是按下時看到的那一版"
    );
    assert!(at.is_some());
}

/// 〔本週做〕〔放棄〕一起送的懂多少、要懂到多深：跟去處同一筆寫；去處被拒就都不寫。
#[test]
fn grasp_is_written_with_the_place() {
    let w = World::full("press-check-grasp");
    let id = w.ids["undecided"];
    let grasp = || -> (Option<String>, Option<String>) {
        w.sql
            .query_row("SELECT know, depth FROM jobs WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap()
    };
    let before = version(&w, id);
    let mv = |seen: i64| MoveAct {
        job: id,
        mv: Move::To(Shelf::ThisWeek),
        actor: Actor::Web { seen },
        grasp: Grasp::new("some", "deep"),
    };
    assert!(matches!(
        w.h.move_job(mv(before - 1)),
        Err(StoreError::Stale { .. })
    ));
    assert_eq!(grasp(), (None, None), "去處被拒就不寫");
    assert_eq!(
        w.h.move_job(mv(before)).unwrap().version,
        before + 1,
        "同一筆、只加一"
    );
    assert_eq!(grasp(), (Some("some".into()), Some("deep".into())));
    assert!(Grasp::new("some", "很深").is_none(), "只組得出清單裡的字");
}

/// 改風險：勾了變高、取消勾回到低，歷史各記一筆；之後再改低、程式送的都不收。
#[test]
fn risk_can_be_raised_and_taken_back_at_the_direction_gate() {
    let w = World::full("press-check-risk");
    let id = w.ids["risk_low"];
    not_now(set_risk(&w, id, false, web(&w, id)), "沒勾過就改低");
    not_now(set_risk(&w, id, true, Actor::Program), "程式送的");
    let before = version(&w, id);
    assert_eq!(set_risk(&w, id, true, web(&w, id)).unwrap(), before + 1);
    assert_eq!(risk(&w, id).as_deref(), Some("high"));
    not_now(set_risk(&w, id, true, web(&w, id)), "已經是高再改高");
    not_now(set_risk(&w, id, false, Actor::Program), "程式送的改回低");
    assert_eq!(set_risk(&w, id, false, web(&w, id)).unwrap(), before + 2);
    assert_eq!(risk(&w, id).as_deref(), Some("low"));
    let notes: Vec<_> = (w.reader.history(id).unwrap().into_iter())
        .filter_map(|h| match h.note {
            Note::RiskSet { from, to } => Some((h.actor, from, to)),
            _ => None,
        })
        .collect();
    assert_eq!(
        notes,
        [
            ("web".to_string(), "low".to_string(), "high".to_string()),
            ("web".to_string(), "high".to_string(), "low".to_string()),
        ]
    );
    let stale = set_risk(&w, id, true, Actor::Web { seen: before });
    assert!(matches!(stale, Err(StoreError::Stale { .. })), "{stale:?}");
}

/// 改不得的：AI 一開始就標高的改低、不在方向確認那一關、步驟表沒宣告風險、改了計畫停不停都一樣。
#[test]
fn risk_changes_that_are_refused() {
    let mut w = World::full("press-check-risk-no");
    let high = w.open_with("high", "結帳頁改版", DIR_RISK, true, |j| {
        j.given = BTreeMap::from([("risk".to_string(), Fact::Str("high".to_string()))]);
    });
    w.pass(high, Report::default(), json!({"asks": "方向對嗎？"}));
    let before = version(&w, high);
    not_now(set_risk(&w, high, false, web(&w, high)), "AI 標高的改低");
    not_now(set_risk(&w, high, true, web(&w, high)), "已經是高");
    assert_eq!(version(&w, high), before);
    // 核准計畫那一關不看風險：改高改低計畫都會停，改了沒用。
    let table = DIR_RISK
        .replace(
            "when = [{ fact = \"risk\", op = \"ne\", value = \"low\" }]\n",
            "",
        )
        .replace("dir-risk", "dir-risk-always");
    assert_ne!(table, DIR_RISK);
    let always = w.open_with("always", "首頁換字型", &table, true, |j| {
        j.given = BTreeMap::from([("risk".to_string(), Fact::Str("low".to_string()))]);
    });
    w.pass(always, Report::default(), json!({"asks": "方向對嗎？"}));
    not_now(
        set_risk(&w, always, true, web(&w, always)),
        "改了計畫停不停都一樣",
    );
    for (name, why) in [
        ("approve_plan", "停在核准計畫，不是方向確認"),
        ("not_started", "還沒開始"),
        ("confirm_direction", "表沒宣告風險"),
        ("no_reject_to", "表沒宣告風險"),
    ] {
        let id = w.ids[name];
        let v = version(&w, id);
        not_now(
            set_risk(&w, id, true, web(&w, id)),
            &format!("{name}（{why}）"),
        );
        assert_eq!(version(&w, id), v);
    }
    // 走過方向確認之後就改不了。
    let id = w.ids["risk_low"];
    let act = Act::new(id, Event::Approve { run: w.run(id) }, web(&w, id));
    w.h.apply(act).unwrap();
    not_now(set_risk(&w, id, true, web(&w, id)), "過了方向確認");
}
