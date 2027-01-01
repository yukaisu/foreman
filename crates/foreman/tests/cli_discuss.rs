//! `foreman job discuss`：首頁複製的那句，新對話的 AI 照它印的帶使用者談。
//!
//! 說明是寫給 AI 照做的，裡面的指令錯一個字就整段白談，所以每一道都代入樣本值真的跑。
//! 邊界：資料檔、指令是真的；沒有工人。保護不到：AI 照著談得順不順。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod flow_common;
mod leftovers_common;
mod store_common;
mod web_common;

use foreman::store::said::{Gave, Said, SaidLeftover, SaidOption, SaidQuestion};
use foreman::store::{Act, Actor, By, JobId, Move, NewJob, SettleAct, SettleHow, Shelf};
use foreman_core::decide::Event;

use leftovers_common::*;
use std::path::Path;
use std::process::{Command, Output};
use store_common::{drop_job, move_to, passed};
use web_common::{repo, section, table, ticked};

const EXE: &str = env!("CARGO_BIN_EXE_foreman");

fn cli(db: &Path, args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(EXE)
        .args(args)
        .arg("--db")
        .arg(db)
        .output()
        .unwrap();
    let all = [out.stdout, out.stderr].concat();
    (out.status.code(), String::from_utf8(all).unwrap())
}

fn discuss(db: &Path, args: &[&str]) -> String {
    let (code, said) = cli(db, &[&["job", "discuss"], args].concat());
    assert_eq!(code, Some(0), "{said}");
    said
}

/// 說明裡的指令（反引號包著、從這支程式開始的），照出現的順序。
fn commands(said: &str) -> Vec<String> {
    let parts = said.split('`').skip(1).step_by(2);
    let all: Vec<String> = (parts.filter(|c| c.starts_with(EXE)))
        .map(str::to_string)
        .collect();
    assert!(!all.is_empty(), "一道指令都沒有：{said}");
    all
}

/// `… job --db X settle 3 …` 的 `settle`。
fn sub(command: &str) -> &str {
    let rest = command.split(" job ").nth(1).unwrap();
    let rest = rest
        .strip_prefix("--db ")
        .map_or(rest, |r| r.split_once(' ').unwrap().1);
    rest.split(' ').next().unwrap()
}

fn sh(command: &str) -> Output {
    Command::new("sh").args(["-c", command]).output().unwrap()
}

/// 兩份說明裡每一道指令都跑得成；會改資料的，README 寫編輯器裡的 AI 下得了。
#[test]
fn every_command_in_the_script_runs() {
    let t = t("discuss-runs");
    // 專案名要引號包得住：有空白的一樣跑得成。
    let mut project = project();
    project.name = "找書 新版".to_string();
    t.h.set_project(project, By::Cli).unwrap();
    store_common::mark_checked(&t.db, "找書 新版");
    let one = |what: &str| SaidLeftover {
        block: Some("配置頁".to_string()),
        block_why: Some("同一頁".to_string()),
        ..item(what, "you")
    };
    let names = ["做完的", "不做的", "開工作的", "拿出去的", "留著的"];
    let job = t.busy_in("找書 新版");
    t.gave(job, 1, names.map(one));
    let db = t.db.clone();
    drop(t);
    for name in ["small-fix", "code-change"] {
        let path = repo().join(format!("tables/{name}.toml"));
        let path = path.to_str().unwrap();
        let (code, said) = cli(&db, &["table", "publish", path, "--why", "測試"]);
        assert_eq!(code, Some(0), "{said}");
    }

    let readme = std::fs::read_to_string(repo().join("README.md")).unwrap();
    let who = table(
        &section(&readme, "### 誰下的指令收不收"),
        "| 指令 | 你本人 | 編輯器裡的 AI | 工作裡的 AI |",
    );
    let editor_may = |name: &str| {
        let row = who
            .rows
            .iter()
            .find(|r| ticked(&r[0]).iter().any(|c| c == name));
        row.map(|r| r[2] == "收")
    };
    let mut item = 0;
    let mut subs = Vec::new();
    for said in [discuss(&db, &["1"]), discuss(&db, &["--job", "1"])] {
        for c in commands(&said) {
            let name = sub(&c).to_string();
            if c.contains("<件號>") {
                item += 1;
            }
            // 開好的第一件小修，拿來登記「變成哪件工作」。
            if c.contains("<新工作編號>") {
                assert!(sh(&small_fix(&said)).status.success());
            }
            let filled = c
                .replace("<件號>", &item.to_string())
                .replace("<編號>", "1")
                .replace("<新工作編號>", "2")
                .replace("<true 或 false>", "true");
            assert!(!filled.contains('<'), "還有沒代入的：{filled}");
            assert!(filled.contains(&db.display().to_string()), "沒帶 --db：{c}");
            let out = Command::new("sh")
                .args(["-c", &filled])
                .env("FOREMAN_TEST_AS", "editor")
                .output()
                .unwrap();
            assert!(out.status.success(), "跑不成：{filled}\n{out:?}");
            let reads = ["show", "blocks"].contains(&name.as_str());
            let may = editor_may(&format!("job {name}"));
            assert_eq!(may, (!reads).then_some(true), "job {name}");
            subs.push(name);
        }
    }
    for want in ["show", "settle", "split", "new", "talk", "blocks"] {
        assert!(subs.iter().any(|s| s == want), "說明裡沒有 job {want}");
    }
    assert_eq!(item, 4, "每種登記各用掉一件");
}

fn small_fix(said: &str) -> String {
    let all = commands(said);
    let found = all.iter().find(|c| c.contains("new small-fix"));
    found.unwrap().clone()
}

/// 沒帶 `--db` 的，說明裡的指令也不帶：讀的都是平常那份資料檔。
#[test]
fn without_db_the_commands_do_not_carry_it() {
    let t = t("discuss-default");
    t.left(vec![item("甲", "you")]);
    let home = t.dir.join("xdg");
    std::fs::create_dir_all(home.join("foreman")).unwrap();
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let to = home.join("foreman/foreman.db");
    conn.execute("VACUUM INTO ?1", [to.to_str().unwrap()])
        .unwrap();
    let out = Command::new(EXE)
        .args(["job", "discuss", "1"])
        .env("XDG_DATA_HOME", &home)
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(said.contains("要你決定：甲"), "{said}");
    assert!(
        commands(&said).iter().all(|c| !c.contains("--db")),
        "{said}"
    );
}

/// 一塊裡混了別件的事，那件的結論還沒收掉：寫先不談，其他的照談。
#[test]
fn an_item_whose_conclusion_is_not_closed_waits() {
    let t = t("discuss-conclusion");
    t.left(vec![item("甲", "you")]);
    let see = "[[step]]\nid = \"see\"\nkind = \"gate\"\ntitle = \"看結論\"\nask = \"conclusion\"\nreject_to = \"handoff\"\n";
    let table = WRAP
        .replace("format = 7", "format = 17")
        .replace("[\"leftovers\"]", "[\"handoff\", \"leftovers\"]")
        .replace(
            "[[step]]\nid = \"wrap-up\"",
            &format!("{see}[[step]]\nid = \"wrap-up\""),
        );
    let project = "foreman".to_string();
    let snapshot = store_common::snapshot_of(&table, "做一件事");
    let new = store_common::new_job("還沒收掉的");
    let opening = foreman::store::Opening::StartNow;
    let given = Default::default();
    let job = NewJob {
        project,
        snapshot,
        opening,
        given,
        ..new
    };
    let job = t.h.open_job(job).unwrap();
    let joined = SaidLeftover {
        join_block: Some(1),
        block_why: Some("一起看".to_string()),
        ..item("乙", "you")
    };
    let gave = Gave {
        texts: vec![("handoff".to_string(), "先不換。".to_string())],
        leftovers: Some(vec![joined]),
        prevent: Some(Box::new(store_common::no_lesson())),
        ..Gave::default()
    };
    let act = Act::new(job, passed(1, None), Actor::Program);
    let said = Some(Said::Gave(gave));
    t.h.apply(Act { said, ..act }).unwrap();

    let said = discuss(&t.db, &["1"]);
    let now = |what: &str| {
        let rest = said.split_once(what).unwrap().1;
        rest.split("現在：").nth(1).unwrap().lines().next().unwrap()
    };
    assert_eq!(now("甲"), "要他決定", "{said}");
    let want = format!("工作 {job} 的結論還沒收掉，先不談");
    assert_eq!(now("乙"), want, "{said}");
}

/// 每一件都寫現在停在哪：要他決定、等他按、在做、放棄了、移走了、有結果了，AI 才分得出哪幾件要談。
#[test]
fn every_item_says_where_it_stands() {
    let mut t = t("discuss-now");
    let fixed = |t: &mut T, what: &str| -> (i64, JobId) {
        t.soon(&[what]);
        let job = *t.ticks(2).first().unwrap();
        (t.reader().blocks(None).unwrap().last().unwrap().id, job)
    };
    let (start, job) = fixed(&mut t, "停在開始");
    t.written(job);
    let (gone, job) = fixed(&mut t, "放棄了");
    t.written(job);
    let seen = t.row(job).version;
    drop_job(&t.h, job, "改別的做法。", Actor::Cli { seen }).unwrap();
    let (away, job) = fixed(&mut t, "移走了");
    t.written(job);
    move_to(&t.h, job, Move::To(Shelf::Paused), Actor::Program).unwrap();
    let (back, job) = fixed(&mut t, "拉回來的");
    t.written(job);
    move_to(&t.h, job, Move::To(Shelf::Paused), Actor::Program).unwrap();
    move_to(&t.h, job, Move::To(Shelf::ThisWeek), Actor::Program).unwrap();
    let (asked, job) = fixed(&mut t, "原因是問句");
    t.written(job);
    let seen = t.row(job).version;
    drop_job(&t.h, job, "真的嗎？", Actor::Cli { seen }).unwrap();
    let (into, job) = fixed(&mut t, "併掉的");
    t.written(job);
    move_to(&t.h, job, Move::MergeInto { into: 1 }, Actor::Program).unwrap();
    t.left(vec![item("還沒決定的", "you")]);
    let undecided = t.reader().blocks(None).unwrap().last().unwrap().id;
    let new = store_common::new_job("還沒決定的那件");
    let project = "foreman".to_string();
    let id = t.h.open_job(NewJob { project, ..new }).unwrap();
    let act = SettleAct {
        item: undecided,
        how: SettleHow::Job { id },
        said: None,
        by: By::Cli,
    };
    t.h.settle(act).unwrap();
    let (broken, job) = fixed(&mut t, "出錯");
    let failed = Event::Failed {
        run: 1,
        reason: "不過".to_string(),
    };
    t.h.apply(Act::new(job, failed, Actor::Program)).unwrap();
    let (asks, job) = fixed(&mut t, "問一題");
    ask(&t, job);
    let (busy, _) = fixed(&mut t, "在做");
    t.publish(&SMALL.replace("ask = \"confirm_start\"", "ask = \"merge\""));
    let (merge, job) = fixed(&mut t, "等合併");
    t.written(job);
    t.publish(&SMALL.replace("ask = \"confirm_start\"", "ask = \"start\""));
    let (ready, job) = fixed(&mut t, "核准過等開始");
    t.written(job);
    t.left(vec![item("還沒談", "you"), item("談好了", "you")]);
    let last = t.reader().blocks(None).unwrap().last().unwrap().items[0].id;
    let how = SettleHow::Done {
        how: words("換好了"),
    };
    let act = SettleAct {
        item: last,
        how,
        said: None,
        by: By::Cli,
    };
    t.h.settle(act).unwrap();

    let now = |item: i64| {
        let said = discuss(&t.db, &[&item.to_string()]);
        let line = said.lines().find(|l| l.trim().starts_with("現在："));
        line.unwrap().trim().to_string()
    };
    for (item, want) in [
        (start, "停在〔開始〕"),
        (busy, "AI 在做，不用跟他談"),
        (gone, "放棄了：改別的做法。要他決定"),
        (
            away,
            "移到「暫停」了，不用跟他談；要接著做就請他按〔繼續〕、再按〔開始〕",
        ),
        (back, "還沒按〔開始〕，請他在首頁按"),
        (into, "併進工作 1 了"),
        (asked, "放棄了：真的嗎？要他決定"),
        (ready, "停下來等他在首頁按"),
        (undecided, "還沒決定哪週做，請他在首頁"),
        (broken, "出錯停住"),
        (asks, "有題目等他在首頁答"),
        (merge, "修好了，等他在首頁按〔合併〕"),
        (last - 1, "要他決定"),
        (last, "已經有結果"),
    ] {
        let said = now(item);
        assert!(said.contains(want), "第 {item} 件要寫「{want}」：{said}");
    }
    let over = discuss(&t.db, &[&last.to_string()]);
    assert!(over.starts_with("這一塊都有結果了"), "{over}");
    assert!(!discuss(&t.db, &[&start.to_string()]).contains("都有結果了"));

    // 放棄了的登記得掉，還在走的登記不了：說明就是這樣分的。
    let db = t.db.clone();
    drop(t);
    let settle = |item: i64| cli(&db, &["job", "settle", &item.to_string(), "--drop", "不做"]);
    assert_eq!(settle(gone).0, Some(0));
    assert_eq!(settle(start).0, Some(1));
}

fn ask(t: &T, job: JobId) {
    let option = |key: &str| SaidOption {
        key: key.to_string(),
        text: key.to_string(),
        outcome: "看得到".to_string(),
        recommended: key == "a",
        goes: None,
    };
    let question = SaidQuestion {
        text: "用哪一種".to_string(),
        context: None,
        options: vec![option("a"), option("b")],
        default: "a".to_string(),
        due_hours: 4,
        undoable: false,
        needs_you: None,
        why: None,
        redo: None,
    };
    let gave = Gave {
        lines: vec![("asks".to_string(), serde_json::json!("用哪一種"))],
        questions: vec![question],
        ..Gave::default()
    };
    t.h.apply(Act {
        said: Some(Said::Gave(gave)),
        ..Act::new(job, Event::Asked { run: 1, count: 1 }, Actor::Program)
    })
    .unwrap();
}

/// 談一件剛做完的：做出了、原本想做、交接全文都印得出來，沒寫的寫「沒寫」；全文裡的控制字元不帶出來。
#[test]
fn a_finished_job_prints_what_the_handoff_said() {
    let t = t("discuss-job");
    let job = t.busy_in("foreman");
    let line = |name: &str, text: &str| (name.to_string(), serde_json::json!(text));
    let gave = Gave {
        lines: vec![
            line("delivered", "清單照區域排"),
            line("intended", "找得到櫃位"),
        ],
        texts: vec![(
            "handoff".to_string(),
            "## 做了什麼\n  - 手機\u{1b}[31m沒試".to_string(),
        )],
        leftovers: Some(Vec::new()),
        prevent: Some(Box::new(store_common::no_lesson())),
        ..Gave::default()
    };
    t.h.apply(Act {
        said: Some(Said::Gave(gave)),
        ..Act::new(job, passed(1, None), Actor::Program)
    })
    .unwrap();
    let said = discuss(&t.db, &["--job", &job.to_string()]);
    for want in [
        "做出了：清單照區域排",
        "原本想做：找得到櫃位",
        "  ## 做了什麼\n    - 手機",
        "工作 1「改存檔失敗的提示」",
    ] {
        assert!(said.contains(want), "少了「{want}」：{said}");
    }
    assert!(!said.contains('\u{1b}'), "{said:?}");
    let bare = t.wrapped(&[]);
    let said = discuss(&t.db, &["--job", &bare.to_string()]);
    assert!(
        said.contains("做出了：沒寫") && said.contains("交接全文：沒寫"),
        "{said}"
    );
}

/// 沒有那一塊、沒有那件、參數不對：講清楚，不印說明。
#[test]
fn wrong_numbers_are_refused() {
    let t = t("discuss-wrong");
    t.left(vec![item("甲", "you")]);
    for (args, code, want) in [
        (&["9"][..], 1, "沒有第 9 塊"),
        (&["--job", "9"], 1, "工作 9 不存在"),
        (&[], 2, "兩個選一個"),
        (&["1", "--job", "1"], 2, "兩個選一個"),
    ] {
        let (got, said) = cli(&t.db, &[&["job", "discuss"], args].concat());
        assert_eq!((got, said.contains(want)), (Some(code), true), "{said}");
        assert!(!said.contains("先看現況再開口"), "{said}");
    }
}
