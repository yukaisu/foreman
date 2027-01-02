//! 相關的剩事分成一塊：怎樣才放一起、併進舊的哪一塊、拿出來、記下談到哪、首頁的收尾那欄。
//!
//! 邊界：資料檔、指令、組首頁的那段是真的；沒有工人，AI 交的由測試直接送（起手在 `leftovers_common`）。
//! 保護不到：真的 AI 分得準不準。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod flow_common;
mod leftovers_common;
mod store_common;

use flow_common::{Answer, flow};
use foreman::store::said::{Gave, Said, SaidLeftover, SaidOption, SaidQuestion, StartCheck};
use foreman::store::{
    Act, Actor, Answer as Picked, AnswerHow, BlockRow, BlockWrite, Brief, By, JobId, QuestionWrite,
    SettleAct, SettleHow, StoreError, SwitchAct, SwitchHow, TakeBackAct,
};
use foreman::taipei::date;
use foreman_core::decide::Status;
use leftovers_common::*;
use std::process::Command;
use store_common::{NOW, passed};

const DAY: i64 = 24 * 60 * MINUTE;

/// 要使用者的一件，寫了塊名與為什麼。
fn grouped(what: &str, block: &str, why: &str) -> SaidLeftover {
    let some = |t: &str| (!t.is_empty()).then(|| t.to_string());
    SaidLeftover {
        block: some(block),
        block_why: some(why),
        ..item(what, "you")
    }
}

/// 要併進舊的第 `to` 塊。
fn joining(what: &str, to: i64, why: &str) -> SaidLeftover {
    SaidLeftover {
        join_block: Some(to),
        same_as: None,
        other_project: None,
        ..grouped(what, "", why)
    }
}

impl T {
    /// 還沒談完的塊：（塊號, 名字, 為什麼, 每件的內容）。
    fn live(&self) -> Vec<(i64, String, Option<String>, Vec<String>)> {
        let all = self.reader().blocks(None).unwrap().into_iter();
        all.map(|b| (b.id, b.name, b.why, whats(&b.items)))
            .collect()
    }

    fn names(&self) -> Vec<(i64, Vec<String>)> {
        self.live().into_iter().map(|(id, .., w)| (id, w)).collect()
    }

    fn one(&self, id: i64) -> BlockRow {
        self.reader().blocks(Some(id)).unwrap().remove(0)
    }

    fn settle(&self, item: i64, how: SettleHow) {
        let act = SettleAct {
            item,
            how,
            said: None,
            by: By::Cli,
        };
        self.h.settle(act).unwrap();
    }

    fn home(&self) -> serde_json::Value {
        foreman::web::data::home(&self.reader(), self.now).unwrap()
    }
}

fn cli(db: &std::path::Path, args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .arg("job")
        .args(args)
        .arg("--db")
        .arg(db)
        .output()
        .unwrap();
    (out.status.code(), String::from_utf8(out.stdout).unwrap())
}

fn whats(items: &[foreman::store::LeftoverRow]) -> Vec<String> {
    items.iter().map(|l| l.what.clone()).collect()
}

fn dropped(why: &str) -> SettleHow {
    SettleHow::Dropped { why: words(why) }
}

/// 同名、其中一件寫了為什麼的放一塊；塊名、為什麼照 AI 寫的。只有一件的自己一塊，塊名也用 AI 取的，沒取才用內容。
#[test]
fn same_name_with_a_reason_goes_together() {
    let t = t("blocks-together");
    t.left(vec![
        grouped("畫示意圖", "後台店內配置頁", ""),
        grouped("後台給誰用", "後台", "都是後台"),
        grouped("改兩句提示", " 後台店內配置頁\n", "都在改同一頁"),
        item("沒取塊名", "you"),
    ]);
    let why = Some("都在改同一頁".to_string());
    let both = vec!["畫示意圖".to_string(), "改兩句提示".to_string()];
    let alone = vec!["後台給誰用".to_string()];
    assert_eq!(
        t.live(),
        [
            (1, "後台店內配置頁".to_string(), why, both),
            (2, "後台".to_string(), None, alone),
            (
                3,
                "沒取塊名".to_string(),
                None,
                vec!["沒取塊名".to_string()]
            ),
        ]
    );
}

/// 同名但沒人寫為什麼：一件一塊。劃掉的也有自己的塊，拿回來就在那一塊。
#[test]
fn without_a_reason_they_stay_apart() {
    let t = t("blocks-apart");
    let gone = SaidLeftover {
        block: Some("後台".to_string()),
        ..item("過期的", "drop")
    };
    t.left(vec![
        grouped("甲", "後台", ""),
        grouped("乙", "後台", " "),
        gone,
    ]);
    let one = |id, what: &str| (id, vec![what.to_string()]);
    assert_eq!(t.names(), [one(1, "甲"), one(2, "乙")]);
    assert_eq!((t.one(1).name, t.one(2).name), ("甲".into(), "乙".into()));
    let back = TakeBackAct {
        item: 3,
        why: words("還沒過期"),
        by: By::Cli,
    };
    t.h.take_back(back).unwrap();
    assert_eq!(t.names(), [one(1, "甲"), one(2, "乙"), one(3, "過期的")]);
}

/// 併進舊塊：同專案、沒拿出來過、有寫為什麼才收；其他當新的一塊。
#[test]
fn joins_an_old_block_only_when_allowed() {
    let t = t("blocks-join");
    t.left(vec![item("甲", "you"), item("乙", "you")]);
    t.h.block(BlockWrite::Split { item: 2 }).unwrap();
    t.left(vec![
        joining("併得進", 1, "都要改同一頁"),
        joining("拿出來過的", 2, "都要改同一頁"),
        joining("沒寫為什麼", 1, ""),
        joining("沒有這塊", 99, "都要改同一頁"),
    ]);
    t.wrapped_in("別的", &[]);
    let job = t.busy_in("別的");
    t.gave(job, 1, vec![joining("別的專案", 1, "都要改同一頁")]);
    let one = |id, what: &str| (id, vec![what.to_string()]);
    assert_eq!(
        t.names(),
        [
            (1, vec!["甲".to_string(), "併得進".to_string()]),
            one(2, "乙"),
            one(3, "拿出來過的"),
            one(4, "沒寫為什麼"),
            one(5, "沒有這塊"),
            one(6, "別的專案"),
        ]
    );
    // 原本自己一塊的沒有理由，用併進來那件寫的；已經有的不被後來的蓋掉。
    assert_eq!(t.one(1).why.as_deref(), Some("都要改同一頁"));
    t.left(vec![joining("再併一件", 1, "另一個理由")]);
    assert_eq!(t.one(1).why.as_deref(), Some("都要改同一頁"));
    t.settle(8, dropped("不做"));
    let list = t.reader().blocks_to_join("foreman").unwrap();
    assert_eq!(
        list[0],
        (1, "甲（都要改同一頁）。裡面有：甲；併得進".to_string())
    );
    assert_eq!(
        list.iter().map(|b| b.0).collect::<Vec<_>>(),
        [1, 3, 4, 5],
        "拿出來的、別的專案的不列"
    );
}

/// 理由、塊名沒有一個看得懂的字，等於沒寫。
#[test]
fn marks_without_words_do_not_count() {
    let t = t("blocks-marks");
    t.left(vec![
        grouped("甲", "後台", "-"),
        grouped("乙", "後台", "…"),
        grouped("丙", "\u{200b}", "同一頁"),
        joining("丁", 1, "—"),
    ]);
    let names: Vec<_> = t.live().into_iter().map(|b| b.1).collect();
    assert_eq!(names, ["甲", "乙", "丙", "丁"]);
}

/// 升級來的塊名可能有換行（029 直接拿內容當塊名）：題目裡一塊還是一行。
#[test]
fn an_upgraded_name_stays_on_one_line_in_the_prompt() {
    let t = t("blocks-line");
    t.left(vec![item("甲", "you")]);
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    conn.execute("UPDATE blocks SET name = '甲' || char(10) || '第二行'", [])
        .unwrap();
    let list = t.reader().blocks_to_join("foreman").unwrap();
    assert_eq!(list, [(1, "甲 第二行。裡面有：甲".to_string())]);
}

/// 交接重做：新的一份可以併回前一份那一塊（談到哪還在），換掉的不印；只剩一件時拿出來不換塊號。
/// 重做前就變成工作的那件，新的一份不會再列，留在原本那塊。
#[test]
fn handing_over_again_can_keep_the_block() {
    let t = t("blocks-again");
    let other = t.busy_in("foreman");
    let job = t.busy_in("foreman");
    let gave = Gave {
        leftovers: Some(vec![item("甲", "you"), item("乙", "you")]),
        prevent: Some(Box::new(store_common::no_lesson())),
        ..Gave::default()
    };
    let failed = foreman_core::decide::Event::Failed {
        run: 1,
        reason: "不過".to_string(),
    };
    let said = Some(Said::Gave(gave));
    t.h.apply(Act {
        said,
        ..Act::new(job, failed, Actor::Program)
    })
    .unwrap();
    t.settle(2, SettleHow::Job { id: other });
    let note = words("先問法務");
    t.h.block(BlockWrite::Talk { block: 1, note }).unwrap();
    let Status::WaitingYou { run, .. } = t.status(job) else {
        panic!("{:?}", t.status(job))
    };
    let seen = t.row(job).version;
    store_common::send(
        &t.h,
        job,
        foreman_core::decide::Event::Retry { run },
        Actor::Web { seen },
    )
    .unwrap();
    let Status::Running { run, .. } = t.status(job) else {
        panic!("{:?}", t.status(job))
    };
    t.gave(job, run, vec![joining("甲改寫過", 1, "同一件")]);
    let one = |id, what: &str| (id, vec![what.to_string()]);
    assert_eq!(t.names(), [one(1, "甲改寫過"), one(2, "乙")]);
    assert_eq!(t.one(1).talk.unwrap().0, "先問法務");
    // 換掉的那件不收，那塊不受影響。
    let old = t.h.block(BlockWrite::Split { item: 1 }).unwrap_err();
    assert!(
        matches!(old, StoreError::BadLeftover { item: 1, .. }),
        "{old}"
    );
    assert!(!t.one(1).alone);
    let split = BlockWrite::Split { item: 3 };
    assert_eq!(t.h.block(split).unwrap().block, 1);
    // 變成的那件放棄了、使用者劃掉：還在那一塊，也列在最近劃掉的；重做時程式換掉的不列。
    let seen = t.row(other).version;
    store_common::drop_job(&t.h, other, "不做", Actor::Cli { seen }).unwrap();
    t.settle(2, dropped("不用做"));
    assert_eq!(whats(&t.one(2).items), ["乙"]);
    let gone = t.home()["wrap_up"]["dropped"].clone();
    assert_eq!(
        (gone.as_array().unwrap().len(), &gone[0]["what"]),
        (1, &"乙".into())
    );
    let why = words("還是要做");
    let back = TakeBackAct {
        item: 2,
        why,
        by: By::Cli,
    };
    t.h.take_back(back).unwrap();
    assert!(t.live().iter().any(|b| b.0 == 2));
}

/// 拿出來：自成一塊、不收新的；本來就自己一塊的不換塊號。
#[test]
fn splitting_moves_one_out_for_good() {
    let t = t("blocks-split");
    t.left(vec![
        grouped("甲", "一起", "同一頁"),
        grouped("乙", "一起", "同一頁"),
    ]);
    let done = t.h.block(BlockWrite::Split { item: 2 }).unwrap();
    assert_eq!((done.block, done.name.as_str()), (2, "乙"));
    assert_eq!(
        t.names(),
        [(1, vec!["甲".to_string()]), (2, vec!["乙".to_string()])]
    );
    assert_eq!((t.one(1).alone, t.one(2).alone), (false, true));
    assert_eq!(t.h.block(BlockWrite::Split { item: 1 }).unwrap().block, 1);
    assert!(t.one(1).alone);
    let none = t.h.block(BlockWrite::Split { item: 9 }).unwrap_err();
    assert_eq!(none, StoreError::NoSuchLeftover(9));
}

/// 談到哪只留最後一次；`job blocks` 不帶塊號列還沒談完的，帶了印每件的前因後果與建議。
#[test]
fn the_last_talk_replaces_the_one_before() {
    let mut t = t("blocks-talk");
    t.left(vec![
        grouped("甲", "一起", "同一頁"),
        grouped("乙", "一起", "同一頁"),
    ]);
    let note = words("先看示意圖");
    t.h.block(BlockWrite::Talk { block: 1, note }).unwrap();
    t.tick_after(MINUTE);
    t.h.block(BlockWrite::Talk {
        block: 1,
        note: words("甲照建議做，乙還沒談"),
    })
    .unwrap();
    assert_eq!(
        t.one(1).talk,
        Some(("甲照建議做，乙還沒談".to_string(), NOW + MINUTE))
    );
    let (_, list) = cli(&t.db, &["blocks"]);
    assert!(
        list.contains("1 一起（專案 foreman）：還有 2 件，2 件要你") && !list.contains("建議："),
        "{list}"
    );
    let (_, one) = cli(&t.db, &["blocks", "1"]);
    for want in [
        "放一起是因為：同一頁",
        "甲照建議做，乙還沒談",
        "工作 1「改存檔失敗的提示」剩下的",
        "為什麼：會看錯　建議：照畫面改",
    ] {
        assert!(one.contains(want), "少了「{want}」：{one}");
    }
    let (code, none) = cli(&t.db, &["blocks", "9"]);
    assert_eq!(
        (code, none.contains("沒有第 9 塊")),
        (Some(1), true),
        "{none}"
    );
    // 每件都有結果了就不列，帶塊號還看得到。
    t.settle(1, dropped("不做"));
    t.settle(2, dropped("不做"));
    assert!(cli(&t.db, &["blocks"]).1.contains("沒有還沒談完的"));
    assert!(cli(&t.db, &["blocks", "1"]).1.contains("劃掉了：甲"));
    // 寫的兩個指令：控制程式沒開著時自己寫。
    let db = t.db.clone();
    drop(t);
    let said = |args: &[&str], want: &str| {
        let (code, said) = cli(&db, args);
        assert_eq!((code, said.contains(want)), (Some(0), true), "{said}");
    };
    said(&["split", "1"], "「甲」自己是第 2 塊");
    said(&["talk", "2", "--note", "下週再說"], "第 2 塊「甲」談到哪");
    said(&["blocks", "2"], "上次談到（剛剛）：下週再說");
}

/// 時候沒到的開成小修、換日子換成另一件工作：還是同一塊，走完之前那塊一直在。
#[test]
fn putting_it_off_stays_in_the_block() {
    let mut t = t("blocks-later");
    let later = SaidLeftover {
        look_on: Some(date(NOW - DAY)),
        kind: "later".to_string(),
        ..grouped("改店名", "店名", "同一個名字")
    };
    t.left(vec![
        later,
        SaidLeftover {
            look_on: Some(date(NOW + DAY)),
            kind: "later".to_string(),
            ..grouped("改英文店名", "店名", "")
        },
    ]);
    assert_eq!(t.ticks(3).len(), 2);
    let job: JobId = t.one(1).items[0].became_job.clone().unwrap().0;
    let look_on = Some(date(NOW + 5 * DAY));
    let start_check = Some(StartCheck {
        go: false,
        why: "還沒上線".to_string(),
        look_on,
    });
    let texts = vec![("direction".to_string(), "改店名".to_string())];
    let said = Some(Said::Gave(Gave {
        texts,
        start_check,
        ..Gave::default()
    }));
    t.h.apply(Act {
        said,
        ..Act::new(job, passed(1, None), Actor::Program)
    })
    .unwrap();
    let b = t.one(1);
    assert_eq!(whats(&b.items), ["改店名", "改英文店名"]);
    let now = b.items[0].became_job.clone().unwrap().0;
    assert!(now > job && b.items[0].live, "{:?}", b.items[0]);
    assert_eq!(t.live().len(), 1);
}

/// 開成的小修停下來等人：算要你；走到收尾：整塊不列；放棄：等於又沒人處理，回來算要你，登記掉才不列。
#[test]
fn the_fix_decides_when_a_block_is_over() {
    let mut t = t("blocks-over");
    t.soon(&["改提示"]);
    t.soon(&["改顏色"]);
    let fixes = t.ticks(4);
    assert_eq!(fixes.len(), 2);
    let you = |t: &T, id| (t.one(id).items[0].live, t.one(id).items[0].you);
    t.written(fixes[0]);
    assert!(t.at_start(fixes[0]));
    assert_eq!(you(&t, 1), (true, true));
    assert_eq!(you(&t, 2), (true, false));
    // 已經變成小修的，帶人談的對話一樣要看得到前因後果與建議。
    let (_, said) = cli(&t.db, &["blocks", "1"]);
    assert!(
        said.contains("變成工作：改提示") && said.contains("為什麼：會看錯　建議：照畫面改"),
        "{said}"
    );
    t.start(fixes[0]);
    let Status::Running { run, .. } = t.status(fixes[0]) else {
        panic!("{:?}", t.status(fixes[0]));
    };
    t.give(fixes[0], run, &[("再下一件", "you")]);
    assert_eq!(you(&t, 1), (false, false));
    assert!(t.live().iter().all(|b| b.0 != 1), "{:?}", t.live());
    let seen = t.row(fixes[1]).version;
    store_common::drop_job(&t.h, fixes[1], "不做", Actor::Cli { seen }).unwrap();
    assert_eq!(you(&t, 2), (true, true));
    assert!(t.live().iter().any(|b| b.0 == 2));
    t.settle(2, dropped("不用改了"));
    assert!(t.live().iter().all(|b| b.0 != 2));
}

/// 停在收尾、程式已經自動開了小修，再換版退回交接重做：那件小修還在做，留在原本那塊。
#[test]
fn a_fix_already_opened_survives_a_redo() {
    let mut t = t("blocks-moveback");
    t.publish(WRAP);
    let over = t.wrapped(&[]);
    let job = t.left(vec![due("改提示", over), item("定版面", "you")]);
    assert_eq!(t.ticks(2).len(), 1);
    t.publish(&WRAP.replace("title = \"收尾\"\nask", "title = \"收尾了\"\nask"));
    let to = "handoff".to_string();
    let act = SwitchAct {
        job,
        to: 2,
        how: SwitchHow::MoveBack { to },
        why: words("重寫交接"),
        seen: t.row(job).version,
        by: By::Cli,
    };
    t.h.switch_table(act).unwrap();
    let Status::Running { run, .. } = t.status(job) else {
        panic!("{:?}", t.status(job))
    };
    t.gave(job, run, vec![item("定版面改寫", "you")]);
    let one = |id, what: &str| (id, vec![what.to_string()]);
    assert_eq!(t.names(), [one(1, "改提示"), one(3, "定版面改寫")]);
}

/// 開成的小修問了一題、還沒答：狀態還是在跑，一樣算要你。
#[test]
fn a_fix_that_asks_needs_you() {
    let mut t = t("blocks-asks");
    t.soon(&["改提示"]);
    let job = t.ticks(2)[0];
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
    assert!(!t.one(1).items[0].you);
    let gave = Gave {
        lines: vec![("asks".to_string(), serde_json::json!("用哪一種"))],
        questions: vec![question],
        ..Gave::default()
    };
    let asked = foreman_core::decide::Event::Asked { run: 1, count: 1 };
    t.h.apply(Act {
        said: Some(Said::Gave(gave)),
        ..Act::new(job, asked, Actor::Program)
    })
    .unwrap();
    assert!(t.one(1).items[0].you);
    // 答完接著做：不再算要你。
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let id: i64 = conn
        .query_row("SELECT id FROM questions", [], |r| r.get(0))
        .unwrap();
    let answer = Picked {
        job,
        question: id,
        key: "a".to_string(),
        how: AnswerHow::Chosen(By::Web),
        text: None,
    };
    t.h.question(QuestionWrite::Answer(answer)).unwrap();
    assert!(!t.one(1).items[0].you);
}

/// 首頁的收尾：哪幾件要使用者、變成哪件工作、最近劃掉的、剛做完的還剩幾件在哪幾塊；三天後劃掉的收起來，
/// 做完的沒按〔標示已讀〕照樣在、按了就不列，沒談完的還在。
#[test]
fn home_says_which_ones_need_you() {
    let mut t = t("blocks-home");
    let ai = SaidLeftover {
        look_on: Some(date(NOW - DAY)),
        kind: "later".to_string(),
        ..grouped("改提示", "配置頁", "同一頁")
    };
    let from = t.left(vec![
        grouped("定版面", "配置頁", ""),
        ai,
        item("過期的", "drop"),
    ]);
    let clean = t.wrapped(&[]);
    assert_eq!(t.home()["wrap_up"]["blocks"][0]["items"][1]["you"], false);
    let made = t.ticks(2);
    let w = &t.home()["wrap_up"];
    let blocks = w["blocks"].as_array().unwrap();
    assert_eq!(
        (blocks.len(), &blocks[0]["name"], &blocks[0]["why"]),
        (1, &"配置頁".into(), &"同一頁".into())
    );
    let items: Vec<_> = (blocks[0]["items"].as_array().unwrap().iter())
        .map(|i| {
            (
                i["what"].as_str().unwrap(),
                i["you"].as_bool().unwrap(),
                i["job"]["id"].as_i64(),
            )
        })
        .collect();
    assert_eq!(
        items,
        [("定版面", true, None), ("改提示", false, Some(made[0]))]
    );
    assert_eq!(w["dropped"][0]["what"], "過期的");
    let done = |w: &serde_json::Value| -> Vec<(i64, i64, String)> {
        let all = w["done"].as_array().unwrap().iter();
        all.map(|d| {
            (
                d["job"]["id"].as_i64().unwrap(),
                d["left"].as_i64().unwrap(),
                d["blocks"].to_string(),
            )
        })
        .collect()
    };
    assert_eq!(
        done(w),
        [(clean, 0, "[]".to_string()), (from, 2, "[1]".to_string())]
    );
    // 沒有 PR 的不寫誰合併的；每件帶〔標示已讀〕。
    assert_eq!(w["done"][0]["merged"], serde_json::Value::Null);
    assert_eq!(
        w["done"][0]["buttons"],
        serde_json::json!({"B100": {"can": true, "check": {"job": clean}}})
    );
    t.tick_after(3 * DAY + MINUTE);
    let w = &t.home()["wrap_up"];
    assert_eq!(
        (
            done(w).len(),
            w["dropped"].to_string(),
            w["blocks"].as_array().unwrap().len()
        ),
        (2, "[]".to_string(), 1),
        "三天後劃掉的收起來，做完的沒按看完了照樣在"
    );
    t.h.result_seen(clean, By::Web).unwrap();
    t.h.result_seen(clean, By::Web).unwrap();
    let w = &t.home()["wrap_up"];
    assert_eq!(
        done(w),
        [(from, 2, "[1]".to_string())],
        "按了看完了就不列，再按一次照樣成功"
    );
}

/// 〔標示已讀〕只收做完的結果：還沒交接的回現在不收，沒有這件回沒有這件工作；不收的什麼都沒寫。
#[test]
fn result_seen_only_takes_results() {
    let t = t("blocks-seen-refused");
    let open = t.h.open_job(store_common::new_job("還在做")).unwrap();
    let before = t.home()["wrap_up"]["done"].clone();
    assert!(matches!(
        t.h.result_seen(open, By::Web),
        Err(StoreError::Refused(foreman_core::decide::Refusal::NotNow))
    ));
    assert!(matches!(
        t.h.result_seen(9999, By::Web),
        Err(StoreError::NoSuchJob(9999))
    ));
    let done = t.wrapped(&[]);
    t.h.result_seen(done, By::Web).unwrap();
    assert_eq!(before, serde_json::json!([]));
    assert_eq!(t.home()["wrap_up"]["done"], serde_json::json!([]));
    let seen: i64 = rusqlite::Connection::open(&t.db)
        .unwrap()
        .query_row(
            "SELECT count(*) FROM results_seen WHERE actor = 'web'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(seen, 1, "只記了收下的那一件");
    // 起點以後才交接的才算結果：新開的資料檔沒有起點，補一個在交接之後，那件不列、按了也不收。
    let other = t.wrapped(&[]);
    assert_eq!(t.home()["wrap_up"]["done"][0]["job"]["id"], other);
    rusqlite::Connection::open(&t.db)
        .unwrap()
        .execute(
            "INSERT OR REPLACE INTO results_start (id, at) VALUES (1, ?1)",
            [store_common::NOW + 30 * DAY],
        )
        .unwrap();
    assert_eq!(
        t.home()["wrap_up"]["done"],
        serde_json::json!([]),
        "起點以前交接的不列"
    );
    assert!(matches!(
        t.h.result_seen(other, By::Web),
        Err(StoreError::Refused(foreman_core::decide::Refusal::NotNow))
    ));
}

/// 真的派工單、題目、收結果：第二件交接的題目列得出第一件的塊，照塊號併得進去；拿出來過的不列。
#[test]
fn the_next_handover_sees_the_old_blocks() {
    let mut f = flow("blocks-real", |o| {
        let one = |what: &str| serde_json::json!({"what": what, "why": "會看錯", "kind": "you", "kind_why": "要選", "advice": "照畫面改"});
        let mut mine = one("也改英文的");
        mine["join_block"] = 1.into();
        mine["block_why"] = "同一個名字".into();
        let list = if o.job == 1 {
            vec![one("改店名"), one("別的事")]
        } else {
            vec![mine]
        };
        Answer::passed(serde_json::json!({"leftovers": list}))
    });
    let open =
        |f: &flow_common::Flow| f.open(WRAP, &|_| Ok("交接".to_string()), &[], Brief::default());
    let first = open(&f);
    f.until_it_stops(first);
    f.h.block(BlockWrite::Split { item: 2 }).unwrap();
    let second = open(&f);
    f.until_it_stops(second);
    let asked: Vec<String> = (f.sys.asked.borrow().iter())
        .map(|(_, _, t)| t.clone())
        .collect();
    let none = "（現在沒有，不要填 join_block）";
    assert!(asked[0].contains(none), "{}", asked[0]);
    let listed = asked[1].contains("- 塊 1：改店名。裡面有：改店名\n");
    assert!(listed && !asked[1].contains("塊 2"), "{}", asked[1]);
    let b = f.reader().blocks(Some(1)).unwrap().remove(0);
    assert_eq!(
        (whats(&b.items), b.why.as_deref()),
        (
            vec!["改店名".to_string(), "也改英文的".to_string()],
            Some("同一個名字")
        )
    );
}
