//! 電腦上其他定時工作停了、沒做成時首頁看得到：照清單讀紀錄檔，開、收頁頂提醒。
//!
//! 邊界：真的資料檔、暫存的清單與紀錄檔；名字與路徑都是編的。
//! 1. 清單、判法、什麼時候開與收：直接給 `TimerWatch` 時間，不起控制程式；檔案時間用 `set_modified` 調。
//! 2. 讀檔卡住、每次都當掉：換掉「看一次」那一步。
//! 3. 真的 `foreman run`（假 AI、`HOME` 換成暫存資料夾）：資料檔在預設位置才看。
//!
//! 保護不到：使用者那份清單的字對不對得上真的紀錄（人拿真的跑過）、畫面放不放得下（人看截圖）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod worker_common;

use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{ALERT_TIMER, AlertWrite, Millis};
use foreman::timer_watch::{GRACE, LOOK, Look, STUCK, Seen, State, TAIL, TimerWatch, load};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};
use store_common::{NO_CRONTAB, NOW, path_with_crontab, ticking_clock};
use worker_common::{Running, wait_until, wait_until_or};

const MIN: Millis = 60_000;
const LIMIT: Duration = Duration::from_secs(60);
const FAILED: &str = "最近一次沒做成。";

/// 一段 `[[timer]]`；`more` 是另外要加的欄位。
fn entry(key: &str, more: &str) -> String {
    format!(
        "[[timer]]\nkey = \"{key}\"\nname = \"澆花\"\nfile = \"~/{key}.log\"\nstale_minutes = 1800\n\
         impact = \"花會乾掉。\"\nfix = \"請人去看。\"\n{more}\n"
    )
}

/// 一段 `[[errors]]`。
fn errors(key: &str, times: u32, within: u32) -> String {
    format!(
        "[[errors]]\nkey = \"{key}\"\nname = \"門口的檢查\"\nfile = \"~/water.log\"\ntimes = {times}\n\
         within_minutes = {within}\nimpact = \"門可能沒鎖。\"\nfix = \"請人去看。\"\n"
    )
}

struct Rig {
    dir: PathBuf,
    db: PathBuf,
    w: Writer,
    s: TimerWatch,
    at: Instant,
}

impl Rig {
    /// 清單只有一件 `water`。
    fn new(test: &str, more: &str) -> Rig {
        let r = Rig::bare(test);
        r.list(&format!("format = 1\n{}", entry("water", more)));
        r
    }

    fn bare(test: &str) -> Rig {
        let dir = store_common::temp_dir(test);
        let db = dir.join("foreman.db");
        let w = Writer::open(&db, ticking_clock()).unwrap();
        let s = watch(&dir, &db);
        let at = Instant::now();
        Rig { dir, db, w, s, at }
    }

    fn list(&self, text: &str) {
        std::fs::write(self.dir.join("timers.toml"), text).unwrap();
    }

    fn log(&self) -> PathBuf {
        self.dir.join("water.log")
    }

    /// 寫 `water` 的紀錄，最後一次寫是 `NOW` 之前 `ago` 分鐘。
    fn wrote(&self, text: impl AsRef<[u8]>, ago: Millis) {
        std::fs::write(self.log(), text).unwrap();
        self.touched(ago);
    }

    fn touched(&self, ago: Millis) {
        let ms = u64::try_from(NOW - ago * MIN).unwrap();
        let f = std::fs::File::options()
            .write(true)
            .open(self.log())
            .unwrap();
        f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_millis(ms))
            .unwrap();
    }

    fn patrol(&mut self) -> Vec<String> {
        let h = self.w.handle();
        let mut put = |subject: &str, open: Option<String>| {
            let (kind, subject) = (ALERT_TIMER.to_string(), subject.to_string());
            let w = match open {
                Some(raw) => AlertWrite::Set { kind, subject, raw },
                None => AlertWrite::Clear { kind, subject },
            };
            h.alert(w).map(drop).map_err(|e| e.to_string())
        };
        self.s.patrol(NOW, self.at, &mut put)
    }

    /// 過 `after` 之後看一次，等它看完、收下，回開著的（哪一件, 原文）。
    fn look(&mut self, after: Duration) -> Vec<(String, String)> {
        self.at += after;
        self.patrol();
        wait_until(LIMIT, "看完一次", || {
            self.patrol();
            !self.s.busy()
        });
        self.open()
    }

    /// 連看滿 `GRACE`：該亮的都亮了。
    fn settled(&mut self) -> Vec<(String, String)> {
        self.look(LOOK);
        self.look(GRACE)
    }

    /// 連看滿 `GRACE`，`water` 那則寫了什麼；沒亮是空字串。
    fn said(&mut self) -> String {
        let open = self.settled();
        assert!(open.len() <= 1, "{open:?}");
        open.into_iter().map(|(_, raw)| raw).collect()
    }

    fn open(&self) -> Vec<(String, String)> {
        Reader::open(&self.db)
            .unwrap()
            .open_alerts(ALERT_TIMER)
            .unwrap()
    }

    fn since(&self) -> Vec<Millis> {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let sql =
            "SELECT since FROM alerts WHERE kind = ?1 AND cleared_at IS NULL ORDER BY subject";
        let mut stmt = conn.prepare(sql).unwrap();
        let rows = stmt.query_map([ALERT_TIMER], |r| r.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    fn restart(&mut self) {
        self.s = watch(&self.dir, &self.db);
    }
}

fn watch(dir: &Path, db: &Path) -> TimerWatch {
    TimerWatch::new(db, Some(dir.join("timers.toml")), dir.to_path_buf())
}

/// 句子是 `what` 時整行該長怎樣。
fn line(r: &Rig, what: &str) -> String {
    format!(
        "澆花：{what}花會乾掉。請人去看。（紀錄檔：{}）",
        r.log().display()
    )
}

const OK: &str = "ok = [\"澆完\"]";

#[test]
fn each_way_to_go_wrong_has_its_own_words() {
    let mut r = Rig::new("timer-words", OK);
    r.wrote("開始\n澆完\n", 1800);
    assert_eq!(r.said(), "", "剛好到時限還不算");
    r.wrote("開始\n澆完\n", 1801);
    let since = foreman::taipei::day_clock(NOW - 1801 * MIN);
    let want = line(&r, &format!("從 {since} 之後就沒再跑。"));
    assert_eq!(r.said(), want);
    r.wrote("開始\n澆完\n開始\n水管斷了\n", 60);
    assert_eq!(r.said(), line(&r, FAILED));
    r.wrote("開始\n澆完\n", 60);
    assert_eq!(r.said(), "", "好了就收");
    std::fs::remove_file(r.log()).unwrap();
    let want = line(&r, "紀錄檔不在，不知道有沒有在跑。");
    assert_eq!(r.said(), want);
    std::fs::create_dir(r.log()).unwrap();
    assert!(r.said().contains("紀錄檔讀不了（不是一般的檔"));
}

/// 管道沒有人寫時，照一般開法會一直等。
#[test]
fn a_pipe_in_place_of_the_record_does_not_hang() {
    let mut r = Rig::new("timer-pipe", OK);
    let made = Command::new("mkfifo").arg(r.log()).status().unwrap();
    assert!(made.success());
    assert!(r.said().contains("紀錄檔讀不了（不是一般的檔"));
}

#[test]
fn waits_before_showing_and_starts_over_when_it_gets_better() {
    let mut r = Rig::new("timer-grace", OK);
    r.wrote("水管斷了\n", 60);
    assert_eq!(r.look(LOOK), []);
    assert_eq!(r.look(GRACE - Duration::from_secs(1)), []);
    r.wrote("澆完\n", 60);
    assert_eq!(r.look(LOOK), []);
    r.wrote("水管斷了\n", 60);
    assert_eq!(r.look(LOOK), []);
    assert_eq!(r.look(GRACE - Duration::from_secs(1)), [], "中間好過，重算");
    // 不到 `LOOK` 不看，下一次才亮。
    r.at += LOOK / 2;
    r.patrol();
    assert!(!r.s.busy());
    assert_eq!(r.look(LOOK).len(), 1);
}

/// 還在寫的那一輪：不開也不收，也不重算那 20 分鐘。
#[test]
fn a_round_still_being_written_changes_nothing() {
    let mut r = Rig::new("timer-writing", OK);
    for text in ["澆完\n開始\n", ""] {
        r.wrote(text, 15);
        assert_eq!(r.said(), "", "15 分鐘內還在寫");
        r.wrote(text, 16);
        let before = r.said();
        assert_eq!(before, line(&r, FAILED));
        r.wrote(text, 1);
        assert_eq!(r.said(), before, "又在跑了，還不知道好壞");
        r.wrote("澆完\n", 60);
        assert_eq!(r.said(), "");
    }
    r.wrote("水管斷了\n", 60);
    r.look(LOOK);
    r.touched(1);
    r.look(GRACE / 2);
    r.touched(60);
    assert_eq!(r.look(GRACE / 2).len(), 1);
}

#[test]
fn a_round_must_have_what_it_needs_and_none_of_the_bad() {
    let more = "ok = [\"澆完\"]\nskip = [\"天氣\"]\nbad = [\"漏水\"]\n\
                need = [[\"失敗 0 盆\"], [\"陽台\", \"門口\"]]";
    let mut r = Rig::new("timer-need", more);
    for (text, good) in [
        ("失敗 0 盆\n陽台\n澆完\n", true),
        ("失敗 0 盆\n門口\n澆完\n\n天氣漏水\n", true),
        ("失敗 2 盆\n陽台\n澆完\n", false),
        ("失敗 0 盆\n澆完\n", false),
        ("失敗 0 盆\n陽台\n漏水\n澆完\n", false),
        ("失敗 0 盆\n陽台\n澆完\n失敗 0 盆\n澆完\n", false),
        ("漏水\n澆完\n失敗 0 盆\n陽台\n澆完\n", true),
    ] {
        r.wrote(text, 60);
        let want = if good {
            String::new()
        } else {
            line(&r, FAILED)
        };
        assert_eq!(r.said(), want, "{text}");
    }
}

#[test]
fn some_are_only_shown_after_several_bad_rounds() {
    let more = "ok = [\"澆完\"]\nbad = [\"漏水\"]\nbad_rounds = 2";
    let mut r = Rig::new("timer-rounds", more);
    r.wrote("漏水\n澆完\n澆完\n漏水\n澆完\n", 60);
    assert_eq!(r.said(), "");
    r.wrote("澆完\n漏水\n澆完\n漏水\n澆完\n", 60);
    assert_eq!(r.said(), line(&r, "連續好幾次沒做成。"));
    r.wrote("澆完\n開始\n", 60);
    assert_eq!(r.said(), line(&r, FAILED), "做到一半停掉一次就說");
}

/// 沒寫 `ok`：整份檔就是最近一輪。
#[test]
fn a_file_rewritten_each_round_is_judged_whole() {
    let mut r = Rig::new("timer-whole", "bad = [\"漏水\"]\nneed = [[\"好\"]]");
    r.wrote("好\n", 60);
    assert_eq!(r.said(), "");
    for text in ["好\n漏水\n", "", "壞\n"] {
        r.wrote(text, 60);
        assert_eq!(r.said(), line(&r, FAILED), "{text}");
    }
    r.wrote("好\n".repeat(20_000), 60);
    assert!(r.said().contains("紀錄檔讀不了（超過 64 KB）"));
}

/// 紀錄比讀得到的長：只看尾端也要判對。
#[test]
fn a_long_record_is_judged_from_its_tail() {
    let more = "ok = [\"澆完\"]\nbad = [\"漏水\"]\nneed = [[\"出門\"]]";
    let mut r = Rig::new("timer-tail", more);
    let much = "水管斷了\n".repeat(10_000);
    assert!(much.len() as u64 > TAIL);
    r.wrote(format!("出門\n澆完\n{much}"), 60);
    assert_eq!(r.said(), line(&r, FAILED), "尾端全是錯誤");
    r.wrote("水".repeat(40_000), 60);
    assert_eq!(r.said(), line(&r, FAILED), "整段沒有換行");
    r.wrote(format!("{much}出門\n澆完\n"), 60);
    assert_eq!(r.said(), "", "隔一次做成了");
    r.wrote(format!("出門\n{much}澆完\n"), 60);
    assert_eq!(r.said(), "", "一輪很長、`need` 在沒讀到的前半");
    r.wrote(format!("出門\n{much}漏水\n澆完\n"), 60);
    assert_eq!(r.said(), line(&r, FAILED), "讀得到的後半有 `bad`");
}

/// 出錯紀錄的一行：`NOW` 之前 `ago` 分鐘，`which` 出錯。
fn error(ago: Millis, which: &str, name: &str) -> String {
    let at = NOW - ago * MIN;
    let (date, clock) = (foreman::taipei::date(at), foreman::taipei::clock(at, at));
    format!("{date}T{clock}:00+08:00\t{which}\t{name}\t壞了\n")
}

#[test]
fn a_check_that_keeps_failing_is_said_at_once() {
    let mut r = Rig::bare("timer-errors");
    r.list(&format!("format = 1\n{}", errors("checks", 3, 60)));
    let want = |who: &str| {
        let line = format!(
            "門口的檢查：{who}60 分鐘內出錯 3 次以上。門可能沒鎖。請人去看。（紀錄檔：{}）",
            r.log().display()
        );
        vec![("checks".to_string(), line)]
    };
    let lock = want("「門鎖」");
    let both = want("「窗戶」、「門鎖」");
    let bare = want("「lock」");
    let odd = want("「\\u202e鎖\\x1b」");
    let long = want(&format!("「{}」", "長".repeat(40)));
    let twice = want(&format!("「{0}」、「{0}」", "長".repeat(40)));
    let many = want("「a」、「b」、「c」、另外還有 2 支，");
    assert_eq!(r.look(LOOK), [], "檔不在是還沒出過錯");
    let e = |ago, which| error(ago, which, if which == "lock" { "門鎖" } else { "窗戶" });
    for (text, open) in [
        (String::new(), vec![]),
        // 不同支各一次、同一支兩次、第三次在一小時以外。
        (e(3, "lock") + &e(2, "window") + &e(1, "door"), vec![]),
        (e(61, "lock") + &e(2, "lock") + &e(1, "lock"), vec![]),
        (e(60, "lock") + &e(2, "lock") + &e(0, "lock"), lock.clone()),
        // 看不懂的行跳過。
        (
            format!(
                "亂寫\n\n{}沒有欄位\n{}{}",
                e(3, "lock"),
                e(2, "lock"),
                e(1, "lock")
            ),
            lock.clone(),
        ),
        ((e(2, "lock") + &e(1, "window")).repeat(3), both),
        // 沒有給人看的名字就用那支的名字。
        (error(1, "lock", "").repeat(3), bare),
        // 兩支同名寫一次；怪字元看得見；名字太長、支數太多都截短。
        (
            (error(1, "a", "門鎖") + &error(1, "b", "門鎖")).repeat(3),
            lock.clone(),
        ),
        (error(1, "a", "\u{202e}鎖\u{1b}").repeat(3), odd),
        (error(1, "a", &"長".repeat(50)).repeat(3), long),
        (
            ["甲", "乙"]
                .map(|end| error(1, end, &("長".repeat(40) + end)).repeat(3))
                .concat(),
            twice,
        ),
        (
            ["a", "b", "c", "d", "e"]
                .map(|w| error(1, w, w).repeat(3))
                .concat(),
            many,
        ),
        // 還沒到的時間不算。
        (e(-5, "lock").repeat(3), vec![]),
        // 只看檔尾也數得對。
        ("x".repeat(70_000) + "\n" + &e(1, "lock").repeat(3), lock),
        (e(70, "lock").repeat(3), vec![]),
    ] {
        r.wrote(&text, 0);
        assert_eq!(r.look(LOOK), open, "{}", &text[..text.len().min(300)]);
    }
}

#[test]
fn an_error_record_that_cannot_be_read_is_said_after_twenty_minutes() {
    let mut r = Rig::bare("timer-errors-unread");
    let list = format!("format = 1\n{}", errors("checks", 3, 60));
    r.list(&list);
    let line = |r: &Rig, why: &str, file: &str| {
        format!(
            "門口的檢查：紀錄檔讀不了（{why}），不知道有沒有在出錯。門可能沒鎖。請人去看。（紀錄檔：{}）",
            r.dir.join(file).display()
        )
    };
    r.wrote("壞了\n又壞了\n", 0);
    assert_eq!(r.look(LOOK), []);
    assert_eq!(r.look(GRACE - Duration::from_secs(1)), []);
    assert_eq!(r.said(), line(&r, "看不懂它的寫法", "water.log"));
    std::fs::remove_file(r.log()).unwrap();
    assert_eq!(r.said(), "");
    r.list(&list.replace("~/water.log", "~/none/water.log"));
    assert_eq!(r.said(), line(&r, "放它的資料夾不在", "none/water.log"));
    r.list(&list);
    std::fs::create_dir(r.log()).unwrap();
    assert!(r.said().contains("紀錄檔讀不了（不是一般的檔"));
}

/// 切在一行中間：前半截的 `skip` 看不到了，剩的半截不能拿來判。
#[test]
fn half_a_line_at_the_cut_is_not_judged() {
    let more = "ok = [\"澆完\"]\nskip = [\"天氣\"]\nbad = [\"漏水\"]";
    let mut r = Rig::new("timer-half", more);
    let long = format!("天氣{}漏水\n澆完\n", "水".repeat(30_000));
    r.wrote(long, 60);
    assert_eq!(r.said(), "");
}

/// 切在中文字中間、混進不是 UTF-8 的字，都不算讀不了。
#[test]
fn odd_bytes_do_not_make_a_record_unreadable() {
    let mut r = Rig::new("timer-bytes", OK);
    for shift in 0..3 {
        let mut bytes = "水".repeat(30_000).into_bytes();
        bytes.extend(b"\n\xff\xfe\n");
        bytes.extend("澆完\n".bytes());
        bytes.extend(vec![b'\n'; shift]);
        r.wrote(&bytes, 60);
        assert_eq!(r.said(), "", "{shift}");
    }
}

#[test]
fn a_pause_the_user_asked_for_is_not_a_failure() {
    let mut r = Rig::new("timer-pause", "ok = [\"澆完\"]\npause_file = \"~/pause\"");
    r.wrote("水管斷了\n", 60);
    assert_ne!(r.said(), "");
    let pause = r.dir.join("pause");
    let secs = NOW / 1000;
    let day = 24 * 3600;
    for (text, quiet) in [
        (format!("{}\n", secs + 60), true),
        (format!("{}", secs + day), true),
        (format!("{}", secs + day + 60), false),
        (format!("{}", secs - 60), false),
        ("明天".to_string(), false),
        (i64::MAX.to_string(), false),
    ] {
        std::fs::write(&pause, &text).unwrap();
        assert_eq!(r.said().is_empty(), quiet, "{text}");
    }
}

#[test]
fn the_list_itself_is_watched_too() {
    let mut r = Rig::bare("timer-list");
    let list = r.dir.join("timers.toml");
    let open = r.look(LOOK);
    let want = format!(
        "沒有定時工作的清單（{}），現在沒在盯電腦的定時工作。\
         請編輯器裡的 AI 照 README〈盯你電腦的定時工作〉寫一份；不需要盯就只寫一行 format = 1。",
        list.display()
    );
    assert_eq!(open, [(String::new(), want)], "看到就說，不等 20 分鐘");
    r.list("format = 1\n");
    assert_eq!(r.look(LOOK), []);

    let good = format!("format = 1\n{}", entry("water", OK));
    r.list(&good);
    r.wrote("水管斷了\n", 60);
    assert_eq!(r.settled().len(), 1);
    r.list(&good.replace("impact", "inpact"));
    r.wrote("澆完\n", 60);
    let open = r.settled();
    assert_eq!(open.len(), 2, "原本亮著的不收：{open:?}");
    let head = format!(
        "定時工作的清單讀不懂，改好之前沒在盯：{} 第 7 行：",
        list.display()
    );
    assert!(open[0].1.starts_with(&head), "{}", open[0].1);
    assert_eq!(open[1].0, "water");
    r.list(&good);
    assert_eq!(r.look(LOOK), []);

    r.wrote("水管斷了\n", 60);
    assert_eq!(r.settled().len(), 1);
    std::fs::remove_file(&list).unwrap();
    let open = r.look(LOOK);
    assert_eq!(open.len(), 1, "清單不在，別的都收");
    assert_eq!(open[0].0, "");
}

#[test]
fn a_wrong_list_says_everything_wrong_at_once() {
    let dir = store_common::temp_dir("timer-load");
    let file = dir.join("timers.toml");
    let try_load = |text: &str| {
        std::fs::write(&file, text).unwrap();
        load(&file, &dir)
    };
    let one = |more: &str| format!("format = 1\n{}", entry("water", more));
    let timers = try_load(&one("")).unwrap().unwrap().timers;
    assert_eq!(timers[0].file, dir.join("water.log"));
    assert_eq!(timers[0].bad_rounds, 1);

    let swap = |from: &str, to: &str| one("").replace(from, to);
    for (text, want) in [
        ("format = 2\n".to_string(), "format 是 2"),
        (one("ok = [\"\"]"), "ok 裡有空的"),
        (one("skip = [\" \"]"), "skip 裡有空的"),
        (one("bad = [\"\"]"), "bad 裡有空的"),
        (one("need = [[]]"), "need 裡有空的"),
        (one("need = [[\"\"]]"), "need 裡有空的"),
        (one("bad_rounds = 0"), "bad_rounds 不能是 0"),
        (one("bad_rounds = 2"), "要寫 ok"),
        (one("pause_file = \"pause\""), "pause_file 要寫絕對路徑"),
        (swap("1800", "0"), "stale_minutes 不能是 0"),
        (swap("~/water.log", "water.log"), "file 要寫絕對路徑"),
        (swap("\"water\"", "\"澆 花\""), "key 只能用"),
        (swap("花會乾掉。", ""), "impact 是空的"),
        (one(&entry("water", "")), "key 跟前面的重複"),
        (one(&errors("water", 3, 60)), "key 跟前面的重複"),
        (one(&errors("e", 0, 60)), "times 不能是 0"),
        (one(&errors("e", 3, 0)), "within_minutes 不能是 0"),
        (
            one(&errors("e", 3, 60).replace("~/", "")),
            "file 要寫絕對路徑",
        ),
        (
            one(&errors("e", 3, 60).replace("times", "time")),
            "unknown field",
        ),
    ] {
        let why = try_load(&text).unwrap_err();
        assert!(why.contains(want), "{want}：{why}");
    }
    let both = one("ok = [\"\"]\nbad_rounds = 0");
    let why = try_load(&both).unwrap_err();
    assert!(
        why.contains("ok 裡有空的") && why.contains("bad_rounds"),
        "{why}"
    );
}

#[test]
fn restarting_keeps_what_is_open_and_clears_what_is_over() {
    let mut r = Rig::bare("timer-restart");
    let both = format!("format = 1\n{}{}", entry("water", OK), entry("gone", OK));
    r.list(&both);
    r.wrote("水管斷了\n", 60);
    assert_eq!(r.settled().len(), 2);
    let since = r.since();

    r.restart();
    assert_eq!(r.look(LOOK).len(), 2, "還在等 20 分鐘時不收");
    assert_eq!(r.look(GRACE).len(), 2);
    assert_eq!(r.since(), since, "沒有重開一則");

    r.restart();
    r.list(&format!("format = 1\n{}", entry("water", OK)));
    let open = r.look(LOOK);
    assert_eq!(open.len(), 1, "從清單刪掉的收掉");
    assert_eq!(open[0].0, "water");
    r.restart();
    r.wrote("澆完\n", 60);
    assert_eq!(r.look(LOOK), [], "關著時好了");
}

/// 那件從清單拿掉、清單寫錯、清單檔不在的那段沒在看：之後要重新連續看滿 20 分鐘。
/// 卡住與當掉的在 `a_stuck_or_crashing_look_is_said_after_five_minutes`。
#[test]
fn a_gap_without_looking_starts_the_wait_over() {
    let mut r = Rig::new("timer-gap", OK);
    let good = std::fs::read_to_string(r.dir.join("timers.toml")).unwrap();
    r.wrote("水管斷了\n", 60);
    for gap in ["format = 1\n", "format = 9\n", ""] {
        r.look(LOOK);
        if gap.is_empty() {
            std::fs::remove_file(r.dir.join("timers.toml")).unwrap();
        } else {
            r.list(gap);
        }
        r.look(LOOK);
        r.list(&good);
        assert_eq!(r.look(GRACE), [], "{gap}");
        assert_eq!(r.look(GRACE - Duration::from_secs(1)), [], "{gap}");
        assert_eq!(r.look(LOOK).len(), 1, "{gap}");
        r.wrote("澆完\n", 60);
        assert_eq!(r.look(LOOK), []);
        r.wrote("水管斷了\n", 60);
    }
}

/// 紀錄檔是捷徑時看它指到的那個檔。
#[test]
fn a_linked_record_is_followed() {
    let mut r = Rig::new("timer-link", OK);
    r.wrote("澆完\n", 60);
    let real = r.dir.join("real.log");
    std::fs::rename(r.log(), &real).unwrap();
    std::os::unix::fs::symlink(&real, r.log()).unwrap();
    assert_eq!(r.said(), "");
}

/// 寫不進去的下次再交；同一個原因只印一次。
#[test]
fn a_failed_write_is_tried_again() {
    let mut r = Rig::bare("timer-refuse");
    let mut tried = 0;
    let mut lines = Vec::new();
    for _ in 0..3 {
        r.at += LOOK;
        let mut refuse = |_: &str, _: Option<String>| {
            tried += 1;
            Err("寫不進去".to_string())
        };
        lines.extend(r.s.patrol(NOW, r.at, &mut refuse));
        wait_until(LIMIT, "看完一次", || {
            lines.extend(r.s.patrol(NOW, r.at, &mut refuse));
            !r.s.busy()
        });
    }
    assert_eq!((tried, lines), (3, vec!["寫不進去".to_string()]));
    assert_eq!(r.look(LOOK).len(), 1);
}

/// 卡住與每次都當掉：巡查馬上回來，滿 5 分鐘說出來，原本亮著的不動；好了就收。
#[test]
fn a_stuck_or_crashing_look_is_said_after_five_minutes() {
    for crash in [false, true] {
        let mut r = Rig::bare(if crash { "timer-crash" } else { "timer-stuck" });
        let broken = Arc::new(AtomicBool::new(false));
        let late = Arc::new(AtomicBool::new(false));
        let (b, l) = (Arc::clone(&broken), Arc::clone(&late));
        let look: Look = Arc::new(move |_| {
            while b.load(Ordering::SeqCst) {
                assert!(!crash, "測試故意當掉");
                std::thread::sleep(Duration::from_millis(5));
            }
            let bad = |key: &str| (key.to_string(), State::Bad("乾了".to_string()));
            let mut each = vec![bad("water")];
            if l.load(Ordering::SeqCst) {
                each.push(bad("late"));
            }
            Seen::Each(each)
        });
        r.s = TimerWatch::with(&r.db, Some(look));
        assert_eq!(r.settled().len(), 1);
        late.store(true, Ordering::SeqCst);
        assert_eq!(r.look(LOOK).len(), 1);

        broken.store(true, Ordering::SeqCst);
        let minutes = u32::try_from(STUCK.as_secs() / LOOK.as_secs()).unwrap();
        for i in 1..=minutes {
            assert_eq!(r.open().len(), 1, "第 {i} 分鐘還不說");
            r.at += LOOK;
            r.patrol();
            if crash {
                wait_until(LIMIT, "當掉了", || {
                    r.patrol();
                    !r.s.busy()
                });
            }
        }
        let open = r.open();
        assert_eq!(open.len(), 2, "{open:?}");
        assert!(open[0].0.is_empty() && open[0].1.contains("卡住了，現在沒在盯"));
        assert_eq!(open[1].0, "water");

        broken.store(false, Ordering::SeqCst);
        let open = r.look(LOOK);
        assert_eq!(open.len(), 1, "{open:?}");
        assert_eq!(open[0].0, "water");
        let open = r.look(GRACE - LOOK);
        assert_eq!(open.len(), 1, "沒在看的那段不算：{open:?}");
        assert_eq!(r.look(GRACE).len(), 2);
    }
}

/// 「卡住了」那則寫不進資料檔：印得出原因，下次再交。
#[test]
fn a_stuck_look_that_cannot_be_written_says_why() {
    let mut r = Rig::bare("timer-stuck-refuse");
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let wait = std::sync::Mutex::new(wait);
    let look: Look = Arc::new(move |_| {
        let _ = wait.lock().unwrap().recv();
        Seen::Each(Vec::new())
    });
    r.s = TimerWatch::with(&r.db, Some(look));
    r.patrol();
    r.at += STUCK;
    let mut refuse = |_: &str, _: Option<String>| Err("寫不進去".to_string());
    let said = r.s.patrol(NOW, r.at, &mut refuse);
    assert_eq!(said, ["寫不進去"]);
    r.at += LOOK;
    r.patrol();
    assert_eq!(r.open().len(), 1);
    drop(release);
}

/// 起 `foreman run`，等 `ready` 成立。
fn run_until(dir: &Path, db: &Path, ready: impl FnMut() -> bool) -> Running {
    let log = dir.join("run.log");
    let file = std::fs::File::create(&log).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
    c.env("HOME", dir.join("home"))
        .env("PATH", path_with_crontab(dir, NO_CRONTAB))
        .env("FOREMAN_TEST_AS", "person")
        .env_remove("XDG_DATA_HOME")
        .env_remove("XDG_CONFIG_HOME")
        .current_dir(dir.join("empty"))
        .stdin(Stdio::null())
        .stderr(file.try_clone().unwrap())
        .stdout(file)
        .args(["run", "--web-port", "0", "--every", "100", "--db"])
        .arg(db)
        .arg("--tables")
        .arg(dir.join("empty"));
    let run = Running(c.spawn().unwrap());
    wait_until_or(LIMIT, "控制程式巡到了", ready, || {
        std::fs::read_to_string(&log).unwrap()
    });
    run
}

#[test]
fn only_the_default_data_file_watches_this_machine() {
    let dir = worker_common::temp_dir("timer-run").canonicalize().unwrap();
    std::fs::create_dir_all(dir.join("empty")).unwrap();
    let usual = dir.join("home/.local/share/foreman/foreman.db");
    let other = dir.join("elsewhere/foreman.db");
    for db in [&usual, &other] {
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        drop(Writer::open(db, foreman::cmd_job::clock()).unwrap());
    }
    // 控制程式建好新結構之前查不了，查不到當還沒好。
    let open = |db: &Path, kind: &str| {
        Reader::open(db)
            .and_then(|r| r.open_alerts(kind))
            .unwrap_or_default()
    };
    let run = run_until(&dir, &usual, || !open(&usual, ALERT_TIMER).is_empty());
    let list = dir.join("home/.config/foreman/timers.toml");
    let raw = &open(&usual, ALERT_TIMER)[0].1;
    assert!(raw.contains(&format!("（{}）", list.display())), "{raw}");
    run.kill();
    store_common::wait_lock_released(&usual);

    // 備份沒設定放哪那則在同一輪、排在它前面；再等幾輪確定它沒有接著開。
    let run = run_until(&dir, &other, || !open(&other, "backup").is_empty());
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(open(&other, ALERT_TIMER), []);
    run.kill();
}
