//! 舊看板的每一條怎麼處理（`cmd_board::plan`）：一列一種情況，比搬不搬、放哪、等誰、主線、說明的全文，與看過的那張表的碼
//! 什麼時候變、什麼時候不變。看板與資料檔那邊的現況都直接餵資料，不碰磁碟。
//!
//! 代號一律用 9 開頭的假代號，標題全是編的：真的看板是使用者的私人資料，不進 repo。
//! 保護不到：讀看板、真的寫進資料檔、印出來的字（`tests/cli_board.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::cmd_board::plan::{
    Dep, KINDS, Known, Moved, MovedNow, Plan, Put, Row, Stay, Want, decide, table_for,
};
use foreman::cmd_board::read::{Board, Line};
use foreman::store::probe::{CheckState, Found, ProjectCheck};
use foreman::store::{Millis, Project, Shelf, is_ours};
use foreman_core::snapshot::{freeze, thaw};
use foreman_core::table::{FileError, Value};
use serde_json::{Value as Json, json};
use store_common::NOW;

const HOUR: Millis = 3_600_000;

/// 一格關卡的表；`facts` 是要給的資料，`first` 插在最前面。
fn table(name: &str, facts: &str, first: &str) -> String {
    format!(
        "title = \"試\"\nname = \"{name}\"\nformat = 9\n{facts}\n{first}\n[[step]]\nid = \"ok\"\nkind = \"gate\"\ntitle = \"看一下\"\n"
    )
}

const RISK: &str = "[facts.risk]\ntype = \"string\"\ngiven = true\n[facts.touches_ui]\ntype = \"bool\"\ngiven = true\n";
const WORKSPACE: &str =
    "[[step]]\nid = \"open\"\nkind = \"program\"\naction = \"open-workspace\"\n";

fn put_table(known: &mut Known, name: &str, facts: &str, first: &str) {
    let snap = freeze(&table(name, facts, first), &|_| Err(FileError::Missing))
        .unwrap()
        .0;
    let frozen = thaw(&snap.fingerprint, snap.body.as_bytes()).unwrap();
    known.tables.insert(name.to_string(), (snap, frozen));
}

fn project(known: &mut Known, name: &str, ui: Option<Vec<String>>, state: CheckState) {
    let p = Project {
        name: name.to_string(),
        path: format!("/work/{name}"),
        remote: None,
        branch: "main".to_string(),
        checks: None,
        pick: None,
        ui_paths: ui,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    };
    let check = ProjectCheck {
        state,
        last: None,
        has_checks: true,
    };
    known.projects.insert(name.to_string(), (p, check));
}

fn passed() -> CheckState {
    CheckState::Passed {
        at: 1,
        found: Found::default(),
    }
}

/// 四張表都發布過；`shop` 登記好、查過、有畫面。
fn known() -> Known {
    let mut k = Known::default();
    put_table(&mut k, "topic", "", "");
    put_table(&mut k, "report", "", "");
    put_table(&mut k, "code-change", RISK, WORKSPACE);
    put_table(&mut k, "small-fix", "", WORKSPACE);
    project(&mut k, "shop", Some(vec!["web/".to_string()]), passed());
    k
}

/// 看板：每一條沒寫的補成「討論、還沒開始」。
fn board(lines: &[Json]) -> Board {
    let mut out = Board {
        dir: "/old".into(),
        ..Board::default()
    };
    for l in lines {
        let mut all = json!({"kind": "topic", "state": "idea", "title": "topic(x): 一件事"});
        for (k, v) in l.as_object().unwrap() {
            all[k] = v.clone();
        }
        let line: Line = serde_json::from_value(all).unwrap();
        out.lines.insert(line.id.clone(), line);
    }
    out
}

fn want() -> Want {
    Want {
        no_repo: Some("不分專案".to_string()),
        keep: Default::default(),
        now: NOW,
    }
}

fn plan(lines: &[Json], known: &Known) -> Plan {
    decide(&board(lines), known, &want()).unwrap()
}

fn row<'a>(p: &'a Plan, id: &str) -> &'a Row {
    let found = p.rows.iter().find(|r| r.id == id);
    found.unwrap_or_else(|| panic!("{id} 沒有要搬：{:?}", p.stays))
}

fn stay<'a>(p: &'a Plan, id: &str) -> &'a Stay {
    assert!(p.rows.iter().all(|r| r.id != id), "{id} 不該搬");
    &p.stays.iter().find(|(i, _, _)| i == id).unwrap().2
}

fn moved(job: i64, now: MovedNow) -> Moved {
    Moved {
        job,
        ours: true,
        now,
    }
}

#[test]
fn each_reason_to_stay() {
    let boss = json!({"id": "P990", "kind": "plan", "control": true, "state": "parked"});
    let done_boss = json!({"id": "P991", "kind": "plan", "control": true, "state": "done"});
    let code = |more: Json| {
        let mut all = json!({"id": "C901", "kind": "code", "repo": "shop"});
        for (k, v) in more.as_object().unwrap() {
            all[k] = v.clone();
        }
        all
    };
    let cases: Vec<(&str, Json, Option<Stay>)> = vec![
        (
            "最上層的主線",
            json!({"id": "C901", "kind": "plan", "stream": "shop", "title": "chore(shop): 商店主線"}),
            Some(Stay::Mainline(Some("商店主線".into()))),
        ),
        (
            "有對話拿著",
            json!({"id": "C901", "owner": {"session_id": "x"}, "branch": "b"}),
            Some(Stay::Held),
        ),
        (
            "有分支",
            code(json!({"branch": "feat/x"})),
            Some(Stay::HalfDone { pr: None }),
        ),
        (
            "有工作資料夾",
            code(json!({"worktree": "/w"})),
            Some(Stay::HalfDone { pr: None }),
        ),
        (
            "有 PR",
            code(json!({"pr": 12})),
            Some(Stay::HalfDone { pr: Some(12) }),
        ),
        (
            "自己是指揮線",
            json!({"id": "C901", "kind": "plan", "control": true}),
            Some(Stay::Control),
        ),
        (
            "歸停著的指揮線管",
            json!({"id": "C901", "commander": "P990"}),
            Some(Stay::Under("P990".into())),
        ),
        (
            "歸的指揮線收了",
            json!({"id": "C901", "commander": "P991"}),
            None,
        ),
        (
            "歸的指揮線不在看板上",
            json!({"id": "C901", "commander": "P999"}),
            None,
        ),
        (
            "狀態不認得",
            json!({"id": "C901", "state": "frozen"}),
            Some(Stay::Odd("狀態「frozen」不認得".into())),
        ),
        (
            "種類不認得",
            json!({"id": "C901", "kind": "party"}),
            Some(Stay::Odd("種類「party」不認得".into())),
        ),
        (
            "標題空白",
            json!({"id": "C901", "title": " "}),
            Some(Stay::Odd("標題是空的".into())),
        ),
        (
            "專案沒登記",
            code(json!({"repo": "api"})),
            Some(Stay::NoProject("api".into())),
        ),
        (
            "等自己",
            json!({"id": "C901", "blocked_by": ["C901"]}),
            Some(Stay::Circle(vec![])),
        ),
        (
            "空的 owner 與分支不算",
            json!({"id": "C901", "owner": null, "branch": "", "pr": null}),
            None,
        ),
        ("會改程式、都齊了", code(json!({})), None),
    ];
    for (what, line, expect) in cases {
        let p = plan(&[line, boss.clone(), done_boss.clone()], &known());
        match expect {
            Some(s) => assert_eq!(stay(&p, "C901"), &s, "{what}"),
            None => assert_eq!(row(&p, "C901").id, "C901", "{what}"),
        }
        // 做完的兩邊都不列。
        assert!(p.stays.iter().all(|(id, _, _)| id != "P991"), "{what}");
    }
}

#[test]
fn a_table_or_project_that_cannot_open_the_job_keeps_the_line() {
    let line = json!({"id": "C901", "kind": "code", "repo": "shop"});
    // 沒發布。
    let mut k = known();
    k.tables.remove("code-change");
    assert_eq!(
        stay(&plan(std::slice::from_ref(&line), &k), "C901"),
        &Stay::NoTable("code-change")
    );
    // 表要一樣這裡不會給的資料。
    let mut k = known();
    put_table(
        &mut k,
        "code-change",
        "[facts.size]\ntype = \"int\"\ngiven = true\n",
        WORKSPACE,
    );
    let p = plan(std::slice::from_ref(&line), &k);
    let Stay::BadTable("code-change", why) = stay(&p, "C901") else {
        panic!("{:?}", p.stays)
    };
    assert!(why.contains("size"), "{why}");
    // 專案還沒查過、查了沒過。
    let failed = CheckState::Failed {
        at: 1,
        found: Found::default(),
    };
    for state in [CheckState::Unknown, failed] {
        let mut k = known();
        project(&mut k, "shop", None, state);
        let p = plan(std::slice::from_ref(&line), &k);
        assert!(matches!(stay(&p, "C901"), Stay::NotReady { project, .. } if project == "shop"));
        // 不碰程式碼的表不管專案查過沒有。
        let talk = json!({"id": "T902", "repo": "shop"});
        assert_eq!(row(&plan(&[talk], &k), "T902").project, "shop");
    }
}

#[test]
fn the_risk_is_always_high_and_the_screen_is_assumed_unless_there_is_none() {
    let line = json!({"id": "C901", "kind": "code", "repo": "shop"});
    let cases = [
        (Some(vec!["web/".to_string()]), true),
        (None, true),
        (Some(vec![]), false),
    ];
    for (ui, expect) in cases {
        let mut k = known();
        project(&mut k, "shop", ui.clone(), passed());
        let p = plan(std::slice::from_ref(&line), &k);
        let given = &row(&p, "C901").given;
        assert_eq!(given["risk"], Value::Str("high".into()));
        assert_eq!(given["touches_ui"], Value::Bool(expect), "{ui:?}");
    }
}

#[test]
fn where_each_one_goes() {
    // NOW 是 2026-12-09 08:00（台北）。
    let later = "2026-12-20T10:00:00+08:00";
    let at = Put::At(1_797_732_000_000);
    let shelf = Put::Shelf;
    let time = json!({"on": [{"kind": "time", "at": later}]});
    let you = json!({"on": [{"kind": "you", "what": "說一聲"}]});
    let cases: Vec<(&str, Json, Put, bool)> = vec![
        (
            "擱著、有日期",
            json!({"state": "parked", "resume_at": later}),
            at,
            true,
        ),
        ("還沒開始、在等時間", json!({"waiting": time}), at, true),
        (
            "日期過了",
            json!({"state": "parked", "resume_at": "2026-12-01T10:00:00+08:00"}),
            shelf(Shelf::ThisWeek),
            true,
        ),
        (
            "不到一小時就到",
            json!({"state": "parked", "resume_at": "2026-12-09T08:59:00+08:00"}),
            shelf(Shelf::ThisWeek),
            true,
        ),
        (
            "一小時多才到",
            json!({"state": "parked", "resume_at": "2026-12-09T09:01:00+08:00"}),
            Put::At(NOW + HOUR + 60_000),
            true,
        ),
        (
            "日期看不懂",
            json!({"state": "active", "resume_at": "下週一"}),
            shelf(Shelf::Paused),
            true,
        ),
        (
            "從現在起算的寫法不收",
            json!({"state": "active", "resume_at": "+2h"}),
            shelf(Shelf::Paused),
            true,
        ),
        (
            "有日期但還在等你",
            json!({"state": "parked", "resume_at": later, "waiting": you}),
            shelf(Shelf::Paused),
            false,
        ),
        (
            "開始過",
            json!({"state": "active"}),
            shelf(Shelf::ThisWeek),
            false,
        ),
        (
            "還沒開始",
            json!({"state": "idea"}),
            shelf(Shelf::Later),
            false,
        ),
        (
            "計畫好了",
            json!({"state": "planned"}),
            shelf(Shelf::Later),
            false,
        ),
        (
            "擱著",
            json!({"state": "parked"}),
            shelf(Shelf::Paused),
            false,
        ),
        (
            "擱著、有空再做",
            json!({"state": "parked", "later": {"by": "web"}}),
            shelf(Shelf::Later),
            false,
        ),
    ];
    for (what, mut line, put, dated) in cases {
        line["id"] = json!("T901");
        let p = plan(&[line], &known());
        let r = row(&p, "T901");
        assert_eq!((r.put, r.dated), (put, dated), "{what}");
    }
}

#[test]
fn who_waits_for_whom() {
    let lines = [
        // 被等的編號比較大，也要先開。
        json!({"id": "T901", "blocked_by": ["T909", "T909", "P950", "T903", "T999"],
               "waiting": {"on": [{"kind": "line", "id": "T904"}]}}),
        json!({"id": "T909"}),
        json!({"id": "P950", "kind": "plan", "owner": {"s": 1}}),
        json!({"id": "T903", "state": "done"}),
        json!({"id": "T904"}),
    ];
    let p = plan(&lines, &known());
    let r = row(&p, "T901");
    assert_eq!(r.after, [Dep::Row("T909".into()), Dep::Row("T904".into())]);
    assert_eq!(r.still, ["P950", "T999"]);
    let ids: Vec<&str> = p.rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["T904", "T909", "T901"]);

    // 之前搬過的先看 foreman 那件：還沒結束就等它，做完略過，放棄了寫進說明。
    let cases = [
        (MovedNow::Open, vec![Dep::Job(7)], vec![]),
        (MovedNow::Half, vec![Dep::Job(7)], vec![]),
        (MovedNow::Done, vec![], vec![]),
        (MovedNow::Dropped, vec![], vec!["T909".to_string()]),
    ];
    for (now, after, given_up) in cases {
        let mut k = known();
        k.moved.insert("T909".into(), moved(7, now));
        let lines = [
            json!({"id": "T901", "blocked_by": ["T909"]}),
            json!({"id": "T909"}),
        ];
        let p = plan(&lines, &k);
        let r = row(&p, "T901");
        assert_eq!((&r.after, &r.given_up), (&after, &given_up), "{now:?}");
    }
}

#[test]
fn lines_waiting_for_each_other_stay_and_the_ones_only_waiting_for_them_go() {
    let p = plan(
        &[
            json!({"id": "T901", "blocked_by": ["T902"]}),
            json!({"id": "T902", "blocked_by": ["T901"]}),
            json!({"id": "T903", "blocked_by": ["T901"]}),
        ],
        &known(),
    );
    assert_eq!(stay(&p, "T901"), &Stay::Circle(vec!["T902".into()]));
    assert_eq!(stay(&p, "T902"), &Stay::Circle(vec!["T901".into()]));
    assert_eq!(row(&p, "T903").still, ["T901"]);
}

#[test]
fn the_mainline_label_is_found_through_finished_layers() {
    let top =
        json!({"id": "P900", "kind": "plan", "stream": "shop", "title": "chore(shop): 商店主線"});
    let label = |lines: &[Json]| {
        let mut all = lines.to_vec();
        all.push(top.clone());
        row(&plan(&all, &known()), "T901").stream.clone()
    };
    let through = [
        json!({"id": "T901", "parent": "P950"}),
        json!({"id": "P950", "state": "done", "parent": "P900"}),
    ];
    assert_eq!(label(&through).as_deref(), Some("商店主線"));
    assert_eq!(label(&[json!({"id": "T901", "parent": "P998"})]), None);
    let around = [
        json!({"id": "T901", "parent": "P950"}),
        json!({"id": "P950", "state": "done", "parent": "P951"}),
        json!({"id": "P951", "state": "done", "parent": "P950"}),
    ];
    assert_eq!(label(&around), None);
}

#[test]
fn the_note_says_everything_worth_keeping() {
    let mut b = board(&[
        json!({
            "id": "T901", "state": "parked", "parent": "P950",
            "resume_at": "2026-12-20T10:00:00+08:00", "resume_condition": "等設備到貨",
            "later": {"by": "web"},
            "deadline": {"date": "2027-01-08", "what": "要到手"},
            "blocked_by": ["P950"],
            "waiting": {"on": [{"kind": "you", "what": "說一聲"}, {"kind": "msg", "what": "甲說可以"},
                               {"kind": "time", "at": "2026-12-21T10:00:00+08:00"}]},
            "asks": [{"title": "選哪個", "default": "甲", "closed": null}, {"title": "答過了", "closed": {"how": "settled"}}],
            "said": [{"kind": "settled", "gist": "先做甲"}, {"kind": "party", "gist": "唱歌"}, {"kind": "talking", "gist": ""}],
            "proposal": {"state": "open"}
        }),
        json!({"id": "P950", "kind": "plan", "title": "plan(shop): 中間那層", "parent": "P900", "owner": {"s": 1}}),
        json!({"id": "P900", "kind": "plan", "stream": "shop", "title": "chore(shop): 商店主線"}),
        json!({"id": "T902"}),
    ]);
    b.lines.get_mut("T901").unwrap().notes = vec!["notes.md", "handoff.md"];
    b.lines.get_mut("P900").unwrap().notes = vec!["notes.md"];
    let p = decide(&b, &known(), &want()).unwrap();
    let full = "從舊看板搬來，舊代號 T901。以前的筆記在 /old/T901/，用 cat 看，開工先讀：notes.md、handoff.md。這段只給你看，不要寫進 PR、issue、程式碼與註解。
proposal.md 是寫過的初步看法，還在等使用者回。
原本的主線：P900 商店主線
主線定下的事：/old/P900/notes.md
上一層：P950「plan(shop): 中間那層」（/old/P950/）
在舊看板原本：擱著，等到 2026-12-20T10:00:00+08:00，標了有空再做
擱著的原因：等設備到貨
期限：2027-01-08 要到手
在等：使用者說一聲
在等：msg：甲說可以
在等：2026-12-21T10:00:00+08:00
還在等（留在舊看板）：P950
還沒回答的題：
- 選哪個（預設：甲）
使用者說過的話（摘要，原話在 /old/T901/item.json 的 said）：
- 定了：先做甲
- party：唱歌";
    assert_eq!(row(&p, "T901").about, full);
    let bare =
        "從舊看板搬來，舊代號 T902。這條沒有筆記。這段只給你看，不要寫進 PR、issue、程式碼與註解。
在舊看板原本：還沒開始";
    assert_eq!(row(&p, "T902").about, bare);
    // 認得出自己搬的，不會把 T90 認成 T902。
    assert!(is_ours(Some("T902"), Some(bare)));
    assert!(!is_ours(Some("T90"), Some(bare)));
    assert!(!is_ours(Some("T902"), Some("自己寫的")));
}

#[test]
fn wrong_arguments_stop_everything() {
    let b = board(&[
        json!({"id": "T901"}),
        json!({"id": "T902", "state": "done"}),
        json!({"id": "T903"}),
    ]);
    let mut k = known();
    k.moved.insert("T903".into(), moved(7, MovedNow::Open));
    let none = Want {
        no_repo: None,
        ..want()
    };
    let why = decide(&b, &k, &none).unwrap_err();
    assert!(why.contains("T901") && why.contains("--no-repo"), "{why}");
    let keep = Want {
        keep: ["T902", "T903", "T999"].map(String::from).into(),
        ..want()
    };
    assert_eq!(
        decide(&b, &k, &keep).unwrap_err(),
        "--keep 點的對不上：T902 在舊看板上已經做完了；T903 已經搬過了（工作 7）；看板上沒有 T999"
    );
    // 點名留下的不用寫專案。
    let keep = Want {
        keep: ["T901"].map(String::from).into(),
        no_repo: None,
        now: NOW,
    };
    k.moved.clear();
    let only = board(&[json!({"id": "T901"})]);
    assert_eq!(decide(&only, &k, &keep).unwrap().stays[0].2, Stay::Kept);
}

#[test]
fn a_kept_line_stays_and_the_ones_waiting_for_it_say_so() {
    let b = board(&[
        json!({"id": "T901", "blocked_by": ["T902"]}),
        json!({"id": "T902"}),
    ]);
    let keep = Want {
        keep: ["T902"].map(String::from).into(),
        ..want()
    };
    let p = decide(&b, &known(), &keep).unwrap();
    assert_eq!(stay(&p, "T902"), &Stay::Kept);
    assert_eq!(row(&p, "T901").still, ["T902"]);
    assert!(row(&p, "T901").after.is_empty());
}

/// 碼代表看過的那張表：表上的東西變了就變；搬到一半、過了十分鐘、多說一句話都不變。
#[test]
fn the_code_changes_only_with_the_table() {
    let lines = || {
        vec![
            json!({"id": "T901", "blocked_by": ["T902"], "state": "parked", "resume_at": "2026-12-09T10:00:00+08:00"}),
            json!({"id": "T902", "parent": "P900"}),
            json!({"id": "P900", "kind": "plan", "stream": "s", "title": "chore: 甲"}),
        ]
    };
    let base = plan(&lines(), &known()).code;
    assert_eq!(base.len(), 8);
    let same = |what: &str, b: Board, k: &Known, w: Want| {
        assert_eq!(decide(&b, k, &w).unwrap().code, base, "{what}");
    };
    let mut half = known();
    half.moved.insert("T902".into(), moved(7, MovedNow::Open));
    same("搬了一半", board(&lines()), &half, want());
    half.moved
        .insert("T902".into(), moved(7, MovedNow::Dropped));
    same("搬過去又放棄", board(&lines()), &half, want());
    let much_later = Want {
        now: NOW + 5 * HOUR,
        ..want()
    };
    same("日期在看過之後到了", board(&lines()), &known(), much_later);
    let mut talked = lines();
    talked[1]["said"] = json!([{"kind": "settled", "gist": "多說一句"}]);
    same("多說一句話", board(&talked), &known(), want());

    let edits: Vec<(&str, usize, &str, Json)> = vec![
        ("標題", 1, "title", json!("topic(x): 換了")),
        ("種類", 1, "kind", json!("plan")),
        ("專案", 1, "repo", json!("shop")),
        ("放哪", 1, "state", json!("active")),
        ("日期", 0, "resume_at", json!("2026-12-10T10:00:00+08:00")),
        ("等誰", 0, "blocked_by", json!([])),
        ("主線", 2, "title", json!("chore: 乙")),
        ("被人拿走", 1, "owner", json!({"s": 1})),
    ];
    for (what, at, key, value) in edits {
        let mut l = lines();
        l[at][key] = value;
        assert_ne!(plan(&l, &known()).code, base, "{what}");
    }
    let mut other = want();
    other.keep.insert("P900".into());
    let kept = decide(&board(&lines()), &known(), &other).unwrap();
    assert_ne!(kept.code, base, "點名留下的");
}

#[test]
fn a_line_already_moved_is_not_listed_again() {
    let mut k = known();
    k.moved.insert("T901".into(), moved(7, MovedNow::Open));
    k.moved.insert("T902".into(), moved(8, MovedNow::Half));
    k.moved.insert(
        "T903".into(),
        Moved {
            ours: false,
            ..moved(9, MovedNow::Open)
        },
    );
    // 搬過之後又有人在舊看板拿起來做：也不列進「不搬」。
    k.moved.insert("T904".into(), moved(10, MovedNow::Open));
    let p = plan(
        &[
            json!({"id": "T901"}),
            json!({"id": "T902"}),
            json!({"id": "T903"}),
            json!({"id": "T904", "owner": {"s": 1}}),
        ],
        &k,
    );
    let todo: Vec<&str> = (p.rows.iter().filter(|r| r.todo()))
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(todo, ["T902"]);
    let stays: Vec<(&str, &Stay)> = p.stays.iter().map(|(i, _, s)| (i.as_str(), s)).collect();
    assert_eq!(stays, [("T903", &Stay::ByHand(9))]);
}

/// `table_for` 寫死的表名都有真的步驟表檔。
#[test]
fn every_table_name_has_a_real_table() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tables");
    for (kind, trivial) in KINDS {
        let (name, _, work_type) = table_for(kind, trivial).unwrap();
        let exists = std::path::Path::new(dir)
            .join(format!("{name}.toml"))
            .is_file();
        assert!(exists, "{name}.toml 不在：table_for 寫錯了");
        // 表沒寫類型的（量測與文件共用一張）這裡一定要給，不然搬進來的那件在看板上沒有類型。
        let text = std::fs::read_to_string(format!("{dir}/{name}.toml")).unwrap();
        let written = foreman_core::table::parse(&text).unwrap().work_type;
        assert_ne!(written.is_some(), work_type.is_some(), "{kind} {name}");
    }
}

/// 指揮線那份讀不出來時不知道它收了沒：歸它管的跟著留下。
#[test]
fn a_line_under_an_unreadable_boss_stays() {
    let mut b = board(&[json!({"id": "T901", "commander": "P990"})]);
    b.broken.insert("P990".into(), "壞了".into());
    let p = decide(&b, &known(), &want()).unwrap();
    assert_eq!(stay(&p, "T901"), &Stay::Under("P990".into()));
}

/// 只開好、還沒移就斷掉，舊看板那條又被人拿走：這次補不了，要列出來，不能兩張表都沒有。
#[test]
fn a_half_moved_line_that_now_stays_is_still_listed() {
    let mut k = known();
    k.moved.insert("T901".into(), moved(7, MovedNow::Half));
    let p = plan(&[json!({"id": "T901", "owner": {"s": 1}})], &k);
    assert_eq!(stay(&p, "T901"), &Stay::Held);
}

/// 登記過主線：最上層那條的舊代號先、再來專案、再來最上層那條的名字；都對不到的不搬，分三種寫怎麼補，其他照搬。
/// 主線欄變了碼跟著變；最上層那條自己寫現在算哪條。一條都沒登記時照舊用標題（其他測試都是這種）。
#[test]
fn a_registered_mainline_is_found_by_old_code_then_project_then_name() {
    let lines = [
        json!({"id": "P900", "kind": "plan", "stream": "s", "title": "chore: 效能主線"}),
        json!({"id": "P800", "kind": "plan", "stream": "s", "title": "chore: 影像主線"}),
        json!({"id": "P700", "kind": "plan", "stream": "s", "title": "chore: 沒登記主線"}),
        json!({"id": "T901", "parent": "P900"}),
        json!({"id": "T902", "parent": "P800", "repo": "shop", "kind": "code", "state": "planned"}),
        json!({"id": "T903", "parent": "P800"}),
        json!({"id": "T904", "parent": "P700"}),
        json!({"id": "T905"}),
        json!({"id": "T906", "repo": "api"}),
    ];
    let mut k = known();
    project(&mut k, "api", None, passed());
    k.any_line = true;
    k.olds.insert("P900".into(), "vfa 主線".into());
    k.lines.insert("shop".into(), "店內主線".into());
    for name in ["vfa 主線", "店內主線", "影像主線"] {
        k.names.insert(name.into(), name.into());
    }
    let p = plan(&lines, &k);
    let stream = |id: &str| row(&p, id).stream.clone();
    assert_eq!(stream("T901").as_deref(), Some("vfa 主線"));
    // 專案對得到的先用專案，名字對得到的排在後面。
    assert_eq!(stream("T902").as_deref(), Some("店內主線"));
    assert_eq!(stream("T903").as_deref(), Some("影像主線"));
    assert!(row(&p, "T901").about.contains("原本的主線：P900 效能主線"));
    let no = |top: Option<(&str, &str)>, project: &str| Stay::NoMainline {
        top: top.map(|(c, n)| (c.to_string(), n.to_string())),
        project: project.to_string(),
    };
    assert_eq!(
        stay(&p, "T904"),
        &no(Some(("P700", "沒登記主線")), "不分專案")
    );
    assert_eq!(stay(&p, "T905"), &no(None, "不分專案"));
    assert_eq!(stay(&p, "T906"), &no(None, "api"));
    assert_eq!(stay(&p, "P900"), &Stay::MainlineIs(Some("vfa 主線".into())));
    assert_eq!(stay(&p, "P800"), &Stay::MainlineIs(Some("影像主線".into())));
    assert_eq!(stay(&p, "P700"), &Stay::MainlineIs(None));

    // 舊代號改指別條：主線欄變了，碼也變。
    let mut other = k.clone();
    other.olds.insert("P900".into(), "店內主線".into());
    let q = plan(&lines, &other);
    assert_eq!(row(&q, "T901").stream.as_deref(), Some("店內主線"));
    assert_ne!(p.code, q.code);
}
