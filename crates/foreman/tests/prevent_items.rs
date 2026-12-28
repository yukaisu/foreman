//! 避免再犯那一區的一筆一筆：同一種併成一筆、次數怎麼數、併與拆、決定過又發生、不會自己消失、當證據的檔一直打得開。
//!
//! 邊界：資料檔、寫入、網頁組資料是真的；證據那支用真的工人與真的巡查放檔。
//! 保護不到：AI 認不認得出同一種事。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod leftovers_common;
mod prevent_common;
mod store_common;
mod take_common;
mod workspace_common;

use foreman::store::prevent_rows::{Evidence, SeenNew};
use foreman::store::{By, JobId, PreventAct, PreventWrite, RuleAt};
use foreman::web::data;
use prevent_common::*;
use serde_json::{Value, json};

const DAY: i64 = 86_400_000;

/// 第二件工作說是同一種：變 2 次，兩次各自的說明與證據都在；清單次數多的在前。
#[test]
fn the_same_kind_becomes_one_with_two_times() {
    let mut t = rig("same");
    t.done_with("第一件", vec![seen("升級之後舊版開不了")]);
    let one = t.done_with("第二件", vec![seen("測試拿秒數判斷")]);
    let secs = t
        .items()
        .iter()
        .find(|i| i.title == "測試拿秒數判斷")
        .unwrap()
        .id;
    t.tick_after(DAY);
    let mut again = same(secs, "等檢查腳本寫死等 5 秒");
    again.happened = "等檢查腳本的測試寫死等 5 秒，電腦一忙就紅".to_string();
    again.evidence = vec![Evidence::Link {
        url: "https://github.com/o/p/pull/570".to_string(),
        say: "PR #570".to_string(),
    }];
    let two = t.done_with("第三件", vec![again]);
    let all = t.items();
    let order: Vec<(usize, &str)> = all.iter().map(|i| (i.times(), i.title.as_str())).collect();
    assert_eq!(order, [(2, "測試拿秒數判斷"), (1, "升級之後舊版開不了")]);
    let item = &all[0];
    let jobs: Vec<JobId> = item
        .seen
        .iter()
        .map(|s| s.job.as_ref().unwrap().0)
        .collect();
    assert_eq!(jobs, [two, one], "新的在前");
    assert!(item.seen[0].happened.contains("寫死等 5 秒"));
    assert!(item.seen[1].happened.contains("重畫那支測試"));
    assert_ne!(item.seen[0].evidence, item.seen[1].evidence);
    // 說是同一種的那筆剛好被併掉：跟著走到現在那一筆。
    let other = all[1].id;
    t.act(PreventWrite::Merge {
        from: other,
        into: secs,
    })
    .unwrap();
    t.done_with("第四件", vec![same(other, "又一次")]);
    let all = t.items();
    assert_eq!((all.len(), all[0].times()), (1, 4));
}

/// 同一件工作的交接重做、再交一次：換掉自己上次那筆的內容，次數不變。
#[test]
fn the_same_job_counts_once() {
    let t = rig("once");
    let job = t.open(FLOW, "重做交接的");
    t.to_handoff(job);
    // 交接交了、停在收尾；演成同一格重做再交一次。
    let give = |s: SeenNew| {
        let gave = foreman::store::said::Gave {
            leftovers: Some(vec![leftovers_common::item("要你選", "you")]),
            prevent: Some(answers(vec![s])),
            ..Default::default()
        };
        t.pass(job, gave).unwrap();
    };
    give(seen("測試拿秒數判斷"));
    let before = t.items();
    back_to_handoff(&t, job);
    let mut second = seen("測試拿秒數判斷");
    second.happened = "第二次寫得比較清楚：重畫那支在慢機器上紅".to_string();
    give(second);
    let after = t.items();
    assert_eq!(
        (after.len(), after[0].times(), after[0].id),
        (1, 1, before[0].id)
    );
    assert!(after[0].seen[0].happened.starts_with("第二次寫得比較清楚"));
}

/// 直接把狀態寫回「交接在跑」：正式的流程交接過了不會重做，這裡演的是換版退回重做那格。
fn back_to_handoff(t: &leftovers_common::T, job: JobId) {
    let mut state = t.row(job).job;
    let run = state.last_run + 1;
    state.last_run = run;
    state.status = foreman_core::decide::Status::Running { step: 2, run };
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let sql =
        "UPDATE jobs SET state = ?1, waiting_since = NULL, version = version + 1 WHERE id = ?2";
    conn.execute(
        sql,
        rusqlite::params![serde_json::to_string(&state).unwrap(), job],
    )
    .unwrap();
    let sql = "INSERT INTO runs (job_id, run, step, entry, started_at) VALUES (?1, ?2, 2, 2, 1)";
    conn.execute(sql, [job, i64::try_from(run).unwrap()])
        .unwrap();
}

/// 併錯的拆得開、漏併的併得起來；剛好是同一件工作交的兩筆併起來也只算一次。
#[test]
fn split_and_merge_put_things_right() {
    let t = rig("split");
    t.done_with("甲", vec![seen("測試拿秒數判斷")]);
    let first = t.items()[0].id;
    t.done_with("乙", vec![same(first, "其實是別種：字被切掉")]);
    let wrong = t.item(first).seen[0].id;
    let apart = t
        .act(PreventWrite::Split { seen: wrong })
        .unwrap()
        .item
        .unwrap();
    assert_eq!((t.item(first).times(), t.item(apart).times()), (1, 1));
    assert_eq!(t.item(apart).title, "其實是別種：字被切掉");
    refused(t.act(PreventWrite::Split { seen: wrong }));
    t.act(PreventWrite::Merge {
        from: apart,
        into: first,
    })
    .unwrap();
    assert_eq!((t.items().len(), t.item(first).times()), (1, 2));
    refused(t.act(PreventWrite::Merge {
        from: first,
        into: first,
    }));
    // 同一件工作交的兩筆。
    t.done_with("丙", vec![seen("第三種錯"), seen("第四種錯")]);
    let ids: Vec<i64> = t
        .items()
        .iter()
        .filter(|i| i.title.starts_with('第'))
        .map(|i| i.id)
        .collect();
    t.act(PreventWrite::Merge {
        from: ids[0],
        into: ids[1],
    })
    .unwrap();
    assert_eq!((t.item(ids[1]).times(), t.item(ids[1]).seen.len()), (1, 2));
    // 看到的是舊的那筆：不收，畫面重抓。
    let gone = t.no(ids[0], "不要了");
    assert!(
        matches!(gone, Err(foreman::store::StoreError::PreventStale(_))),
        "{gone:?}"
    );
}

/// 併起來不會讓使用者的決定、還沒決定的事不見：還附給每個 AI 的規則不能被併掉；編輯器裡的 AI 併進決定過的要附原話。
#[test]
fn merging_never_loses_a_decision() {
    let mut t = rig("merge-keep");
    for n in ["沒跑過卻說跑過", "字被切掉", "說不要的"] {
        t.done_with(n, vec![seen(n)]);
    }
    let id = |t: &leftovers_common::T, n: &str| t.items().iter().find(|i| i.title == n).unwrap().id;
    let (rule, other, no) = (
        id(&t, "沒跑過卻說跑過"),
        id(&t, "字被切掉"),
        id(&t, "說不要的"),
    );
    let line = "沒跑過就寫沒跑過。";
    t.rule(rule, line, RuleAt::All).unwrap();
    t.no(no, "只有我一個人用").unwrap();
    t.tick_after(DAY);
    t.done_with("又一件", vec![same(rule, "又沒跑就說過了")]);
    assert_eq!(t.item(rule).state, "open", "又發生，回到等你決定");
    let rules = || t.reader().shared_rules().unwrap();
    assert_eq!(rules(), [line]);
    let why = refused(t.act(PreventWrite::Merge {
        from: rule,
        into: other,
    }));
    assert!(
        why.contains("還附給每個 AI") && why.contains("反過來"),
        "{why}"
    );
    assert_eq!((rules(), t.items().len()), (vec![line.to_string()], 3));
    // 編輯器裡的 AI：兩筆都在等的不用原話；併進「不要」的沒附原話不收，等決定的還在。
    let merge = |from, into, said: Option<&str>| {
        t.h.prevent(PreventAct {
            what: PreventWrite::Merge { from, into },
            said: said.map(prevent_common::said),
            by: By::Cli,
            editor: true,
        })
    };
    let why = refused(merge(other, no, None));
    assert!(why.contains("--said"), "{why}");
    assert_eq!(
        (t.item(other).state.as_str(), t.item(no).times()),
        ("open", 1)
    );
    merge(other, rule, None).unwrap();
    assert_eq!((rules(), t.item(rule).times()), (vec![line.to_string()], 3));
    let late = t.done_with("再一件", vec![seen("另一種")]);
    assert!(t.answer(late).is_some());
    merge(id(&t, "另一種"), no, Some("那個也不要")).unwrap();
    assert_eq!((t.item(no).state.as_str(), t.item(no).times()), ("no", 2));
}

/// 同一次交的兩筆，派工之後那兩種剛好被併起來：各留一列，說明與證據都在，次數還是一次；重交時各換各的。
#[test]
fn two_answers_landing_on_one_item_keep_both() {
    let t = rig("both");
    t.done_with("甲", vec![seen("第一種")]);
    t.done_with("乙", vec![seen("第二種")]);
    let id = |n: &str| t.items().iter().find(|i| i.title == n).unwrap().id;
    let (a, b) = (id("第一種"), id("第二種"));
    t.act(PreventWrite::Merge { from: b, into: a }).unwrap();
    let job = t.open(FLOW, "丙");
    t.to_handoff(job);
    let give = |x: &str, y: &str| {
        let one = |id, happened: &str| SeenNew {
            happened: happened.to_string(),
            ..same(id, "又一次")
        };
        let gave = foreman::store::said::Gave {
            leftovers: Some(vec![leftovers_common::item("要你選", "you")]),
            prevent: Some(answers(vec![one(a, x), one(b, y)])),
            ..Default::default()
        };
        t.pass(job, gave).unwrap();
        let mut told: Vec<String> = (t.item(a).seen.iter())
            .filter(|s| s.job.as_ref().unwrap().0 == job)
            .map(|s| s.happened.clone())
            .collect();
        told.sort();
        assert_eq!(told, [x, y]);
        assert_eq!(t.item(a).times(), 3);
    };
    give("AAAA 這一次的說明在這裡", "BBBB 這一次的說明在這裡");
    back_to_handoff(&t, job);
    give("CCCC 重交之後的說明在這", "DDDD 重交之後的說明在這");
}

/// 決定過又發生：四種各一列。
#[test]
fn decided_ones_that_happen_again() {
    let mut t = rig("again");
    t.publish(CODE);
    store_common::mark_checked(&t.db, "foreman");
    let names = ["已結案的檢查", "寫好的規則", "還在做的檢查", "說不要的"];
    for n in names {
        t.done_with(n, vec![seen(n)]);
    }
    let id = |n: &str| t.items().iter().find(|i| i.title == n).unwrap().id;
    let ids = names.map(id);
    let job = t.check(ids[0]).unwrap().opened.unwrap();
    let must = vec![foreman::store::CHECK_MUST.to_string()];
    t.walk_became(job, &must, foreman_core::criteria::Verdict::Met);
    assert_eq!(t.item(ids[0]).state, "closed");
    t.rule(ids[1], "沒跑過就寫沒跑過。", RuleAt::All).unwrap();
    t.check(ids[2]).unwrap();
    t.no(ids[3], "只有我一個人用").unwrap();
    t.tick_after(DAY);
    for (n, id) in names.iter().zip(ids) {
        t.done_with("又一件", vec![same(id, n)]);
    }
    for (id, state) in ids.into_iter().zip(["open", "open", "job", "no"]) {
        let item = t.item(id);
        assert_eq!(
            (item.state.as_str(), item.times()),
            (state, 2),
            "{}",
            item.title
        );
        let note = item.note.as_deref().unwrap_or_default();
        assert_eq!(
            note == "做過之後又發生",
            state == "open",
            "{}：{note}",
            item.title
        );
    }
    // 沒擋住的規則，在使用者重新決定之前照舊附給 AI。
    assert_eq!(t.reader().shared_rules().unwrap(), ["沒跑過就寫沒跑過。"]);
    t.no(ids[1], "寫了也沒用").unwrap();
    assert_eq!(t.reader().shared_rules().unwrap(), [] as [String; 0]);
}

fn reminder(t: &leftovers_common::T, days: i64) -> Option<Value> {
    let home = data::home(&t.reader(), store_common::NOW + days * DAY).unwrap();
    let all = home["health"].as_array().unwrap();
    all.iter()
        .find(|h| h["raw"].as_str().unwrap().contains("避免再犯"))
        .cloned()
}

/// 放一年還在；放滿 7 天首頁提醒、6 天沒有，決定完就不見。
#[test]
fn waiting_never_expires_and_reminds_after_seven_days() {
    let mut t = rig("wait");
    assert_eq!(reminder(&t, 30), None, "沒有東西不提醒");
    t.done_with("甲", vec![seen("測試拿秒數判斷"), seen("字被切掉")]);
    assert_eq!(reminder(&t, 6), None);
    let told = reminder(&t, 7).expect("放滿 7 天沒提醒");
    assert_eq!(told["raw"], "避免再犯有 2 筆等你決定，最久的放了 7 天");
    assert_eq!(told["link"], "prevent.html");
    assert!(
        reminder(&t, 9).unwrap()["raw"]
            .as_str()
            .unwrap()
            .ends_with("放了 9 天")
    );
    t.tick_after(365 * DAY);
    let open = t.items().iter().filter(|i| i.state == "open").count();
    assert_eq!(open, 2, "一年後還在等你決定");
    for i in t.items() {
        t.no(i.id, "都不要了").unwrap();
    }
    assert_eq!(reminder(&t, 400), None, "決定完就不見");
}

/// AI 指的檔另存一份：清掉工作的資料夾之後，畫面給的那個網址照樣打得開。外面的檔、捷徑、網頁開不了的種類退回。
#[test]
fn evidence_opens_after_cleanup() {
    use take_common::{Rig, SAVES, take};
    let mut rig = Rig::direct("prevent-evidence");
    let bad = |file: &str| {
        json!({"leftovers": [], "prevent": {"items": [{
            "title": "量測沒記電腦忙不忙", "happened": "兩次數字差三倍，查不出是哪裡變慢",
            "evidence": [{"file": file, "say": "那次的紀錄"}],
            "again": "每一件要比數字快慢的量測工作", "make": "rule",
            "proposal": "量測時把電腦忙不忙一起記下來。", "scope": "all"}]}})
    };
    let form = |v: &Value| format!("fake: form {v}");
    rig.script("talk", 1, &[&take("先不要換")]);
    let make = "fake: sh mkdir -p logs && echo 第一行 > logs/跑一次.log && ln -s 跑一次.log logs/連.log && printf '\\0\\1' > logs/x.bin";
    let secret = rig.site.dir.join("外面.txt");
    std::fs::write(&secret, "外面的").unwrap();
    // 三份都不收、請它補也沒改：停在那格，寫得出各是哪裡不對。
    let mut three = bad("logs/連.log");
    let evidence = &mut three["prevent"]["items"][0]["evidence"];
    *evidence = json!([{"file": "logs/連.log"}, {"file": secret}, {"file": "logs/x.bin"}]);
    let handoff =
        r#"{"texts":[{"kind":"handoff","body":"結論"}],"summary":{"delivered":"量好了"}}"#;
    let merged = |v: &Value| {
        let mut all: Value = serde_json::from_str(handoff).unwrap();
        all["leftovers"] = v["leftovers"].clone();
        all["prevent"] = v["prevent"].clone();
        all
    };
    rig.script("conclude", 1, &[SAVES, make, &form(&merged(&three))]);
    let job = rig.open("topic", "demo");
    rig.until_look(job);
    rig.press(job, "B19", "take_accept", Value::Null);
    let stopped = format!("{:?}", rig.until_it_stops(job));
    for why in ["是捷徑", "不在目前所在的資料夾裡", "不是文字也不是圖"] {
        assert!(stopped.contains(why), "{why}：{stopped}");
    }
    // 第二次進這一格；資料夾裡上次做的檔還在。剛才停下也算途中出過的事，要交代一句。
    let mut fixed = bad("logs/跑一次.log");
    fixed["prevent"]["passed_over"] = json!([{"n": 1, "why": "只是證據指錯檔，這次改對了"}]);
    rig.script("conclude", 2, &[SAVES, &form(&merged(&fixed))]);
    let reply = rig.press(job, "B21", "job_retry", Value::Null);
    assert_eq!(reply["ok"], true, "{reply}");
    let end = rig.until_it_stops(job);
    assert_eq!(end, foreman_core::decide::Status::Done);
    let items = rig.reader().prevent_items().unwrap();
    let Evidence::File { name, .. } = &items[0].seen[0].evidence[0] else {
        panic!("{:?}", items[0].seen[0].evidence);
    };
    assert!(
        name.starts_with("證據-r") && name.ends_with("跑一次.log.txt"),
        "{name}"
    );
    let _ = std::fs::remove_dir_all(rig.site.places.ai(job));
    let page = data::panel(
        &rig.reader(),
        foreman::web::source::Ask::Prevent,
        foreman::cmd_job::now(),
    );
    let page = page.unwrap_or_else(|_| panic!("那一頁拿不到"));
    let shown = &page["prevent"]["items"][0]["evidence"][0];
    assert_eq!(
        (&shown["file"]["job"], &shown["file"]["name"]),
        (&json!(job), &json!(name))
    );
    assert_eq!(
        (&shown["say"], &shown["gone"]),
        (&json!("那次的紀錄"), &json!(false))
    );
    let (path, _) = data::output(&rig.reader(), job, name).unwrap_or_else(|_| panic!("檔打不開"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "第一行\n");
}
