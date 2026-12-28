//! 大檢查出錯時首頁看得到：控制程式讀定時那支的紀錄檔，開、收頁頂提醒。
//!
//! 邊界：真的資料檔、暫存的紀錄檔。
//! 1. 什麼時候開、什麼時候收：直接給 `BatchWatch` 時間與紀錄檔，不起控制程式。
//! 2. 兩邊抄了兩份的（種類名單、90 分鐘）對回腳本原文。
//! 3. 真的 `foreman run`（假 AI、`HOME` 換成暫存資料夾）：資料檔在預設位置才看。
//!
//! 保護不到：紀錄檔裡的句子怎麼寫出來的（`web/tests/batch-local.test.mjs`）、畫面放不放得下（人看截圖）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod worker_common;

use foreman::batch_watch::{BatchWatch, GRACE, KEYS, LOOK, STALE_MIN};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{ALERT_BATCH, AlertWrite, Millis};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use store_common::{NO_CRONTAB, NOW, path_with_crontab, ticking_clock};
use worker_common::{Running, wait_until_or};

const MIN: Millis = 60_000;
const LIMIT: Duration = Duration::from_secs(60);

/// 開著的那幾則：（哪一種, 原文, 開始時間）。
fn open_alerts(db: &Path) -> Vec<(String, String, Millis)> {
    let sql = "SELECT subject, raw, since FROM alerts WHERE kind = ?1 AND cleared_at IS NULL ORDER BY subject";
    let conn = Connection::open(db).unwrap();
    let mut stmt = conn.prepare(sql).unwrap();
    stmt.query_map([ALERT_BATCH], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

struct Rig {
    db: PathBuf,
    file: PathBuf,
    w: Writer,
}

impl Rig {
    fn new(test: &str) -> Rig {
        let dir = store_common::temp_dir(test);
        let db = dir.join("foreman.db");
        let w = Writer::open(&db, ticking_clock()).unwrap();
        let file = dir.join("state.json");
        Rig { db, file, w }
    }

    fn watch(&self) -> BatchWatch {
        BatchWatch::new(Some(self.file.clone()))
    }

    fn record(&self, v: &Value) {
        std::fs::write(&self.file, v.to_string()).unwrap();
    }

    /// 看一次、把提醒真的寫進資料檔，回要印的行。
    fn look(&self, s: &mut BatchWatch, now: Millis, at: Instant) -> Vec<String> {
        let h: Handle = self.w.handle();
        let mut put = |subject: &str, open: Option<String>| {
            let (kind, subject) = (ALERT_BATCH.to_string(), subject.to_string());
            let w = match open {
                Some(raw) => AlertWrite::Set { kind, subject, raw },
                None => AlertWrite::Clear { kind, subject },
            };
            h.alert(w).map(drop).map_err(|e| e.to_string())
        };
        s.patrol(now, at, &mut put)
    }

    fn open(&self) -> Vec<(String, String)> {
        let all = open_alerts(&self.db);
        all.into_iter()
            .map(|(which, raw, _)| (which, raw))
            .collect()
    }
}

fn pairs(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter()
        .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
        .collect()
}

#[test]
fn shows_what_the_record_says_and_clears_it_when_gone() {
    let r = Rig::new("batch-shows");
    let mut s = r.watch();
    let at = Instant::now();
    assert_eq!(r.look(&mut s, NOW, at), Vec::<String>::new());
    assert_eq!(r.open(), []);

    let all: serde_json::Map<String, Value> = KEYS[..7]
        .iter()
        .map(|k| ((*k).to_string(), json!(format!("{k} 出事"))))
        .collect();
    r.record(&json!({"at": NOW, "alerts": &all}));
    // 不到 `LOOK` 不看。
    r.look(&mut s, NOW, at + LOOK / 2);
    assert_eq!(r.open(), []);
    r.look(&mut s, NOW, at + LOOK);
    assert_eq!(
        r.open(),
        pairs(&[
            ("late", "late 出事"),
            ("minutes", "minutes 出事"),
            ("offline", "offline 出事"),
            ("result", "result 出事"),
            ("slow", "slow 出事"),
            ("stuck", "stuck 出事"),
            ("untested", "untested 出事"),
        ])
    );

    // 只有「小檢查變慢」好了：收它自己，其他六則照舊。
    let rest: serde_json::Map<String, Value> = (all
        .iter()
        .filter(|(k, _)| *k != "slow")
        .map(|(k, v)| (k.clone(), v.clone())))
    .collect();
    r.record(&json!({"at": NOW, "alerts": rest}));
    r.look(&mut s, NOW, at + LOOK * 2);
    let left: Vec<String> = r.open().into_iter().map(|(which, _)| which).collect();
    assert_eq!(
        left,
        ["late", "minutes", "offline", "result", "stuck", "untested"]
    );

    // 剩一則：別的收掉。空的當沒有。
    r.record(&json!({"at": NOW, "alerts": {"result": "紅", "late": " "}}));
    r.look(&mut s, NOW, at + LOOK * 3);
    assert_eq!(r.open(), pairs(&[("result", "紅")]));
    let before = open_alerts(&r.db);

    // 重開控制程式：還開著的開始時間不動。
    let mut s = r.watch();
    r.look(&mut s, NOW, at);
    assert_eq!(open_alerts(&r.db), before);
    // 關著時好了的也收得掉。
    r.record(&json!({"at": NOW, "alerts": {}}));
    r.look(&mut r.watch(), NOW, at);
    assert_eq!(r.open(), []);
}

/// 沒裝定時（沒有檔）、拿掉定時（檔裡沒有 `at`）：八則都收，過多久都不亮「沒動靜」。
#[test]
fn nothing_is_shown_without_the_timer() {
    let r = Rig::new("batch-off");
    let at = Instant::now();
    for off in [None, Some(json!({"off": NOW, "alerts": {"result": "紅"}}))] {
        r.record(&json!({"at": NOW, "alerts": {"result": "紅"}}));
        let mut s = r.watch();
        r.look(&mut s, NOW, at);
        assert_eq!(r.open().len(), 1);
        match off {
            Some(v) => r.record(&v),
            None => std::fs::remove_file(&r.file).unwrap(),
        }
        r.look(&mut s, NOW + 500 * MIN, at + LOOK);
        r.look(&mut s, NOW + 500 * MIN, at + LOOK + GRACE);
        assert_eq!(r.open(), []);
    }
    // 資料檔不在預設位置時不給紀錄檔：什麼都不交。
    let mut never = |_: &str, _: Option<String>| panic!("不該動提醒");
    let said = BatchWatch::new(None).patrol(NOW, at, &mut never);
    assert_eq!(said, Vec::<String>::new());
}

#[test]
fn a_stopped_timer_is_shown_after_a_grace_period() {
    let r = Rig::new("batch-quiet");
    let seen = NOW - STALE_MIN * MIN;
    r.record(&json!({"at": seen, "alerts": {"result": "紅"}}));
    let mut s = r.watch();
    let at = Instant::now();
    // 剛好 90 分鐘還不算。
    r.look(&mut s, NOW, at);
    r.look(&mut s, NOW, at + GRACE);
    assert_eq!(r.open(), pairs(&[("result", "紅")]));

    // 過了 90 分鐘，連續看到 20 分鐘才亮。
    let at = at + GRACE;
    r.look(&mut s, NOW + 1, at + LOOK);
    r.look(&mut s, NOW + 1, at + LOOK + GRACE - Duration::from_secs(1));
    assert_eq!(r.open().len(), 1);
    r.look(&mut s, NOW + 1, at + LOOK * 2 + GRACE);
    let said = format!(
        "看大檢查結果的定時從 {} 起沒動靜，現在不知道大檢查好不好。\
         請編輯器裡的 AI 看 systemctl --user status foreman-batch.timer。",
        foreman::taipei::day_clock(seen)
    );
    assert_eq!(
        r.open(),
        pairs(&[("quiet", said.as_str()), ("result", "紅")])
    );
    let before = open_alerts(&r.db);

    // 重開控制程式：還在等的那 20 分鐘不收它，也不重開一則。
    let mut s = r.watch();
    r.look(&mut s, NOW + 2, at);
    assert_eq!(open_alerts(&r.db), before);
    r.look(&mut s, NOW + 2, at + GRACE);
    assert_eq!(open_alerts(&r.db), before);

    // 它又動了。
    r.record(&json!({"at": NOW, "alerts": {}}));
    r.look(&mut s, NOW, at + GRACE + LOOK);
    assert_eq!(r.open(), []);
    // 中間好過一次，20 分鐘重新算。
    r.look(&mut s, NOW + 500 * MIN, at + GRACE + LOOK * 2);
    assert_eq!(r.open(), []);
}

#[test]
fn an_unreadable_record_keeps_the_rest_and_says_so_later() {
    let r = Rig::new("batch-broken");
    r.record(&json!({"at": NOW, "alerts": {"result": "紅"}}));
    let mut s = r.watch();
    let mut at = Instant::now();
    r.look(&mut s, NOW, at);
    for bad in [
        "{".to_string(),
        "[]".to_string(),
        json!({"at": "今天"}).to_string(),
        json!({"at": NOW, "alerts": []}).to_string(),
        json!({"at": NOW, "alerts": {"result": 1}}).to_string(),
        " ".repeat(70_000),
    ] {
        std::fs::write(&r.file, &bad).unwrap();
        at += LOOK;
        let said = r.look(&mut s, NOW, at);
        assert!(
            said.iter().all(|l| l.starts_with("讀不了大檢查的紀錄檔：")),
            "{said:?}"
        );
        assert_eq!(r.open(), pairs(&[("result", "紅")]));
        at += GRACE;
        r.look(&mut s, NOW, at);
        let open = r.open();
        assert_eq!(open.len(), 2, "{open:?}");
        assert_eq!(open[0].0, "quiet");
        assert!(open[0].1.starts_with("大檢查的紀錄檔讀不懂，"));
        assert!(open[0].1.contains(&r.file.display().to_string()));

        r.record(&json!({"at": NOW, "alerts": {"result": "紅"}}));
        at += LOOK;
        r.look(&mut s, NOW, at);
        assert_eq!(r.open(), pairs(&[("result", "紅")]));
    }
}

/// 不認得的鍵不顯示；同一句只印一次。寫不進去的下次再交。
#[test]
fn unknown_keys_and_failed_writes_are_said_once() {
    let r = Rig::new("batch-said");
    r.record(&json!({"at": NOW, "alerts": {"result": "紅", "quiet": "假的", "new": "x"}}));
    let mut s = r.watch();
    let at = Instant::now();
    let mut tried = 0;
    let mut refuse = |_: &str, _: Option<String>| {
        tried += 1;
        Err("寫不進去".to_string())
    };
    let said = s.patrol(NOW, at, &mut refuse);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said[0].contains("不認得的提醒") && said[0].contains("quiet") && said[0].contains("new")
    );
    assert_eq!(said[1], "寫不進去");
    assert_eq!(s.patrol(NOW, at + LOOK, &mut refuse), Vec::<String>::new());
    assert_eq!(tried, 16, "八則各交兩次");
    r.look(&mut s, NOW, at + LOOK * 2);
    assert_eq!(r.open(), pairs(&[("result", "紅")]));
}

/// 抄了第二份的兩樣，跟腳本原文對。
#[test]
fn names_and_minutes_match_the_scripts() {
    let script = |name: &str| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../scripts")
            .join(name);
        std::fs::read_to_string(path).unwrap()
    };
    let text = script("batch-local.mjs");
    let (_, rest) = text.split_once("export const ALERTS = [").unwrap();
    let names: Vec<&str> = rest
        .split_once("];")
        .unwrap()
        .0
        .split(',')
        .map(|w| w.trim().trim_matches('\''))
        .collect();
    assert_eq!(names, KEYS[..7]);
    assert_eq!(KEYS[7], "quiet");
    assert!(script("batch.mjs").contains(&format!("export const STALE_MIN = {STALE_MIN};")));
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
fn only_the_default_data_file_looks_at_this_machines_record() {
    let dir = worker_common::temp_dir("batch-run").canonicalize().unwrap();
    std::fs::create_dir_all(dir.join("empty")).unwrap();
    let share = dir.join("home/.local/share");
    let usual = share.join("foreman/foreman.db");
    let other = dir.join("elsewhere/foreman/foreman.db");
    let now = foreman::cmd_job::now();
    // 別處那份資料檔往上兩層也放一個紅的：少了「只看預設位置」的話它會讀到。
    for data in [&share, &dir.join("elsewhere")] {
        std::fs::create_dir_all(data.join("foreman-batch")).unwrap();
        let record = json!({"at": now, "alerts": {"result": "紅"}});
        std::fs::write(data.join("foreman-batch/state.json"), record.to_string()).unwrap();
    }
    for db in [&usual, &other] {
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        drop(Writer::open(db, foreman::cmd_job::clock()).unwrap());
    }
    // 控制程式建好新結構之前查不了，查不到當還沒好。
    let count = |db: &Path, kind: &str| -> i64 {
        let sql = "SELECT count(*) FROM alerts WHERE kind = ?1 AND cleared_at IS NULL";
        Connection::open(db)
            .and_then(|c| c.query_row(sql, [kind], |r| r.get(0)))
            .unwrap_or(0)
    };

    let run = run_until(&dir, &usual, || count(&usual, ALERT_BATCH) == 1);
    run.kill();
    store_common::wait_lock_released(&usual);
    // 關著時好了：重開就收掉。
    let fixed = json!({"at": foreman::cmd_job::now(), "alerts": {}});
    std::fs::write(share.join("foreman-batch/state.json"), fixed.to_string()).unwrap();
    let run = run_until(&dir, &usual, || count(&usual, ALERT_BATCH) == 0);
    run.kill();

    // 備份沒設定放哪那則跟它在同一輪、排在它前面；再等幾輪確定它沒有接著開。
    let run = run_until(&dir, &other, || count(&other, "backup") == 1);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(count(&other, ALERT_BATCH), 0);
    run.kill();
}
