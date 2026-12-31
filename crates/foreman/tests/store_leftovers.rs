//! 剩下的事存進資料檔：存下來、還沒處理完工作不能結束、收完最後一件自己結束。
//!
//! 邊界：直接送事給寫入的那一支（扮演工人交結果），不起 AI、不起巡查；真的走一輪在 `leftovers_flow.rs`。
//! 保護不到：AI 把沒人做的事填成過期或重複（劃掉的都印在 `job show`，靠人看）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::said::{Gave, Said, SaidLeftover};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Act, Actor, Applied, By, JobId, LeftoverDone, LeftoverWrite, Move, MoveAct, NewChild, NewJob,
    OpenChildren, Opened, Opening, Publish, SettleAct, SettleHow, Settled, Shelf, StoreError,
    SwitchAct, SwitchBack, SwitchHow, TakeBackAct, Words, WrapUp,
};
use foreman_core::decide::{
    Event, MERGE_UNSEEN, MergeDoubt, NOT_MERGED, Note, Refusal, Status, Why,
};
use foreman_core::place::Place;
use std::collections::BTreeMap;
use std::path::PathBuf;
use store_common::{
    NOW, drop_job, dump, move_to, open_writer, passed, readable, send, snapshot_of, temp_dir,
    to_children,
};

/// 交接交剩下的事 → 清資料夾（換成一格 AI）→ 收尾。
const WRAP: &str = r#"format = 7
name = "wrap"
title = "收尾"
[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"
gives = ["leftovers"]
[[step]]
id = "tidy"
kind = "ai"
prompt = "p/a.md"
[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 合併 → 交接 → 清資料夾 → 收尾，跟正式流程的後半一樣。
const MERGED: &str = r#"format = 7
name = "merged"
title = "合併後"
[[step]]
id = "merge"
kind = "program"
action = "merge"
[[step]]
id = "handoff"
label = "交接"
kind = "ai"
prompt = "p/a.md"
gives = ["leftovers"]
[[step]]
id = "note"
label = "寫紀錄"
kind = "ai"
prompt = "p/a.md"
[[step]]
id = "cleanup"
label = "清資料夾"
kind = "program"
action = "cleanup"
[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 同名的另一版：沒有收尾那關，也不交剩下的事（現在平常用的流程就是這樣）。
const PLAIN: &str = r#"format = 6
name = "wrap"
title = "收尾"
[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"
[[step]]
id = "tidy"
kind = "ai"
prompt = "p/a.md"
"#;

struct T {
    db: PathBuf,
    h: Handle,
    _w: Writer,
}

fn t(name: &str) -> T {
    let dir = temp_dir(&format!("leftovers-{name}"));
    let w = open_writer(&dir);
    T {
        db: dir.join("foreman.db"),
        h: w.handle(),
        _w: w,
    }
}

fn words(s: &str) -> Words {
    Words::new(s).unwrap()
}

fn new(table: &str, title: &str, opening: Opening) -> NewJob {
    NewJob {
        snapshot: snapshot_of(table, "做一件事"),
        given: BTreeMap::new(),
        opening,
        ..store_common::new_job(title)
    }
}

fn item(what: &str, kind: &str) -> SaidLeftover {
    SaidLeftover {
        what: what.to_string(),
        why: "不處理會有人看錯".to_string(),
        kind: kind.to_string(),
        kind_why: format!("{what}是這一種"),
        advice: "照畫面改".to_string(),
        drop_as: None,
        by_job: None,
        wait_job: None,
        look_on: None,
        block: None,
        block_why: None,
        join_block: None,
        same_as: None,
        other_project: None,
    }
}

fn dropped(what: &str, drop_as: &str, by_job: Option<JobId>) -> SaidLeftover {
    SaidLeftover {
        drop_as: Some(drop_as.to_string()),
        by_job,
        ..item(what, "drop")
    }
}

impl T {
    fn open(&self, table: &str) -> JobId {
        self.h
            .open_job(new(table, "頁面改版", Opening::StartNow))
            .unwrap()
    }

    /// 第 `run` 次執行交 `list`，結果是 `event`。
    fn give(
        &self,
        job: JobId,
        event: Event,
        list: Option<Vec<SaidLeftover>>,
    ) -> Result<Applied, StoreError> {
        self.h.apply(Act {
            said: Some(Said::Gave(Gave {
                leftovers: list,
                prevent: Some(Box::new(store_common::no_lesson())),
                ..Gave::default()
            })),
            ..Act::new(job, event, Actor::Program)
        })
    }

    /// 開一件、交 `list`、清完資料夾；回工作。
    fn wrapped(&self, list: Vec<SaidLeftover>) -> JobId {
        let job = self.open(WRAP);
        self.give(job, passed(1, None), Some(list)).unwrap();
        send(&self.h, job, passed(2, None), Actor::Program).unwrap();
        job
    }

    fn reader(&self) -> Reader {
        Reader::open(&self.db).unwrap()
    }

    fn read(&self, job: JobId) -> foreman::store::Readable {
        readable(self.reader().job(job).unwrap().unwrap())
    }

    fn status(&self, job: JobId) -> Status {
        self.read(job).row.job.status
    }

    fn at_wrap_up(&self, job: JobId) -> bool {
        matches!(
            self.status(job),
            Status::WaitingYou {
                why: Why::WrapUp,
                ..
            }
        )
    }

    /// 還沒處理的編號。
    fn open_items(&self, job: JobId) -> Vec<i64> {
        let all = self.reader().leftovers(job).unwrap();
        all.iter()
            .filter(|l| l.state == "open")
            .map(|l| l.id)
            .collect()
    }

    fn settle(&self, item: i64, how: SettleHow) -> Result<Settled, StoreError> {
        self.h.settle(SettleAct {
            item,
            how,
            said: Some(words("這樣就好")),
            by: By::Cli,
        })
    }

    fn done(&self, item: i64) -> Settled {
        let how = SettleHow::Done {
            how: words("改好了"),
        };
        self.settle(item, how).unwrap()
    }

    /// 送一件該被「還有 `count` 件」擋下的事：錯誤對、資料檔一個字都沒變。
    fn blocked<X: std::fmt::Debug>(&self, count: i64, f: impl FnOnce() -> Result<X, StoreError>) {
        let before = dump(&self.db);
        match f() {
            Err(StoreError::LeftoversOpen { count: n, .. }) if n == count => {}
            other => panic!("該回還有 {count} 件：{other:?}"),
        }
        assert_eq!(dump(&self.db), before, "被擋了還寫了東西");
    }
}

#[test]
fn three_items_hold_the_job_until_the_last_is_settled() {
    let t = t("three");
    let job = t.wrapped(vec![
        item("示意圖", "you"),
        item("提示寫錯", "ai"),
        item("換規則", "later"),
    ]);
    assert!(t.at_wrap_up(job));
    let r = t.read(job);
    assert_eq!(r.wrap_up, Some(WrapUp::Open(3)));
    assert!(r.you.is_none(), "停在收尾不算等你");
    let items = t.open_items(job);
    assert_eq!(items.len(), 3);
    let run = r.row.job.status.run().unwrap();
    let seen = Actor::Cli {
        seen: r.row.version,
    };

    // 核准、放棄、併進別件都擋下，寫出還有幾件。
    t.blocked(3, || send(&t.h, job, Event::Approve { run }, seen));
    t.blocked(3, || drop_job(&t.h, job, "不要了", seen));
    let other = t.open(WALK_UI);
    t.blocked(3, || {
        move_to(&t.h, job, Move::MergeInto { into: other }, seen)
    });
    let note = "再改".to_string();
    let back = send(&t.h, job, Event::Reject { run, note }, seen);
    assert_eq!(back.unwrap_err(), StoreError::Refused(Refusal::NotNow));

    let rx = t.h.subscribe().unwrap();
    let first = t.done(items[0]);
    assert_eq!((first.left, first.applied.is_some()), (2, false));
    assert_eq!(rx.try_iter().count(), 1, "剩幾件變了要通知，版本號沒變也要");
    // 同一件再收一次不算。
    let again = t.settle(
        items[0],
        SettleHow::Done {
            how: words("又一次"),
        },
    );
    assert_eq!(again.unwrap_err(), StoreError::LeftoverSettled(items[0]));
    let why = SettleHow::Dropped {
        why: words("不做了"),
    };
    assert_eq!(t.settle(items[1], why).unwrap().left, 1);
    assert!(t.at_wrap_up(job), "倒數第二件還不能結束");
    // 變成另一件工作：開出來就算，不等它做完。
    let last = t.settle(items[2], SettleHow::Job { id: other }).unwrap();
    assert_eq!(last.left, 0);
    assert_eq!(last.applied.unwrap().job.status, Status::Done);
    assert_eq!(t.status(job), Status::Done);
    let notes: Vec<Note> = (t.reader().history(job).unwrap().into_iter())
        .map(|h| h.note)
        .collect();
    assert!(notes.contains(&Note::WrapUpPassed { step: 2 }), "{notes:?}");
    let states: Vec<String> = (t.reader().leftovers(job).unwrap().into_iter())
        .map(|l| l.state)
        .collect();
    assert_eq!(states, ["done", "dropped", "job"]);
    assert_eq!(
        t.settle(999, SettleHow::Job { id: other }).unwrap_err(),
        StoreError::NoSuchLeftover(999)
    );
}

const WALK_UI: &str = r#"format = 1
name = "one"
title = "一格"
[[step]]
id = "make"
kind = "ai"
prompt = "p/a.md"
"#;

#[test]
fn a_refused_settle_changes_nothing() {
    let t = t("refused");
    let job = t.wrapped(vec![item("示意圖", "you")]);
    let id = t.open_items(job)[0];
    let gone = t.open(WALK_UI);
    drop_job(&t.h, gone, "不要了", Actor::Program).unwrap();
    let before = dump(&t.db);
    for target in [job, gone] {
        let e = t.settle(id, SettleHow::Job { id: target }).unwrap_err();
        assert!(matches!(e, StoreError::BadLeftover { .. }), "{e:?}");
    }
    let e = t.settle(id, SettleHow::Job { id: 999 }).unwrap_err();
    assert_eq!(e, StoreError::NoSuchJob(999));
    // 做完、劃掉是人的判斷，程式送的不收。
    for how in [
        SettleHow::Done {
            how: words("好了")
        },
        SettleHow::Dropped {
            why: words("不做")
        },
    ] {
        let act = SettleAct {
            item: id,
            how,
            said: None,
            by: By::Program,
        };
        let e = t.h.settle(act).unwrap_err();
        assert!(matches!(e, StoreError::BadLeftover { .. }), "{e:?}");
    }
    assert_eq!(dump(&t.db), before);
    assert!(t.at_wrap_up(job));
}

#[test]
fn an_empty_list_finishes_and_a_missing_one_is_refused() {
    let t = t("empty");
    let job = t.wrapped(Vec::new());
    assert_eq!(t.status(job), Status::Done, "沒有剩下的，清完資料夾就結束");

    // 說「過」卻沒交：工人會先請它補，這裡是底線，整筆不收。
    let job = t.open(WRAP);
    let before = dump(&t.db);
    let e = t.give(job, passed(1, None), None).unwrap_err();
    assert!(matches!(e, StoreError::Db(_)), "{e:?}");
    assert_eq!(dump(&t.db), before);
}

#[test]
fn a_failed_handoff_keeps_its_list_and_a_redo_replaces_it() {
    let t = t("failed");
    let job = t.open(WRAP);
    let failed = |run| Event::Failed {
        run,
        reason: "寫不完".to_string(),
    };
    let list = vec![item("示意圖", "you"), item("提示寫錯", "ai")];
    t.give(job, failed(1), Some(list)).unwrap();
    assert_eq!(t.open_items(job).len(), 2, "不過也存");
    t.blocked(2, || drop_job(&t.h, job, "不要了", Actor::Program));
    // 再試一次、又不過、沒交：前一份照留。
    let retry = |t: &T| {
        let run = t.status(job).run().unwrap();
        let Status::Running { run, .. } = send(&t.h, job, Event::Retry { run }, Actor::Program)
            .unwrap()
            .job
            .status
        else {
            panic!("沒有重做");
        };
        run
    };
    t.give(job, failed(retry(&t)), None).unwrap();
    assert_eq!(t.open_items(job).len(), 2);
    // 重做交了新的一份：舊的劃掉，看得到原因。
    t.give(
        job,
        passed(retry(&t), None),
        Some(vec![item("示意圖", "you")]),
    )
    .unwrap();
    let all = t.reader().leftovers(job).unwrap();
    assert_eq!(t.open_items(job).len(), 1);
    assert!(all[..2].iter().all(|l| l.state == "dropped"));
    assert_eq!(all[0].how.as_deref(), Some("這一格重做，換成新的一份"));
}

/// 說「有人在做」：那件真的在做才劃掉，其他一律留著並寫原因。
#[test]
fn taken_is_checked_against_the_named_job() {
    let t = t("taken");
    let busy = t.open(WALK_UI);
    let ended = t.open(WALK_UI);
    send(&t.h, ended, passed(1, None), Actor::Program).unwrap();
    let idle =
        t.h.open_job(new(WALK_UI, "還沒開始", Opening::Undecided))
            .unwrap();
    let elsewhere = NewJob {
        project: "別的".to_string(),
        ..new(WALK_UI, "別的專案", Opening::StartNow)
    };
    let elsewhere = t.h.open_job(elsewhere).unwrap();
    let wrapping = t.wrapped(vec![item("示意圖", "you")]);
    let me = wrapping + 1;
    let by = |what: &str, id| dropped(what, "taken", id);
    let job = t.wrapped(vec![
        by("真的在做", Some(busy)),
        dropped("過期的", "stale", None),
        dropped("重複的", "duplicate", None),
        by("沒寫是哪件", None),
        by("不存在", Some(999)),
        by("自己", Some(me)),
        by("結束了", Some(ended)),
        by("沒在做", Some(idle)),
        by("別的專案", Some(elsewhere)),
        by("也停在收尾", Some(wrapping)),
    ]);
    assert_eq!(job, me);
    let all = t.reader().leftovers(job).unwrap();
    let got: Vec<(&str, &str, bool)> = all
        .iter()
        .map(|l| (l.what.as_str(), l.state.as_str(), l.doubt.is_some()))
        .collect();
    assert_eq!(
        got,
        [
            ("真的在做", "dropped", false),
            ("過期的", "dropped", false),
            ("重複的", "dropped", false),
            ("沒寫是哪件", "open", true),
            ("不存在", "open", true),
            ("自己", "open", true),
            ("結束了", "open", true),
            ("沒在做", "open", true),
            ("別的專案", "open", true),
            ("也停在收尾", "open", true),
        ]
    );
    // 每種原因寫得不一樣，看得出查到什麼；題目列的「還在做的工作」跟這裡查的是同一句。
    let reasons: std::collections::BTreeSet<_> =
        all.iter().filter_map(|l| l.doubt.clone()).collect();
    assert_eq!(reasons.len(), 7, "{reasons:?}");
    let listed = t.reader().others_busy(job, "foreman").unwrap();
    assert_eq!(listed, [(busy, "頁面改版".to_string())]);
}

/// 平常用的流程沒有要這樣東西：AI 順手多交的不存，照樣做完、放棄得掉。
#[test]
fn a_flow_that_never_asked_ignores_extra_items() {
    let t = t("plain");
    let extra = || Some(vec![item("示意圖", "you"), item("提示寫錯", "ai")]);
    let job = t.open(PLAIN);
    t.give(job, passed(1, None), extra()).unwrap();
    t.give(job, passed(2, None), extra()).unwrap();
    assert_eq!(t.status(job), Status::Done);
    assert!(t.reader().leftovers(job).unwrap().is_empty());
    let job = t.open(PLAIN);
    t.give(job, passed(1, None), extra()).unwrap();
    drop_job(&t.h, job, "不要了", Actor::Program).unwrap();
}

/// 移出本週後處理完最後一件：先不結束，拉回本週按開始那一刻才結束。
#[test]
fn settled_outside_the_week_finishes_on_start() {
    let t = t("later");
    let job = t.wrapped(vec![item("示意圖", "you")]);
    move_to(&t.h, job, Move::To(Shelf::Later), Actor::Program).unwrap();
    let last = t.done(t.open_items(job)[0]);
    assert_eq!((last.left, last.applied), (0, None));
    assert!(t.at_wrap_up(job));
    let run = t.status(job).run().unwrap();
    let e = send(&t.h, job, Event::Approve { run }, Actor::Program).unwrap_err();
    assert_eq!(
        e,
        StoreError::Refused(Refusal::NotNow),
        "在以後變做完就移不動了"
    );
    move_to(&t.h, job, Move::To(Shelf::ThisWeek), Actor::Program).unwrap();
    assert!(t.at_wrap_up(job));
    let started = move_to(&t.h, job, Move::Start, Actor::Program).unwrap();
    assert_eq!(
        (started.job.status, started.place),
        (Status::Done, Place::ThisWeek)
    );
}

/// 等它做完的別件：停在收尾就放行；開工作時已經停在收尾的也一樣。
#[test]
fn waiting_jobs_go_on_when_it_reaches_wrap_up() {
    let t = t("after");
    let job = t.open(WRAP);
    let wait = |after| NewJob {
        after: vec![after],
        ..new(WALK_UI, "等它的", Opening::StartNow)
    };
    let next = t.h.open_job(wait(job)).unwrap();
    assert_eq!(t.status(next), Status::Pending);
    let start = || send(&t.h, next, Event::Start, Actor::Program);
    assert_eq!(start().unwrap_err(), StoreError::Refused(Refusal::NotNow));
    t.give(job, passed(1, None), Some(vec![item("示意圖", "you")]))
        .unwrap();
    assert_eq!(
        start().unwrap_err(),
        StoreError::Refused(Refusal::NotNow),
        "資料夾還沒清完"
    );
    send(&t.h, job, passed(2, None), Actor::Program).unwrap();
    assert!(matches!(
        start().unwrap().job.status,
        Status::Running { .. }
    ));
    let late = t.h.open_job(wait(job)).unwrap();
    assert!(matches!(t.status(late), Status::Running { .. }));
}

/// 開它的上層：子工作停在收尾就往下走；上層放棄時，停在收尾的不跟著放棄。
#[test]
fn a_parent_goes_on_when_the_child_reaches_wrap_up() {
    let t = t("parent");
    let (parent, run, effect) = to_children(&t.h, &t.db, "大工作");
    let kid = |title: &str| NewChild {
        title: words(title),
        snapshot: snapshot_of(WRAP, "做一件事"),
        given: BTreeMap::new(),
    };
    let children = vec![kid("子一"), kid("子二")];
    let opened = t.h.open_children(OpenChildren {
        effect,
        parent,
        run,
        children,
    });
    let Opened::Opened(kids) = opened.unwrap() else {
        panic!("子工作沒開好");
    };
    let done = Event::ChildrenDone { run, cancelled: 0 };
    let wrap = |kid| {
        t.give(kid, passed(1, None), Some(vec![item("示意圖", "you")]))
            .unwrap();
        send(&t.h, kid, passed(2, None), Actor::Program).unwrap();
    };
    wrap(kids[0]);
    assert_eq!(t.reader().children(parent, run).unwrap(), [kids[1]]);
    let e = send(&t.h, parent, done.clone(), Actor::Program).unwrap_err();
    assert_eq!(e, StoreError::Refused(Refusal::NotNow));
    wrap(kids[1]);
    assert_eq!(t.reader().waiting_parents().unwrap()[0].open, 0);
    let on = send(&t.h, parent, done, Actor::Program).unwrap();
    assert!(
        matches!(on.job.status, Status::Running { .. }),
        "{:?}",
        on.job.status
    );
    assert!(t.at_wrap_up(kids[0]));
}

/// 還有沒處理的，換不到沒有收尾那關的版本，換回也一樣；停在收尾換到也有收尾的版本照收。
#[test]
fn switching_to_a_version_without_wrap_up_is_refused() {
    let t = t("switch");
    let publish = |table: &str, prompt: &str| t.publish(table, prompt);
    publish(WRAP, "做一件事");
    let job = t.wrapped(vec![item("示意圖", "you")]);
    publish(PLAIN, "做一件事");
    publish(WRAP, "換個說法");
    let switch = |to| {
        t.h.switch_table(SwitchAct {
            job,
            to,
            how: SwitchHow::MoveOn,
            why: words("試"),
            seen: t.read(job).row.version,
            by: By::Cli,
        })
    };
    let before = dump(&t.db);
    let Err(StoreError::SwitchRefused { problems, .. }) = switch(2) else {
        panic!("換到沒有收尾的版本該擋");
    };
    assert!(
        problems.concat().contains("還有 1 件剩下的事"),
        "{problems:?}"
    );
    assert_eq!(dump(&t.db), before);
    switch(3).unwrap();
    assert!(t.at_wrap_up(job));

    // 換過去之前沒有收尾、換過去之後才交了清單：換回也擋（交了清單就開始做過格子，另一道也會擋）。
    publish(PLAIN, "再換個說法");
    let old = t.open_published(PLAIN, "再換個說法");
    publish(WRAP, "第五版");
    let seen = t.read(old).row.version;
    let on = SwitchAct {
        job: old,
        to: 5,
        how: SwitchHow::MoveOn,
        why: words("試"),
        seen,
        by: By::Cli,
    };
    assert!(t.h.switch_table(on).is_ok());
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    conn.execute(
        "INSERT INTO leftovers (job_id, run, n, what, why, kind, kind_why, advice, state, at) \
         VALUES (?1, 1, 1, '示意圖', '舊了', 'you', '要選', '換', 'open', ?2)",
        [old, NOW],
    )
    .unwrap();
    let back = t.h.switch_back(SwitchBack {
        job: old,
        why: words("換回"),
        seen: t.read(old).row.version,
        by: By::Cli,
    });
    assert!(
        matches!(back, Err(StoreError::SwitchRefused { .. })),
        "{back:?}"
    );
}

/// 換到沒有收尾那版之後，處理過的不准放回清單：放回去的話最後一格的結果會一直被拒，沒有出口。
#[test]
fn nothing_goes_back_on_the_list_without_a_wrap_up() {
    let t = t("back-plain");
    t.publish(WRAP, "做一件事");
    let job = t.open(WRAP);
    let list = vec![dropped("舊文案", "stale", None)];
    t.give(job, passed(1, None), Some(list)).unwrap();
    t.publish(PLAIN, "做一件事");
    let reason = "壞了".to_string();
    send(&t.h, job, Event::Broken { run: 2, reason }, Actor::Program).unwrap();
    t.switch(job, 2, SwitchHow::MoveOn).unwrap();

    let before = dump(&t.db);
    let (why, by) = (words("還沒改"), By::Cli);
    let e = t.h.take_back(TakeBackAct { item: 1, why, by }).unwrap_err();
    assert!(e.to_string().contains("沒有收尾關卡"), "{e}");
    assert_eq!(dump(&t.db), before);
}

/// 同名的關卡一版是收尾、另一版不是：換過去照新版那一格算，不照搬。
#[test]
fn switching_between_a_wrap_up_and_a_plain_gate_follows_the_new_table() {
    let plain_gate = PLAIN.to_string()
        + "[[step]]\nid = \"wrap-up\"\nkind = \"gate\"\ntitle = \"看一下\"\n\
           [[step]]\nid = \"more\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n";
    let t = t("gate-kind");
    t.publish(WRAP, "做一件事");
    let job = t.wrapped(vec![item("示意圖", "you")]);
    t.publish(&plain_gate, "做一件事");

    // 收尾 → 一般關卡：剩事都處理完了，也要等人核准，不會由程式自己過、接著叫 AI。
    t.mv(job, Move::To(Shelf::Later));
    t.done(t.open_items(job)[0]);
    t.switch(job, 2, SwitchHow::MoveOn).unwrap();
    t.mv(job, Move::To(Shelf::ThisWeek));
    t.mv(job, Move::Start);
    let status = t.status(job);
    assert!(
        matches!(status, Status::WaitingYou { why: Why::Gate, .. }),
        "{status:?}"
    );

    // 一般關卡 → 收尾：算停在收尾（等它的照樣放行、不收退回）。
    let job = t.open(&plain_gate);
    for run in [1, 2] {
        send(&t.h, job, passed(run, None), Actor::Program).unwrap();
    }
    t.switch(job, 1, SwitchHow::MoveOn).unwrap();
    assert!(t.at_wrap_up(job), "{:?}", t.status(job));
    let run = t.status(job).run().unwrap();
    let note = "重做".to_string();
    let e = send(&t.h, job, Event::Reject { run, note }, Actor::Program).unwrap_err();
    assert_eq!(e, StoreError::Refused(Refusal::NotNow));
}

/// 換過去或換回就停在收尾、又沒有沒處理的：當場做完，不會停在那裡沒有東西再推它。
#[test]
fn landing_on_wrap_up_with_nothing_left_finishes() {
    let tidy = "[[step]]\nid = \"tidy\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n";
    let look = "[[step]]\nid = \"look\"\nkind = \"gate\"\ntitle = \"先看\"\n";
    let first = "[[step]]\nid = \"handoff\"";
    assert!(WRAP.contains(tidy) && WRAP.contains(first));
    let t = t("land");
    t.publish(WRAP, "做一件事");
    let broken = t.open(WRAP);
    let wrapped = t.wrapped(vec![item("示意圖", "you")]);
    t.publish(&WRAP.replace(tidy, ""), "做一件事");
    t.publish(&WRAP.replace(first, &format!("{look}{first}")), "做一件事");

    // 清單是空的、停在沒做完的那格，新版拿掉那格、退回到收尾。
    let job = broken;
    t.give(job, passed(1, None), Some(Vec::new())).unwrap();
    let reason = "壞了".to_string();
    send(&t.h, job, Event::Broken { run: 2, reason }, Actor::Program).unwrap();
    let to = |s: &str| SwitchHow::MoveBack { to: s.to_string() };
    t.switch(job, 2, to("wrap-up")).unwrap();
    assert_eq!(t.status(job), Status::Done);

    // 換到先看一眼的版本、這中間剩事處理完了，再換回。
    let job = wrapped;
    t.switch(job, 3, to("look")).unwrap();
    t.done(t.open_items(job)[0]);
    let back = SwitchBack {
        job,
        why: words("換回"),
        seen: t.read(job).row.version,
        by: By::Cli,
    };
    t.h.switch_back(back).unwrap();
    assert_eq!(t.status(job), Status::Done);
}

impl T {
    fn publish(&self, table: &str, prompt: &str) {
        let p = Publish {
            snapshot: snapshot_of(table, prompt),
            trial: false,
            why: words("改版"),
        };
        self.h.publish_table(p, By::Cli).unwrap();
    }

    fn switch(&self, job: JobId, to: i64, how: SwitchHow) -> Result<(), StoreError> {
        let act = SwitchAct {
            job,
            to,
            how,
            why: words("試"),
            seen: self.read(job).row.version,
            by: By::Cli,
        };
        self.h.switch_table(act).map(|_| ())
    }

    fn mv(&self, job: JobId, mv: Move) {
        let seen = self.read(job).row.version;
        let actor = Actor::Cli { seen };
        let act = MoveAct {
            job,
            mv,
            actor,
            grasp: None,
        };
        self.h.move_job(act).unwrap();
    }

    /// 用已發布的那一份開一件，還沒開始。
    fn open_published(&self, table: &str, prompt: &str) -> JobId {
        let job = NewJob {
            snapshot: snapshot_of(table, prompt),
            ..new(table, "舊版的", Opening::Undecided)
        };
        self.h.open_job(job).unwrap()
    }
}

/// 沒有清單紀錄的（換版過來才會）停在收尾：不自己過，畫面分得出「沒交過」，人看過核准就結束。
#[test]
fn without_a_list_a_person_has_to_approve() {
    let t = t("nolist");
    let job = t.open(WRAP);
    // 沒帶 `said` 的「過」：扮演換版跳過交接那格的工作。
    send(&t.h, job, passed(1, None), Actor::Program).unwrap();
    send(&t.h, job, passed(2, None), Actor::Program).unwrap();
    let r = t.read(job);
    assert_eq!(r.wrap_up, Some(WrapUp::NoList));
    let run = r.row.job.status.run().unwrap();
    let seen = Actor::Cli {
        seen: r.row.version,
    };
    let end = send(&t.h, job, Event::Approve { run }, seen).unwrap();
    assert_eq!(end.job.status, Status::Done);
}

impl T {
    fn run(&self, job: JobId) -> u64 {
        self.status(job).run().unwrap()
    }

    /// 在跑的那一格過。
    fn go_on(&self, job: JobId) {
        send(&self.h, job, passed(self.run(job), None), Actor::Program).unwrap();
    }

    /// 在跑的那一格沒做完，停下等你。
    fn broke(&self, job: JobId, reason: &str) {
        let (run, reason) = (self.run(job), reason.to_string());
        send(&self.h, job, Event::Broken { run, reason }, Actor::Program).unwrap();
    }

    fn skip(&self, job: JobId, actor: Actor) -> Result<Applied, StoreError> {
        let run = self.run(job);
        send(&self.h, job, Event::SkipAfterMerge { run }, actor)
    }

    fn web_skip(&self, job: JobId) -> Applied {
        let seen = self.read(job).row.version;
        self.skip(job, Actor::Web { seen }).unwrap()
    }

    fn what(&self, job: JobId) -> Vec<(String, String)> {
        let all = self.reader().leftovers(job).unwrap();
        all.into_iter().map(|l| (l.what, l.state)).collect()
    }
}

const NO_HANDOFF: &str = "交接沒寫成：還剩什麼事沒有人整理";
const NOT_CLEANED: &str = "資料夾與分支沒清";

/// 沒交過清單就跳過交接：開一份、裡面就這一件；再跳過清資料夾，兩件都在同一份。
/// 工作停在收尾、程式不會自動開它，兩件都處理完才結束。
#[test]
fn skipping_after_the_merge_leaves_something_to_decide() {
    let t = t("skip-none");
    let job = t.open(MERGED);
    t.go_on(job);
    t.broke(job, "逾時");
    t.web_skip(job);
    let open = |what: &str| (what.to_string(), "open".to_string());
    assert_eq!(t.what(job), [open(NO_HANDOFF)]);
    t.go_on(job);
    t.broke(job, "分支刪不掉");
    t.web_skip(job);
    assert!(t.at_wrap_up(job), "{:?}", t.status(job));
    assert_eq!(t.what(job), [open(NO_HANDOFF), open(NOT_CLEANED)]);
    assert_eq!(t.read(job).wrap_up, Some(WrapUp::Open(2)));

    let all = t.reader().leftovers(job).unwrap();
    for (l, reason) in all.iter().zip(["逾時", "分支刪不掉"]) {
        assert!(l.you && l.kind == "you", "要你決定的：{l:?}");
        assert_eq!(l.why, format!("你按了跳過。停下的原因：{reason}"));
        let done = t.h.leftover(LeftoverWrite::Open { item: l.id }).unwrap();
        assert_eq!(done, LeftoverDone::NotNow, "程式不會自己開它");
    }
    assert!(t.reader().leftovers_to_open().unwrap().is_empty());

    let items = t.open_items(job);
    t.done(items[0]);
    assert!(t.at_wrap_up(job), "還有一件沒處理");
    t.done(items[1]);
    assert_eq!(t.status(job), Status::Done);
}

/// 交過清單的，跳過留的那件加在同一份後面。都處理完了才跳過也一樣停在收尾：
/// 寫剩事排在 `pass_if_settled` 後面的話，工作會在同一筆自己結束，那件沒有人看得到。
#[test]
fn a_skip_joins_the_newest_list_and_never_ends_the_job() {
    let t = t("skip-listed");
    for settled in [true, false] {
        let job = t.open(MERGED);
        t.go_on(job);
        let list = vec![item("補說明", "you")];
        t.give(job, passed(t.run(job), None), Some(list)).unwrap();
        t.go_on(job);
        t.broke(job, "分支刪不掉");
        if settled {
            t.done(t.open_items(job)[0]);
        }
        let applied = t.web_skip(job);
        assert!(
            matches!(
                applied.job.status,
                Status::WaitingYou {
                    why: Why::WrapUp,
                    ..
                }
            ),
            "{:?}",
            applied.job.status
        );
        let first = if settled { "done" } else { "open" };
        assert_eq!(
            t.what(job),
            [
                ("補說明".to_string(), first.to_string()),
                (NOT_CLEANED.to_string(), "open".to_string())
            ]
        );
        for id in t.open_items(job) {
            t.done(id);
        }
        assert_eq!(t.status(job), Status::Done);
    }
}

/// 不是交接也不是清資料夾的那種：寫出是哪一步。
#[test]
fn skipping_another_step_names_it() {
    let t = t("skip-other");
    let job = t.open(MERGED);
    t.go_on(job);
    t.give(job, passed(t.run(job), None), Some(Vec::new()))
        .unwrap();
    t.broke(job, "逾時");
    t.web_skip(job);
    assert_eq!(t.what(job)[0].0, "「寫紀錄」沒做完");
}

/// 跳過只收網頁按的：指令、程式送的不收；還在跑、停在合併那格、停在收尾的，網頁按也不收。都什麼都沒寫。
#[test]
fn only_a_web_press_can_skip_and_only_after_the_merge() {
    let t = t("skip-who");
    let refused = |job: JobId, actor: Actor| {
        let before = dump(&t.db);
        match t.skip(job, actor) {
            Err(StoreError::Refused(Refusal::NotNow)) => {}
            other => panic!("{actor:?}：{other:?}"),
        }
        assert_eq!(dump(&t.db), before, "{actor:?}：不收還寫了東西");
    };
    let web = |job: JobId| Actor::Web {
        seen: t.read(job).row.version,
    };
    let job = t.open(MERGED);
    refused(job, web(job));
    t.broke(job, "PR 被關掉");
    refused(job, web(job));
    let run = t.run(job);
    send(&t.h, job, Event::Retry { run }, Actor::Program).unwrap();
    t.go_on(job);
    t.broke(job, "逾時");
    let seen = t.read(job).row.version;
    refused(job, Actor::Cli { seen });
    refused(job, Actor::Program);
    t.web_skip(job);
    t.go_on(job);
    t.go_on(job);
    assert!(t.at_wrap_up(job));
    refused(job, web(job));
}

/// 清資料夾那格停在「GitHub 上還沒合併」：放得掉（存了種類的看種類，只有文字的舊紀錄認開頭），還沒處理的剩事同一筆記成不用做（誰放棄的就記誰）、已經處理的不動；
/// 版本號對不上的不收、什麼都沒寫。停在別的原因照舊被剩事擋下。
#[test]
fn dropping_a_job_github_never_merged_settles_its_leftovers() {
    use MergeDoubt::{NotMerged, Unseen};
    for (k, (who, reason, doubt, drops)) in [
        // 舊紀錄：只有文字。
        ("cli", format!("{NOT_MERGED}：PR #1 還開著"), None, true),
        ("program", format!("{NOT_MERGED}：PR #1 還開著"), None, true),
        ("cli", format!("{MERGE_UNSEEN}：沒登入"), None, false),
        ("cli", "GitHub 上的分支刪不掉".to_string(), None, false),
        // 帶種類的：字怎麼寫都不看。
        ("cli", "PR #1 還開著".to_string(), Some(NotMerged), true),
        ("program", "PR #1 還開著".to_string(), Some(NotMerged), true),
        ("cli", "沒登入".to_string(), Some(Unseen), false),
    ]
    .into_iter()
    .enumerate()
    {
        let t = t(&format!("unmerged-{k}"));
        let job = t.open(WRAP);
        let list = vec![item("一", "you"), item("二", "ai"), item("三", "you")];
        t.give(job, passed(1, None), Some(list)).unwrap();
        let first = t.open_items(job)[0];
        t.done(first);
        let event = match doubt {
            Some(doubt) => Event::Unmerged {
                run: 2,
                reason,
                doubt,
            },
            None => Event::Broken { run: 2, reason },
        };
        send(&t.h, job, event, Actor::Program).unwrap();
        let seen = t.read(job).row.version;
        let actor = if who == "cli" {
            Actor::Cli { seen }
        } else {
            Actor::Program
        };
        if !drops {
            t.blocked(2, || drop_job(&t.h, job, "不要了", actor));
            continue;
        }
        let before = dump(&t.db);
        let old = Actor::Cli { seen: seen - 1 };
        assert!(drop_job(&t.h, job, "不要了", old).is_err(), "舊版本號不收");
        assert_eq!(dump(&t.db), before, "沒收卻寫了東西");

        drop_job(&t.h, job, "不要了", actor).unwrap();
        assert_eq!(t.status(job), Status::Cancelled);
        let all = t.reader().leftovers(job).unwrap();
        let states: Vec<&str> = all.iter().map(|l| l.state.as_str()).collect();
        assert_eq!(states, ["done", "dropped", "dropped"], "{who}");
        let c = rusqlite::Connection::open(&t.db).unwrap();
        let by: String = c
            .query_row(
                "SELECT group_concat(DISTINCT actor) FROM leftovers WHERE job_id = ?1 AND state = 'dropped'",
                [job],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(by, who);
    }
}
