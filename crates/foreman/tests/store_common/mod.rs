//! 資料檔那幾支測試共用的小工具：暫存資料夾、固定的與會走的時鐘、幾份示範表與凍結好的內容、送事的小工具。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

// 同一支測試同時引兩個共用模組時 scratch 會編兩份：各自有清單與 panic hook（hook 串起來、各記各的），行為一樣。
#[allow(clippy::duplicate_mod)]
#[path = "../scratch/mod.rs"]
pub mod scratch;

#[allow(clippy::duplicate_mod)]
#[path = "../exec_file/mod.rs"]
mod exec_file;

use foreman::store::read::Reader;
use foreman::store::writer::{Clock, Handle, Writer, lock_path};
use foreman::store::{
    Act, Actor, Applied, By, EffectId, JobId, Millis, Move, MoveAct, NewChild, NewJob, Opening,
    Read, Readable, Shelf, StoreError, Words,
};
use foreman_core::criteria::Report;
use foreman_core::decide::{ChildSpec, Effect, Event, Status};
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::{FileError, Value};
use rusqlite::{Connection, params};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

/// 固定的時間：2026-12-09 00:00 UTC。
pub const NOW: Millis = 1_796_774_400_000;

pub fn clock() -> Clock {
    Box::new(|| NOW)
}

/// 會走的時鐘：第 k 次叫（從 0 算）回 `NOW + k` 秒。寫入的執行緒每次寫（開工作、送事）叫一次，
/// 所以第 k 次寫入的時間就是 `tick(k)`；固定的時鐘測不出更新時間寫錯。
pub fn ticking_clock() -> Clock {
    let calls = Arc::new(AtomicI64::new(0));
    Box::new(move || tick(calls.fetch_add(1, Ordering::SeqCst)))
}

/// 會走的時鐘第 k 次叫回的時間。
pub fn tick(k: i64) -> Millis {
    NOW + k * 1_000
}

/// 這支測試自己的空資料夾（帶程序編號與測試名，跑之前先清空）。測試過了就刪，沒過留著給查（見 `scratch`）。
pub fn temp_dir(test: &str) -> PathBuf {
    scratch::make("foreman-store", test)
}

/// 在 `dir/cron/` 放一支假的 `crontab`（內容是 `script`），回把它排最前面的 PATH。
/// 資料檔在預設位置的 `foreman run` 每分鐘會叫 `crontab -l`：起那種的測試都要用，不讀這台真的。
pub fn path_with_crontab(dir: &std::path::Path, script: &str) -> String {
    let bin = dir.join("cron");
    std::fs::create_dir_all(&bin).unwrap();
    exec_file::write(&bin.join("crontab"), &format!("#!/bin/sh\n{script}\n"));
    format!("{}:{}", bin.display(), std::env::var("PATH").unwrap())
}

/// 假的 `crontab`：這個帳號沒有設。
pub const NO_CRONTAB: &str = "echo 'no crontab for me' >&2; exit 1";

/// 一份示範表：開工作時要給 `lines`（整數）與 `ui`（布林）。
pub const DEMO: &str = r#"title = "示範"
name = "demo"
format = 1

[facts.lines]
type = "int"
given = true

[facts.ui]
type = "bool"
given = true

[[step]]
kind = "ai"
id = "a"
prompt = "p/a.md"
when = [{ fact = "ui", op = "eq", value = true }]
"#;

/// 凍結示範表；`prompt` 是 p/a.md 的內容，換內容就是另一份凍結。
pub fn demo_snapshot(prompt: &str) -> Snapshot {
    let prompt = prompt.to_string();
    let read = move |path: &str| {
        if path == "p/a.md" {
            Ok(prompt.clone())
        } else {
            Err(FileError::Missing)
        }
    };
    freeze(DEMO, &read).unwrap().0
}

pub fn given(lines: i64, ui: bool) -> BTreeMap<String, Value> {
    BTreeMap::from([
        ("lines".to_string(), Value::Int(lines)),
        ("ui".to_string(), Value::Bool(ui)),
    ])
}

pub fn new_job(title: &str) -> NewJob {
    NewJob {
        stream: None,
        project: "foreman".to_string(),
        title: title.to_string(),
        snapshot: demo_snapshot("做一件事"),
        given: given(120, true),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        by: By::Program,
        opening: Opening::Undecided,
        brief: Default::default(),
    }
}

pub fn open_writer(dir: &std::path::Path) -> Writer {
    Writer::open(&dir.join("foreman.db"), clock()).unwrap()
}

/// 會走的示範表：AI 寫計畫 → 關卡 → 開子工作（清單從計畫來）→ 有畫面才截圖 → AI 收尾。
/// 計畫交回空清單時第 2 格被跳過，`ui = false` 時第 3 格被跳過。
pub const WALK: &str = r#"title = "會走的示範"
name = "walk"
format = 1

[facts.ui]
type = "bool"
given = true

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "ok"
kind = "gate"
title = "核准"
reject_to = "plan"

[[step]]
id = "kids"
kind = "children"
from = "plan"

[[step]]
id = "shots"
kind = "ai"
prompt = "p/a.md"
when = [{ fact = "ui", op = "eq", value = true }]

[[step]]
id = "wrap"
kind = "ai"
prompt = "p/a.md"
"#;

/// 缺資料的示範表：第 0 格（算 `m` 的程式格子）只有 `flag` 為真才做；第 1 格要 `m`。
/// 開工作時給 `flag = false`，開始後第 0 格被跳過、第 1 格停在「缺資料 m」。
pub const NEEDS_FACT: &str = r#"title = "缺資料的示範"
name = "needs"
format = 1

[facts.flag]
type = "bool"
given = true

[facts.m]
type = "int"
set_by = "q"

[[step]]
id = "q"
kind = "program"
action = "fake-facts"
sets = ["m"]
when = [{ fact = "flag", op = "eq", value = true }]

[[step]]
id = "x"
kind = "ai"
prompt = "p/a.md"
when = [{ fact = "m", op = "gt", value = 0 }]
"#;

/// 凍結任一份表；`prompt` 是 p/a.md 的內容，換內容就是另一份凍結。
pub fn snapshot_of(table: &str, prompt: &str) -> Snapshot {
    let prompt = prompt.to_string();
    let read = move |path: &str| {
        if path == "p/a.md" {
            Ok(prompt.clone())
        } else {
            Err(FileError::Missing)
        }
    };
    freeze(table, &read).unwrap().0
}

/// 子工作用的表：一個關卡（測試自己按核准，子工作才會做完）。換版那幾支放進表的資料夾當 kid.toml。
pub const KID: &str = r#"title = "子工作"
name = "kid"
format = 1

[[step]]
id = "ok"
kind = "gate"
title = "子工作核准"
"#;

/// 凍結一份表；p/a.md 是「做一件事」，開子工作那格讀的 kids.json 是 `kids_json`。
pub fn snapshot_with_kids(table: &str, kids_json: &str) -> Snapshot {
    let read = |path: &str| match path {
        "p/a.md" => Ok("做一件事".to_string()),
        "kids.json" => Ok(kids_json.to_string()),
        _ => Err(FileError::Missing),
    };
    freeze(table, &read).unwrap().0
}

/// 照 `WALK` 走的一件工作。
pub fn walk_job(title: &str, ui: bool) -> NewJob {
    NewJob {
        stream: None,
        project: "foreman".to_string(),
        title: title.to_string(),
        snapshot: snapshot_of(WALK, "做一件事"),
        given: BTreeMap::from([("ui".to_string(), Value::Bool(ui))]),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        by: By::Program,
        opening: Opening::Undecided,
        brief: Default::default(),
    }
}

/// 照 `WALK` 走、使用者明說要做的一件工作：開出來就在本週、已經開始走（停在第 0 格在跑）。
pub fn started_walk_job(title: &str, ui: bool) -> NewJob {
    NewJob {
        opening: Opening::StartNow,
        ..walk_job(title, ui)
    }
}

/// 照 `NEEDS_FACT` 走的一件工作（`flag = false`）。
pub fn needs_fact_job(title: &str) -> NewJob {
    NewJob {
        stream: None,
        project: "foreman".to_string(),
        title: title.to_string(),
        snapshot: snapshot_of(NEEDS_FACT, "做一件事"),
        given: BTreeMap::from([("flag".to_string(), Value::Bool(false))]),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        by: By::Program,
        opening: Opening::Undecided,
        brief: Default::default(),
    }
}

/// 一份子工作清單裡的一件。
pub fn child(title: &str) -> ChildSpec {
    ChildSpec {
        table: "code-change".to_string(),
        title: title.to_string(),
        facts: BTreeMap::new(),
    }
}

/// 工人回報「過」：`children` 是交清單那一格要交的（`WALK` 的第 0 格一定要交，空的也要）。
pub fn passed(run: u64, children: Option<Vec<ChildSpec>>) -> Event {
    Event::Passed {
        run,
        facts: BTreeMap::new(),
        children,
        report: Report::default(),
    }
}

/// 照 `WALK` 走到開子工作那一格的大工作：交兩件的清單、核准。回（工作, 開子工作那次的執行編號, 那一筆要做的事的編號）。
pub fn to_children(h: &Handle, db: &std::path::Path, title: &str) -> (JobId, u64, EffectId) {
    let job = h.open_job(started_walk_job(title, true)).unwrap();
    send(
        h,
        job,
        passed(1, Some(vec![child("子一"), child("子二")])),
        Actor::Program,
    )
    .unwrap();
    send(h, job, Event::Approve { run: 2 }, Actor::Program).unwrap();
    let reader = Reader::open(db).unwrap();
    let status = readable(reader.job(job).unwrap().unwrap()).row.job.status;
    let Status::WaitingChildren { run, .. } = status else {
        panic!("大工作應該停在等子工作，拿到 {status:?}");
    };
    let effect = reader
        .open_effects()
        .unwrap()
        .into_iter()
        .find(|e| e.job == job && matches!(e.effect, Ok(Effect::OpenChildren { .. })))
        .expect("大工作沒有開子工作那一筆")
        .id;
    (job, run, effect)
}

/// 照 `WALK` 走的一件子工作（開出來就在第 0 格在跑）。
pub fn new_child(title: &str) -> NewChild {
    NewChild {
        title: Words::new(title).unwrap(),
        snapshot: snapshot_of(WALK, "子工作的提示詞"),
        given: BTreeMap::from([("ui".to_string(), Value::Bool(true))]),
    }
}

/// 讀出來的一件一定要讀得出來；讀不出來直接失敗並印錯誤原文（測試不因一件讀不出來就變寬鬆）。
pub fn readable(read: Read) -> Readable {
    match read {
        Read::Ok(r) => *r,
        Read::Unreadable(u) => panic!("工作 {} 讀不出來：{}", u.id, u.error),
    }
}

/// 送一件事。
pub fn send(h: &Handle, job: JobId, event: Event, actor: Actor) -> Result<Applied, StoreError> {
    h.apply(Act::new(job, event, actor))
}

/// 改去處或按開始。
pub fn move_to(h: &Handle, job: JobId, mv: Move, actor: Actor) -> Result<Applied, StoreError> {
    h.move_job(MoveAct {
        job,
        mv,
        actor,
        grasp: None,
    })
}

/// 放棄一件工作；`reason` 要不是空白。
pub fn drop_job(h: &Handle, job: JobId, reason: &str, actor: Actor) -> Result<Applied, StoreError> {
    let reason = Words::new(reason).expect("測試給的放棄原因是空白");
    move_to(h, job, Move::Drop { reason }, actor)
}

/// 把 `job` 第 `run` 次執行交的題改回升級前存的樣子：交的時候標了要動手（`held_why = 'needs_you'`）的，
/// 改成退得掉、不記停著的原因；全部記成答了不用動手。這樣的題不會當場答掉，照舊等人答、到期照預設答。
/// 要測「到期照預設」那條路的測試交題目時標 `needs_you: true`，交完叫這支（不用動手的題交出來就當場答掉了）。
pub fn questions_as_before(db: &std::path::Path, job: JobId, run: u64) {
    let conn = rusqlite::Connection::open(db).unwrap();
    let run = i64::try_from(run).unwrap();
    conn.execute(
        "UPDATE questions SET undoable = CASE WHEN held_why = 'needs_you' THEN 1 ELSE undoable END, \
         held_why = CASE WHEN held_why = 'needs_you' THEN NULL ELSE held_why END, needs_you = 0 \
         WHERE job_id = ?1 AND run = ?2 AND answer IS NULL",
        params![job, run],
    )
    .unwrap();
}

/// 移到本週再按開始（程式送，不比版本號）。
pub fn bring_in_and_start(h: &Handle, job: JobId) -> Applied {
    move_to(h, job, Move::To(Shelf::ThisWeek), Actor::Program).unwrap();
    move_to(h, job, Move::Start, Actor::Program).unwrap()
}

/// 把登記的專案直接記成「查過、可以開工作」：不是在測查專案的測試登記完叫這支，不用真的跑一次。
pub fn mark_checked(db: &std::path::Path, project: &str) {
    let conn = rusqlite::Connection::open(db).unwrap();
    conn.busy_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    let sql = "UPDATE projects SET check_state = 'passed', check_found = '{}', check_at = 1 WHERE name = ?1";
    assert_eq!(
        conn.execute(sql, [project]).unwrap(),
        1,
        "專案 {project} 沒登記"
    );
}

/// 整個資料檔每張表每一列，轉成文字（比「什麼都沒寫」用）。
pub fn dump(db: &std::path::Path) -> String {
    let conn = Connection::open(db).unwrap();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut out = String::new();
    for table in tables {
        let mut stmt = conn.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let n = stmt.column_count();
        let rows = stmt
            .query_map([], |r| {
                (0..n)
                    .map(|i| r.get::<_, rusqlite::types::Value>(i))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap();
        for values in rows {
            out.push_str(&format!("{table}: {:?}\n", values.unwrap()));
        }
    }
    out
}

/// 剛被強制砍掉的 `foreman run` 放掉資料檔的鎖之前不往下走：每 20 毫秒叫一次 `flock -n` 試，最多 2 秒。
/// 為什麼要等：被砍的那一刻它可能正在開子程序，子程序剛複製出來、還沒換成要跑的程式，手上有鎖檔的副本；
/// 它自己被砍來不及先放鎖，鎖要等那個子程序換掉才放（幾毫秒）。緊接著起的第二支就會說「有人在寫」。
/// 正式服務被砍後系統隔 1 秒才重起（服務檔的 `RestartSec=1`），碰不到這種。
/// 用子程序試，不在這支測試程式自己開鎖檔：自己開會變成這邊握著鎖檔，別的測試開子程序時又帶出去。
/// 2 秒：換程式平常幾毫秒，機器很忙時量到近 100 毫秒，約 20 倍餘裕；到 2 秒還拿不到就是真的有人沒放，
/// 讓這列紅，不要調大。
pub fn wait_lock_released(db: &std::path::Path) {
    let lock = lock_path(db);
    let began = Instant::now();
    loop {
        let free = Command::new("flock")
            .arg("-n")
            .arg(&lock)
            .arg("true")
            .status()
            .unwrap()
            .success();
        if free {
            return;
        }
        assert!(
            began.elapsed() < Duration::from_secs(2),
            "被砍掉的 foreman run 2 秒後還沒放掉資料檔的鎖（{}）",
            lock.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// 交接那格交的「以後怎麼防」：沒有值得防的。直接組交件結果餵資料檔的測試用它：沒交的話，說「過」整筆會被拒絕。
pub fn no_lesson() -> foreman::store::prevent_rows::Prevented {
    foreman::store::prevent_rows::Prevented {
        none_why: Some("測試用的假工作，步驟照腳本走，沒有會再犯的錯。".to_string()),
        ..foreman::store::prevent_rows::Prevented::default()
    }
}

/// 他說過、還沒有人分過類的每一句都分成隨口。
pub fn sort_the_rest(conn: &Connection, reader: &Reader, job: JobId) {
    for s in reader.to_sort(job).unwrap() {
        conn.execute(
            "INSERT INTO said_sorted (job_id, seq, kind, gist, quote, src, said_at, at) VALUES (?1, \
             (SELECT coalesce(max(seq), 0) + 1 FROM said_sorted WHERE job_id = ?1), 'casual', '', ?2, ?3, ?4, ?4)",
            params![job, s.text, s.src, s.at],
        )
        .unwrap();
    }
}
