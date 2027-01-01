//! `Door` 每一個寫入方法都先認是誰下的（`who`）：工作裡的 AI 一律不收、什麼都沒寫；編輯器裡的 AI 核准那欄不收、
//! 開工作那欄放過。控制程式沒開、自己寫的那條路（`Door::Own`），也就是控制程式那頭擋不到的時候。
//! 少了任何一個方法的 `gate`，這裡那個方法紅。
//!
//! 邊界：用開發版的「當成誰」開關（這支測試自己的環境）換身分；整個檔只有一支測試，改環境變數不會跟別支搶。
//! 給的參數不必合理：判斷在照表檢查之前，放過的那些回什麼錯都不管，只看是不是「不收：」。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

mod store_common;

use foreman::inbox::door::{Door, NoteSent, send_note};
use foreman::store::sorted::SortLine;
use foreman::store::talks::TalkWrite;
use foreman::store::writer::Writer;
use foreman::store::{
    Act, Actor, BlockWrite, By, DropTrial, Edit, EditAct, MainlineSet, Move, MoveAct, PickAct,
    Project, Publish, Rearrange, RearrangeAct, SeenWrite, SettleAct, SettleHow, StoreError,
    SubprojectSet, SwitchAct, SwitchBack, SwitchHow, TakeBackAct, UndoAct, Words,
};
use foreman_core::decide::Event;
use foreman_core::snapshot::Snapshot;
use store_common::{clock, new_job, temp_dir};

fn snapshot() -> Snapshot {
    serde_json::from_str(r#"{"fingerprint":"ab","body":"{}"}"#).unwrap()
}

/// 每一個寫入方法叫一次：（名字, 是不是只收你本人, 結果：被「不收」擋下回那句話，沒擋回 None）。
fn every_write(door: &Door) -> Vec<(&'static str, bool, Option<String>)> {
    let w = |s: &str| Words::new(s).unwrap();
    let cli = Actor::Cli { seen: 1 };
    let refused = |r: Result<(), StoreError>| match r {
        Err(StoreError::Inbox(why)) if why.starts_with("不收：") => Some(why),
        _ => None,
    };
    let act = |event| Act::new(1, event, Actor::Cli { seen: 1 });
    let mv = |mv| MoveAct {
        job: 1,
        mv,
        actor: Actor::Cli { seen: 1 },
        grasp: None,
    };
    vec![
        (
            "open_job",
            false,
            refused(door.open_job(new_job("t")).map(drop)),
        ),
        (
            "start",
            false,
            refused(door.move_job(mv(Move::Start)).map(drop)),
        ),
        (
            "drop",
            true,
            refused(
                door.move_job(mv(Move::Drop {
                    reason: w("不要了"),
                }))
                .map(drop),
            ),
        ),
        (
            "approve",
            true,
            refused(door.apply(act(Event::Approve { run: 1 })).map(drop)),
        ),
        (
            "reject",
            true,
            refused(
                door.apply(act(Event::Reject {
                    run: 1,
                    note: "x".into(),
                }))
                .map(drop),
            ),
        ),
        (
            "retry",
            false,
            refused(door.apply(act(Event::Retry { run: 1 })).map(drop)),
        ),
        (
            "criteria_draft",
            false,
            refused(
                door.apply_criteria(
                    act(Event::SetCriteria {
                        items: vec!["甲".into()],
                        why: "x".into(),
                    }),
                    false,
                )
                .map(drop),
            ),
        ),
        (
            "criteria_locked",
            true,
            refused(
                door.apply_criteria(
                    act(Event::SetCriteria {
                        items: vec!["甲".into()],
                        why: "x".into(),
                    }),
                    true,
                )
                .map(drop),
            ),
        ),
        (
            "edit_job",
            false,
            refused(
                door.edit_job(EditAct::new(1, Edit::Title(w("新")), cli))
                    .map(drop),
            ),
        ),
        (
            "set_mainline",
            false,
            refused(
                door.set_mainline(MainlineSet {
                    name: w("書店線"),
                    projects: Vec::new(),
                    olds: Vec::new(),
                })
                .map(drop),
            ),
        ),
        (
            "set_subproject",
            false,
            refused(
                door.set_subproject(SubprojectSet {
                    project: w("書店"),
                    name: w("後台"),
                    scopes: vec![w("admin")],
                    projects: Vec::new(),
                    rest: None,
                })
                .map(drop),
            ),
        ),
        (
            "publish_table",
            false,
            refused(
                door.publish_table(
                    Publish {
                        snapshot: snapshot(),
                        trial: true,
                        why: w("試"),
                    },
                    By::Cli,
                )
                .map(drop),
            ),
        ),
        (
            "drop_trial",
            false,
            refused(
                door.drop_trial(
                    DropTrial {
                        name: "demo".into(),
                        why: w("不試了"),
                    },
                    By::Cli,
                )
                .map(drop),
            ),
        ),
        (
            "switch_table",
            true,
            refused(
                door.switch_table(SwitchAct {
                    job: 1,
                    to: 2,
                    how: SwitchHow::MoveOn,
                    why: w("換"),
                    seen: 1,
                    by: By::Cli,
                })
                .map(drop),
            ),
        ),
        (
            "switch_back",
            true,
            refused(
                door.switch_back(SwitchBack {
                    job: 1,
                    why: w("換回"),
                    seen: 1,
                    by: By::Cli,
                })
                .map(drop),
            ),
        ),
        (
            "rearrange",
            false,
            refused(
                door.rearrange(RearrangeAct {
                    job: 1,
                    how: Rearrange::Detach,
                    why: w("無關"),
                    seen: 1,
                    by: By::Cli,
                    editor: false,
                })
                .map(drop),
            ),
        ),
        (
            "settle",
            false,
            refused(
                door.settle(SettleAct {
                    item: 1,
                    how: SettleHow::Job { id: 2 },
                    said: None,
                    by: By::Cli,
                })
                .map(drop),
            ),
        ),
        (
            "take_back",
            false,
            refused(
                door.take_back(TakeBackAct {
                    item: 1,
                    why: w("劃錯了"),
                    by: By::Cli,
                })
                .map(drop),
            ),
        ),
        (
            "block",
            false,
            refused(door.block(BlockWrite::Split { item: 1 }).map(drop)),
        ),
        (
            "job_talk",
            false,
            refused(
                door.job_talk(TalkWrite {
                    job: 1,
                    note: w("談定"),
                    seen: 0,
                })
                .map(drop),
            ),
        ),
        (
            "conclusion_seen",
            false,
            refused(door.conclusion_seen(SeenWrite {
                job: 1,
                n: 1,
                said: "可以".into(),
            })),
        ),
        (
            "sort_said",
            false,
            refused(
                door.sort_said(
                    1,
                    vec![SortLine {
                        line: 1,
                        quote: "我再想想".into(),
                        kind: "talking".into(),
                        on: None,
                        gist: Some("排序".into()),
                    }],
                )
                .map(drop),
            ),
        ),
        (
            // 只有改版那關寫得進去，歸開工作那欄。
            "pick_upgrade",
            false,
            refused(
                door.pick_upgrade(PickAct {
                    upgrade: 2,
                    job: 1,
                    choice: "a".into(),
                    seen: 1,
                    by: By::Cli,
                    editor: false,
                })
                .map(drop),
            ),
        ),
        (
            "undo_upgrade",
            true,
            refused(
                door.undo_upgrade(UndoAct {
                    upgrade: 2,
                    job: 1,
                    why: w("換回"),
                    seen: 1,
                    by: By::Cli,
                })
                .map(drop),
            ),
        ),
        (
            "set_project",
            false,
            refused(door.set_project(Project {
                name: "demo".into(),
                path: "/work/demo".into(),
                remote: None,
                branch: "main".into(),
                checks: None,
                pick: None,
                ui_paths: None,
                lessons: None,
                pr_title: None,
                keep_running: None,
                only_you: None,
                merge_behind: false,
            })),
        ),
        (
            "auto_start_off",
            false,
            refused(door.auto_start_off("demo").map(drop)),
        ),
        ("web_pair", true, refused(door.web_pair().map(drop))),
        (
            "web_pair_stage",
            false,
            refused(door.web_pair_stage().map(drop)),
        ),
        ("web_off", false, refused(door.web_off().map(drop))),
        (
            "release_account",
            false,
            refused(door.release_account("a@x.com").map(drop)),
        ),
    ]
}

fn set_as(who: &str) {
    // SAFETY: 這個檔只有一支測試、一條執行緒在改與讀環境變數。
    unsafe { std::env::set_var("FOREMAN_TEST_AS", who) };
}

#[test]
fn every_write_asks_who_first() {
    let dir = temp_dir("door-gate");
    let db = dir.join("foreman.db");

    // 工作裡的 AI：連寫入權都不拿，資料檔不會被建出來；試跑結果也不送。
    set_as("job");
    let opened = Door::open(&db, clock());
    assert!(
        matches!(&opened, Err(StoreError::Inbox(why)) if why.starts_with("不收：這是工作裡的 AI")),
        "{:?}",
        opened.err()
    );
    assert!(!db.exists(), "被擋卻建出了資料檔");
    match send_note(&db, Some("沒換成".into())) {
        NoteSent::NotWritten(why) => assert!(why.starts_with("不收："), "{why}"),
        other => panic!("工作裡的 AI 交了試跑結果：{other:?}"),
    }

    // 已經開好的寫入權（測試直接造）：每個方法自己也判。
    let door = Door::Own(Writer::open(&db, clock()).unwrap());
    for (name, _, got) in every_write(&door) {
        let why = got.unwrap_or_else(|| panic!("工作裡的 AI 下 {name} 沒被擋"));
        assert!(
            why.starts_with("不收：這是工作裡的 AI 下的指令（測試指定）"),
            "{name}：{why}"
        );
    }
    let reader = foreman::store::read::Reader::open(&db).unwrap();
    assert!(reader.job(1).unwrap().is_none(), "被擋卻開出了工作");

    // 編輯器裡的 AI：核准那欄擋、開工作那欄放過。
    set_as("editor");
    for (name, only_you, got) in every_write(&door) {
        match (only_you, got) {
            (true, Some(why)) => {
                assert!(
                    why.starts_with("不收：這是編輯器裡的 AI 下的指令"),
                    "{name}：{why}"
                );
            }
            (true, None) => panic!("編輯器裡的 AI 下 {name} 沒被擋"),
            (false, Some(why)) => panic!("編輯器裡的 AI 下 {name} 被擋：{why}"),
            (false, None) => {}
        }
    }

    // 試跑結果歸開工作那欄：編輯器裡的 AI 不被「只收你本人」擋（控制程式沒開，回沒開）。
    assert_eq!(send_note(&db, Some("沒換成".into())), NoteSent::NoDaemon);

    // 你本人：哪個都不擋。
    set_as("person");
    for (name, _, got) in every_write(&door) {
        assert_eq!(got, None, "你本人下 {name} 被擋");
    }
}
