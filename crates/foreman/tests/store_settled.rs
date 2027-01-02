//! 談定的事交代去處、主線查得到（`store/settled.rs`）。
//!
//! 每一例都看兩樣：哪幾條還沒交代（`settled_left`）、主線列出什麼（`settled_in`）；用主線名字查的那份（`mainline_settled`）
//! 與交代過、後來不算數的為什麼（`settled_lapsed`）各有一支。他說過的話分好類的那幾列
//! 由測試直接寫進 `said_sorted`（怎麼分、引的是不是他的話由 `store_said` 那幾支測），交代走真的寫入執行緒。
//! 最容易錯的是 AI 重寫自己寫錯的一條、他只收回一條裡的一半、改口之後又談定：除了逐例列舉，
//! 最後一支隨機操作幾百組，拿一份照規則另外算的答案比。
//!
//! 邊界：真的資料檔與寫入的執行緒；沒有指令（`cli_settled.rs` 測）。併進走真的併進（交代過的跟著過去），這裡看算在哪條主線、
//! 之後收回與重新交代；每一條換到別件的路都帶得過去由 `store_follow.rs` 測，重新開啟也在那邊。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::said::{Gave, GaveSettled, Said};
use foreman::store::sorted::{Reviewed, Sentence, SortDone, SortLine, SortWrite};
use foreman::store::{
    Act, Actor, Applied, BoardRow, BoardTable, By, Changed, Edit, EditAct, JobId, Lapse, Lapsed,
    MainFact, MainlineSet, Move, SettleAct, SettleHow, SettledDone, SettledGo, SettledLine,
    SettledWrite, StoreError, Words, WrapUp, topic_key,
};
use foreman::typed::Talk;
use foreman_core::decide::{Event, Status};
use foreman_core::said::{DROPPED, SETTLED, TALKING};
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::{FileError, Value as Fact};
use rusqlite::params;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use web_store::{FLOW, TOPIC_SEEN, World};

struct Desk {
    w: World,
    /// 他說的時間，每句晚一點。
    t: Cell<i64>,
}

impl Desk {
    fn new(test: &str) -> Desk {
        Desk {
            w: World::empty(test),
            t: Cell::new(1_000),
        }
    }

    /// 開一件掛在 `line` 的工作（`None` 是主線空白）。
    fn job(&mut self, key: &'static str, line: Option<&str>) -> JobId {
        let line = line.map(str::to_string);
        self.w.open_with(key, "搜尋結果加上庫存", FLOW, false, |j| {
            j.stream = line.as_deref().and_then(Words::new);
        })
    }

    /// 他說了一句，分成第 `n` 條的 `kind`（新的一條或改那一條）；回那一列的 `seq`。
    fn say(&self, job: JobId, n: i64, kind: &str) -> i64 {
        let t = self.t.get() + 1;
        self.t.set(t);
        let sql = "INSERT INTO said_sorted (job_id, seq, n, kind, gist, quote, src, said_at, at) \
             VALUES (?1, (SELECT coalesce(max(seq), 0) + 1 FROM said_sorted WHERE job_id = ?1), \
                     ?2, ?3, ?4, ?5, ?6, ?7, ?7)";
        let (gist, quote, src) = (
            format!("第 {n} 條"),
            format!("他說的第 {t} 句"),
            format!("chat:1#{t}"),
        );
        self.w.exec(sql, params![job, n, kind, gist, quote, src, t]);
        let sql = "SELECT max(seq) FROM said_sorted WHERE job_id = ?1";
        self.w.sql.query_row(sql, [job], |r| r.get(0)).unwrap()
    }

    fn write(&self, job: JobId, lines: Vec<SettledLine>) -> Result<SettledDone, StoreError> {
        self.w.h.settle_to(SettledWrite { job, lines })
    }

    /// 照這份交代，要收。
    fn settle(&self, job: JobId, lines: Vec<SettledLine>) -> SettledDone {
        self.write(job, lines).unwrap()
    }

    /// 照這份交代，要不收、而且兩張表都沒動；回為什麼。
    fn refused(&self, job: JobId, lines: Vec<SettledLine>) -> String {
        let before = self.count();
        let e = self.write(job, lines).unwrap_err();
        assert!(matches!(e, StoreError::SaidRefused { .. }), "{e}");
        assert_eq!(self.count(), before, "不收卻寫了：{e}");
        e.to_string()
    }

    fn count(&self) -> (i64, i64) {
        let n = |t: &str| {
            let sql = format!("SELECT count(*) FROM {t}");
            self.w.sql.query_row(&sql, [], |r| r.get(0)).unwrap()
        };
        (n("mainline_settled"), n("settled_to"))
    }

    fn left(&self, job: JobId) -> Vec<i64> {
        let left = self.w.reader.settled_left(job).unwrap();
        left.iter().map(|e| e.n).collect()
    }

    fn facts(&self, line: &str) -> Vec<MainFact> {
        self.w.reader.settled_in(line).unwrap()
    }

    /// 主線列出的：主題 → 內容。
    fn shown(&self, line: &str) -> BTreeMap<String, String> {
        let facts = self.facts(line);
        facts.into_iter().map(|f| (f.topic, f.body)).collect()
    }
}

/// 寫回主線：內容就寫「<主題>：<what>」，看得出是哪一次寫的。
fn main(said: &[i64], topic: &str, what: &str, replace: bool) -> SettledLine {
    SettledLine {
        line: 1,
        said: said.to_vec(),
        to: SettledGo::Main {
            topic: topic.to_string(),
            body: what.to_string(),
            replace,
        },
    }
}

fn here(said: &[i64]) -> SettledLine {
    SettledLine {
        line: 1,
        said: said.to_vec(),
        to: SettledGo::Here {
            why: "只有這次示範用".to_string(),
        },
    }
}

/// 第二行起照順序編行號。
fn lines(mut all: Vec<SettledLine>) -> Vec<SettledLine> {
    for (i, l) in all.iter_mut().enumerate() {
        l.line = i + 1;
    }
    all
}

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    (pairs.iter())
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

const LINE: &str = "店內找書";
const STOCK: &str = "搜尋結果的庫存";

/// 一件已經在主線上寫過「庫存」的舊工作，與一件新的；回（舊的, 新的）。
fn old_and_new(d: &mut Desk) -> (JobId, JobId) {
    let old = d.job("old", Some(LINE));
    d.say(old, 1, SETTLED);
    d.settle(old, vec![main(&[1], STOCK, "顯示有幾本", false)]);
    let new = d.job("new", Some(LINE));
    (old, new)
}

/// 沒交代、只管這件、寫回：一條「定了」不是列在還沒交代，就是有去處；不是「定了」的不用交代。
#[test]
fn every_settled_one_is_left_or_has_a_place() {
    let mut d = Desk::new("settled-basic");
    let job = d.job("a", Some(LINE));
    assert_eq!(d.left(job), Vec::<i64>::new(), "沒分過就沒有要交代的");
    d.say(job, 1, SETTLED);
    d.say(job, 2, SETTLED);
    d.say(job, 3, SETTLED);
    d.say(job, 4, TALKING);
    assert_eq!(d.left(job), [1, 2, 3]);

    let done = d.settle(
        job,
        lines(vec![
            main(&[1, 2], STOCK, "只顯示有或沒有", false),
            here(&[3]),
        ]),
    );
    assert_eq!((done.main, done.here, done.left), (1, 1, 0));
    assert_eq!(done.line.as_deref(), Some(LINE));
    assert_eq!(d.left(job), Vec::<i64>::new());
    assert_eq!(d.shown(LINE), map(&[(STOCK, "只顯示有或沒有")]));
    let f = &d.facts(LINE)[0];
    assert_eq!(f.job, Some(job));
    let quotes: Vec<&str> = f.said.iter().map(|(q, _)| q.as_str()).collect();
    assert_eq!(
        quotes,
        ["他說的第 1001 句", "他說的第 1002 句"],
        "原話從分好類的那幾句抄"
    );

    let view = d.w.reader.settled_of(job).unwrap();
    assert_eq!(view.main.len(), 1);
    assert_eq!(view.main[0].0, [1, 2]);
    assert_eq!(view.here, [(vec![3], "只有這次示範用".to_string())]);
    assert_eq!(view.topics, [STOCK]);

    // 還在談的不用交代：寫了不收。
    let why = d.refused(job, vec![here(&[4])]);
    assert!(why.contains("S4 現在是還在談，只有定了的要交代"), "{why}");
}

/// 他改成不要了、還在談、改了內容：靠它寫回的那條就不列，也不會退回更早定的；要重新交代才算交代完。
#[test]
fn when_he_changes_his_mind_the_line_goes_and_the_older_does_not_come_back() {
    for to in [DROPPED, TALKING, SETTLED] {
        let mut d = Desk::new(&format!("settled-recant-{to}"));
        let (_, new) = old_and_new(&mut d);
        d.say(new, 1, SETTLED);
        d.settle(new, vec![main(&[1], STOCK, "只顯示有或沒有", true)]);
        assert_eq!(d.shown(LINE), map(&[(STOCK, "只顯示有或沒有")]));

        d.say(new, 1, to);
        assert_eq!(
            d.shown(LINE),
            map(&[]),
            "{to}：舊的「顯示有幾本」不會跑回來"
        );
        let want: &[i64] = if to == SETTLED { &[1] } else { &[] };
        assert_eq!(d.left(new), want, "{to}");
        if to == SETTLED {
            // 改了內容、寫回同主題：寫不寫「換掉舊的」都收，換掉過列得出他前一次定的。
            for replace in [false, true] {
                d.settle(
                    new,
                    vec![main(&[1], STOCK, "有或沒有，沒貨的排後面", replace)],
                );
                assert_eq!(d.shown(LINE), map(&[(STOCK, "有或沒有，沒貨的排後面")]));
            }
            let olds: Vec<String> = d.facts(LINE)[0]
                .olds
                .iter()
                .map(|o| o.body.clone())
                .collect();
            assert_eq!(olds, ["只顯示有或沒有", "顯示有幾本"]);
        }
    }
}

/// 審查一次替同一條寫兩列：交代時記的是最後那一列，照樣算交代完。同主題寫三次，前兩次都在換掉過。
#[test]
fn two_rows_for_one_line_and_three_times_on_one_topic() {
    let mut d = Desk::new("settled-rows");
    let (old, new) = old_and_new(&mut d);
    d.say(new, 1, SETTLED);
    d.say(new, 1, SETTLED);
    d.settle(new, vec![main(&[1], STOCK, "只顯示有或沒有", true)]);
    assert_eq!(d.left(new), Vec::<i64>::new());
    let third = d.job("third", Some(LINE));
    d.say(third, 1, SETTLED);
    d.settle(
        third,
        vec![main(&[1], STOCK, "有幾本，五本以上寫很多", true)],
    );
    let f = &d.facts(LINE)[0];
    assert_eq!(
        (f.job, f.body.as_str()),
        (Some(third), "有幾本，五本以上寫很多")
    );
    let olds: Vec<(Option<JobId>, &str)> =
        f.olds.iter().map(|o| (o.job, o.body.as_str())).collect();
    assert_eq!(
        olds,
        [(Some(new), "只顯示有或沒有"), (Some(old), "顯示有幾本")]
    );
}

/// AI 把寫錯的一條改寫成只管這件、換主題、拆成兩條：主線列出現在還算數的，被它蓋掉的舊定案會回來。
#[test]
fn rewriting_a_wrong_line_brings_back_what_it_covered() {
    let mut d = Desk::new("settled-rewrite");
    let (_, new) = old_and_new(&mut d);
    d.say(new, 1, SETTLED);
    d.say(new, 2, SETTLED);
    d.settle(
        new,
        vec![main(&[1, 2], STOCK, "只顯示有或沒有；沒貨的排後面", true)],
    );

    // 寫錯了：S1、S2 其實只管這件。
    d.settle(new, vec![here(&[1, 2])]);
    assert_eq!(d.shown(LINE), map(&[(STOCK, "顯示有幾本")]));

    // 主題寫錯再改對：寫到「排序」，再改回「庫存」。
    d.settle(new, vec![main(&[1, 2], "排序", "沒貨的排後面", false)]);
    assert_eq!(
        d.shown(LINE),
        map(&[(STOCK, "顯示有幾本"), ("排序", "沒貨的排後面")])
    );
    d.settle(new, vec![main(&[1, 2], STOCK, "只顯示有或沒有", true)]);
    assert_eq!(
        d.shown(LINE),
        map(&[(STOCK, "只顯示有或沒有")]),
        "排序那列重寫過，當成沒寫過"
    );

    // 一列引兩條再拆開。
    d.settle(
        new,
        lines(vec![
            main(&[1], STOCK, "只顯示有或沒有", true),
            main(&[2], "排序", "沒貨的排後面", false),
        ]),
    );
    assert_eq!(
        d.shown(LINE),
        map(&[(STOCK, "只顯示有或沒有"), ("排序", "沒貨的排後面")])
    );
    assert_eq!(d.left(new), Vec::<i64>::new());
}

/// AI 重寫自己那列：不用寫「換掉舊的」；那列當初換掉過別人的，舊的那列先算回來了，要再寫一次。
#[test]
fn rewriting_own_line_needs_replace_only_when_it_covered_another() {
    let mut d = Desk::new("settled-own");
    let job = d.job("a", Some(LINE));
    d.say(job, 1, SETTLED);
    d.settle(job, vec![main(&[1], STOCK, "只顯示有或沒有", false)]);
    d.settle(
        job,
        vec![main(&[1], STOCK, "只顯示有或沒有（含門市）", false)],
    );
    assert_eq!(d.shown(LINE), map(&[(STOCK, "只顯示有或沒有（含門市）")]));

    let mut d = Desk::new("settled-own-covered");
    let (_, new) = old_and_new(&mut d);
    d.say(new, 1, SETTLED);
    d.settle(new, vec![main(&[1], STOCK, "只顯示有或沒有", true)]);
    let why = d.refused(
        new,
        vec![main(&[1], STOCK, "只顯示有或沒有（含門市）", false)],
    );
    assert!(
        why.contains("已經有「搜尋結果的庫存」：顯示有幾本"),
        "{why}"
    );
    d.settle(
        new,
        vec![main(&[1], STOCK, "只顯示有或沒有（含門市）", true)],
    );
    assert_eq!(d.shown(LINE), map(&[(STOCK, "只顯示有或沒有（含門市）")]));
}

/// 別件比較晚說的已經改成不要了，再寫同主題：照收、不用換掉，也不會讓更早的回來。
#[test]
fn a_later_dropped_one_does_not_block_or_bring_back() {
    let mut d = Desk::new("settled-later-dropped");
    let (_, mid) = old_and_new(&mut d);
    let late = d.job("late", Some(LINE));
    d.say(mid, 1, SETTLED);
    d.say(late, 1, SETTLED);
    d.settle(late, vec![main(&[1], STOCK, "不顯示", true)]);
    d.say(late, 1, DROPPED);
    assert_eq!(d.shown(LINE), map(&[]));
    d.settle(mid, vec![main(&[1], STOCK, "只顯示有或沒有", false)]);
    assert_eq!(
        d.shown(LINE),
        map(&[(STOCK, "只顯示有或沒有")]),
        "之後才寫的蓋不掉"
    );
}

/// 一列引兩條、他只收回一條：另一條改成只管這件、換到別的主題、寫回同主題，更早定的都不會回來。
#[test]
fn he_takes_back_half_of_a_line() {
    for next in ["here", "other", "same"] {
        let mut d = Desk::new(&format!("settled-half-{next}"));
        let (_, new) = old_and_new(&mut d);
        d.say(new, 1, SETTLED);
        d.say(new, 2, SETTLED);
        d.settle(
            new,
            vec![main(&[1, 2], STOCK, "只顯示有或沒有；沒貨的排後面", true)],
        );
        d.say(new, 1, DROPPED);
        assert_eq!(d.left(new), [2], "{next}：同一列的另一條也要重新交代");
        assert_eq!(d.shown(LINE), map(&[]), "{next}");
        match next {
            "here" => drop(d.settle(new, vec![here(&[2])])),
            "other" => drop(d.settle(new, vec![main(&[2], "排序", "沒貨的排後面", false)])),
            _ => drop(d.settle(new, vec![main(&[2], STOCK, "沒貨的排後面", false)])),
        }
        let want = match next {
            "here" => map(&[]),
            "other" => map(&[("排序", "沒貨的排後面")]),
            _ => map(&[(STOCK, "沒貨的排後面")]),
        };
        assert_eq!(d.shown(LINE), want, "{next}：「顯示有幾本」不會回來");
        assert_eq!(d.left(new), Vec::<i64>::new());
    }
}

/// 他先說再想想、後來談定成別的，或直接改了內容，接著寫到別的主題或只管這件：更早定的不會回來。
#[test]
fn after_talking_or_changing_the_older_stays_gone() {
    for (via, next) in [
        (TALKING, "other"),
        (TALKING, "here"),
        (SETTLED, "other"),
        (SETTLED, "here"),
    ] {
        let mut d = Desk::new(&format!("settled-after-{via}-{next}"));
        let (_, new) = old_and_new(&mut d);
        d.say(new, 1, SETTLED);
        d.settle(new, vec![main(&[1], STOCK, "只顯示有或沒有", true)]);
        if via == TALKING {
            d.say(new, 1, TALKING);
        }
        d.say(new, 1, SETTLED);
        assert_eq!(d.left(new), [1], "{via}：改了要重新交代");
        match next {
            "other" => drop(d.settle(new, vec![main(&[1], "排序", "沒貨的排後面", false)])),
            _ => drop(d.settle(new, vec![here(&[1])])),
        }
        assert!(!d.shown(LINE).contains_key(STOCK), "{via} {next}");
    }
}

/// 寫錯主題換掉別件的、他又改了那句：那個主題變成沒有定案，回覆帶出舊的；在原本那件重新交代就回來。
#[test]
fn a_topic_left_empty_is_named_with_its_old_text() {
    let mut d = Desk::new("settled-gone");
    let (old, new) = old_and_new(&mut d);
    d.say(new, 1, SETTLED);
    d.settle(new, vec![main(&[1], STOCK, "排序照書名", true)]);
    d.say(new, 1, SETTLED);
    let done = d.settle(new, vec![main(&[1], "排序", "照書名", false)]);
    assert_eq!(d.shown(LINE), map(&[("排序", "照書名")]));
    let gone: Vec<(&str, &str)> = done
        .gone
        .iter()
        .map(|g| (g.topic.as_str(), g.body.as_str()))
        .collect();
    assert_eq!(gone, [(STOCK, "顯示有幾本")]);
    assert!(
        done.gone[0].job.ends_with(&old.to_string()),
        "{:?}",
        done.gone
    );

    d.settle(old, vec![main(&[1], STOCK, "顯示有幾本", false)]);
    assert_eq!(
        d.shown(LINE),
        map(&[(STOCK, "顯示有幾本"), ("排序", "照書名")])
    );
}

/// 寫入不收的幾種，整份都沒寫進去。
#[test]
fn refused_writes_keep_nothing() {
    let mut d = Desk::new("settled-refused");
    let (old, new) = old_and_new(&mut d);
    d.say(new, 1, SETTLED);
    d.say(new, 2, SETTLED);

    let why = d.refused(new, vec![main(&[1], STOCK, "只顯示有或沒有", false)]);
    assert!(
        why.contains("已經有「搜尋結果的庫存」：顯示有幾本（"),
        "{why}"
    );
    assert!(
        why.contains("寫成「寫回主線「搜尋結果的庫存」（換掉舊的）：…」"),
        "{why}"
    );

    let why = d.refused(new, vec![main(&[1], "排序", "沒貨的排後面", true)]);
    assert!(
        why.contains("沒有「排序」這個主題，不用寫「（換掉舊的）」"),
        "{why}"
    );

    // 同一份裡兩行同主題（只差括號註記與全形）；一行不合格，前面合格的那行也不存。
    let both = lines(vec![
        here(&[2]),
        main(&[1], STOCK, "只顯示有或沒有", true),
        main(&[2], "搜尋結果的庫存（12/29 定）", "x", true),
    ]);
    let why = d.refused(new, both);
    assert!(
        why.contains("第 3 行") && why.contains("S2 在這份裡寫了兩次"),
        "{why}"
    );
    let same = lines(vec![
        main(&[1], STOCK, "只顯示有或沒有", true),
        main(&[2], "搜尋結果的庫存（12/29 定）", "x", true),
    ]);
    assert!(d.refused(new, same).contains("跟第 1 行是同一個主題"));

    // 同一件另一條已經寫了同主題。
    d.settle(new, vec![main(&[1], STOCK, "只顯示有或沒有", true)]);
    let why = d.refused(new, vec![main(&[2], STOCK, "沒貨的排後面", false)]);
    assert!(
        why.contains("已經有「搜尋結果的庫存」：只顯示有或沒有"),
        "{why}"
    );

    // 拿他比較早說的話去換比較晚說的。
    let early = d.job("early", Some(LINE));
    let sql = "INSERT INTO said_sorted VALUES (?1, 1, 1, 'settled', '早', '他很早說的', 'chat:9#0', 5, 5)";
    d.w.exec(sql, [early]);
    let why = d.refused(early, vec![main(&[1], STOCK, "顯示有幾本", true)]);
    assert!(
        why.contains("是他後來在") && why.contains("改寫成只管這件"),
        "{why}"
    );

    // 整個主題都在括號裡、沒有這條、空的。
    let why = d.refused(new, vec![main(&[2], "（暫定）", "x", false)]);
    assert!(why.contains("整個在括號裡"), "{why}");
    assert!(d.refused(new, vec![here(&[9])]).contains("沒有 S9 這一條"));
    assert!(
        d.refused(new, vec![main(&[2], STOCK, " ", true)])
            .contains("內容是空的")
    );
    let long = "長".repeat(41);
    assert!(
        d.refused(new, vec![main(&[2], &long, "x", false)])
            .contains("主題最多 40 字，現在 41 字")
    );
    let _ = old;
}

/// 主題怎麼比：跟舊看板同規則。
#[test]
fn topics_compare_like_the_old_board() {
    let same = [
        "搜尋結果的庫存",
        "**搜尋結果的庫存**",
        "搜尋結果的庫存（2026-12-29，C1090）",
        "搜尋結果的庫存 (12/29) (改過)",
        "`搜尋結果的庫存`",
    ];
    for t in same {
        assert_eq!(topic_key(t), "搜尋結果的庫存", "{t}");
    }
    assert_eq!(topic_key("ＣＩ　設定"), "ci 設定");
    assert_eq!(topic_key("（暫定）"), "");
    assert_eq!(topic_key("a (b (c))"), "a (b (c))", "括號裡還有括號的不拿");
}

/// 主線空白的照樣交代得完；之後補上主線，那條主線就查得到。換主線，跟著新的走。
#[test]
fn a_job_without_a_mainline_still_settles() {
    let mut d = Desk::new("settled-blank");
    let job = d.job("a", None);
    d.say(job, 1, SETTLED);
    let done = d.settle(job, vec![main(&[1], STOCK, "只顯示有或沒有", false)]);
    assert_eq!((done.line, done.left), (None, 0));
    assert_eq!(d.left(job), Vec::<i64>::new());
    let view = d.w.reader.settled_of(job).unwrap();
    assert_eq!((view.line, view.topics), (None, vec![STOCK.to_string()]));

    // 另一件也空白：不算同一條，同主題照收。
    let other = d.job("b", None);
    d.say(other, 1, SETTLED);
    d.settle(other, vec![main(&[1], STOCK, "不顯示", false)]);

    d.w.exec(
        "UPDATE jobs SET stream = ?1, version = version + 1 WHERE id = ?2",
        params![LINE, job],
    );
    assert_eq!(d.shown(LINE), map(&[(STOCK, "只顯示有或沒有")]));
    d.w.exec(
        "UPDATE jobs SET stream = '門市主線', version = version + 1 WHERE id = ?1",
        [job],
    );
    assert_eq!(d.shown(LINE), map(&[]));
    assert_eq!(d.shown("門市主線"), map(&[(STOCK, "只顯示有或沒有")]));
}

/// 走寫入那層的兩條路換主線，談定的事也跟著走：登記主線時補上的、`job edit --stream` 改的。
#[test]
fn filling_or_editing_the_mainline_carries_what_was_settled() {
    let mut d = Desk::new("settled-filled");
    let job = d.job("a", None);
    d.say(job, 1, SETTLED);
    d.settle(job, vec![main(&[1], STOCK, "只顯示有或沒有", false)]);
    let sql = "SELECT project FROM jobs WHERE id = ?1";
    let project: String = d.w.sql.query_row(sql, [job], |r| r.get(0)).unwrap();
    assert_eq!(d.shown(LINE), map(&[]));
    let line = |name: &str, projects: Vec<Words>| MainlineSet {
        name: Words::new(name).unwrap(),
        projects,
        olds: Vec::new(),
    };
    let done =
        d.w.h
            .set_mainline(line(LINE, vec![Words::new(&project).unwrap()]));
    assert_eq!(done.unwrap().filled.len(), 1);
    assert_eq!(d.shown(LINE), map(&[(STOCK, "只顯示有或沒有")]));

    d.w.h.set_mainline(line("門市主線", Vec::new())).unwrap();
    let sql = "SELECT version FROM jobs WHERE id = ?1";
    let seen = d.w.sql.query_row(sql, [job], |r| r.get(0)).unwrap();
    let to = Edit::Stream(Words::new("門市主線"));
    d.w.h
        .edit_job(EditAct::new(job, to, Actor::Cli { seen }))
        .unwrap();
    assert_eq!(d.shown(LINE), map(&[]));
    assert_eq!(d.shown("門市主線"), map(&[(STOCK, "只顯示有或沒有")]));
}

/// 把一件工作換到 `line`（`None` 是改成空白）。
fn move_to(d: &Desk, job: JobId, line: Option<&str>) {
    d.w.exec(
        "UPDATE jobs SET stream = ?1, version = version + 1 WHERE id = ?2",
        params![line, job],
    );
}

/// 他在別處改口的那列，之後才補上或換到這條主線：只讓它當初換掉過的失效，
/// 這條主線上別件寫的定案照樣查得到、照樣算交代完。
#[test]
fn a_recant_elsewhere_does_not_wipe_the_new_mainline() {
    for from in [None, Some("門市主線")] {
        let mut d = Desk::new(&format!("settled-move-recant-{}", from.is_some()));
        let (old, _) = old_and_new(&mut d);
        let moving = d.job("moving", from);
        d.say(moving, 1, SETTLED);
        d.settle(moving, vec![main(&[1], STOCK, "不顯示", false)]);
        d.say(moving, 1, DROPPED);
        move_to(&d, moving, Some(LINE));
        assert_eq!(
            d.shown(LINE),
            map(&[(STOCK, "顯示有幾本")]),
            "{from:?}：別處的改口不會蓋掉這條主線上的"
        );
        assert_eq!(
            d.left(old),
            Vec::<i64>::new(),
            "{from:?}：寫回的那件照樣算交代完"
        );
    }
}

/// 在這條主線換掉別件的那列，他改口之後那件換去別條主線：被換掉的舊定案不會在這條跑回來。
#[test]
fn a_recanted_line_that_moves_away_does_not_bring_back_what_it_covered() {
    let mut d = Desk::new("settled-move-away");
    let (_, new) = old_and_new(&mut d);
    d.say(new, 1, SETTLED);
    d.settle(new, vec![main(&[1], STOCK, "只顯示有或沒有", true)]);
    d.say(new, 1, DROPPED);
    move_to(&d, new, Some("門市主線"));
    assert_eq!(d.shown(LINE), map(&[]), "他不要的舊定案不會回來");
    assert_eq!(d.shown("門市主線"), map(&[]));
}

/// 併進別件：主線空白的算進併進的那件的主線；自己有主線的照自己的；併進之後不能再在原本那件交代。
/// 併進的那件兩條都算交代過，列出時帶著各自算在哪條主線（自己有主線的那條跟這件不同，`cli_settled.rs` 看標示）。
#[test]
fn a_merged_job_counts_where_it_belongs() {
    let mut d = Desk::new("settled-merge");
    let into = d.job("into", Some(LINE));
    let blank = d.job("blank", None);
    let own = d.job("own", Some("門市主線"));
    for (job, what) in [(blank, "只顯示有或沒有"), (own, "顯示有幾本")] {
        d.say(job, 1, SETTLED);
        d.settle(job, vec![main(&[1], STOCK, what, false)]);
        d.w.mv(job, Move::MergeInto { into });
    }
    assert_eq!(d.shown(LINE), map(&[(STOCK, "只顯示有或沒有")]));
    assert_eq!(d.shown("門市主線"), map(&[(STOCK, "顯示有幾本")]));
    let why = d.refused(blank, vec![here(&[1])]);
    assert!(why.contains("這件已經換成"), "{why}");

    assert_eq!(d.left(into), Vec::<i64>::new());
    let view = d.w.reader.settled_of(into).unwrap();
    let went: Vec<(Vec<i64>, &str, Option<&str>)> = (view.main.iter())
        .map(|(ns, f, line)| (ns.clone(), f.body.as_str(), line.as_deref()))
        .collect();
    let want = [
        (vec![1], "只顯示有或沒有", Some(LINE)),
        (vec![2], "顯示有幾本", Some("門市主線")),
    ];
    assert_eq!(went, want);
    assert_eq!(view.line.as_deref(), Some(LINE));
}

/// 併進之後他在新的那件收回其中一條：主線就不列那條，被它換掉過的更早的也不回來，跟沒併進時一樣。
#[test]
fn taking_one_back_after_the_merge_does_not_bring_back_the_older() {
    let mut d = Desk::new("settled-merge-recant");
    let (_, mover) = old_and_new(&mut d);
    d.say(mover, 1, SETTLED);
    d.settle(mover, vec![main(&[1], STOCK, "只顯示有或沒有", true)]);
    let into = d.job("into", Some(LINE));
    d.say(into, 1, SETTLED);
    d.settle(into, vec![here(&[1])]);
    d.w.mv(mover, Move::MergeInto { into });
    assert_eq!(d.left(into), Vec::<i64>::new());
    assert_eq!(d.shown(LINE), map(&[(STOCK, "只顯示有或沒有")]));

    d.say(into, 2, DROPPED);
    assert_eq!(d.shown(LINE), map(&[]), "被它換掉過的不回來");
    assert_eq!(d.left(into), Vec::<i64>::new(), "不要了的不用交代");
}

/// 主線空白時寫的，併進有主線的那件、或之後補上主線：同主題比主線原有的晚說，直接算數，不用寫「（換掉舊的）」，
/// 原有的列在換掉過；他之後收回晚說的那條，主線原有的回來（他從沒說過要換掉它）。
#[test]
fn a_blank_one_joining_a_mainline_wins_when_said_later() {
    for merged in [true, false] {
        let mut d = Desk::new(&format!("settled-blank-joins-{merged}"));
        let (_, into) = old_and_new(&mut d);
        let blank = d.job("blank", None);
        d.say(blank, 1, SETTLED);
        d.settle(blank, vec![main(&[1], STOCK, "只顯示有或沒有", false)]);
        let job = match merged {
            true => {
                d.w.mv(blank, Move::MergeInto { into });
                into
            }
            false => {
                move_to(&d, blank, Some(LINE));
                blank
            }
        };
        assert_eq!(d.shown(LINE), map(&[(STOCK, "只顯示有或沒有")]), "{merged}");
        let olds: Vec<String> = d.facts(LINE)[0]
            .olds
            .iter()
            .map(|o| o.body.clone())
            .collect();
        assert_eq!(olds, ["顯示有幾本"], "{merged}：原有的在換掉過");
        assert_eq!(d.left(job), Vec::<i64>::new(), "{merged}");

        d.say(job, 1, DROPPED);
        assert_eq!(
            d.shown(LINE),
            map(&[(STOCK, "顯示有幾本")]),
            "{merged}：原有的回來"
        );
    }
}

/// 併進前在自己主線寫的，AI 在新的那件重新交代到這件的主線：算 AI 改寫，原本那條回到更早定的那筆，
/// 新的寫在這件的主線。
#[test]
fn settling_it_again_after_the_merge_moves_it_and_brings_back_the_older() {
    let mut d = Desk::new("settled-merge-again");
    let first = d.job("first", Some("門市主線"));
    d.say(first, 1, SETTLED);
    d.settle(first, vec![main(&[1], STOCK, "最早定的", false)]);
    let own = d.job("own", Some("門市主線"));
    d.say(own, 1, SETTLED);
    d.settle(own, vec![main(&[1], STOCK, "顯示有幾本", true)]);
    let into = d.job("into", Some(LINE));
    d.w.mv(own, Move::MergeInto { into });
    let line = |d: &Desk| d.w.reader.settled_of(into).unwrap().main[0].2.clone();
    assert_eq!(line(&d).as_deref(), Some("門市主線"));
    assert_eq!(d.left(into), Vec::<i64>::new());

    d.settle(into, vec![main(&[1], STOCK, "顯示有幾本", false)]);
    assert_eq!(d.shown("門市主線"), map(&[(STOCK, "最早定的")]));
    assert_eq!(d.shown(LINE), map(&[(STOCK, "顯示有幾本")]));
    assert_eq!(line(&d).as_deref(), Some(LINE));
    assert_eq!(d.left(into), Vec::<i64>::new());
}

/// 登記過的主線，用舊名字、舊代號查也查得到；工作上寫的是舊名字也算進那條。
#[test]
fn old_names_find_the_same_mainline() {
    let mut d = Desk::new("settled-olds");
    let job = d.job("a", Some("P9001"));
    d.w.put(
        "mainlines",
        serde_json::json!({"name": LINE, "created_at": 1}),
    );
    d.w.put(
        "mainline_olds",
        serde_json::json!({"code": "P9001", "label": "店內找書主線", "mainline": LINE}),
    );
    d.say(job, 1, SETTLED);
    d.settle(job, vec![main(&[1], STOCK, "只顯示有或沒有", false)]);
    for name in [LINE, "P9001", "店內找書主線"] {
        assert_eq!(d.shown(name), map(&[(STOCK, "只顯示有或沒有")]), "{name}");
    }
}

/// 用主線名字查（`mainline_settled`）的「現在沒有定案的主題」：他改口之後列、重新交代之後不列、一直算數的不列；
/// 現在算數的那幾件跟 `settled_in`、從工作找到同一條主線（`settled_of`）列的一樣。
#[test]
fn gone_in_lists_only_topics_without_a_standing_fact() {
    let mut d = Desk::new("settled-gone-in");
    let (_, new) = old_and_new(&mut d);
    d.say(new, 1, SETTLED);
    d.say(new, 2, SETTLED);
    d.settle(
        new,
        lines(vec![
            main(&[1], STOCK, "只顯示有或沒有", true),
            main(&[2], "排序", "照書名", false),
        ]),
    );
    let topics = |f: &[MainFact]| -> Vec<String> { f.iter().map(|f| f.topic.clone()).collect() };
    let found = d.w.reader.mainline_settled(LINE).unwrap();
    assert!(found.listed, "一條都沒登記過時什麼名字都算");
    assert_eq!(found.name, LINE);
    assert!(found.gone.is_empty(), "都還算數：{:?}", found.gone);

    d.say(new, 1, SETTLED);
    let found = d.w.reader.mainline_settled(LINE).unwrap();
    assert_eq!(topics(&found.now), ["排序"]);
    let gone: Vec<(&str, &str)> = (found.gone.iter())
        .map(|f| (f.topic.as_str(), f.body.as_str()))
        .collect();
    assert_eq!(gone, [(STOCK, "顯示有幾本")], "一直算數的「排序」不列");
    let view = d.w.reader.settled_of(new).unwrap();
    assert_eq!(view.topics, topics(&found.now), "從工作找與用名字查一樣");
    assert_eq!(topics(&d.facts(LINE)), topics(&found.now));

    d.settle(
        new,
        vec![main(&[1], STOCK, "有或沒有，沒貨的排後面", false)],
    );
    let found = d.w.reader.mainline_settled(LINE).unwrap();
    assert!(found.gone.is_empty(), "重新交代之後不列：{:?}", found.gone);
    assert_eq!(topics(&found.now), [STOCK, "排序"]);
}

/// 交代過、後來不算數的每一條說得出為什麼：他改了這條、改了一起交代的別條、AI 把一起交代的別條重新交代到別處、
/// 只管這件的被改；兩種同時成立時取前面那種。從沒交代過的不列。
#[test]
fn lapsed_says_which_one_changed() {
    let lapse = |n: i64, topic: Option<&str>, why: Lapse| Lapsed {
        n,
        topic: topic.map(str::to_string),
        why,
    };
    // 他改這條、改一起交代的別條；只管這件的被改；從沒交代過的。
    let mut d = Desk::new("settled-lapsed");
    let job = d.job("a", Some(LINE));
    for n in 1..=4 {
        d.say(job, n, SETTLED);
    }
    d.settle(
        job,
        lines(vec![
            main(&[1, 2], STOCK, "只顯示有或沒有", false),
            here(&[3]),
        ]),
    );
    assert_eq!(d.w.reader.settled_lapsed(job).unwrap(), [], "S4 從沒交代過");
    d.say(job, 1, SETTLED);
    d.say(job, 3, SETTLED);
    assert_eq!(
        d.w.reader.settled_lapsed(job).unwrap(),
        [
            lapse(1, Some(STOCK), Lapse::Changed),
            lapse(2, Some(STOCK), Lapse::WithChanged(vec![1])),
            lapse(3, None, Lapse::Changed),
        ]
    );
    assert_eq!(d.left(job), [1, 2, 3, 4]);

    // AI 把一起交代的別條重新交代到別處。
    let mut d = Desk::new("settled-lapsed-redone");
    let job = d.job("a", Some(LINE));
    d.say(job, 1, SETTLED);
    d.say(job, 2, SETTLED);
    d.settle(job, vec![main(&[1, 2], STOCK, "只顯示有或沒有", false)]);
    d.settle(job, vec![here(&[1])]);
    assert_eq!(
        d.w.reader.settled_lapsed(job).unwrap(),
        [lapse(2, Some(STOCK), Lapse::WithRedone(vec![1]))]
    );

    // 同時成立：S3 被重新交代、S1 被他改了；S1 說他改了這條，S2 說的是 S1 他改了（不是 S3 重新交代）。
    let mut d = Desk::new("settled-lapsed-both");
    let job = d.job("a", Some(LINE));
    for n in 1..=3 {
        d.say(job, n, SETTLED);
    }
    d.settle(job, vec![main(&[1, 2, 3], STOCK, "只顯示有或沒有", false)]);
    d.settle(job, vec![here(&[3])]);
    d.say(job, 1, SETTLED);
    assert_eq!(
        d.w.reader.settled_lapsed(job).unwrap(),
        [
            lapse(1, Some(STOCK), Lapse::Changed),
            lapse(2, Some(STOCK), Lapse::WithChanged(vec![1])),
        ]
    );
}

/// 背景的寫入執行緒以外沒有別條路：工作結束的時機跟現在一樣，有還沒交代的照樣放棄得掉（這一段還不擋）。
#[test]
fn left_ones_do_not_stop_a_job_yet() {
    let mut d = Desk::new("settled-not-yet");
    let job = d.job("a", Some(LINE));
    d.say(job, 1, SETTLED);
    d.w.mv(
        job,
        foreman::store::Move::Drop {
            reason: Words::new("不做了").unwrap(),
        },
    );
    assert_eq!(d.left(job), [1], "放棄了照樣列得出來");
    d.settle(job, vec![here(&[1])]);
    assert_eq!(d.left(job), Vec::<i64>::new(), "結束了的也收");
}

/// 固定種子的亂數（splitmix64），跟 `github_random.rs` 同一份。
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
    fn pick<T: Copy>(&mut self, all: &[T]) -> T {
        all[usize::try_from(self.below(all.len() as u64)).unwrap()]
    }
}

/// 照規則另外算的那份：每一筆交代、哪幾列被他改口（`flag`）、哪幾列被改口的那列蓋掉之後不能再算數（`ban`）。
#[derive(Default)]
struct Book {
    /// （編號, 哪件, 第幾條, 那時的最後一列, 寫回的那列）
    cites: Vec<(i64, JobId, i64, i64, Option<i64>)>,
    flag: BTreeSet<i64>,
    ban: BTreeSet<i64>,
}

impl Book {
    fn read(d: &Desk) -> Vec<(i64, JobId, i64, i64, Option<i64>)> {
        let sql = "SELECT id, job_id, n, seq, settled FROM settled_to ORDER BY id";
        let mut stmt = d.w.sql.prepare(sql).unwrap();
        let rows = stmt.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        });
        rows.unwrap().map(Result::unwrap).collect()
    }

    fn last(&self, job: JobId, n: i64) -> Option<(i64, JobId, i64, i64, Option<i64>)> {
        self.cites
            .iter()
            .rev()
            .find(|c| c.1 == job && c.2 == n)
            .copied()
    }

    /// 引這列的某一條後面還有下一次交代。
    fn rewritten(&self, row: i64) -> bool {
        (self.cites.iter().filter(|c| c.4 == Some(row))).any(|c| {
            self.cites
                .iter()
                .any(|o| o.1 == c.1 && o.2 == c.2 && o.0 > c.0)
        })
    }
}

/// 那列引的話裡，他最晚說的時間；從舊看板抄來的用抄的時候記下的，沒寫日期是 0。
fn said_at(d: &Desk, row: i64) -> i64 {
    let sql = "SELECT coalesce((SELECT max(s.said_at) FROM settled_to t JOIN said_sorted s \
         ON s.job_id = t.job_id AND s.seq = t.seq WHERE t.settled = ?1), \
         (SELECT said_at FROM mainline_settled WHERE id = ?1), 0)";
    d.w.sql.query_row(sql, [row], |r| r.get(0)).unwrap()
}

/// 現在舊看板表裡不見了的抄來的列：（編號, 鍵, 寫入時換掉的那列）。
fn board_gone(d: &Desk) -> Vec<(i64, String, Option<i64>)> {
    let sql = "SELECT id, key, over FROM mainline_settled WHERE gone_at IS NOT NULL";
    let mut stmt = d.w.sql.prepare(sql).unwrap();
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
    rows.unwrap().map(Result::unwrap).collect()
}

/// 舊看板拿掉的那幾列，與它們寫入時一路換掉的：都不能列成算數的。
fn board_banned(d: &Desk) -> BTreeSet<i64> {
    let mut out = BTreeSet::new();
    for (id, _, mut at) in board_gone(d) {
        out.insert(id);
        while let Some(o) = at {
            if !out.insert(o) {
                break;
            }
            let sql = "SELECT over FROM mainline_settled WHERE id = ?1";
            at = d.w.sql.query_row(sql, [o], |r| r.get(0)).unwrap();
        }
    }
    out
}

/// 隨機一步：舊看板那張表放進或拿掉一列（從備好的幾列裡挑），整張抄一次。
fn random_pull(d: &Desk, r: &mut Rng, code: &str, pool: &mut [(BoardRow, bool)]) {
    let at = usize::try_from(r.below(pool.len() as u64)).unwrap();
    pool[at].1 = !pool[at].1;
    let rows = (pool.iter().filter(|(_, on)| *on)).map(|(row, _)| row.clone());
    d.pull(vec![board(code, rows.collect())]);
}

/// 隨機那支每組備的舊看板四列：主題甲或乙，比先後的時間落在他接下來會說的那幾句之間，五分之一沒寫日期。
fn board_pool(d: &Desk, r: &mut Rng, topics: [&str; 2]) -> Vec<(BoardRow, bool)> {
    let t0 = d.t.get();
    (0..4)
        .map(|i| {
            let topic = if r.chance(50) { topics[0] } else { topics[1] };
            let on = t0 + i64::try_from(r.below(14)).unwrap();
            let day = (!r.chance(20)).then_some(on - DAY + 1);
            (board_row(topic, &format!("舊看板{i}"), day), false)
        })
        .collect()
}

fn key_of(d: &Desk, row: i64) -> String {
    let sql = "SELECT key FROM mainline_settled WHERE id = ?1";
    d.w.sql.query_row(sql, [row], |r| r.get(0)).unwrap()
}

/// 那一條現在的最後一列：（seq, 哪一種）。
fn cur(d: &Desk, job: JobId, n: i64) -> Option<(i64, String)> {
    let sql =
        "SELECT seq, kind FROM said_sorted WHERE job_id = ?1 AND n = ?2 ORDER BY seq DESC LIMIT 1";
    let row =
        d.w.sql
            .query_row(sql, params![job, n], |r| Ok((r.get(0)?, r.get(1)?)));
    row.ok()
}

/// 這件說過的每一條，照編號。
fn ns_of(d: &Desk, job: JobId) -> Vec<i64> {
    let sql = "SELECT DISTINCT n FROM said_sorted WHERE job_id = ?1 ORDER BY n";
    let mut stmt = d.w.sql.prepare(sql).unwrap();
    stmt.query_map([job], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// 隨機一步：他對第幾條說一句。說之前那條還算交代完、寫回了主線的話，那列記成他改口，
/// 同主題比它早寫、他說得不比它晚的都記成不能再算數。
fn random_say(d: &Desk, r: &mut Rng, book: &mut Book, job: JobId) {
    // 從這件現有的條裡挑（併進之後含抄過來的），不到 3 條時也可能開新的一條。
    let top = ns_of(d, job).last().copied().unwrap_or(0).max(3);
    let n = i64::try_from(r.below(u64::try_from(top).unwrap())).unwrap() + 1;
    let now = cur(d, job, n);
    if now.as_ref().is_some_and(|(_, k)| k == DROPPED) {
        return;
    }
    if let (Some((seq, _)), Some(c)) = (&now, book.last(job, n))
        && let Some(row) = c.4
        && c.3 == *seq
    {
        book.flag.insert(row);
        let k = key_of(d, row);
        let sql = "SELECT id FROM mainline_settled WHERE key = ?1 AND id < ?2";
        let mut stmt = d.w.sql.prepare(sql).unwrap();
        let older: Vec<i64> = (stmt.query_map(params![k, row], |r| r.get(0)).unwrap())
            .map(Result::unwrap)
            .collect();
        let top = said_at(d, row);
        book.ban
            .extend(older.into_iter().filter(|m| said_at(d, *m) <= top));
    }
    let kind = match now {
        None => SETTLED,
        Some(_) => r.pick(&[SETTLED, SETTLED, TALKING, DROPPED]),
    };
    d.say(job, n, kind);
}

/// 隨機一步：挑這件幾條現在「定了」的，寫回甲或乙兩個主題之一，或只管這件；收不收都行。
fn random_settle(d: &Desk, r: &mut Rng, book: &mut Book, job: JobId, topics: [&str; 2]) {
    let mut ns: Vec<i64> = (ns_of(d, job).into_iter())
        .filter(|n| cur(d, job, *n).is_some_and(|(_, k)| k == SETTLED))
        .collect();
    if ns.is_empty() {
        return;
    }
    let keep = usize::try_from(r.below(ns.len() as u64)).unwrap() + 1;
    while ns.len() > keep {
        let at = usize::try_from(r.below(ns.len() as u64)).unwrap();
        ns.remove(at);
    }
    let line = match r.chance(75) {
        true => {
            let topic = if r.chance(50) { topics[0] } else { topics[1] };
            main(&ns, topic, "x", r.chance(60))
        }
        false => here(&ns),
    };
    let _ = d.write(job, vec![line]);
    book.cites = Book::read(d);
}

/// 主線列出的現在算數的：沒被他改口、沒重寫過、沒被改口的那列蓋掉；舊看板拿掉的與它一路換掉的也不列。
fn check_shown(d: &Desk, book: &Book, line: &str, seed: u64) {
    let banned = board_banned(d);
    for f in d.facts(line) {
        assert!(
            !banned.contains(&f.id),
            "種子 {seed}：舊看板拿掉的、或它換掉過的列成算數的"
        );
        assert!(
            !book.flag.contains(&f.id),
            "種子 {seed}：他改口的那列列成算數的"
        );
        assert!(!book.rewritten(f.id), "種子 {seed}：重寫過的那列列成算數的");
        assert!(
            !book.ban.contains(&f.id),
            "種子 {seed}：他不要的舊定案跑回來"
        );
    }
}

/// 一件的還沒交代跟另外算的一樣；都交代了的，主題要列得出來，或之後有他改口的同主題那列。
fn check_left(d: &Desk, book: &Book, job: JobId, shown: &BTreeSet<String>, seed: u64) {
    let mut want = Vec::new();
    for n in ns_of(d, job) {
        let (seq, kind) = cur(d, job, n).unwrap();
        if kind != SETTLED {
            continue;
        }
        let c = book.last(job, n);
        let counts = c.is_some_and(|c| {
            c.3 == seq
                && c.4
                    .is_none_or(|row| !book.flag.contains(&row) && !book.rewritten(row))
        });
        if !counts {
            want.push(n);
            continue;
        }
        if let Some(row) = c.and_then(|c| c.4) {
            let k = key_of(d, row);
            let why = book.flag.iter().any(|m| *m > row && key_of(d, *m) == k)
                || board_banned(d).contains(&row);
            assert!(shown.contains(&k) || why, "種子 {seed}：交代了卻查不到 {k}");
        }
    }
    assert_eq!(d.left(job), want, "種子 {seed}：還沒交代的不一樣");
}

/// 隨機說話、改分類、交代、把一件併進另一件、舊看板放進或拿掉一列再抄，每一步拿照規則另外算的答案比：
/// 被他改口的那列蓋掉、比它早寫的（含抄來的），不能列成現在算數的；舊看板拿掉的與它寫入時一路換掉的也不能；
/// 都交代了的主題要列得出來，或以前有過他改口的、之後抄來又被拿掉的；還沒交代的跟另外算的一樣。
/// 併進之後只對新的那件說話與交代（換走的那件不收，`Desk::say` 不擋，這裡自己守），條號從新的那件現有的條裡挑，
/// 才測得到抄過去的條被改口。種子固定，跑 200 組，每組 14 步。
/// 併進那一步自己算新的那件還沒交代的該是哪幾條（原本的，加上舊的那件的每條加位移），不讀資料庫：`carry` 漏抄、抄錯都會紅。
#[test]
fn random_steps_never_bring_back_what_he_took_back() {
    let mut d = Desk::new("settled-random");
    let mut checked = 0;
    for seed in 0..200u64 {
        let mut r = Rng(seed);
        let line = format!("主線{seed}");
        let (a, b) = (format!("甲{seed}"), format!("乙{seed}"));
        let code = format!("B{seed}");
        d.w.put(
            "mainlines",
            serde_json::json!({"name": line, "created_at": 1}),
        );
        let old =
            serde_json::json!({"code": code, "label": format!("{code} 主線"), "mainline": line});
        d.w.put("mainline_olds", old);
        let jobs = [d.job_leak(&line), d.job_leak(&line)];
        let mut pool = board_pool(&d, &mut r, [&a, &b]);
        let mut book = Book::default();
        let mut merged = false;
        for _ in 0..14 {
            let live = if merged { &jobs[1..] } else { &jobs[..] };
            let job = r.pick(live);
            if !merged && r.chance(10) {
                let last = ns_of(&d, jobs[1]).last().copied().unwrap_or(0);
                let mut want = d.left(jobs[1]);
                want.extend(d.left(jobs[0]).into_iter().map(|n| n + last));
                d.w.mv(jobs[0], Move::MergeInto { into: jobs[1] });
                assert_eq!(
                    d.left(jobs[1]),
                    want,
                    "種子 {seed}：併進之後還沒交代的不一樣"
                );
                merged = true;
                book.cites = Book::read(&d);
            } else if r.chance(15) {
                random_pull(&d, &mut r, &code, &mut pool);
            } else if r.chance(45) {
                random_say(&d, &mut r, &mut book, job);
            } else {
                random_settle(&d, &mut r, &mut book, job, [&a, &b]);
            }
            check_shown(&d, &book, &line, seed);
            let shown: BTreeSet<String> =
                d.facts(&line).iter().map(|f| topic_key(&f.topic)).collect();
            for job in jobs {
                check_left(&d, &book, job, &shown, seed);
                checked += 1;
            }
        }
    }
    assert!(checked > 4_000, "比了 {checked} 次");
}

// ---- 從舊看板抄來的定案（`settled_pull.rs`；比誰算數照 `settled.rs` 同一套）----

/// 台北一天。
const DAY: i64 = 86_400_000;

/// 第 `n` 天（從 1970-01-01 起算）台北零點。
fn taipei_day(n: i64) -> i64 {
    n * DAY - 8 * 3_600_000
}

/// 舊看板定案表的一列；出處照 `wf fact` 寫的樣子。
fn board_row(topic: &str, body: &str, day: Option<i64>) -> BoardRow {
    BoardRow {
        topic: topic.to_string(),
        body: body.to_string(),
        source: "線 T12，使用者原話「照這樣」".to_string(),
        day,
    }
}

fn board(code: &str, rows: Vec<BoardRow>) -> BoardTable {
    BoardTable {
        code: code.to_string(),
        rows,
    }
}

impl Desk {
    /// 照這幾份抄，要收；回每個代號的（新抄, 回來, 拿掉）。
    fn pull(&self, tables: Vec<BoardTable>) -> Vec<(usize, usize, usize)> {
        let done = self.w.h.pull_settled(tables).unwrap();
        done.per.iter().map(|p| (p.new, p.back, p.gone)).collect()
    }

    /// 登記主線 `LINE`，這幾個舊代號都算進它。
    fn olds(&self, codes: &[&str]) {
        let row = serde_json::json!({"name": LINE, "created_at": 1});
        self.w.put("mainlines", row);
        for code in codes {
            let row = serde_json::json!({"code": code, "label": format!("{code} 主線"), "mainline": LINE});
            self.w.put("mainline_olds", row);
        }
    }

    /// 主線現在算數的那條與換掉過的：（內容, 哪天, 在哪談定的）。
    fn listed(&self, line: &str) -> Vec<Vec<(String, String, String)>> {
        let each = |f: &MainFact| (f.body.clone(), f.day(), f.by());
        (self.facts(line).iter())
            .map(|f| {
                std::iter::once(each(f))
                    .chain(f.olds.iter().map(each))
                    .collect()
            })
            .collect()
    }

    /// 現在算數的那幾條的內容。
    fn bodies(&self, line: &str) -> Vec<String> {
        self.facts(line).into_iter().map(|f| f.body).collect()
    }
}

fn fact3(body: &str, day: &str, by: &str) -> (String, String, String) {
    (body.to_string(), day.to_string(), by.to_string())
}

/// 同主題兩邊都有：晚的算數、早的在換掉過。foreman 那邊是他說的時間，舊看板是那天最後一刻（抄的那天用抄的時間），
/// 同一天多半算舊看板的；沒寫日期的最舊，印「日期沒寫」。
#[test]
fn board_and_ours_on_one_topic_the_later_counts() {
    // foreman 晚：他在第 20 天說，舊看板寫第 10 天。
    let mut d = Desk::new("pull-ours-later");
    d.t.set(20 * DAY);
    let job = d.job("a", Some("P7"));
    d.say(job, 1, SETTLED);
    d.settle(job, vec![main(&[1], STOCK, "foreman 版", false)]);
    let ours = d.facts("P7")[0].by();
    assert_eq!(
        d.pull(vec![board(
            "P7",
            vec![board_row(STOCK, "舊看板版", Some(taipei_day(10)))]
        )]),
        [(1, 0, 0)]
    );
    assert_eq!(
        d.listed("P7"),
        [vec![
            fact3("foreman 版", "1/21", &ours),
            fact3("舊看板版", "1/11", "舊看板 T12")
        ]]
    );

    // 舊看板晚：寫第 30 天。
    let mut d = Desk::new("pull-board-later");
    d.t.set(20 * DAY);
    let job = d.job("a", Some("P7"));
    d.say(job, 1, SETTLED);
    d.settle(job, vec![main(&[1], STOCK, "foreman 版", false)]);
    d.pull(vec![board(
        "P7",
        vec![board_row(STOCK, "舊看板版", Some(taipei_day(30)))],
    )]);
    assert_eq!(d.bodies("P7"), ["舊看板版"]);
    assert_eq!(d.facts("P7")[0].olds.len(), 1);

    // 同一天：他在第 20 天早上說，舊看板也寫第 20 天，算舊看板的。
    let mut d = Desk::new("pull-same-day");
    d.t.set(20 * DAY);
    let job = d.job("a", Some("P7"));
    d.say(job, 1, SETTLED);
    d.settle(job, vec![main(&[1], STOCK, "foreman 版", false)]);
    d.pull(vec![board(
        "P7",
        vec![board_row(STOCK, "舊看板版", Some(taipei_day(20)))],
    )]);
    assert_eq!(d.bodies("P7"), ["舊看板版"], "同一天算舊看板的");

    // 沒寫日期：最舊。
    let mut d = Desk::new("pull-no-day");
    let job = d.job("a", Some("P7"));
    d.say(job, 1, SETTLED);
    d.settle(job, vec![main(&[1], STOCK, "foreman 版", false)]);
    d.pull(vec![board("P7", vec![board_row(STOCK, "舊看板版", None)])]);
    let listed = d.listed("P7");
    assert_eq!(listed[0][0].0, "foreman 版");
    assert_eq!(listed[0][1], fact3("舊看板版", "日期沒寫", "舊看板 T12"));

    // 抄的那天就是出處寫的那天：用抄的時間，不是那天最後一刻。出處抓不到「線 <代號>」寫主線代號。
    let d = Desk::new("pull-today");
    d.pull(vec![board("P8", vec![board_row("排序", "照書名", None)])]);
    let at: i64 =
        d.w.sql
            .query_row("SELECT at FROM mainline_settled", [], |r| r.get(0))
            .unwrap();
    let today = (at + 8 * 3_600_000).div_euclid(DAY) * DAY - 8 * 3_600_000;
    let mut row = board_row("排序", "照書名", Some(today));
    row.source = "人手寫的".to_string();
    d.pull(vec![board("P7", vec![row])]);
    let sql = "SELECT at, said_at FROM mainline_settled WHERE board = 'P7'";
    let (at, said): (i64, i64) =
        d.w.sql
            .query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
    assert_eq!(said, at, "抄的那天用抄的時間");
    assert_eq!(d.facts("P7")[0].by(), "舊看板 P7");

    // 日期大到加一天會溢位：照「比抄的那天晚」夾成抄的時間，寫入的執行緒照常活著。
    let d = Desk::new("pull-huge-day");
    let row = board_row("排序", "照書名", Some(i64::MAX));
    assert_eq!(d.pull(vec![board("P7", vec![row])]), [(1, 0, 0)]);
    let sql = "SELECT at, said_at FROM mainline_settled";
    let (at, said): (i64, i64) =
        d.w.sql
            .query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
    assert_eq!(said, at);
}

/// foreman 的 AI 寫到抄來的主題：沒寫「換掉舊的」不收、印出舊看板那條；寫了就收。之後他改口，舊看板那條不回來，
/// 不管是先抄、後寫（靠 `over`），還是先寫、後抄進一條比它早的（靠抄進來時記的 `under`）。
#[test]
fn ai_writing_a_board_topic_needs_replace_and_a_recant_keeps_it_gone() {
    let mut d = Desk::new("pull-ai-writes");
    d.t.set(20 * DAY);
    d.pull(vec![board(
        "P7",
        vec![board_row(STOCK, "舊看板版", Some(taipei_day(10)))],
    )]);
    let job = d.job("a", Some("P7"));
    d.say(job, 1, SETTLED);
    let why = d.refused(job, vec![main(&[1], STOCK, "foreman 版", false)]);
    assert!(
        why.contains("主線「P7」已經有「搜尋結果的庫存」：舊看板版（1/11，舊看板 T12）"),
        "{why}"
    );
    d.settle(job, vec![main(&[1], STOCK, "foreman 版", true)]);
    assert_eq!(d.bodies("P7"), ["foreman 版"]);
    d.say(job, 1, DROPPED);
    assert_eq!(
        d.bodies("P7"),
        Vec::<String>::new(),
        "他改口之後舊看板那條不回來"
    );

    // 先寫、後抄進一條比它早的：他改口之後照樣不回來；別條主線上的抄來的不受影響。
    let mut d = Desk::new("pull-after-ours");
    d.t.set(20 * DAY);
    let job = d.job("a", Some("P7"));
    d.say(job, 1, SETTLED);
    d.settle(job, vec![main(&[1], STOCK, "foreman 版", false)]);
    d.pull(vec![
        board(
            "P7",
            vec![board_row(STOCK, "舊看板版", Some(taipei_day(10)))],
        ),
        board("P8", vec![board_row(STOCK, "別條的", Some(taipei_day(10)))]),
    ]);
    assert_eq!(d.bodies("P7"), ["foreman 版"]);
    d.say(job, 1, DROPPED);
    assert_eq!(
        d.bodies("P7"),
        Vec::<String>::new(),
        "比它早的舊看板定案不回來"
    );
    assert_eq!(d.bodies("P8"), ["別條的"]);
    let gone = d.w.reader.mainline_settled("P7").unwrap().gone;
    assert_eq!(gone.len(), 1, "列在現在沒有定案的主題：{gone:?}");

    // 兩個代號登記到同一條主線：蓋掉晚的那個代號的再改口，另一個代號更早的那列也不回來。
    let mut d = Desk::new("pull-two-codes-recant");
    d.olds(&["P7", "P8"]);
    d.pull(vec![
        board("P7", vec![board_row(STOCK, "照甲", Some(taipei_day(10)))]),
        board("P8", vec![board_row(STOCK, "照乙", Some(taipei_day(11)))]),
    ]);
    d.t.set(20 * DAY);
    let job = d.job("a", Some(LINE));
    d.say(job, 1, SETTLED);
    d.settle(job, vec![main(&[1], STOCK, "foreman 版", true)]);
    d.say(job, 1, DROPPED);
    assert_eq!(
        d.bodies(LINE),
        Vec::<String>::new(),
        "另一個代號的舊條不回來"
    );
}

/// 抄進一條比 foreman 早的、舊看板又拿掉：foreman 那條照樣算數（沒被它蓋過）。
/// 先寫、後抄進比它早的，他改口之後那件工作換主線：原本那條照樣擋；帶著改口那列換進別條，那條抄來的照樣算數。
#[test]
fn an_older_board_row_only_hides_under_what_it_was_pulled_under() {
    let mut d = Desk::new("pull-under");
    d.t.set(20 * DAY);
    let job = d.job("a", Some("P7"));
    d.say(job, 1, SETTLED);
    d.settle(job, vec![main(&[1], STOCK, "foreman 版", false)]);
    d.pull(vec![board(
        "P7",
        vec![board_row(STOCK, "舊看板版", Some(taipei_day(10)))],
    )]);
    assert_eq!(d.pull(vec![board("P7", vec![])]), [(0, 0, 1)]);
    assert_eq!(
        d.bodies("P7"),
        ["foreman 版"],
        "拿掉比它早的，foreman 那條照樣算數"
    );

    let mut d = Desk::new("pull-under-move");
    d.t.set(20 * DAY);
    let job = d.job("a", Some("P7"));
    d.say(job, 1, SETTLED);
    d.settle(job, vec![main(&[1], STOCK, "foreman 版", false)]);
    d.pull(vec![
        board(
            "P7",
            vec![board_row(STOCK, "舊看板版", Some(taipei_day(10)))],
        ),
        board("P9", vec![board_row(STOCK, "P9 的", Some(taipei_day(10)))]),
    ]);
    d.say(job, 1, DROPPED);
    move_to(&d, job, Some("P9"));
    assert_eq!(
        d.bodies("P7"),
        Vec::<String>::new(),
        "換走之後原本那條照樣擋"
    );
    assert_eq!(d.bodies("P9"), ["P9 的"], "換進去那條抄來的不受影響");
}

/// 舊看板表裡不見了的標成不算數：更早的不回來，連 foreman 先定、被它蓋過的也不回來；放回來就恢復。
/// 換掉一條：新的算數、舊的在換掉過；再拿掉新的，舊的不回來。抄兩次第二次什麼都不動。
#[test]
fn a_row_gone_from_the_board_does_not_bring_back_the_older() {
    let mut d = Desk::new("pull-gone");
    let job = d.job("a", Some("P7"));
    d.say(job, 1, SETTLED);
    d.settle(job, vec![main(&[1], STOCK, "foreman 版", false)]);
    let first = board_row(STOCK, "舊看板版", Some(taipei_day(10)));
    let table = board("P7", vec![first, board_row("排序", "照書名", None)]);
    assert_eq!(d.pull(vec![table.clone()]), [(2, 0, 0)]);
    assert_eq!(d.pull(vec![table.clone()]), [(0, 0, 0)], "第二次沒有新的");
    assert_eq!(d.bodies("P7"), ["舊看板版", "照書名"]);

    assert_eq!(
        d.pull(vec![board("P7", vec![board_row("排序", "照書名", None)])]),
        [(0, 0, 1)]
    );
    assert_eq!(d.bodies("P7"), ["照書名"], "foreman 先定、被它蓋過的不回來");
    assert_eq!(
        d.pull(vec![board("P7", vec![board_row("排序", "照書名", None)])]),
        [(0, 0, 0)]
    );
    assert_eq!(d.pull(vec![table]), [(0, 1, 0)]);
    assert_eq!(d.bodies("P7"), ["舊看板版", "照書名"], "放回來就恢復");

    // 換掉一條：新的進表、舊的不見。
    let newer = board_row(STOCK, "舊看板新版", Some(taipei_day(11)));
    assert_eq!(d.pull(vec![board("P7", vec![newer])]), [(1, 0, 2)]);
    assert_eq!(
        d.listed("P7")[0],
        [
            fact3("舊看板新版", "1/12", "舊看板 T12"),
            fact3("舊看板版", "1/11", "舊看板 T12"),
            fact3("foreman 版", "1/1", &d.facts("P7")[0].olds[1].by()),
        ]
    );
    // 表頭在、資料列刪光：全部不算數。
    assert_eq!(d.pull(vec![board("P7", vec![])]), [(0, 0, 1)]);
    assert_eq!(d.bodies("P7"), Vec::<String>::new());
}

/// 同一條主線兩列抄來的同主題：晚的算數；晚的那列不見，還在表裡的早的那列算數。
/// 兩個代號登記到同一條主線也一樣。整列一模一樣的只抄一份。
#[test]
fn two_board_rows_on_one_topic() {
    let d = Desk::new("pull-two-rows");
    let (a, b) = ("需求異動（甲）", "需求異動（乙）");
    let early = board_row(a, "照甲", Some(taipei_day(10)));
    let late = board_row(b, "照乙", Some(taipei_day(11)));
    let table = board("P7", vec![early.clone(), late.clone(), late.clone()]);
    assert_eq!(d.pull(vec![table]), [(2, 0, 0)], "整列一樣的只抄一份");
    assert_eq!(d.listed("P7")[0].len(), 2);
    assert_eq!(d.bodies("P7"), ["照乙"]);
    d.pull(vec![board("P7", vec![early.clone()])]);
    assert_eq!(d.bodies("P7"), ["照甲"], "早的那列還在表裡就算數");

    let d = Desk::new("pull-two-codes");
    d.olds(&["P7", "P8"]);
    d.pull(vec![board("P7", vec![early]), board("P8", vec![late])]);
    assert_eq!(d.bodies(LINE), ["照乙"]);
    assert_eq!(d.bodies("P8"), ["照乙"], "用舊代號查也查得到");
    assert_eq!(d.pull(vec![board("P8", vec![])]), [(0, 0, 1)]);
    assert_eq!(d.bodies(LINE), ["照甲"], "另一個代號那列還算數");
}

/// 有一處不對整份不收、什麼都沒寫：同一個代號兩份、主題或定案是空的、主題整個在括號裡。
#[test]
fn a_bad_pull_keeps_nothing() {
    let d = Desk::new("pull-refused");
    let ok = board("P8", vec![board_row(STOCK, "照這樣", None)]);
    for (bad, want) in [
        (vec![ok.clone(), ok.clone()], "P8 送了兩份"),
        (
            vec![ok.clone(), board("P7", vec![board_row(" ", "x", None)])],
            "P7 第 1 列的主題或定案是空的",
        ),
        (
            vec![board("P7", vec![board_row("x", "", None)]), ok],
            "P7 第 1 列的主題或定案是空的",
        ),
        (
            vec![board("P7", vec![board_row("（暫定）", "x", None)])],
            "整個在括號裡",
        ),
        (vec![board(" ", vec![])], "沒寫主線代號"),
    ] {
        let e = d.w.h.pull_settled(bad).unwrap_err();
        assert!(matches!(e, StoreError::MainlineRefused(_)), "{e}");
        assert!(e.to_string().contains(want), "{e}");
        assert_eq!(d.count(), (0, 0), "不收卻寫了：{e}");
    }
}

impl Desk {
    /// 隨機那支一組開兩件：鍵要 `'static`，名字用不到，借一份不收回。
    fn job_leak(&mut self, line: &str) -> JobId {
        let key: &'static str = Box::leak(format!("{line}-{}", self.w.ids.len()).into_boxed_str());
        self.job(key, Some(line))
    }
}

// ---- 談定的事沒交代就不能結束（`settled.rs` 的 `holds`、`pending`、`then`）----

/// 照 `tables/<name>.toml` 凍結的正式表。
fn real(name: &str) -> Snapshot {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let read = |path: &str| std::fs::read_to_string(dir.join(path)).map_err(|_| FileError::Missing);
    let text = std::fs::read_to_string(dir.join(format!("{name}.toml"))).unwrap();
    freeze(&text, &read).unwrap().0
}

/// 最後一格是一般關卡（不是收尾）的表：沒有收尾那一關，結束時不擋。
const PLAIN_GATE: &str = r#"format = 4
name = "plain-gate"
title = "只有一個關卡"
[[step]]
id = "ok"
kind = "gate"
title = "看一下"
"#;

impl Desk {
    /// 開一件照凍結內容 `snap` 的工作：按過開始、在本週，主線「店內找書」。
    fn open_snap(&mut self, key: &'static str, snap: Snapshot) -> JobId {
        self.open_given(key, snap, BTreeMap::new())
    }

    /// 同上，帶開工作時要給的資料。
    fn open_given(
        &mut self,
        key: &'static str,
        snap: Snapshot,
        given: BTreeMap<String, Fact>,
    ) -> JobId {
        self.w
            .open_with(key, "搜尋結果加上庫存", PLAIN_GATE, true, |j| {
                j.snapshot = snap;
                j.given = given;
                j.stream = Words::new(LINE);
            })
    }

    /// 照 `tables/<table>.toml` 開一件；那份表開工作時要給的資料照填（值隨便，狀態之後直接改）。
    fn open_real(&mut self, key: &'static str, table: &str) -> JobId {
        let str = |k: &str, v: &str| (k.to_string(), Fact::Str(v.to_string()));
        let given = match table {
            "code-change" => BTreeMap::from([
                str("risk", "high"),
                ("touches_ui".to_string(), Fact::Bool(false)),
            ]),
            "upgrade" => {
                BTreeMap::from([str("table", "small-fix"), ("to".to_string(), Fact::Int(2))])
            }
            "redteam" => BTreeMap::from([("with_plan".to_string(), Fact::Bool(true))]),
            _ => BTreeMap::new(),
        };
        self.open_given(key, real(table), given)
    }

    /// 直接改狀態（`status` 那段 JSON），版本加一。
    fn put_status(&self, job: JobId, status: &str) {
        let sql = format!(
            "UPDATE jobs SET state = json_set(state, '$.status', json('{status}')), version = version + 1 WHERE id = ?1"
        );
        self.w.exec(&sql, [job]);
    }

    /// 照正式表 `table` 開一件、直接改成停在收尾（收尾要 AI 真的走過才到得了）；`listed` 是交過一份空的剩事清單。
    fn at_wrap(&mut self, key: &'static str, table: &str, listed: bool) -> JobId {
        let job = self.open_real(key, table);
        let r = store_common::readable(self.w.reader.job(job).unwrap().unwrap());
        let steps = &r.table.as_ref().unwrap().steps;
        let wrap = steps.iter().position(|s| s.id == "wrap-up").unwrap();
        self.put_status(
            job,
            &format!(
                r#"{{"kind":"waiting_you","step":{wrap},"run":9,"why":{{"kind":"wrap_up"}}}}"#
            ),
        );
        if listed {
            let sql = "INSERT INTO leftover_lists (job_id, run, at) VALUES (?1, 9, 1)";
            self.w.exec(sql, [job]);
        }
        job
    }

    /// 照正式的統籌表開一件，直接改成停在開著的那格。
    fn lead(&mut self, key: &'static str) -> JobId {
        let job = self.open_real(key, "lead");
        self.put_status(
            job,
            r#"{"kind":"waiting_children","step":0,"run":9,"open":true}"#,
        );
        job
    }

    fn status(&self, job: JobId) -> Status {
        store_common::readable(self.w.reader.job(job).unwrap().unwrap())
            .row
            .job
            .status
    }

    fn wrap_up(&self, job: JobId) -> Option<WrapUp> {
        store_common::readable(self.w.reader.job(job).unwrap().unwrap()).wrap_up
    }

    /// 使用者在終端機下核准（收尾、統籌的〔結束工作〕都是核准）。
    fn end(&self, job: JobId) -> Result<Applied, StoreError> {
        let r = store_common::readable(self.w.reader.job(job).unwrap().unwrap());
        let run = r.row.job.status.run().unwrap();
        let actor = Actor::Cli {
            seen: r.row.version,
        };
        store_common::send(&self.w.h, job, Event::Approve { run }, actor)
    }

    /// 核准要被擋下、什麼都沒寫；回整句。
    fn held(&self, job: JobId) -> String {
        let before = store_common::readable(self.w.reader.job(job).unwrap().unwrap()).row;
        let e = self.end(job).unwrap_err();
        assert!(matches!(e, StoreError::SettledLeft(_)), "{e}");
        let after = store_common::readable(self.w.reader.job(job).unwrap().unwrap()).row;
        assert_eq!(after.version, before.version, "擋下卻寫了：{e}");
        e.to_string()
    }

    /// 他在〔對話〕說一句、AI 讀到了，再由編輯器的 AI 把第 `on` 條改成 `kind`（走真的寫入執行緒）。
    fn resort(&self, job: JobId, on: i64, kind: &str, text: &str) -> SortDone {
        self.w.you_said(job, text);
        self.w.all_heard(job);
        let line = SortLine {
            line: 1,
            quote: text.to_string(),
            kind: kind.to_string(),
            on: Some(on),
            gist: None,
        };
        let w = SortWrite {
            job,
            lines: vec![line],
            talk: Talk::default(),
        };
        self.w.h.sort_said(w).unwrap()
    }
}

/// 有收尾那一關的表：定了沒交代時，剩事都處理完也不自己結束，硬核准也擋，說得出哪一條、怎麼補；交代完同一筆結束。
fn holds_until_settled(table: &str) {
    let mut d = Desk::new(&format!("hold-{table}"));
    let job = d.at_wrap("a", table, true);
    d.say(job, 1, SETTLED);
    assert!(
        matches!(d.wrap_up(job), Some(WrapUp::Settled(ref p)) if p.left == 1 && p.talking == 0 && p.first == "第 1 條"),
        "{table}：{:?}",
        d.wrap_up(job)
    );
    let why = d.held(job);
    for want in [
        "尚有 1 項已定案事項未交代",
        "S1 第 1 條",
        "接手",
        "補齊後即自動結束",
    ] {
        assert!(why.contains(want), "{table} 少了「{want}」：{why}");
    }
    let done = d.settle(job, vec![here(&[1])]);
    assert!(done.done.is_some(), "{table}：交代完要同一筆結束：{done:?}");
    assert_eq!(d.status(job), Status::Done, "{table}");
}

#[test]
fn hold_topic_until_settled() {
    holds_until_settled("topic");
}

#[test]
fn hold_report_until_settled() {
    holds_until_settled("report");
}

#[test]
fn hold_small_fix_until_settled() {
    holds_until_settled("small-fix");
}

#[test]
fn hold_code_change_until_settled() {
    holds_until_settled("code-change");
}

/// 統籌按〔結束工作〕也擋，寫明補完要再按一次；補完不自己結束（統籌本來就要人按），再按就結束。
#[test]
fn hold_lead_until_settled_then_press_again() {
    let mut d = Desk::new("hold-lead");
    let job = d.lead("lead");
    d.say(job, 1, SETTLED);
    let why = d.held(job);
    assert!(why.contains("再按一次〔結束工作〕"), "{why}");
    let then = d.w.reader.settled_then(job).unwrap();
    assert!(then.contains("再按一次〔結束工作〕"), "{then}");
    let done = d.settle(job, vec![here(&[1])]);
    assert_eq!(done.done, None, "統籌不自己結束");
    d.end(job).unwrap();
    assert_eq!(d.status(job), Status::Done);
}

/// 沒有分類過的話：每種表照現在的時機結束（核准就結束）；放棄、併進別件有沒交代的也照做得到。
#[test]
fn hold_nothing_sorted_ends_as_before_and_drop_is_never_held() {
    let mut d = Desk::new("hold-none");
    for (key, table) in [
        ("topic", "topic"),
        ("report", "report"),
        ("small", "small-fix"),
        ("code", "code-change"),
    ] {
        let job = d.at_wrap(key, table, false);
        assert_eq!(d.wrap_up(job), Some(WrapUp::NoList), "{table}");
        d.end(job).unwrap();
        assert_eq!(d.status(job), Status::Done, "{table}");
    }
    let lead = d.lead("lead");
    d.end(lead).unwrap();
    assert_eq!(d.status(lead), Status::Done);
    // 放棄、併進：有沒交代的也不擋。
    let gone = d.at_wrap("gone", "topic", true);
    d.say(gone, 1, SETTLED);
    d.w.mv(
        gone,
        Move::Drop {
            reason: Words::new("不做了").unwrap(),
        },
    );
    let into = d.job("into", Some(LINE));
    let merged = d.at_wrap("merged", "report", true);
    d.say(merged, 1, SETTLED);
    d.w.mv(merged, Move::MergeInto { into });
    let lead2 = d.lead("lead2");
    d.say(lead2, 1, SETTLED);
    d.w.mv(
        lead2,
        Move::Drop {
            reason: Words::new("不做了").unwrap(),
        },
    );
    assert_eq!(d.left(gone), [1], "放棄了照樣列得出來");
}

/// 沒有收尾那一關的表不擋（最後一格是程式的那幾種、或最後是一般關卡）。
#[test]
fn hold_tables_without_wrap_up_do_not_hold() {
    let mut d = Desk::new("hold-no-wrap");
    let job = d.open_snap("plain", store_common::snapshot_of(PLAIN_GATE, ""));
    d.say(job, 1, SETTLED);
    d.end(job).unwrap();
    assert_eq!(d.status(job), Status::Done, "一般關卡核准照樣結束");
    for (key, table) in [
        ("check", "project-check"),
        ("up", "upgrade"),
        ("red", "redteam"),
    ] {
        let job = d.open_real(key, table);
        d.say(job, 1, SETTLED);
        let then = d.w.reader.settled_then(job).unwrap();
        assert_eq!(
            then, "尚有 1 項已定案事項未交代；此類工作結束時不檢查，補交的內容仍會記錄",
            "{table}"
        );
    }
}

/// 沒交過清單的：交代完不自己結束（本來就要人看過再核准），改成要他在終端機核准，再按就結束。
#[test]
fn hold_without_a_list_needs_approve_after_settling() {
    let mut d = Desk::new("hold-no-list");
    let job = d.at_wrap("a", "topic", false);
    d.say(job, 1, SETTLED);
    assert!(matches!(d.wrap_up(job), Some(WrapUp::Settled(_))));
    let why = d.held(job);
    assert!(why.contains("foreman job approve"), "{why}");
    let done = d.settle(job, vec![here(&[1])]);
    assert_eq!(done.done, None);
    assert!(done.at_wrap_up);
    assert_eq!(d.wrap_up(job), Some(WrapUp::NoList));
    d.end(job).unwrap();
    assert_eq!(d.status(job), Status::Done);
}

/// 交代完一條還差一條：不結束、通知整頁；最後一條交代完同一筆結束、通知那件；不在收尾的什麼都不發。
#[test]
fn hold_last_settled_one_ends_and_tells_the_page() {
    let mut d = Desk::new("hold-tell");
    let job = d.at_wrap("a", "topic", true);
    d.say(job, 1, SETTLED);
    d.say(job, 2, SETTLED);
    let other = d.job("b", Some(LINE));
    d.say(other, 1, SETTLED);
    let rx = d.w.h.subscribe().unwrap();
    let drain = || rx.try_iter().collect::<Vec<Changed>>();

    let one = d.settle(job, vec![here(&[1])]);
    assert_eq!((one.done, one.at_wrap_up), (None, true));
    assert_eq!(drain(), [Changed::Page], "還停在收尾：卡上的件數要換");
    let two = d.settle(job, vec![here(&[2])]);
    let v = two.done.expect("最後一條交代完要結束");
    assert_eq!(drain(), [Changed::Job { job, version: v }]);
    assert_eq!(d.status(job), Status::Done);

    let elsewhere = d.settle(other, vec![here(&[1])]);
    assert_eq!((elsewhere.done, elsewhere.at_wrap_up), (None, false));
    assert_eq!(drain(), Vec::<Changed>::new(), "沒停在收尾的不發通知");
}

/// 最後一條沒交代的改成不要了：停在收尾的同一筆結束、回覆帶版本、通知那件。
#[test]
fn hold_last_one_dropped_ends_it() {
    let mut d = Desk::new("hold-dropped");
    let job = d.at_wrap("a", "small-fix", true);
    d.say(job, 1, SETTLED);
    let rx = d.w.h.subscribe().unwrap();
    let done = d.resort(job, 1, DROPPED, "那個庫存的事不要了");
    let v = done.done.expect("改成不要了要結束");
    assert_eq!(d.status(job), Status::Done);
    let told: Vec<Changed> = rx.try_iter().collect();
    assert!(told.contains(&Changed::Job { job, version: v }), "{told:?}");
}

/// 還在談的（交過清單的）：程式不自己結束；交代完一條另一條還在談也不結束；使用者硬核准照樣結束。
#[test]
fn hold_talking_waits_but_he_can_still_approve() {
    let mut d = Desk::new("hold-talking");
    let job = d.at_wrap("a", "topic", true);
    d.say(job, 1, SETTLED);
    d.say(job, 2, TALKING);
    let done = d.settle(job, vec![here(&[1])]);
    assert_eq!(done.done, None, "還有一件還在談");
    assert!(
        matches!(d.wrap_up(job), Some(WrapUp::Settled(ref p)) if p.left == 0 && p.talking == 1),
        "{:?}",
        d.wrap_up(job)
    );
    let then = d.w.reader.settled_then(job).unwrap();
    assert_eq!(then, "尚有 1 項仍在討論，定案或確認不要後才會結束");
    // 交代過的那條改成還在談：也不會讓它結束。
    let again = d.resort(job, 1, TALKING, "庫存那件我還要再想一下");
    assert_eq!(again.done, None);
    assert!(again.at_wrap_up);
    assert!(
        matches!(d.wrap_up(job), Some(WrapUp::Settled(ref p)) if p.talking == 2),
        "{:?}",
        d.wrap_up(job)
    );
    d.end(job).unwrap();
    assert_eq!(d.status(job), Status::Done, "還在談不擋他本人核准");
}

/// 處理完最後一件剩事，但還有還在談的：不結束，回話接著說還差什麼。
#[test]
fn hold_last_leftover_with_talking_does_not_end() {
    let mut d = Desk::new("hold-leftover");
    let job = d.w.wrap(
        "wrap",
        "搜尋結果加上庫存",
        vec![web_store::left("示意圖要不要換", "you", "照現在的畫面重畫")],
    );
    d.say(job, 1, TALKING);
    let item: i64 =
        d.w.sql
            .query_row("SELECT id FROM leftovers WHERE job_id = ?1", [job], |r| {
                r.get(0)
            })
            .unwrap();
    let s =
        d.w.h
            .settle(SettleAct {
                item,
                how: SettleHow::Dropped {
                    why: Words::new("不用了").unwrap(),
                },
                said: None,
                by: By::Cli,
            })
            .unwrap();
    assert!(s.applied.is_none(), "還有還在談的，不結束");
    assert!(matches!(d.wrap_up(job), Some(WrapUp::Settled(_))));
}

/// 補完之後會怎樣，九種各一格（由上往下第一個符合的）。
#[test]
fn hold_then_says_what_happens_next() {
    let mut d = Desk::new("hold-then");
    let then = |d: &Desk, job| d.w.reader.settled_then(job).unwrap();
    // 1. 已經結束。
    let ended = d.job("ended", Some(LINE));
    d.say(ended, 1, SETTLED);
    d.w.mv(
        ended,
        Move::Drop {
            reason: Words::new("不做了").unwrap(),
        },
    );
    assert_eq!(then(&d, ended), "此工作已結束，補交的內容仍會記錄");
    // 2. 這種表不擋：見 hold_tables_without_wrap_up_do_not_hold。
    let plain = d.open_snap("plain", store_common::snapshot_of(PLAIN_GATE, ""));
    d.say(plain, 1, SETTLED);
    assert!(then(&d, plain).ends_with("此類工作結束時不檢查，補交的內容仍會記錄"));
    // 3. 還沒走到收尾。討論現在也由寫結論的 AI 交代（`AtEnd`），`Early` 只剩沒有交剩下的事那格的表：統籌還沒開始時。
    let topic = d.open_real("topic3", "topic");
    d.say(topic, 1, SETTLED);
    assert_eq!(
        then(&d, topic),
        "尚有 1 項已定案事項未交代：尚未執行到提交遺留事項的步驟，最後一步的 AI 會交代，未交代的再補"
    );
    let early = d.open_real("early", "lead");
    // 開出來就停在開著的子工作格（`Lead`）：改回還沒開始。
    let sql = "UPDATE jobs SET started = 0, state = json_set(state, '$.status', json('{\"kind\":\"pending\"}')), \
               version = version + 1 WHERE id = ?1";
    d.w.exec(sql, [early]);
    d.say(early, 1, SETTLED);
    assert_eq!(
        then(&d, early),
        "尚有 1 項已定案事項未交代，須在執行到最後一步前補齊，否則無法結束"
    );
    // 4. 還有剩事。
    let rest = d.w.wrap(
        "rest",
        "剩事",
        vec![web_store::left("示意圖要不要換", "you", "重畫")],
    );
    d.say(rest, 1, SETTLED);
    assert_eq!(
        then(&d, rest),
        "尚有 1 項已定案事項未交代，補齊後其餘 1 項遺留事項也處理完畢後才會結束"
    );
    // 5. 還在談。
    let talk = d.at_wrap("talk", "topic", true);
    d.say(talk, 1, SETTLED);
    d.say(talk, 2, TALKING);
    assert_eq!(
        then(&d, talk),
        "尚有 1 項已定案事項未交代，補齊後尚有 1 項仍在討論，定案或確認不要後才會結束"
    );
    // 6. 統籌：底下還有在做的、沒有的。
    let lead = d.lead("lead6");
    let kid = d.job("kid6", Some(LINE));
    let sql = "UPDATE jobs SET parent_job = ?1, parent_step = 0, parent_run = 9, parent_index = 0, \
         version = version + 1 WHERE id = ?2";
    d.w.exec(sql, [lead, kid]);
    d.say(lead, 1, SETTLED);
    assert_eq!(
        then(&d, lead),
        "尚有 1 項已定案事項未交代，補齊後底下都結束後再按〔結束工作〕"
    );
    let idle = d.lead("idle");
    d.say(idle, 1, SETTLED);
    assert_eq!(
        then(&d, idle),
        "尚有 1 項已定案事項未交代，補齊後再按一次〔結束工作〕"
    );
    // 7. 不在本週。
    let later = d.at_wrap("later", "topic", true);
    d.say(later, 1, SETTLED);
    d.w.shelve(later, foreman::store::Shelf::Later);
    assert_eq!(
        then(&d, later),
        "尚有 1 項已定案事項未交代，補齊後移回本週並按開始即可結束"
    );
    // 8. 沒交過清單。
    let nolist = d.at_wrap("nolist", "topic", false);
    d.say(nolist, 1, SETTLED);
    let v = store_common::readable(d.w.reader.job(nolist).unwrap().unwrap())
        .row
        .version;
    assert!(
        then(&d, nolist).contains(&format!("foreman job approve {nolist} --seen {v}")),
        "{}",
        then(&d, nolist)
    );
    // 9. 其他：補完就自己結束；都補完了單獨成句。
    let itself = d.at_wrap("itself", "topic", true);
    d.say(itself, 1, SETTLED);
    assert_eq!(
        then(&d, itself),
        "尚有 1 項已定案事項未交代，補齊後即自動結束"
    );
}

/// 程式自己送核准的地方都要先問 `wrap_up`：數 `store/` 裡寫成 `walk(…, &Event::Approve { run })` 的，跟名單比。
#[test]
fn hold_every_program_approve_asks_wrap_up_first() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/store");
    let mut found = BTreeMap::new();
    for f in std::fs::read_dir(&dir).unwrap() {
        let path = f.unwrap().path();
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let n = text.matches("&Event::Approve { run })").count();
        if n > 0 {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            found.insert(name, n);
        }
    }
    let known = BTreeMap::from([("grant.rs".to_string(), 1), ("leftovers.rs".to_string(), 2)]);
    assert_eq!(
        found, known,
        "新加的自動核准先問 `wrap_up`，再加進這份名單與 `conclusion.rs` 檔頭的清單"
    );
}

/// 最後一格（交接）交剩下的事、寫交接全文，跟改程式、小修的交接格一樣，沒有看結論那一關。
const HAND_FLOW: &str = r#"format = 7
name = "hand-flow"
title = "交接到收尾"

[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"
gives = ["handoff", "leftovers"]

[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

impl Desk {
    /// 開一件掛在主線 `LINE`、正在交接那格的工作。
    fn handing(&mut self, key: &'static str) -> JobId {
        self.w
            .open_with(key, "匯出的欄名寫錯", HAND_FLOW, true, |j| {
                j.stream = Words::new(LINE);
            })
    }

    /// 交接那格交「過」：全文、一件剩下的事、這份分類與去處。
    fn hand_in(
        &self,
        job: JobId,
        settled: Vec<GaveSettled>,
        sorted: Vec<Reviewed>,
    ) -> Result<(), StoreError> {
        let gave = Gave {
            texts: vec![("handoff".to_string(), "交接全文".to_string())],
            leftovers: Some(vec![web_store::left(
                "匯出的檔要打開看",
                "you",
                "打開看一眼",
            )]),
            sorted,
            settled,
            prevent: Some(Box::new(store_common::no_lesson())),
            ..Gave::default()
        };
        let event = store_common::passed(self.w.run(job), None);
        let act = Act {
            said: Some(Said::Gave(gave)),
            ..Act::new(job, event, Actor::Program)
        };
        self.w.h.apply(act).map(|_| ())
    }

    fn handoff(&self, job: JobId) -> String {
        let sql = "SELECT group_concat(body) FROM texts WHERE job_id = ?1 AND kind = 'handoff'";
        let body: Option<String> = self.w.sql.query_row(sql, [job], |r| r.get(0)).unwrap();
        body.unwrap_or_default()
    }

    fn count_of(&self, sql: &str, job: JobId) -> i64 {
        self.w.sql.query_row(sql, [job], |r| r.get(0)).unwrap()
    }
}

/// AI 交的一行：引的 S 與組派工單時那條的最後一列。
fn gave(said: &[(i64, i64)], to: SettledGo) -> GaveSettled {
    GaveSettled {
        said: said.to_vec(),
        rows: Vec::new(),
        to,
    }
}

fn to_main(topic: &str, body: &str, replace: bool) -> SettledGo {
    SettledGo::Main {
        topic: topic.to_string(),
        body: body.to_string(),
        replace,
    }
}

fn to_here() -> SettledGo {
    SettledGo::Here {
        why: "只有這次示範用".to_string(),
    }
}

/// 這一格開始之後，編輯器那邊交代過的條、他改過內容的條、這件從編輯器寫過的主題：AI 那份碰到的整行跳過，
/// 其餘行照寫；跳過那幾行引的條照舊算還沒交代，交接全文逐行寫為什麼沒寫。
#[test]
fn settle_at_end_what_the_editor_did_first_wins() {
    let mut d = Desk::new("settle-end-editor");
    let job = d.handing("editor");
    let seq: Vec<i64> = (1..=6).map(|n| d.say(job, n, SETTLED)).collect();
    d.w.at(2_990);
    d.settle(job, vec![here(&[1])]);
    d.say(job, 3, SETTLED);
    d.settle(job, vec![main(&[5], "X", "編輯器寫的 X", false)]);
    let lines = vec![
        gave(&[(1, seq[0]), (2, seq[1])], to_here()),
        gave(&[(3, seq[2])], to_main("Y", "AI 寫的 Y", false)),
        gave(&[(6, seq[5])], to_main("X", "AI 寫的 X", true)),
        gave(&[(4, seq[3])], to_main("Z", "AI 寫的 Z", false)),
    ];
    d.hand_in(job, lines, Vec::new()).unwrap();
    assert_eq!(d.left(job), [2, 3, 6]);
    assert_eq!(
        d.shown(LINE),
        map(&[("X", "編輯器寫的 X"), ("Z", "AI 寫的 Z")])
    );
    let text = d.handoff(job);
    for want in [
        "交接全文\n\n## 已定案事項的去處（已寫入）\n寫回主線「店內找書」：\n  - Z：AI 寫的 Z（S4）\n",
        "第 1 行（S1、S2）未寫入：編輯器端已先交代，以該份為準\n",
        "第 2 行（S3）未寫入：使用者後來修改了其中一條的內容，需依新內容重新交代\n",
        "第 3 行（S6）未寫入：此工作已從編輯器寫過此主題，以該份為準\n",
    ] {
        assert!(text.contains(want), "少了「{want}」：\n{text}");
    }
    assert_eq!(d.w.reader.settle_refused(job).unwrap(), None);
}

/// 主線那邊不收（別件先寫了同一個主題、AI 沒寫換掉）：這份一行都不留，交接、剩下的事照收，
/// 記下原因給 `job settled`、接手印；交接全文寫「沒存進去」。
#[test]
fn settle_at_end_a_refused_copy_keeps_the_rest_of_the_hand_in() {
    let mut d = Desk::new("settle-end-refused");
    let (_, _) = old_and_new(&mut d);
    let job = d.handing("refused");
    let s1 = d.say(job, 1, SETTLED);
    let s2 = d.say(job, 2, SETTLED);
    let before = d.count();
    let lines = vec![
        gave(&[(1, s1)], to_here()),
        gave(&[(2, s2)], to_main(STOCK, "只顯示有或沒有", false)),
    ];
    d.hand_in(job, lines, Vec::new()).unwrap();
    assert_eq!(d.count(), before, "不收的那份留下了一部分");
    assert_eq!(d.left(job), [1, 2]);
    let why = d.w.reader.settle_refused(job).unwrap().expect("沒記原因");
    assert!(why.starts_with("第 2 行"), "{why}");
    let left = "SELECT count(*) FROM leftovers WHERE job_id = ?1";
    assert_eq!(d.count_of(left, job), 1, "剩下的事沒收下");
    let text = d.handoff(job);
    assert!(
        text.contains(&format!("未儲存：{why}。這幾條仍視為尚未交代（S1、S2）")),
        "{text}"
    );
    // 補完（都交代了）就不再印原因。
    d.settle(
        job,
        vec![here(&[1]), main(&[2], STOCK, "只顯示有或沒有", true)],
    );
    assert_eq!(d.w.reader.settle_refused(job).unwrap(), None);
}

/// 引的分類沒存成（引的話不是他說的，`from_review` 略過）：那一整行拿掉、引的 S 照舊算還沒交代，其他行照寫。
#[test]
fn settle_at_end_an_unsaved_sort_row_takes_its_whole_line() {
    let mut d = Desk::new("settle-end-unsaved");
    let job = d.handing("unsaved");
    let s2 = d.say(job, 2, SETTLED);
    let s3 = d.say(job, 3, SETTLED);
    let never = Reviewed {
        words: vec![Sentence {
            src: "chat:99#1".to_string(),
            at: 5,
            text: "他沒說過這句".to_string(),
        }],
        kind: SETTLED.to_string(),
        gist: Some("沒說過的".to_string()),
        change: None,
        from: None,
    };
    let lines = vec![
        GaveSettled {
            rows: vec![0],
            ..gave(&[(2, s2)], to_main("Y", "AI 寫的 Y", false))
        },
        gave(&[(3, s3)], to_here()),
    ];
    d.hand_in(job, lines, vec![never]).unwrap();
    assert_eq!(d.left(job), [2]);
    assert_eq!(d.shown(LINE), BTreeMap::new());
    let text = d.handoff(job);
    assert!(
        text.contains(
            "第 1 行（S2）未寫入：引用的分類或本次修改的紀錄未儲存成功，這幾條仍視為尚未交代"
        ),
        "{text}"
    );
}

/// 資料檔本身出錯（不是主線不收）：照樣往外丟，整筆交件退掉，不被只退這份的那層吞掉。
#[test]
fn settle_at_end_a_disk_error_is_not_swallowed() {
    let mut d = Desk::new("settle-end-disk");
    let job = d.handing("disk");
    let s1 = d.say(job, 1, SETTLED);
    let boom = "CREATE TRIGGER boom BEFORE INSERT ON settled_to BEGIN SELECT RAISE(ABORT, '寫不進去'); END";
    d.w.exec(boom, []);
    let e = d.hand_in(job, vec![gave(&[(1, s1)], to_here())], Vec::new());
    let e = e.unwrap_err();
    assert!(!matches!(e, StoreError::SaidRefused { .. }), "{e}");
    assert_eq!(d.handoff(job), "", "出錯了交接卻收下了");
    let wait = "SELECT count(*) FROM settled_wait WHERE job_id = ?1";
    assert_eq!(d.count_of(wait, job), 0);
}

impl Desk {
    /// 他在〔對話〕說一句、AI 讀到了；回那一句（審查的 AI 分類時引的）。
    fn heard(&self, job: JobId, text: &str) -> Sentence {
        self.w.you_said(job, text);
        self.w.all_heard(job);
        let sql = "SELECT id, at FROM chat WHERE job_id = ?1 ORDER BY id DESC LIMIT 1";
        let (id, at): (i64, i64) = self
            .w
            .sql
            .query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        Sentence {
            src: format!("chat:{id}#0"),
            at,
            text: text.to_string(),
        }
    }
}

/// 分類的一筆。
fn reviewed(
    words: Vec<Sentence>,
    kind: &str,
    change: Option<i64>,
    from: Option<usize>,
) -> Reviewed {
    Reviewed {
        words,
        kind: kind.to_string(),
        gist: Some("這次分的".to_string()),
        change,
        from,
    }
}

/// 第 0 筆新開一條還在談、第 1 筆 `from: 0` 把它改成定了卻沒存成：引第 0 筆的那行要拿掉（那條還在談），
/// 其他行照寫；只看 `change` 的話會把那行當成已經定了，主線整份不收。
#[test]
fn settle_at_end_a_chained_unsaved_change_takes_only_its_line() {
    let mut d = Desk::new("settle-end-chain");
    let job = d.handing("chain");
    let s2 = d.say(job, 2, SETTLED);
    let said = d.heard(job, "沒貨的要不要排後面我再想想");
    let never = Sentence {
        src: "chat:99#0".to_string(),
        at: 5,
        text: "他沒說過這句".to_string(),
    };
    let sorted = vec![
        reviewed(vec![said], TALKING, None, None),
        reviewed(vec![never], SETTLED, None, Some(0)),
    ];
    let lines = vec![
        GaveSettled {
            rows: vec![0],
            ..gave(&[], to_here())
        },
        gave(&[(2, s2)], to_main("Y", "AI 寫的 Y", false)),
    ];
    d.hand_in(job, lines, sorted).unwrap();
    assert_eq!(d.w.reader.settle_refused(job).unwrap(), None);
    assert_eq!(d.shown(LINE), map(&[("Y", "AI 寫的 Y")]));
    let text = d.handoff(job);
    assert!(
        text.contains(
            "第 1 行（S3）未寫入：引用的分類或本次修改的紀錄未儲存成功，這幾條仍視為尚未交代"
        ),
        "{text}"
    );
}

/// 這次改了既有一條的內容、同一份又交代它：當下算數，記的最後一列取剛寫的，不當成「他後來改了」跳過。
#[test]
fn settle_at_end_changing_a_line_and_telling_it_counts_now() {
    let mut d = Desk::new("settle-end-changed");
    let job = d.handing("changed");
    let s2 = d.say(job, 2, SETTLED);
    let said = d.heard(job, "字再大一點就好");
    let sorted = vec![reviewed(vec![said], SETTLED, Some(2), None)];
    let lines = vec![gave(&[(2, s2)], to_main("Y", "AI 寫的 Y", false))];
    d.hand_in(job, lines, sorted).unwrap();
    let sql = "SELECT max(seq) FROM said_sorted WHERE job_id = ?1 AND n = 2";
    assert!(d.count_of(sql, job) > s2, "這次沒改到 S2，測不到");
    assert_eq!(d.left(job), Vec::<i64>::new());
    assert_eq!(d.shown(LINE), map(&[("Y", "AI 寫的 Y")]));
}

/// 交接那格還沒走到、正在做、停在那格，各說各的：補過還錯停下（走真的「沒做完」事件，存成等你）、人叫停，
/// 都不能說「還沒走到」或「正在做」，要說再跑那格 AI 會再交代、不想等就接手（跟停下原因叫人接手的說法一致）。
#[test]
fn settle_at_end_then_at_the_handoff_step_itself() {
    let mut d = Desk::new("settle-end-then");
    let job = d.handing("then");
    d.say(job, 1, SETTLED);
    let then = |d: &Desk| d.w.reader.settled_then(job).unwrap();
    // 停下、還沒開始跑的不能標按過開始（資料檔的規則），跑著的要。
    let put = |d: &Desk, status: &str, started: bool| {
        let sql = format!(
            "UPDATE jobs SET started = ?2, state = json_set(state, '$.status', json('{status}')), \
             version = version + 1 WHERE id = ?1"
        );
        d.w.exec(&sql, params![job, started]);
    };
    put(&d, r#"{"kind":"ready","step":0}"#, false);
    assert!(
        then(&d).contains("尚未執行到提交遺留事項的步驟，最後一步的 AI 會交代"),
        "{}",
        then(&d)
    );
    put(&d, r#"{"kind":"halted","step":0}"#, false);
    let stopped = "尚有 1 項已定案事項未交代：提交遺留事項的步驟已停止，重新執行該步驟時 AI 會再交代；如不等待，請在編輯器貼上「接手";
    assert!(then(&d).starts_with(stopped), "{}", then(&d));
    put(&d, r#"{"kind":"running","step":0,"run":9}"#, true);
    assert_eq!(
        then(&d),
        "尚有 1 項已定案事項未交代：提交遺留事項的步驟執行中，該步驟的 AI 會交代，未交代的再補"
    );
    let broken = Event::Broken {
        run: 9,
        reason: "請 AI 補過一次，談定的事交代得還是不對".to_string(),
    };
    store_common::send(&d.w.h, job, broken, Actor::Program).unwrap();
    assert!(
        matches!(d.status(job), Status::WaitingYou { step: 0, .. }),
        "{:?}",
        d.status(job)
    );
    assert!(then(&d).starts_with(stopped), "{}", then(&d));
}

impl Desk {
    /// 開一件掛在主線 `LINE` 的討論，走到寫結論那格（正在跑）。
    fn concluding(&mut self, key: &'static str) -> JobId {
        let job = self
            .w
            .open_with(key, "搜尋要不要換引擎", TOPIC_SEEN, true, |j| {
                j.stream = Words::new(LINE);
            });
        self.w.give(job, "take", "先不要換", Vec::new());
        self.w.approve(job);
        job
    }

    /// 寫結論那格交「過」：結論全文、`rest` 件剩下的事、這份去處；之後停在看結論。
    fn conclude(&self, job: JobId, settled: Vec<GaveSettled>, rest: usize) {
        self.w.conclude(job, "先不換引擎。", settled, rest);
    }

    /// 最新一版結論全文（看結論那一關卡片顯示的那份）。
    fn conclusion(&self, job: JobId) -> String {
        let shown = self.w.reader.texts_shown(&[job]).unwrap();
        let text = shown[&job].iter().find(|t| t.kind == "handoff").unwrap();
        text.body.clone()
    }

    /// 給他看過、網頁按〔收掉〕（帶他看到的那一份）。
    fn close(&self, job: JobId) {
        self.w.close_conclusion(job);
    }

    /// 網頁按〔退回重寫〕。
    fn rewrite(&self, job: JobId) {
        let seen = store_common::readable(self.w.reader.job(job).unwrap().unwrap())
            .row
            .version;
        let reject = Event::Reject {
            run: self.w.run(job),
            note: "漏了為什麼".to_string(),
        };
        self.w.event(job, reject, Actor::Web { seen });
    }

    /// 停在哪一格（做完是「完」）。
    fn step_of(&self, job: JobId) -> String {
        let r = store_common::readable(self.w.reader.job(job).unwrap().unwrap());
        match r.row.job.status {
            Status::Running { step, .. } | Status::WaitingYou { step, .. } => {
                r.table.unwrap().steps[step].id.clone()
            }
            Status::Done => "完".to_string(),
            other => panic!("{other:?}"),
        }
    }

    /// 這次執行記的那列寫了沒（`settled_wait.done_at` 不是空的），一列一個，照 run。
    fn waits_done(&self, job: JobId) -> Vec<bool> {
        let sql = "SELECT done_at IS NOT NULL FROM settled_wait WHERE job_id = ?1 ORDER BY run";
        let mut stmt = self.w.sql.prepare(sql).unwrap();
        let rows = stmt.query_map([job], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    }
}

/// 討論寫結論的 AI 交兩行（一行寫回主線、一行只管這件）：結論全文最後列出來、標「按〔收掉〕才算數」；
/// 收掉之前主線沒有、照舊算還沒交代，網頁按〔收掉〕那一筆才寫進去。拿掉 `apply_in` 收掉時那道，收掉後主線是空的。
#[test]
fn settle_at_close_the_conclusion_lists_it_and_closing_writes_it() {
    let mut d = Desk::new("close-writes");
    let job = d.concluding("writes");
    let s1 = d.say(job, 1, SETTLED);
    let s2 = d.say(job, 2, SETTLED);
    let lines = vec![
        gave(&[(1, s1)], to_main(STOCK, "只顯示有或沒有", false)),
        gave(&[(2, s2)], to_here()),
    ];
    d.conclude(job, lines, 1);
    assert_eq!(d.step_of(job), "see");
    assert_eq!(d.left(job), [1, 2], "還沒按〔收掉〕就算交代了");
    assert_eq!(d.shown(LINE), map(&[]), "還沒按〔收掉〕就寫進主線");
    let text = d.conclusion(job);
    assert!(
        text.ends_with(
            "## 已定案事項的去處（按〔接受結論〕後才生效）\n寫回主線「店內找書」：\n  - 搜尋結果的庫存：只顯示有或沒有（S1）\n僅限此工作：\n  - 只有這次示範用（S2）\n"
        ),
        "{text}"
    );
    d.close(job);
    assert_eq!(d.step_of(job), "wrap-up", "有一件剩下的事，該停在收尾");
    assert_eq!(d.left(job), Vec::<i64>::new());
    assert_eq!(d.shown(LINE), map(&[(STOCK, "只顯示有或沒有")]));
    assert_eq!(
        d.conclusion(job),
        text,
        "結論全文是他看過的那份，不該跟著改"
    );
}

/// 收掉時剩下的事已經處理完（這次沒有剩下的事）：寫進主線與結束同一下。
/// 寫入放到 `pass_if_settled` 之後的話，收尾先被判成還有沒交代的，停在收尾。
#[test]
fn settle_at_close_with_nothing_left_it_ends_in_the_same_press() {
    let mut d = Desk::new("close-ends");
    let job = d.concluding("ends");
    let s1 = d.say(job, 1, SETTLED);
    d.conclude(job, vec![gave(&[(1, s1)], to_here())], 0);
    d.close(job);
    assert_eq!(d.step_of(job), "完");
    assert_eq!(d.left(job), Vec::<i64>::new());
}

/// 退回重寫：只有新的那版交的在收掉時寫進去，舊的那列永遠不寫。
#[test]
fn settle_at_close_a_rewritten_conclusion_only_counts_the_new_one() {
    let mut d = Desk::new("close-rewrite");
    let job = d.concluding("rewrite");
    let s1 = d.say(job, 1, SETTLED);
    d.conclude(
        job,
        vec![gave(&[(1, s1)], to_main("甲", "第一版寫的", false))],
        1,
    );
    d.rewrite(job);
    assert_eq!(d.step_of(job), "conclude");
    d.conclude(
        job,
        vec![gave(&[(1, s1)], to_main("乙", "第二版寫的", false))],
        1,
    );
    d.close(job);
    assert_eq!(d.shown(LINE), map(&[("乙", "第二版寫的")]));
    assert_eq!(d.waits_done(job), [false, true], "第一版那列被寫了");
}

/// 沒收掉就放棄：什麼都不寫。
#[test]
fn settle_at_close_dropping_before_closing_writes_nothing() {
    let mut d = Desk::new("close-drop");
    let job = d.concluding("drop");
    let s1 = d.say(job, 1, SETTLED);
    d.conclude(
        job,
        vec![gave(&[(1, s1)], to_main(STOCK, "只顯示有或沒有", false))],
        1,
    );
    d.w.mv(
        job,
        Move::Drop {
            reason: Words::new("不做了").unwrap(),
        },
    );
    assert_eq!(d.shown(LINE), map(&[]));
    assert_eq!(d.waits_done(job), [false]);
}

/// 收掉前在編輯器交代了 S1（AI 那份 S1 跟 S2 同一行）：那一行不寫、編輯器那份還在，另一行照寫；
/// 問進度先說 AI 那段有幾條沒寫進去。拿掉 `missed_at_close` 這句就紅。
#[test]
fn settle_at_close_what_the_editor_told_first_wins_line_by_line() {
    let mut d = Desk::new("close-editor");
    let job = d.concluding("editor");
    let seq: Vec<i64> = (1..=3).map(|n| d.say(job, n, SETTLED)).collect();
    let lines = vec![
        gave(
            &[(1, seq[0]), (2, seq[1])],
            to_main("甲", "AI 寫的甲", false),
        ),
        gave(&[(3, seq[2])], to_main(STOCK, "只顯示有或沒有", false)),
    ];
    d.conclude(job, lines, 1);
    d.w.at(2_990);
    d.settle(job, vec![here(&[1])]);
    d.close(job);
    assert_eq!(d.left(job), [2]);
    assert_eq!(d.shown(LINE), map(&[(STOCK, "只顯示有或沒有")]));
    let view = d.w.reader.settled_of(job).unwrap();
    assert_eq!(view.here.len(), 1, "編輯器那份不見了：{:?}", view.here);
    let then = d.w.reader.settled_then(job).unwrap();
    assert!(
        then.starts_with(
            "結論最後一段是按〔接受結論〕前 AI 提交的，有 1 條未寫入（S2），以此處所列為準。"
        ),
        "{then}"
    );
}

/// 收掉前他改了 S1 的內容（AI 那份 S1 跟 S2 同一行）：那一行不寫、S1、S2 照舊算還沒交代，另一行照寫。
/// 拿掉 `skip_why` 的「他後來改了」那道，S1、S2 會照舊內容寫進去。
#[test]
fn settle_at_close_a_line_he_changed_is_not_written() {
    let mut d = Desk::new("close-changed");
    let job = d.concluding("changed");
    let seq: Vec<i64> = (1..=3).map(|n| d.say(job, n, SETTLED)).collect();
    let lines = vec![
        gave(
            &[(1, seq[0]), (2, seq[1])],
            to_main("甲", "AI 寫的甲", false),
        ),
        gave(&[(3, seq[2])], to_main(STOCK, "只顯示有或沒有", false)),
    ];
    d.conclude(job, lines, 1);
    d.say(job, 1, SETTLED);
    d.close(job);
    assert_eq!(d.left(job), [1, 2]);
    assert_eq!(d.shown(LINE), map(&[(STOCK, "只顯示有或沒有")]));
}

/// 收掉前主線同一個主題被別件寫成別的：收掉照收、結論與剩下的事都在，去處那份整份不存、記原因；
/// 問進度先印原因，不再印「有幾條沒寫進去」。
#[test]
fn settle_at_close_a_refused_copy_still_closes() {
    let mut d = Desk::new("close-refused");
    let job = d.concluding("refused");
    let s1 = d.say(job, 1, SETTLED);
    let s2 = d.say(job, 2, SETTLED);
    let lines = vec![
        gave(&[(1, s1)], to_here()),
        gave(&[(2, s2)], to_main(STOCK, "只顯示有或沒有", false)),
    ];
    d.conclude(job, lines, 1);
    let text = d.conclusion(job);
    d.w.at(2_990);
    let _ = old_and_new(&mut d);
    d.close(job);
    assert_eq!(d.step_of(job), "wrap-up");
    assert_eq!(d.left(job), [1, 2]);
    assert_eq!(d.conclusion(job), text);
    let left = "SELECT count(*) FROM leftovers WHERE job_id = ?1";
    assert_eq!(d.count_of(left, job), 1, "剩下的事沒收下");
    let why = d.w.reader.settle_refused(job).unwrap().expect("沒記原因");
    assert!(why.starts_with("第 2 行"), "{why}");
    let then = d.w.reader.settled_then(job).unwrap();
    assert!(
        then.starts_with(&format!("最後一步的 AI 提交的去處未儲存：{why}。")),
        "{then}"
    );
    assert!(!then.contains("結論最後一段是"), "{then}");
}

/// 停在看結論那一關：問進度說「按〔收掉〕就寫進去」，件數照結論那段交到的數；沒交到去處的說「結論沒寫到去處」。
#[test]
fn settle_at_close_then_at_the_gate_says_closing_writes_it() {
    let mut d = Desk::new("close-then");
    let job = d.concluding("then");
    let s1 = d.say(job, 1, SETTLED);
    d.say(job, 2, SETTLED);
    d.conclude(job, vec![gave(&[(1, s1)], to_here())], 1);
    assert_eq!(
        d.w.reader.settled_then(job).unwrap(),
        "尚有 2 項已定案事項未交代：結論最後一段已寫明其中 1 項的去處，按〔接受結論〕即寫入；未寫明或無法寫入的再補"
    );
    let none = d.concluding("none");
    d.say(none, 1, SETTLED);
    d.conclude(none, Vec::new(), 1);
    let then = d.w.reader.settled_then(none).unwrap();
    assert!(
        then.starts_with(
            "尚有 1 項已定案事項未交代：結論未寫明去處，請按〔接受結論〕後在編輯器貼上「接手"
        ),
        "{then}"
    );
    assert!(then.ends_with("或按〔退回重寫〕讓 AI 重新交代"), "{then}");
}

/// 第一版交了去處、退回重寫後第二版沒交：停在看結論時說「結論沒寫到去處」，不拿舊版的講成「按〔收掉〕就寫進去」。
#[test]
fn settle_at_close_an_old_version_is_not_taken_for_the_new() {
    let mut d = Desk::new("close-old");
    let job = d.concluding("old");
    let s1 = d.say(job, 1, SETTLED);
    d.conclude(job, vec![gave(&[(1, s1)], to_here())], 1);
    d.rewrite(job);
    d.conclude(job, Vec::new(), 1);
    let then = d.w.reader.settled_then(job).unwrap();
    assert!(then.contains("結論未寫明去處"), "{then}");
    assert_eq!(
        d.w.reader.settle_at_close(job).unwrap(),
        Some(Default::default())
    );
}

/// 正在寫結論：說「那格的 AI 會交代」（討論也由最後一格的 AI 交代了）。
#[test]
fn settle_at_close_while_concluding_the_ai_will_tell() {
    let mut d = Desk::new("close-running");
    let job = d.concluding("running");
    d.say(job, 1, SETTLED);
    assert_eq!(
        d.w.reader.settled_then(job).unwrap(),
        "尚有 1 項已定案事項未交代：提交遺留事項的步驟執行中，該步驟的 AI 會交代，未交代的再補"
    );
}

/// AI 一行寫 S1、S2，停在看結論時編輯器先交代了 S1：不說 S2「按〔收掉〕就寫進去」，說那一行收掉時不寫。
/// `at_close` 不照 `skip_why` 判的話會把 S2 算成收掉會寫。
#[test]
fn settle_at_close_a_line_the_editor_touched_is_not_promised() {
    let mut d = Desk::new("close-promise");
    let job = d.concluding("promise");
    let s1 = d.say(job, 1, SETTLED);
    let s2 = d.say(job, 2, SETTLED);
    d.conclude(job, vec![gave(&[(1, s1), (2, s2)], to_here())], 1);
    d.w.at(2_990);
    d.settle(job, vec![here(&[1])]);
    let close = d.w.reader.settle_at_close(job).unwrap().unwrap();
    assert_eq!((close.write, close.skip), (Vec::new(), vec![2]));
    assert_eq!(
        d.w.reader.settled_then(job).unwrap(),
        "尚有 1 項已定案事項未交代：結論中 S2 那一行已由編輯器先行修改，接受結論時不寫入，以編輯器那份為準，未交代的再補"
    );
}

/// 寫結論途中（那格開始之後、交件之前）編輯器先交代了 S1：結論全文那段 S1 那行標「沒寫」，不列在寫回主線下面。
#[test]
fn settle_at_close_the_editor_before_the_hand_in_shows_as_not_written() {
    let mut d = Desk::new("close-before");
    let job = d.concluding("before");
    let s1 = d.say(job, 1, SETTLED);
    let s2 = d.say(job, 2, SETTLED);
    d.w.at(2_990);
    d.settle(job, vec![here(&[1])]);
    let lines = vec![
        gave(&[(1, s1)], to_main("甲", "AI 寫的甲", false)),
        gave(&[(2, s2)], to_main(STOCK, "只顯示有或沒有", false)),
    ];
    d.conclude(job, lines, 1);
    let text = d.conclusion(job);
    assert!(
        text.ends_with(
            "寫回主線「店內找書」：\n  - 搜尋結果的庫存：只顯示有或沒有（S2）\n第 1 行（S1）未寫入：編輯器端已先交代，以該份為準\n"
        ),
        "{text}"
    );
}

/// 收掉那一下寫進去的條，之後他改了內容又變成沒交代：照舊要補，但不說成「收掉時沒寫進去」。
#[test]
fn settle_at_close_written_then_changed_is_not_called_skipped() {
    let mut d = Desk::new("close-written-changed");
    let job = d.concluding("written");
    let s1 = d.say(job, 1, SETTLED);
    d.conclude(job, vec![gave(&[(1, s1)], to_here())], 1);
    d.close(job);
    assert_eq!(d.left(job), Vec::<i64>::new());
    d.say(job, 1, SETTLED);
    assert_eq!(d.left(job), [1]);
    let then = d.w.reader.settled_then(job).unwrap();
    assert!(!then.contains("沒寫進去"), "{then}");
}
