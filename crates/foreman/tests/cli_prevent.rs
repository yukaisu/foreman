//! `foreman prevent`：帶使用者一次審完、從檔案送進來、代使用者記決定。
//!
//! 說明是寫給 AI 照做的，裡面的指令錯一個字就整段白談，所以每一道都代入樣本值真的跑。
//! 邊界：資料檔、指令是真的；沒有工人，控制程式沒開（指令自己寫）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod leftovers_common;
mod prevent_common;
mod store_common;

use foreman::store::prevent_rows::Evidence;
use foreman::store::read::Reader;
use foreman::store::{By, PreventWrite};
use prevent_common::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use store_common::no_lesson;

const EXE: &str = env!("CARGO_BIN_EXE_foreman");

fn cli_as(who: &str, db: &Path, args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(EXE)
        .arg("prevent")
        .args(args)
        .arg("--db")
        .arg(db)
        .env("FOREMAN_TEST_AS", who)
        .output()
        .unwrap();
    let all = [out.stdout, out.stderr].concat();
    (out.status.code(), String::from_utf8(all).unwrap())
}

fn cli(db: &Path, args: &[&str]) -> String {
    let (code, said) = cli_as("person", db, args);
    assert_eq!(code, Some(0), "{args:?}：{said}");
    said
}

fn item(db: &Path, id: i64) -> foreman::store::prevent_rows::ItemRow {
    let all = Reader::open(db).unwrap().prevent_items().unwrap();
    all.into_iter().find(|i| i.id == id).unwrap()
}

/// 一個有兩筆等決定、一件補不到的資料檔；步驟表都發布了。
fn filled(name: &str) -> PathBuf {
    let mut t = rig(name);
    t.publish(CODE);
    t.publish(&small());
    store_common::mark_checked(&t.db, "foreman");
    let items = ["測試拿秒數判斷", "手機版的字被切掉", "三", "四", "五"].map(seen);
    let [a, b, c, d, e] = items;
    t.done_with("第一件", vec![a, b, c]);
    t.done_with("第二件", vec![d, e]);
    t.done_with("第三件", vec![same(1, "又拿秒數判斷")]);
    let gone = t.open(FLOW, "匯出的欄名寫錯");
    t.drop_why(gone, "不做了");
    let ask = t.ticks(1)[0];
    t.drop_why(ask, "不要補");
    t.db.clone()
}

/// 拆出來、還在等決定的那一筆。
fn item_apart(db: &Path) -> String {
    let all = Reader::open(db).unwrap().prevent_items().unwrap();
    let one = all.iter().find(|i| i.state == "open").unwrap();
    one.id.to_string()
}

/// 說明裡的指令（反引號包著、從這支程式開始的），照出現的順序。
fn commands(said: &str) -> Vec<String> {
    let parts = said.split('`').skip(1).step_by(2);
    parts
        .filter(|c| c.starts_with(EXE))
        .map(str::to_string)
        .collect()
}

/// 貼到新對話的那句印得出整區每一筆與怎麼帶；裡面每一道指令，編輯器裡的 AI 都跑得成。
#[test]
fn discuss_prints_everything_and_its_commands_run() {
    let db = filled("cli-discuss");
    let said = cli(&db, &["discuss"]);
    for want in [
        "等他決定的 5 筆",
        "2 次  測試拿秒數判斷",
        "手機版的字被切掉",
        "這次發生了什麼：",
        "以後哪裡會再犯：",
        "PR #562",
        "沒補答到的 1 件：",
        "匯出的欄名寫錯",
    ] {
        assert!(said.contains(want), "少了「{want}」：\n{said}");
    }
    let all = commands(&said);
    assert!(all.len() >= 10, "{all:?}");
    let seen_of = |db: &Path, id: i64| item(db, id).seen[0].id.to_string();
    let mut subs = Vec::new();
    // 併進、拆開先跑，後面每一道決定各用一筆還沒決定的。
    let mut next = [2, 3, 4, 5].into_iter();
    for c in &all {
        let sub = c.split(" prevent ").nth(1).unwrap();
        let sub = sub
            .split(' ')
            .find(|w| !w.starts_with("--") && !w.contains('/'))
            .unwrap();
        let mut run = c
            .replace("他的原話", "照你說的")
            .replace("那一句", "沒跑過就寫沒跑過。");
        run = run
            .replace("為什麼", "之後會整批換掉")
            .replace("<專案>", "foreman");
        run = run.replace("<工作編號>", "4");
        run = match sub {
            // 先教的是兩筆都在等的；後面那道併進決定過的，要附原話。用到時第 2 筆已經決定了。
            "merge" if run.contains("<決定過的筆號>") => run
                .replace("<決定過的筆號>", "2")
                .replace("<筆號>", &item_apart(&db)),
            "merge" => run.replacen("<筆號>", "1", 1).replacen("<筆號>", "2", 1),
            "split" => run.replace("<那一次的編號>", &seen_of(&db, 2)),
            "back" => run.replace("<筆號>", "5"),
            "decide" => run.replace("<筆號>", &next.next().unwrap().to_string()),
            _ => run,
        };
        let out = Command::new("sh")
            .args(["-c", &run])
            .env("FOREMAN_TEST_AS", "editor")
            .output()
            .unwrap();
        let told = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        // 再補答之後那件不在框裡了，「不用補」要等它又補不到；其他都要照做。
        if sub == "waive" {
            assert!(told.contains("不在「沒補答到」裡"), "{run}：{told}");
        } else {
            assert_eq!(out.status.code(), Some(0), "{run}：{told}");
        }
        subs.push(sub.to_string());
    }
    for want in ["merge", "split", "decide", "back", "again", "waive", "list"] {
        assert!(subs.iter().any(|s| s == want), "說明沒教 {want}：{subs:?}");
    }
}

/// 誰能記決定：編輯器裡的 AI 要附使用者的原話，附了的寫得出是 AI 代記的；工作裡的 AI 一律不收。
#[test]
fn only_with_the_users_words() {
    let db = filled("cli-who");
    let no = ["decide", "1", "--no", "之後會整批換掉"];
    let (code, told) = cli_as("editor", &db, &no);
    assert_eq!(code, Some(1), "{told}");
    assert!(told.contains("--said"), "{told}");
    assert_eq!(item(&db, 1).state, "open", "代記決定沒附原話不收");
    let with = [&no[..], &["--said", "秒數那個不要"]].concat();
    let (code, told) = cli_as("editor", &db, &with);
    assert_eq!(code, Some(0), "{told}");
    let done = item(&db, 1);
    assert_eq!(
        (done.by_editor, done.said.as_deref()),
        (true, Some("秒數那個不要"))
    );
    assert!(cli(&db, &["list", "--decided"]).contains("AI 代你記的"));
    // 你本人下的不用附。
    cli(&db, &["decide", "2", "--no", "之後會整批換掉"]);
    assert!(!item(&db, 2).by_editor);
    let writes: [&[&str]; 6] = [
        &["decide", "3", "--check", "--said", "好"],
        &["back", "1", "--said", "好"],
        &["merge", "3", "--into", "4"],
        &["again", "4"],
        &["waive", "4", "--said", "好"],
        &["add", "--file", "/dev/null"],
    ];
    for args in writes {
        let (code, told) = cli_as("job", &db, args);
        assert_ne!(code, Some(0), "工作裡的 AI 不收：{args:?} {told}");
    }
    assert_eq!(item(&db, 3).state, "open");
    // 只看的誰都行。
    assert_eq!(cli_as("job", &db, &["show", "3"]).0, Some(0));
}

fn write(dir: &Path, name: &str, v: &Value) -> String {
    let path = dir.join(name);
    std::fs::write(&path, v.to_string()).unwrap();
    path.display().to_string()
}

/// 舊看板送進同一區：收下後寫得出是舊看板哪條線；同一份送第二次不會多；欄位少一樣就整份不收，說是哪一筆缺什麼。
#[test]
fn old_board_lines_come_in_once() {
    let t = rig("cli-add");
    let (dir, db) = (t.dir.clone(), t.db.clone());
    drop(t);
    let one = |title: &str, from: &str| {
        json!({"project": "foreman", "title": title, "happened": "砍掉工人的測試規定 2 秒內要結束，機器忙就紅",
            "evidence": ["舊看板 C987 的收線紀錄", "https://github.com/o/p/pull/500"],
            "again": "任何新寫的測試，只要用幾秒內要做完來判對錯", "make": "check",
            "proposal": "測試檔裡出現拿秒數比大小的寫法就紅", "scope": "project", "from": from, "at": "2026-12-22"})
    };
    let file = write(
        &dir,
        "two.json",
        &json!([one("測試拿秒數判斷", "C987"), one("字被切掉", "c962")]),
    );
    let said = cli(&db, &["add", "--file", &file]);
    assert_eq!(said.matches("收下了，等使用者決定").count(), 2, "{said}");
    let shown = cli(&db, &["show", "1"]);
    assert!(
        shown.contains("舊看板 C987") && shown.contains("12/22"),
        "{shown}"
    );
    let again = cli(&db, &["add", "--file", &file]);
    assert_eq!(again.matches("已經有了，次數不變").count(), 2, "{again}");
    assert_eq!(
        (item(&db, 1).times(), item(&db, 2).seen[0].from.as_deref()),
        (1, Some("C962"))
    );
    // 畫面拿到的也是這個編號。
    let page = foreman::web::data::panel(
        &Reader::open(&db).unwrap(),
        foreman::web::source::Ask::Prevent,
        0,
    );
    let page = page.unwrap_or_else(|_| panic!("那一頁拿不到"));
    let codes: Vec<&Value> = (page["prevent"]["items"].as_array().unwrap().iter())
        .map(|i| &i["seen"][0]["from"])
        .collect();
    assert!(codes.contains(&&json!("C987")), "{codes:?}");
    // 同一條線、別的錯：另外一筆；寫了是同一種的併進去。
    let mut same = one("又拿秒數判斷", "C1000");
    same["same_as"] = json!(1);
    let file = write(&dir, "same.json", &json!([same]));
    assert!(cli(&db, &["add", "--file", &file]).contains("併進同一種的那一筆"));
    assert_eq!(item(&db, 1).times(), 2);
    for key in [
        "project", "title", "happened", "evidence", "again", "make", "proposal", "scope",
    ] {
        let mut bad = one("新的一種", "C1001");
        bad.as_object_mut().unwrap().remove(key);
        let file = write(&dir, "bad.json", &json!([one("好的那筆", "C1002"), bad]));
        let (code, told) = cli_as("person", &db, &["add", "--file", &file]);
        assert_eq!(code, Some(1), "{key}：{told}");
        assert!(
            told.contains("第 2 筆") && told.contains(key),
            "{key}：{told}"
        );
        assert_eq!(
            Reader::open(&db).unwrap().prevent_items().unwrap().len(),
            2,
            "{key}：整份不收"
        );
    }
    // 規則的建議太長：跟工作裡的 AI 交的同一套查。
    let mut long = one("新的一種", "C1003");
    long["make"] = json!("rule");
    long["proposal"] = json!("規則".repeat(120));
    let file = write(&dir, "long.json", &json!([long]));
    let (code, told) = cli_as("person", &db, &["add", "--file", &file]);
    assert!(code == Some(1) && told.contains("最多 200 字"), "{told}");
}

/// 第一批三件：送進空的資料檔後三筆都列得出來。
#[test]
fn first_three_come_in() {
    let t = rig("cli-first");
    let db = t.db.clone();
    drop(t);
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/prevent/first-three.json"
    );
    cli(&db, &["add", "--file", file]);
    let said = cli(&db, &["list"]);
    for want in ["自動檢查要怎麼寫才算數", "時好時壞", "CI 跑不了的測試"] {
        assert!(said.contains(want), "少了「{want}」：{said}");
    }
    let items = Reader::open(&db).unwrap().prevent_items().unwrap();
    assert_eq!(items.len(), 3);
    assert!(items.iter().all(|i| i.state == "open"));
}

/// 參數打錯：印用法、結束碼 2，什麼都沒寫。
#[test]
fn wrong_arguments_exit_2() {
    let t = rig("cli-args");
    let act = |what| {
        t.h.prevent(foreman::store::PreventAct {
            what,
            said: None,
            by: By::Cli,
            editor: false,
        })
    };
    assert!(act(PreventWrite::Split { seen: 1 }).is_err());
    let db = t.db.clone();
    drop(t);
    let rows: [&[&str]; 9] = [
        &[],
        &["what"],
        &["decide", "1"],
        &["decide", "x", "--check"],
        &["decide", "1", "--check", "--no", "a"],
        &["decide", "1", "--rule", "一句"],
        &["merge", "1"],
        &["add"],
        &["list", "--file", "a"],
    ];
    for args in rows {
        let (code, told) = cli_as("person", &db, args);
        assert_eq!(code, Some(2), "{args:?}：{told}");
        assert!(told.contains("用法"), "{args:?}");
    }
}

/// 給這件一個給人看的編號（這幾支測試沒接舊看板，本來沒有）。
fn number(db: &Path, job: i64, num: i64) {
    let conn = rusqlite::Connection::open(db).unwrap();
    let sql = "INSERT INTO job_codes (job_id, letter, num) VALUES (?1, 'C', ?2)";
    conn.execute(sql, [job, num]).unwrap();
}

/// 證據指到的工作寫編號：產出資料夾用編號取名，寫內部的數字使用者找不到那個資料夾。
#[test]
fn evidence_names_jobs_by_code() {
    let t = rig("cli-evidence");
    t.publish(CODE);
    let mut one = seen("測試拿秒數判斷");
    one.evidence = vec![Evidence::Setback {
        job: 1,
        say: "退回一次".to_string(),
    }];
    let job = t.done_with("第一件", vec![one]);
    number(&t.db, job, 902);
    let said = cli(&t.db, &["show", "1"]);
    assert!(said.contains("退回一次（工作 C902 途中出過的）"), "{said}");
}

/// `job show` 印得出那件答了什麼、答「沒有」的理由、還沒答到走到哪；沒走到要答的一行都不多。
#[test]
fn job_show_says_what_was_answered() {
    let mut t = rig("cli-show");
    let show = |db: &Path, job: i64| {
        let mut c = Command::new(EXE);
        c.args(["job", "show", &job.to_string(), "--db"]).arg(db);
        let out = c.output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        let all = String::from_utf8(out.stdout).unwrap();
        let ours = all.lines().filter(|l| l.contains("以後怎麼防"));
        ours.map(str::to_string).collect::<Vec<_>>().join("\n")
    };
    let told = t.done_with("第一件", vec![seen("測試拿秒數判斷")]);
    assert_eq!(
        show(&t.db, told),
        "以後怎麼防：避免再犯第 1 筆「測試拿秒數判斷」"
    );
    let none = t.open(FLOW, "第二件");
    t.to_handoff(none);
    t.hand_over_lesson(none, no_lesson());
    let why = t.reader().prevent_answer(none).unwrap().unwrap().none_why;
    assert_eq!(
        show(&t.db, none),
        format!("以後怎麼防：沒有要防的：{}", why.unwrap())
    );
    let going = t.open(FLOW, "還在做");
    assert_eq!(show(&t.db, going), "");
    t.drop_why(going, "不做了");
    assert_eq!(
        show(&t.db, going),
        "以後怎麼防：還沒答到（排著，背景會補問）"
    );
    let ask = t.ticks(1)[0];
    assert_eq!(
        show(&t.db, going),
        format!("以後怎麼防：還沒答到（背景在補問：工作 {ask}）")
    );
    number(&t.db, ask, 901);
    assert_eq!(
        show(&t.db, going),
        "以後怎麼防：還沒答到（背景在補問：工作 C901）"
    );
    t.drop_why(ask, "不要補");
    assert!(show(&t.db, going).starts_with("以後怎麼防：還沒答到（背景補不到，等使用者決定"));
    // 不在「沒補答到」裡的不收，回話寫編號。
    let refused = t.act(PreventWrite::Waive { job: ask }).unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("工作 C901 現在不在「沒補答到」裡"),
        "{refused}"
    );
    t.act(PreventWrite::Waive { job: going }).unwrap();
    assert_eq!(show(&t.db, going), "以後怎麼防：使用者說不用補答");
}

/// 做成檢查認不出主線：指令印出 `discuss.md` 叫 AI 等的那句與 `--mainline`，加了就開得成。
#[test]
fn no_mainline_says_how_to_pick_one() {
    let db = {
        let t = rig("cli-no-mainline");
        t.publish(CODE);
        t.publish(&small());
        store_common::mark_checked(&t.db, "foreman");
        t.done_with("第一件", vec![seen("測試拿秒數判斷")]);
        let words = |s: &str| foreman::store::Words::new(s).unwrap();
        let act = foreman::store::MainlineSet {
            name: words("丙線"),
            projects: Vec::new(),
            olds: Vec::new(),
        };
        t.h.set_mainline(act).unwrap();
        t.db
    };
    let id = item_apart(&db);
    let (code, said) = cli_as("person", &db, &["decide", &id, "--check"]);
    assert_eq!(code, Some(1), "{said}");
    let discuss = include_str!("../src/cmd_prevent/discuss.md");
    assert!(discuss.contains("印「認不出主線」"), "說明改了，這裡跟著改");
    for want in ["認不出主線", "--mainline <主線>", "foreman mainline set"] {
        assert!(said.contains(want), "{want}：{said}");
    }
    let n: i64 = id.parse().unwrap();
    assert_eq!(item(&db, n).state, "open", "那筆不動");
    cli(&db, &["decide", &id, "--check", "--mainline", "丙線"]);
    assert_eq!(item(&db, n).state, "job", "指定主線就開得成");
}
