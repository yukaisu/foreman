//! 使用者在「避免再犯」怎麼決定：做成檢查、寫成規則、不要、拿回來，與開成的工作做完之後結不結案。
//!
//! 邊界：資料檔、寫入是真的，工作往下走由測試直接送結果；請 AI 補完成條件那支用真的工人，題目那支用真的派工單。
//! 保護不到：AI 真的寫出來的檢查擋不擋得住（那是審程式的 AI 判的）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod flow_common;
mod leftovers_common;
mod prevent_common;
mod store_common;
mod worker_common;

use flow_common::{Answer, flow, full};
use foreman::store::{
    Actor, By, CHECK_MUST, JobId, PreventAct, PreventWrite, RuleAt, StoreError, rule_must,
};
use foreman::worker::message::{Outcome, read_finish, write_order};
use foreman_core::criteria::Verdict;
use foreman_core::decide::{Event, Status};
use foreman_core::table::Value as Fact;
use prevent_common::*;
use store_common::{no_lesson, send};
use worker_common::{order, run_worker, sh};

/// 有一筆等決定的、兩種步驟表都發布了。
fn ready(name: &str) -> (leftovers_common::T, i64) {
    let t = rig(name);
    t.publish(CODE);
    t.publish(&small());
    store_common::mark_checked(&t.db, "foreman");
    t.done_with("第一件", vec![seen("測試拿秒數判斷")]);
    let id = t.items()[0].id;
    (t, id)
}

/// 真的工人接一支照本宣科的假 AI：第一輪、請它補的那輪各交這幾條完成條件；回（結果, 補的那輪問了什麼）。
fn planned(name: &str, must: &[String], first: &[&str], fix: &[&str]) -> (Outcome, String) {
    let dir = worker_common::temp_dir(&format!("must-{name}"));
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let say = |file: &str, items: &[&str]| {
        let line =
            serde_json::json!({"type": "result", "outcome": {"kind": "passed"}, "criteria": items});
        std::fs::write(dir.join(file), format!("{line}\n")).unwrap();
        dir.join(file).display().to_string()
    };
    let (a, b) = (say("a", first), say("b", fix));
    let asked = dir.join("fix").display().to_string();
    let script = format!(
        r#"printf '{{"type":"session","id":"%s"}}\n' "$1"; IFS= read -r line; case "$line" in *你交的完成條件少了一定要有的*) printf '%s' "$line" > '{asked}'; cat '{b}' ;; *) cat '{a}' ;; esac; cat > /dev/null"#
    );
    let mut o = order("寫計畫", sh(&script));
    o.ai.cwd = Some(work);
    o.gives_criteria = true;
    o.must_criteria = must.to_vec();
    write_order(&dir, &o).unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let said = std::fs::read_to_string(&asked).unwrap_or_default();
    (read_finish(&dir).unwrap().unwrap().outcome, said)
}

#[test]
fn check_opens_a_job_with_the_proof_line() {
    let (t, id) = ready("check");
    let job = t.check(id).unwrap().opened.expect("沒開工作");
    let item = t.item(id);
    assert_eq!(
        (item.state.as_str(), item.became.as_ref().unwrap().0),
        ("job", job)
    );
    let row = t.row(job);
    assert_eq!(
        (row.project.as_str(), row.title.as_str()),
        ("foreman", "做成檢查：測試拿秒數判斷")
    );
    // 用正式的改程式那張表開時，風險高、會改到畫面：一定停在核准計畫。縮小版的表不收這兩項。
    let real = foreman::shipped::freeze_one("code-change").unwrap().1.table;
    let facts = foreman::store::risk::cautious(&real, None);
    assert_eq!(facts["risk"], Fact::Str("high".to_string()));
    assert_eq!(t.reader().must_criteria(job).unwrap(), [CHECK_MUST]);
    assert!(row.about.unwrap().contains(CHECK_MUST));
    // 決定過的不能再決定一次。
    refused(t.check(id));
    // 沒發布、專案沒登記：什麼都不寫，說得出原因。
    let bare = rig("check-bare");
    bare.done_with("甲", vec![seen("字被切掉")]);
    let why = refused(bare.check(bare.items()[0].id));
    assert!(why.contains("還沒發布"), "{why}");
    assert_eq!(bare.items()[0].state, "open");
    the_plan_step_cannot_drop_the_proof_line();
}

/// 做成檢查、寫成規則開的工作掛哪條主線：明寫的、這一筆在選定專案最近一次發生那件的、專案唯一的那條，
/// 照這個先後；都認不出來就不開，那一筆留在等你決定，原因回給畫面。
#[test]
fn check_job_follows_the_mainline() {
    struct Case {
        name: &'static str,
        lines: &'static [(&'static str, &'static [&'static str])],
        src: Option<&'static str>,
        project: Option<&'static str>,
        given: Option<&'static str>,
        want: Result<&'static str, &'static str>,
    }
    const ALL: &[(&str, &[&str])] = &[("甲線", &["foreman"]), ("乙線", &["other"]), ("丙線", &[])];
    let cases = [
        Case {
            name: "明寫",
            lines: ALL,
            src: Some("甲線"),
            project: None,
            given: Some("丙線"),
            want: Ok("丙線"),
        },
        Case {
            name: "接得到",
            lines: ALL,
            src: Some("丙線"),
            project: None,
            given: None,
            want: Ok("丙線"),
        },
        Case {
            name: "選了另一個專案",
            lines: ALL,
            src: Some("丙線"),
            project: Some("other"),
            given: None,
            want: Ok("乙線"),
        },
        Case {
            name: "專案唯一",
            lines: ALL,
            src: None,
            project: None,
            given: None,
            want: Ok("甲線"),
        },
        Case {
            name: "認不出",
            lines: &[("丙線", &[])],
            src: None,
            project: None,
            given: None,
            want: Err("主線"),
        },
    ];
    for c in cases {
        let t = rig(&format!("mainline-{}", c.name));
        t.publish(CODE);
        t.publish(&small());
        let other = foreman::store::Project {
            name: "other".to_string(),
            path: "/work/other".to_string(),
            ..leftovers_common::project()
        };
        t.h.set_project(other, By::Cli).unwrap();
        store_common::mark_checked(&t.db, "foreman");
        store_common::mark_checked(&t.db, "other");
        let src = t.done_with("第一件", vec![seen("測試拿秒數判斷")]);
        for (line, projects) in c.lines {
            let words = |s: &str| foreman::store::Words::new(s).unwrap();
            let act = foreman::store::MainlineSet {
                name: words(line),
                projects: projects.iter().map(|p| words(p)).collect(),
                olds: Vec::new(),
            };
            t.h.set_mainline(act).unwrap();
        }
        // 登記時會替沒有主線的工作補上專案那條：照這一列要的改回來。
        let conn = rusqlite::Connection::open(&t.db).unwrap();
        let sql = "UPDATE jobs SET stream = ?1, version = version + 1 WHERE id = ?2";
        conn.execute(sql, rusqlite::params![c.src, src]).unwrap();
        let id = t.items()[0].id;
        let got = t.act(PreventWrite::Check {
            item: id,
            rev: None,
            project: c.project.map(str::to_string),
            mainline: c.given.map(str::to_string),
        });
        match c.want {
            Ok(line) => {
                let job = got.unwrap().opened.expect("沒開工作");
                assert_eq!(t.row(job).stream.as_deref(), Some(line), "{}", c.name);
            }
            Err(says) => {
                // 認不出主線照原種類回（指令靠它教怎麼補 `--mainline`），不壓成一句文字。
                let why = match got {
                    Err(e @ foreman::store::StoreError::NoMainline { .. }) => e.to_string(),
                    other => panic!("{}：該回認不出主線：{other:?}", c.name),
                };
                assert!(why.contains(says), "{}：{why}", c.name);
                let item = t.item(id);
                assert_eq!(
                    (item.state.as_str(), item.became),
                    ("open", None),
                    "{}",
                    c.name
                );
            }
        }
    }
    // 寫成規則（只跟一個專案有關、開小修）走同一條：明寫的照收。
    let (t, id) = ready("mainline-rule");
    let words = |s: &str| foreman::store::Words::new(s).unwrap();
    for (line, projects) in [("甲線", vec![words("foreman")]), ("丙線", Vec::new())] {
        let act = foreman::store::MainlineSet {
            name: words(line),
            projects,
            olds: Vec::new(),
        };
        t.h.set_mainline(act).unwrap();
    }
    let done = t.act(PreventWrite::Rule {
        item: id,
        rev: None,
        text: "測試不准拿秒數判斷對錯".to_string(),
        at: RuleAt::Project(None),
        mainline: Some("丙線".to_string()),
    });
    let job = done.unwrap().opened.expect("沒開小修");
    assert_eq!(t.row(job).stream.as_deref(), Some("丙線"));
}

/// 寫計畫那格漏寫一定要有的那條：請它補一次，補了就過、補完還沒有就停住；照抄的放過，像提交編號的字也不叫它改。
fn the_plan_step_cannot_drop_the_proof_line() {
    let must = [CHECK_MUST.to_string()];
    let (outcome, asked) = planned("missing", &must, &["別的條件"], &["還是別的"]);
    assert!(asked.contains(CHECK_MUST), "沒請它補：{asked}");
    let Outcome::Broken { reason } = outcome else {
        panic!("補完還沒有該停住：{outcome:?}");
    };
    assert!(reason.contains("故意放一個會犯這種錯的例子"), "{reason}");
    let (outcome, asked) = planned("fixed", &must, &["別的條件"], &["別的條件", CHECK_MUST]);
    assert_eq!(outcome, Outcome::Passed { children: None });
    assert!(asked.contains(CHECK_MUST), "{asked}");
    let (outcome, asked) = planned("kept", &must, &["別的條件", CHECK_MUST], &[]);
    assert_eq!(
        (outcome, asked.as_str()),
        (Outcome::Passed { children: None }, "")
    );
    let rule = rule_must("還原時用 da00c521 這種編號，不要用分支名");
    let (outcome, again) = planned("commit", std::slice::from_ref(&rule), &[&rule], &[]);
    assert_eq!(
        (outcome, again.as_str()),
        (Outcome::Passed { children: None }, "")
    );
}

/// 併進別件的不算證明；打回來的那句寫接手那件的編號，使用者只認得編號。
#[test]
fn merged_away_says_the_code_of_the_other_job() {
    let (t, id) = ready("close-merged");
    let job = t.check(id).unwrap().opened.unwrap();
    let into = t.open(FLOW, "接手的");
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let sql = "INSERT INTO job_codes (job_id, letter, num) VALUES (?1, 'C', 903)";
    conn.execute(sql, [into]).unwrap();
    t.merge(job, into);
    let note = t.item(id).note.unwrap();
    assert!(note.contains("併進工作 C903 了"), "{note}");
}

/// 四種各一列（沒達到分「沒達到」「看不出來」兩列）：達到才結案，沒達到、那條被拿掉、放棄都回到等你決定並寫原因。
#[test]
fn closes_only_when_proven() {
    let must = vec!["別的條件".to_string(), CHECK_MUST.to_string()];
    let rows: [(&str, &str); 5] = [
        ("proven", ""),
        ("not_met", "沒有判那一條達到"),
        ("cant_tell", "沒有判那一條達到"),
        ("removed", "被拿掉了"),
        ("dropped", "放棄了：先不做"),
    ];
    for (how, why) in rows {
        let (t, id) = ready(&format!("close-{how}"));
        let job = t.check(id).unwrap().opened.unwrap();
        match how {
            "proven" => t.walk_became(job, &must, Verdict::Met),
            "dropped" => t.drop_why(job, "先不做"),
            "removed" => {
                t.reviewed(job, &must, Verdict::Met);
                let event = Event::SetCriteria {
                    items: vec!["別的條件".to_string()],
                    why: "不想證明".to_string(),
                };
                let seen = t.row(job).version;
                send(&t.h, job, event, Actor::Web { seen }).unwrap();
                t.hand_over_lesson(job, no_lesson());
            }
            _ => {
                t.reviewed(job, &must, Verdict::Met);
                // 正式流程判沒達到走不到做完；直接改那次判的，演「做完了、那一條卻沒達到」。
                let conn = rusqlite::Connection::open(&t.db).unwrap();
                let sql = "UPDATE runs SET returned = replace(returned, '\"met\"', '\"' || ?2 || '\"') WHERE job_id = ?1";
                conn.execute(sql, rusqlite::params![job, how]).unwrap();
                t.hand_over_lesson(job, no_lesson());
            }
        }
        let item = t.item(id);
        if why.is_empty() {
            assert_eq!(item.state, "closed", "{how}");
            assert!(item.proof.unwrap().contains("檢查紅在 a.css"));
            assert_eq!(item.became.unwrap().0, job);
        } else {
            assert_eq!(item.state, "open", "{how}");
            assert!(item.waiting_since.is_some());
            let note = item.note.unwrap();
            assert!(note.contains(why), "{how}：{note}");
        }
    }
}

#[test]
fn project_rule_goes_through_a_small_fix() {
    let (t, id) = ready("rule-project");
    let text = "付款頁的字先給使用者看過再改。";
    let job = t
        .rule(id, &format!("  {text}\n"), RuleAt::Project(None))
        .unwrap()
        .opened
        .unwrap();
    let must = rule_must(text);
    assert!(must.contains(&format!("『{text}』")));
    assert_eq!(t.reader().must_criteria(job).unwrap(), [must.as_str()]);
    let row = t.row(job);
    assert_eq!(
        t.reader().frozen(&row.fingerprint).unwrap().table.name,
        "small-fix"
    );
    assert!(row.purpose.unwrap().contains(text));
    assert_eq!(t.item(id).state, "job", "做完前還在做");
    assert_eq!(
        t.reader().shared_rules().unwrap(),
        [] as [String; 0],
        "只有一個專案的不附給每個 AI"
    );
    t.walk_became(job, &[must], Verdict::Met);
    let item = t.item(id);
    assert_eq!(
        (item.state.as_str(), item.rule_at.as_deref()),
        ("rule", Some("project"))
    );
    // 已經合進程式的沒有拿回來。
    let why = refused(t.back(id));
    assert!(why.contains("另開一件工作"), "{why}");
}

/// 每個專案都用得到的規則：按下就寫好，之後派的每一格題目都有那一句，含叫統籌工作的 AI 起來看的那種。
#[test]
fn shared_rule_is_in_every_order() {
    const WAKE: &str = "format = 15\nname = \"lead\"\ntitle = \"統籌\"\n[[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\nprompt = \"wake.md\"\n";
    let text = "回報裡沒跑過就寫沒跑過。";
    let mut f = flow("rule-every", |o| Answer::passed(full(o)));
    let read = |_: &str| Ok("做一件事".to_string());
    let id = {
        let add = PreventWrite::Add {
            seen: vec![foreman::store::prevent_rows::SeenNew {
                project: Some("foreman".to_string()),
                ..seen("沒跑過卻說跑過")
            }],
        };
        let act = |what| {
            let (said, by, editor) = (None, By::Web, false);
            f.h.prevent(PreventAct {
                what,
                said,
                by,
                editor,
            })
            .unwrap()
        };
        let id = act(add).added[0].item;
        act(PreventWrite::Rule {
            mainline: None,
            item: id,
            rev: None,
            text: text.to_string(),
            at: RuleAt::All,
        });
        id
    };
    assert_eq!(
        f.reader().prevent_items().unwrap()[0].state,
        "rule",
        "按下就寫好了"
    );
    let job = f.open(FLOW, &read, &[], Default::default());
    f.until_it_stops(job);
    let run = f.status(job).run().unwrap();
    let seen_at = f.row(job).version;
    send(
        &f.h,
        job,
        Event::Approve { run },
        Actor::Cli { seen: seen_at },
    )
    .unwrap();
    f.until_it_stops(job);
    let lead = f.open(WAKE, &read, &[], Default::default());
    f.h.mark(foreman::store::MarkAct::Say {
        job: lead,
        text: "看一下".to_string(),
        now: store_common::NOW,
    })
    .unwrap();
    for _ in 0..4 {
        f.tick_after(1_000);
    }
    let asked = f.sys.asked.borrow().clone();
    let steps: Vec<&str> = asked.iter().map(|(s, ..)| s.as_str()).collect();
    assert_eq!(steps, ["work", "handoff", "run"]);
    assert!(asked.iter().all(|(.., t)| t.contains(text)), "{asked:?}");
    // 拿回來之後，下一格就沒有了。
    let what = PreventWrite::Back {
        item: id,
        rev: None,
    };
    f.h.prevent(PreventAct {
        what,
        said: None,
        by: By::Web,
        editor: false,
    })
    .unwrap();
    let next = f.open(FLOW, &read, &[], Default::default());
    f.until_it_stops(next);
    assert!(!f.sys.asked.borrow().last().unwrap().2.contains(text));
}

/// 規則只收一行、最多 200 字：兩種都一樣，不合的什麼都不寫、說是哪一樣。
#[test]
fn rule_is_one_short_line() {
    let (t, id) = ready("rule-line");
    let long = "字".repeat(201);
    for at in [RuleAt::All, RuleAt::Project(None)] {
        for (text, why) in [
            ("第一行\n第二行", "規則有換行，只收一行"),
            (" \n ", "規則是空的，要寫一句"),
            (&long, "規則有 201 個字，最多 200 字"),
        ] {
            let told = refused(t.rule(id, text, at.clone()));
            assert!(told.contains(why), "{told}");
            assert_eq!(t.item(id).state, "open");
        }
    }
    let just = "字".repeat(200);
    t.rule(id, &just, RuleAt::All).unwrap();
    assert_eq!(t.item(id).text.as_deref(), Some(just.as_str()));
}

#[test]
fn no_needs_a_reason() {
    let (t, id) = ready("no");
    for blank in ["", " \n", "。。"] {
        assert!(refused(t.no(id, blank)).contains("理由"), "{blank:?}");
    }
    assert_eq!(t.item(id).state, "open");
    t.no(id, "這幾支之後會整批換掉").unwrap();
    let item = t.item(id);
    assert_eq!(
        (item.state.as_str(), item.text.as_deref()),
        ("no", Some("這幾支之後會整批換掉"))
    );
    assert_eq!(item.decided_at, Some(store_common::NOW));
}

/// 拿得回來的只有「不要」與每個專案都用得到的規則；還在做的說放棄那件工作就會回來，真的放棄就回來。
#[test]
fn taking_back_returns_it() {
    let (t, id) = ready("back");
    let open = |t: &leftovers_common::T| {
        let i = t.item(id);
        assert_eq!((i.state.as_str(), i.text, i.rule_at), ("open", None, None));
    };
    t.no(id, "先不要").unwrap();
    t.back(id).unwrap();
    open(&t);
    refused(t.back(id));
    t.rule(id, "沒跑過就寫沒跑過。", RuleAt::All).unwrap();
    assert_eq!(t.reader().shared_rules().unwrap().len(), 1);
    t.back(id).unwrap();
    open(&t);
    assert_eq!(t.reader().shared_rules().unwrap(), [] as [String; 0]);
    let job: JobId = t.check(id).unwrap().opened.unwrap();
    assert!(refused(t.back(id)).contains("放棄那件工作就會回來"));
    t.drop_why(job, "先不做");
    open(&t);
    // 沒從頭看過的那一版不收：別的分頁剛改過。
    let stale = t.act(PreventWrite::No {
        item: id,
        rev: Some(1),
        why: "不要了".to_string(),
    });
    assert!(
        matches!(stale, Err(StoreError::PreventStale(_))),
        "{stale:?}"
    );
    assert_eq!(t.status(job), Status::Cancelled);
}
