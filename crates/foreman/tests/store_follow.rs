//! 工作換到另一件時，分好類的整份跟著過去，還在談的到了那邊一樣不能合併（`store/sorted.rs` 的 `follow`）；
//! 談定的事交代過的去處也跟著過去，新的那件不會列成還沒交代（`store/settled.rs` 的 `carry`）。
//!
//! 換過去的路一條一例：用指令併進、網頁按〔併進〕等 10 秒、日子沒到換一天再看、重新開啟。
//! 把 `apply.rs` 的 `write`、`reopen.rs` 的 `open_copy` 裡叫 `follow` 的那句拿掉，對應的就會紅；
//! 拿掉 `follow` 裡叫 `carry` 的那句，交代過的那幾例會紅。
//!
//! 邊界：真的資料檔與寫入的執行緒；換日子那一例加上巡查，AI 交的結果由測試直接送。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod leftovers_common;
mod store_common;
mod talking_common;
mod web_store;

use foreman::engine::Report;
use foreman::store::said::{Gave, Said, SaidLeftover, StartCheck};
use foreman::store::{
    Act, Actor, GrantWhat, HeldWrite, JobId, Move, ReopenAct, Reopening, SettledGo, SettledLine,
    SettledWrite, StoreError, ThroughStop,
};
use foreman::taipei::date;
use foreman::web::press::held;
use foreman_core::decide::{Event, Status};
use foreman_core::said::{CASUAL, SETTLED, TALKING};
use rusqlite::Connection;
use store_common::{NOW, move_to, passed, readable, snapshot_of};
use talking_common::{Case, TABLE};

const SAID: &str = "沒貨的要不要排後面我再想想";
const GIST: &str = "沒貨的要不要排後面";

/// 另開一件，之後的動作都對它；回原本那件的編號。
fn switch(c: &mut Case) -> JobId {
    let id = c.w.open("b", "書單頁改版", TABLE, true);
    std::mem::replace(&mut c.id, id)
}

fn merge(c: &Case, from: JobId) {
    c.later();
    c.w.mv(from, Move::MergeInto { into: c.id });
}

const LINE: &str = "店內找書";
const STOCK: &str = "搜尋結果的庫存";

fn to_main(line: usize, said: &[i64], body: &str) -> SettledLine {
    SettledLine {
        line,
        said: said.to_vec(),
        to: SettledGo::Main {
            topic: STOCK.to_string(),
            body: body.to_string(),
            replace: false,
        },
    }
}

fn to_here(line: usize, said: &[i64], why: &str) -> SettledLine {
    SettledLine {
        line,
        said: said.to_vec(),
        to: SettledGo::Here {
            why: why.to_string(),
        },
    }
}

/// 編輯器裡的 AI 照這份交代，要收。
fn settle(c: &Case, lines: Vec<SettledLine>) {
    c.later();
    c.w.h.settle_to(SettledWrite { job: c.id, lines }).unwrap();
}

fn stream(c: &Case, job: JobId, line: &str) {
    let sql = "UPDATE jobs SET stream = ?1, version = version + 1 WHERE id = ?2";
    c.w.exec(sql, rusqlite::params![line, job]);
}

/// 還沒交代的那幾條。
fn left(r: &foreman::store::read::Reader, job: JobId) -> Vec<i64> {
    r.settled_left(job).unwrap().iter().map(|e| e.n).collect()
}

/// 主線上寫回的有幾列；抄去處不抄定案，換到別件前後一樣多。
fn facts(db: &std::path::Path) -> i64 {
    let conn = Connection::open(db).unwrap();
    let sql = "SELECT count(*) FROM mainline_settled";
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// 這件每一筆交代指到的那列，第幾條都跟交代的那條對得上：`seq` 換成抄過去的那一列，不是照抄舊的。
fn cites_point_home(db: &std::path::Path, job: JobId) -> (i64, i64) {
    let conn = Connection::open(db).unwrap();
    let all = "SELECT count(*) FROM settled_to WHERE job_id = ?1";
    let home = "SELECT count(*) FROM settled_to t JOIN said_sorted s \
         ON s.job_id = t.job_id AND s.seq = t.seq AND s.n = t.n WHERE t.job_id = ?1";
    let n = |sql: &str| conn.query_row(sql, [job], |r| r.get(0)).unwrap();
    (n(all), n(home))
}

/// 每一列：第幾條、哪一種、出處、他說的時間、記下的時間。
fn rows(db: &std::path::Path, job: JobId) -> Vec<(Option<i64>, String, String, i64, i64)> {
    let sql = "SELECT n, kind, src, said_at, at FROM said_sorted WHERE job_id = ?1 ORDER BY seq";
    let conn = Connection::open(db).unwrap();
    let mut stmt = conn.prepare(sql).unwrap();
    let all = stmt.query_map([job], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    });
    all.unwrap().map(Result::unwrap).collect()
}

/// 用指令併進正在合的那件：當場停下，先前按過的〔合併〕不算；接在它自己分好的後面，出處不會指到它的別一筆。
#[test]
fn merging_it_into_one_being_merged_stops_that_one() {
    let mut c = Case::new("follow-merge");
    c.says(SAID);
    c.go("review");
    c.review(true, vec![c.row(&[SAID], TALKING, GIST)]);
    c.go("merge");
    let (run, note) = (c.w.run(c.id), "字再放大一點點比較好".to_string());
    c.event(|_, _| Event::Reject {
        run,
        note: note.clone(),
    });
    let old = c.id;
    c.w.exec(
        "UPDATE history SET actor = 'web' WHERE kind = 'rejected'",
        [],
    );
    c.go("review");
    c.review(true, vec![c.row(&[&note], SETTLED, "字放大")]);
    c.sort(CASUAL, None, None);
    let before = rows(&c.w.db, old);
    assert_eq!(before.len(), 3);

    switch(&mut c);
    c.sort(SETTLED, None, Some("只顯示有或沒有"));
    c.go("merge");
    c.press().unwrap();
    c.runs("land");
    c.later();
    let seen = {
        let r = readable(c.w.reader.job(old).unwrap().unwrap());
        r.row.version
    };
    let into = c.id;
    move_to(&c.w.h, old, Move::MergeInto { into }, Actor::Cli { seen }).unwrap();
    c.halted("還有 1 件沒談定（沒貨的要不要排後面）");

    let kinds: Vec<(i64, String)> = c.sorted().into_iter().map(|(n, k, _)| (n, k)).collect();
    let want = [(1, SETTLED), (2, TALKING), (3, SETTLED)];
    assert_eq!(kinds, want.map(|(n, k)| (n, k.to_string())));
    let after = rows(&c.w.db, into).split_off(1);
    assert_eq!(after.len(), 3);
    for (was, now) in before.iter().zip(&after) {
        assert_eq!((was.0.map(|n| n + 1), &was.1), (now.0, &now.1));
        let src = match was.2.starts_with("talk:") {
            true => was.2.clone(),
            false => format!("was:{old}:{}", was.2),
        };
        assert_eq!((&src, was.3), (&now.2, now.3), "他說的時間照抄");
        assert!(now.4 > was.4, "記下的時間是抄的這一刻");
    }
    let from = |head: &str| before.iter().any(|r| r.2.starts_with(head));
    assert!(from("chat:") && from("history:") && from("talk:"));
    assert_eq!(rows(&c.w.db, old), before, "舊的那件一列都不動");

    // 那邊談定了、再按一次才合。
    c.refused(Case::press);
    c.sort(SETTLED, Some(2), Some("沒貨的排後面"));
    c.press().unwrap();
    c.runs("land");
}

/// 帶過去的是談定過的：那件先前按的〔合併〕答應的不是這個，一樣停下。從來沒有還在談的不影響正在合的。
#[test]
fn only_what_was_ever_open_takes_back_his_consent() {
    for talked in [false, true] {
        let mut c = Case::new(&format!("follow-settled-{talked}"));
        if talked {
            c.talk();
            c.settle();
        } else {
            c.sort(SETTLED, None, Some("字放大"));
        }
        let old = switch(&mut c);
        c.go("merge");
        c.press().unwrap();
        let version = c.now().row.version;
        merge(&c, old);
        if talked {
            c.halted("談定的內容剛改過");
        } else {
            c.runs("land");
            assert_eq!(c.now().row.version, version);
        }
        assert_eq!(c.sorted().len(), 1);
    }
}

/// 帶過去的是談定過的，那件開著〔做到好〕、還在寫程式：走到合併要停下等他按，不能自己合。
/// 只抄每一條的現況就會自己合：看不出它曾經是還在談。
#[test]
fn what_was_settled_before_still_stops_one_going_through() {
    let mut c = Case::new("follow-settled-through");
    c.talk();
    c.settle();
    let old = switch(&mut c);
    c.tick(GrantWhat::Through);
    c.go("code");
    merge(&c, old);
    c.runs("code");
    c.go("land");
    c.waits("merge");
    assert!(
        matches!(c.why(), Some(ThroughStop::JustSettled(_))),
        "{:?}",
        c.why()
    );
}

/// 沒有分過類的併進去，那件什麼都沒變。
#[test]
fn nothing_sorted_changes_nothing() {
    let mut c = Case::new("follow-none");
    c.says(SAID);
    let old = switch(&mut c);
    c.go("merge");
    c.tick(GrantWhat::Merge);
    let version = c.now().row.version;
    merge(&c, old);
    assert_eq!((c.now().row.version, c.ticked()), (version, true));
    assert_eq!(rows(&c.w.db, c.id), []);
}

/// 要併進去的那件狀態讀不出來：照樣併得進去，分好的也帶過去。
#[test]
fn one_that_cannot_be_read_still_takes_it() {
    let mut c = Case::new("follow-broken");
    c.talk();
    let old = switch(&mut c);
    let sql = "UPDATE jobs SET state = '{\"x\":1}', version = version + 1 WHERE id = ?1";
    c.w.exec(sql, [c.id]);
    merge(&c, old);
    assert_eq!(c.sorted(), [(1, TALKING.to_string(), GIST.to_string())]);
}

/// 網頁按〔併進〕，10 秒後才送：到時一樣帶過去。
#[test]
fn the_button_that_waits_ten_seconds_carries_it() {
    let mut c = Case::new("follow-held");
    c.talk();
    let old = switch(&mut c);
    c.go("merge");
    c.waits("merge");
    let seen = readable(c.w.reader.job(old).unwrap().unwrap());
    let (seen, now) = (seen.row.version, c.later());
    let press = serde_json::json!({
        "format": 4, "button": "B31", "action": "job_merge_into", "job": old, "version": seen,
        "check": null, "input": {"into": c.id, "know": "some", "depth": "gist"},
    });
    c.w.h
        .held(HeldWrite::Hold {
            job: old,
            seen,
            slot: held::merge_slot(old),
            press: press.to_string(),
            now,
            due_at: now + held::WAIT_MS,
            into: Some(c.id),
        })
        .unwrap();
    assert_eq!(c.sorted(), [], "還沒到時");
    let mut report = Report::default();
    held::fire_due(&c.w.reader, &c.w.h, now + held::WAIT_MS, &mut report).unwrap();
    assert_eq!(report.fired.len(), 1, "{report:?}");
    c.refused(Case::press);
}

/// 談定三條、兩條寫回主線一條只管這件，再併進一件自己已經有 S1、S2 的：抄過去的成了 S3～S5，都算交代過，
/// 寫回的照舊算在同一條主線、主線沒有多一列；新的那件自己交代的不受影響。
#[test]
fn merging_carries_where_the_settled_ones_went() {
    let mut c = Case::new("follow-settled-to");
    stream(&c, c.id, LINE);
    for gist in [
        "庫存只顯示有或沒有",
        "沒貨的排最後面",
        "示範用 12/20 的資料",
    ] {
        c.sort(SETTLED, None, Some(gist));
    }
    let lines = vec![
        to_main(1, &[1, 2], "只顯示有或沒有；沒貨的排最後面"),
        to_here(2, &[3], "只有這次示範用"),
    ];
    settle(&c, lines);
    let old = switch(&mut c);
    stream(&c, c.id, LINE);
    c.sort(SETTLED, None, Some("書名放大"));
    c.sort(SETTLED, None, Some("按鈕改成藍色"));
    settle(&c, vec![to_here(1, &[1, 2], "只改這一頁")]);
    let before = facts(&c.w.db);

    merge(&c, old);
    let r = &c.w.reader;
    assert_eq!(left(r, c.id), Vec::<i64>::new(), "抄過去的不算還沒交代");
    let view = r.settled_of(c.id).unwrap();
    assert_eq!(view.main.len(), 1);
    let (ns, f, line) = &view.main[0];
    assert_eq!(
        (ns.as_slice(), f.job, line.as_deref()),
        (&[3, 4][..], Some(old), Some(LINE))
    );
    assert_eq!(f.body, "只顯示有或沒有；沒貨的排最後面");
    let here = [
        (vec![5], "只有這次示範用".to_string()),
        (vec![1, 2], "只改這一頁".to_string()),
    ];
    assert_eq!(view.here, here);
    assert_eq!(facts(&c.w.db), before, "主線沒有多一列");
    assert_eq!(cites_point_home(&c.w.db, c.id), (5, 5));
    let shown = r.settled_in(LINE).unwrap();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].said.len(), 2, "抄過去的引的是同一句，只列一次");
    assert_eq!(left(r, old), Vec::<i64>::new(), "舊的那件照舊");
}

/// 交代完、放棄了再重新開啟：另開的那件算交代過；寫回的跟著新的那件，之後新的那件換主線也跟著換。
#[test]
fn opening_it_again_carries_where_they_went() {
    let c = Case::new("follow-settled-reopen");
    c.w.publish(snapshot_of(TABLE, "做一件事"));
    stream(&c, c.id, LINE);
    c.sort(SETTLED, None, Some("庫存只顯示有或沒有"));
    settle(&c, vec![to_main(1, &[1], "只顯示有或沒有")]);
    c.go("merge");
    let reason = foreman::store::Words::new("先不做").unwrap();
    c.w.mv(c.id, Move::Drop { reason });
    c.later();
    let act = ReopenAct {
        job: c.id,
        actor: c.web(),
    };
    let Reopening::Done(new) = c.w.h.reopen(act).unwrap() else {
        panic!("該開得回來");
    };
    let r = &c.w.reader;
    assert_eq!(left(r, new.job), Vec::<i64>::new());
    let view = r.settled_of(new.job).unwrap();
    assert_eq!(view.main.len(), 1);
    assert_eq!(
        (&view.main[0].0, view.main[0].2.as_deref()),
        (&vec![1], Some(LINE))
    );

    stream(&c, new.job, "門市主線");
    assert_eq!(r.settled_in(LINE).unwrap(), []);
    let moved = r.settled_in("門市主線").unwrap();
    assert_eq!(
        moved.iter().map(|f| f.body.as_str()).collect::<Vec<_>>(),
        ["只顯示有或沒有"]
    );
    let view = r.settled_of(new.job).unwrap();
    assert_eq!(view.main[0].2.as_deref(), Some("門市主線"));
    assert_eq!(left(r, new.job), Vec::<i64>::new());
}

/// 開始過、放棄了再重新開啟：另開的那件走到合併一樣停。
#[test]
fn opening_it_again_carries_it() {
    let mut c = Case::new("follow-reopen");
    c.w.publish(snapshot_of(TABLE, "做一件事"));
    c.talk();
    c.go("merge");
    let reason = foreman::store::Words::new("先不做").unwrap();
    c.w.mv(c.id, Move::Drop { reason });
    c.later();
    let act = ReopenAct {
        job: c.id,
        actor: c.web(),
    };
    let Reopening::Done(new) = c.w.h.reopen(act).unwrap() else {
        panic!("該開得回來");
    };
    assert_ne!(new.job, c.id);
    c.id = new.job;
    assert_eq!(c.sorted(), [(1, TALKING.to_string(), GIST.to_string())]);
    c.w.mv(c.id, Move::Start);
    c.go("land");
    c.waits("merge");
    c.refused(Case::press);
}

/// 日子沒到、換一天再看：〔對話〕也帶過去了，分過的指到新的那一則、不再請人分一次；升級前說的到了那邊照樣不用分。
/// 再往後排一次也一樣。
#[test]
fn putting_it_off_carries_it_with_the_words() {
    const DAY: i64 = 86_400_000;
    let mut t = leftovers_common::t("follow-later");
    let day = |n: i64| Some(date(NOW + n * DAY));
    t.left(vec![SaidLeftover {
        look_on: day(-1),
        ..leftovers_common::item("改店名", "later")
    }]);
    let mut job = t.ticks(2)[0];
    let conn = Connection::open(&t.db).unwrap();
    let told = |at: i64, text: &str, must_sort: bool| {
        let sql = "INSERT INTO chat (job_id, who, text, at, run, delivered_at, must_sort) VALUES (?1, 'you', ?2, ?3, 1, ?3, ?4)";
        conn.execute(sql, (job, text, at, must_sort)).unwrap();
    };
    told(1, "升級之前就說過的一句話", false);
    told(2, &format!("字放大一點點比較好。{SAID}"), true);
    told(3, "按鈕改成藍色的好了", true);
    // 隔一陣子又說了一模一樣的一則：各分各的，到了那邊也各指各的。
    told(4, &format!("字放大一點點比較好。{SAID}"), true);
    told(5, "示範只用這一天的資料", true);
    let line = |line| foreman::store::sorted::SortLine {
        line,
        quote: SAID.to_string(),
        kind: TALKING.to_string(),
        on: None,
        gist: Some(GIST.to_string()),
    };
    let demo = foreman::store::sorted::SortLine {
        line: 3,
        quote: "示範只用這一天的資料".to_string(),
        kind: SETTLED.to_string(),
        on: None,
        gist: Some("示範只用這一天".to_string()),
    };
    let write = foreman::store::sorted::SortWrite {
        job,
        lines: vec![line(1), line(2), demo],
        talk: Default::default(),
    };
    t.h.sort_said(write).unwrap();
    // 談定的那條交代成只管這件：換到別天之後跟著過去，不用重來。
    let lines = vec![to_here(1, &[3], "只有這次示範用")];
    t.h.settle_to(SettledWrite { job, lines }).unwrap();
    for (n, days) in [(1, 9), (2, 20)] {
        let Status::Running { run, .. } = t.status(job) else {
            panic!("沒在跑：{:?}", t.status(job));
        };
        let gave = Gave {
            texts: vec![("direction".to_string(), "改店名".to_string())],
            start_check: Some(StartCheck {
                go: false,
                why: "後台還是舊的店名頁".to_string(),
                look_on: day(days),
            }),
            ..Gave::default()
        };
        let act = Act {
            said: Some(Said::Gave(gave)),
            ..Act::new(job, passed(run, None), Actor::Program)
        };
        t.h.apply(act).unwrap();
        job = t.row(job).merged_into.unwrap();

        let reader = t.reader();
        let stops = reader.still_talking_at_merge(job).unwrap().unwrap();
        assert_eq!(stops.list.len(), 2, "第 {n} 次");
        let chat = reader.chat_of(job).unwrap();
        let both = chat.iter().filter(|c| c.text.contains(SAID));
        let both: Vec<String> = both.map(|c| format!("chat:{}#1", c.id)).collect();
        let srcs = rows(&t.db, job).into_iter().filter(|r| r.1 == TALKING);
        let srcs: Vec<String> = srcs.map(|r| r.2).collect();
        assert_eq!(srcs, both);
        assert_eq!(left(&reader, job), Vec::<i64>::new(), "第 {n} 次");
        let here = [(vec![3], "只有這次示範用".to_string())];
        assert_eq!(reader.settled_of(job).unwrap().here, here, "第 {n} 次");
        let left: Vec<String> = (reader.to_sort(job).unwrap().into_iter())
            .map(|s| s.text)
            .collect();
        let again = "字放大一點點比較好";
        assert_eq!(left, [again, "按鈕改成藍色的好了", again]);
        // 到了那天，新的那件開始跑，才能再往後排。
        let ms = foreman::taipei::morning(&day(days).unwrap()).unwrap() - t.now;
        assert_eq!(t.tick_after(ms).started, [job]);
    }
}

/// 換走之後，編輯器裡的 AI 還照舊的編號記還在談：不收、說換成哪一件。收下的話只留在舊的那件，新的照樣合得進去。
/// 日子沒到換一天的也是併進（`merged_into`），跟第一段同一條路。
#[test]
fn sorting_on_the_one_that_moved_is_refused_and_names_the_new_one() {
    let refused = |c: &Case, new: JobId| {
        let before = store_common::dump(&c.w.db);
        let code = readable(c.w.reader.job(new).unwrap().unwrap()).row.code;
        let name = code.unwrap_or_else(|| new.to_string());
        match c.try_sort(TALKING, None, Some(GIST)) {
            Err(StoreError::SaidRefused { why, .. }) => {
                assert!(why.contains(&format!("已經換成 {name}，")), "{why}");
            }
            other => panic!("要不收：{other:?}"),
        }
        assert_eq!(before, store_common::dump(&c.w.db));
    };
    let mut c = Case::new("follow-late-merge");
    let old = switch(&mut c);
    merge(&c, old);
    let new = std::mem::replace(&mut c.id, old);
    refused(&c, new);
    // 照它說的分到新的那件就擋得到。
    c.id = new;
    c.talk();
    c.go("merge");
    c.refused(Case::press);

    let mut c = Case::new("follow-late-reopen");
    c.w.publish(snapshot_of(TABLE, "做一件事"));
    c.go("merge");
    let reason = foreman::store::Words::new("先不做").unwrap();
    c.w.mv(c.id, Move::Drop { reason });
    // 只是放棄、還沒另開：照收，重新開啟時會帶過去。
    c.talk();
    c.later();
    let act = ReopenAct {
        job: c.id,
        actor: c.web(),
    };
    let Reopening::Done(new) = c.w.h.reopen(act).unwrap() else {
        panic!("該開得回來");
    };
    refused(&c, new.job);
    let old = std::mem::replace(&mut c.id, new.job);
    assert_eq!(c.sorted().len(), 1);
    // 另開的那件也放棄了、又從原本那件再開一次：說的是最後開的那件。
    c.w.mv(c.id, Move::Start);
    c.go("code");
    let reason = foreman::store::Words::new("又不做了").unwrap();
    c.w.mv(c.id, Move::Drop { reason });
    c.id = old;
    c.later();
    let act = ReopenAct {
        job: old,
        actor: c.web(),
    };
    let Reopening::Done(last) = c.w.h.reopen(act).unwrap() else {
        panic!("該開得回來");
    };
    assert_ne!(last.job, new.job);
    refused(&c, last.job);
}

/// 併進又併進：出處一層一層留著，擋得到最後那件。
#[test]
fn going_through_two_jobs_still_stops_the_last() {
    let mut c = Case::new("follow-twice");
    c.says(SAID);
    c.go("review");
    c.review(true, vec![c.row(&[SAID], TALKING, GIST)]);
    let first = switch(&mut c);
    merge(&c, first);
    let second = c.id;
    c.id = c.w.open("c", "首頁改版", TABLE, true);
    c.go("merge");
    merge(&c, second);
    let src = &rows(&c.w.db, c.id)[0].2;
    assert!(
        src.starts_with(&format!("was:{second}:was:{first}:chat:")),
        "{src}"
    );
    assert!(matches!(c.press(), Err(StoreError::StillTalking(_))));
}
