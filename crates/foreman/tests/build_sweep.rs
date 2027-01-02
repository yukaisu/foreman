//! 工作停著等你滿 2 小時、或放棄滿 2 小時且收尾已經存好，兩份程式碼的編譯結果會清掉；其他的一個檔都不動。
//!
//! 邊界：真的資料檔、真的資料夾與 git；時間用傳的。`/proc` 多半換成假的資料夾，另有一支看真的。
//! 歸屬記號 `j<工作>.owner` 是這裡手寫的；真的由 `worker/watch.rs` 寫，`tests/watch_tick.rs` 守。
//! 1. 哪些工作清、哪些不清（時間、狀態、有沒有人用）：直接叫 `BuildSweep`，不起控制程式。
//! 2. 哪些資料夾認成編譯結果；歸屬記號對不上的（舊工作留下的）不碰。
//! 3. 先搬再刪、重開接著刪、git 出錯與卡住。
//! 4. 真的 `foreman run` 有接上。
//!
//! 保護不到：別的帳號的程式在用（讀不到它的 `/proc`）；程式的位置在別處、只是開著裡面的檔；
//! 「搬走跟起工人在同一條執行緒」由型別守（`BuildSweep` 搬不到別條，編不過），這裡不測；
//! 「刪檔不在巡查那條執行緒、同時最多一條」：要靠比快慢才看得出來，不穩定，靠審查。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod worker_common;
mod workspace_common;

use foreman::build_sweep::{BuildSweep, IDLE, LOOK, TRASH};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, JobId, Millis, Move, Shelf, TidyState, TidyWrite, WaitOn, WaitWrite};
use foreman::workspace::Places;
use foreman_core::decide::Event;
use rusqlite::Connection;
use std::os::fd::AsRawFd;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use store_common::{NOW, drop_job, move_to, passed, send, started_walk_job, ticking_clock};
use worker_common::{Running, wait_until, wait_until_or};
use workspace_common::{fingerprint, sh_git, site};

const P: Actor = Actor::Program;
const LIMIT: Duration = Duration::from_secs(60);
/// 比每件開始等的時間都晚很多：全部都算停滿了。
const LONG_AFTER: Millis = NOW + 10 * IDLE;

struct Rig {
    dir: PathBuf,
    db: PathBuf,
    places: Places,
    proc: PathBuf,
    w: Writer,
}

fn rig(name: &str) -> Rig {
    let dir = store_common::temp_dir(name).canonicalize().unwrap();
    let db = dir.join("foreman.db");
    let w = Writer::open(&db, ticking_clock()).unwrap();
    let proc = dir.join("proc");
    std::fs::create_dir(&proc).unwrap();
    let places = Places::beside_work(&foreman::cmd_run::work_dir(&db));
    Rig {
        dir,
        db,
        places,
        proc,
        w,
    }
}

fn write(file: &Path, text: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// 編過一次的樣子：認得出的記號、一個產物。
fn build_in(dir: &Path) {
    write(&dir.join(".cargo-lock"), "");
    write(&dir.join("deps/a.rlib"), "編出來的");
}

/// 歸屬記號：這個編號的資料夾是哪一件的（照建立時間認）。
fn own(places: &Places, job: JobId, created_at: Millis) {
    let owner = format!("{{\"format\":1,\"created_at\":{created_at}}}");
    write(&places.work.join(format!("j{job}.owner")), &owner);
}

fn created_at(db: &Path, job: JobId) -> Millis {
    let sql = "SELECT created_at FROM jobs WHERE id = ?1";
    let conn = Connection::open(db).unwrap();
    conn.query_row(sql, [job], |r| r.get(0)).unwrap()
}

/// 一件工作的兩份：程式、檢查留下的東西、編譯結果。AI 那份另有還沒提交的改動。
fn copies(places: &Places, job: JobId, created_at: Millis) {
    own(places, job, created_at);
    let control = places.control(job);
    write(&control.join(".gitignore"), "target/\n");
    write(&control.join("src/lib.rs"), "pub fn a() {}\n");
    sh_git(&control, &["init", "-q"]);
    sh_git(&control, &["add", "-A"]);
    write(&places.ai(job).join(".gitignore"), "target/\n");
    write(&places.ai(job).join("src/lib.rs"), "pub fn 改到一半() {}\n");
    write(&places.ai(job).join("new.rs"), "還沒提交\n");
    for copy in [places.ai(job), control] {
        for kept in [
            "checks/ran.txt",
            "test-logs/a/b.log",
            "web-shots/a.png",
            "shots/a.png",
        ] {
            write(&copy.join("target").join(kept), kept);
        }
        build_in(&copy.join("target/debug"));
    }
}

impl Rig {
    fn h(&self) -> Handle {
        self.w.handle()
    }

    fn sweep(&self) -> BuildSweep {
        BuildSweep::with(&self.db, self.places.clone(), &self.proc)
    }

    /// 一件在跑的，兩份都編過。
    fn running(&self) -> JobId {
        let job = self.h().open_job(started_walk_job("示範", true)).unwrap();
        copies(&self.places, job, created_at(&self.db, job));
        job
    }

    /// 一件停在核准的，兩份都編過。
    fn waiting(&self) -> JobId {
        let job = self.running();
        send(&self.h(), job, passed(1, Some(Vec::new())), P).unwrap();
        job
    }

    fn sql(&self, sql: &str, job: JobId) {
        let n = Connection::open(&self.db)
            .unwrap()
            .execute(sql, [job])
            .unwrap();
        assert_eq!(n, 1, "{sql}");
    }

    /// 一件停在核准的，放棄掉；`saved` 時收尾第一段也做完了（存好、記了幾點刪）。
    fn dropped(&self, saved: bool) -> JobId {
        let job = self.waiting();
        drop_job(&self.h(), job, "不做了", P).unwrap();
        if saved {
            self.tidy(job, TidyState::Todo);
        }
        job
    }

    /// 照收尾工人的寫法記一筆；`todo` 時帶存好之後那句與一天後刪。
    fn tidy(&self, job: JobId, state: TidyState) {
        let kept = (state == TidyState::Todo).then(|| ("存好了".to_string(), LONG_AFTER * 2));
        let w = TidyWrite {
            job,
            state,
            detail: None,
            now: NOW,
            pr_state: None,
            next_at: (state == TidyState::Retry).then_some(LONG_AFTER * 2),
            kept,
        };
        self.h().tidy(w).unwrap();
    }

    fn dropped_at(&self, job: JobId) -> Millis {
        let sql = "SELECT place_since FROM jobs WHERE id = ?1 AND place = 'dropped'";
        let conn = Connection::open(&self.db).unwrap();
        conn.query_row(sql, [job], |r| r.get(0)).unwrap()
    }

    fn since(&self, job: JobId) -> Millis {
        let sql = "SELECT waiting_since FROM jobs WHERE id = ?1";
        let conn = Connection::open(&self.db).unwrap();
        conn.query_row(sql, [job], |r| r.get(0)).unwrap()
    }

    /// 兩份的 `target/debug` 各還在不在。
    fn left(&self, job: JobId) -> [bool; 2] {
        [self.places.ai(job), self.places.control(job)].map(|c| c.join("target/debug").exists())
    }

    /// 還沒刪完的有幾個。
    fn trash(&self) -> usize {
        [&self.places.work, &self.places.repos]
            .iter()
            .filter_map(|top| std::fs::read_dir(top.join(TRASH)).ok())
            .map(Iterator::count)
            .sum()
    }

    /// 假 `/proc` 裡放一支程式，`link` 是 `cwd` 或 `exe`。
    fn program(&self, pid: &str, link: &str, at: &Path) {
        std::fs::create_dir_all(self.proc.join(pid)).unwrap();
        symlink(at, self.proc.join(pid).join(link)).unwrap();
    }
}

/// 看一次，等背景刪完，回印過的每一行。
fn look(s: &mut BuildSweep, now: Millis, at: Instant) -> Vec<String> {
    let mut lines = s.patrol(now, at);
    wait_until(LIMIT, "背景刪完", || {
        lines.extend(s.patrol(now, at));
        !s.busy()
    });
    lines
}

fn cleared(job: JobId) -> String {
    format!("{job} 停著等你滿 2 小時，清掉編譯結果 2 份")
}

fn cleared_dropped(job: JobId) -> String {
    format!("{job} 放棄滿 2 小時，清掉編譯結果 2 份")
}

const NOTHING: Vec<String> = Vec::new();

/// 差 1 毫秒什麼都不動；剛好到就清，而且只少編譯結果，其他每個檔（含 `.git`）一字不差。
#[test]
fn two_hours_of_waiting_clears_only_the_builds() {
    let r = rig("sweep-two-hours");
    let job = r.waiting();
    let due = r.since(job) + IDLE;
    let both = [r.places.ai(job), r.places.control(job)];
    let before = both.clone().map(|c| fingerprint(&c));
    let at = Instant::now();
    let mut s = r.sweep();
    assert_eq!(look(&mut s, due - 1, at), NOTHING);
    assert_eq!(both.clone().map(|c| fingerprint(&c)), before);
    // 還沒過 `LOOK` 不看。
    assert_eq!(look(&mut s, due, at + LOOK / 2), NOTHING);
    assert_eq!(r.left(job), [true; 2]);

    assert_eq!(look(&mut s, due, at + LOOK), [cleared(job)]);
    let want = before.map(|mut all| {
        all.retain(|p, _| p != "target/debug" && !p.starts_with("target/debug/"));
        assert!(all.contains_key("target/web-shots/a.png"));
        all
    });
    assert_eq!(both.map(|c| fingerprint(&c)), want);
    assert_eq!(r.trash(), 0, "搬走的刪掉了");
    assert_eq!(look(&mut s, due, at + LOOK * 2), NOTHING, "沒東西就不說話");
}

/// 放棄、收尾已經存好：從放棄那刻算，差 1 毫秒不動；剛好滿 2 小時就清，只少編譯結果，程式碼資料夾照樣留著。
#[test]
fn two_hours_after_a_saved_drop_clears_only_the_builds() {
    let r = rig("sweep-dropped");
    let job = r.dropped(true);
    let due = r.dropped_at(job) + IDLE;
    let both = [r.places.ai(job), r.places.control(job)];
    let before = both.clone().map(|c| fingerprint(&c));
    let at = Instant::now();
    let mut s = r.sweep();
    assert_eq!(look(&mut s, due - 1, at), NOTHING);
    assert_eq!(both.clone().map(|c| fingerprint(&c)), before);

    assert_eq!(look(&mut s, due, at + LOOK), [cleared_dropped(job)]);
    let want = before.map(|mut all| {
        all.retain(|p, _| p != "target/debug" && !p.starts_with("target/debug/"));
        assert!(all.contains_key("src/lib.rs"), "程式碼照樣留著");
        all
    });
    assert_eq!(both.map(|c| fingerprint(&c)), want);
    assert_eq!(r.trash(), 0, "搬走的刪掉了");
}

#[test]
fn only_jobs_stopped_for_you_are_cleared() {
    let r = rig("sweep-which");
    let h = r.h();
    let gate = r.waiting();
    let broken = r.running();
    let reason = "逾時".to_string();
    send(&h, broken, Event::Broken { run: 1, reason }, P).unwrap();
    // 收尾那格要真的走到得交一整份清單；這裡只要它的狀態。
    let wrap = r.waiting();
    r.sql(
        "UPDATE jobs SET version = version + 1, state = json_set(state, '$.status.why', json('{\"kind\":\"wrap_up\"}')) WHERE id = ?1",
        wrap,
    );

    let running = r.running();
    let asking = r.running();
    r.sql(
        "INSERT INTO questions (job_id, run, question, default_answer, undoable, asked_at) VALUES (?1, 1, '選哪個', 'a', 1, 0)",
        asking,
    );
    let queued = h.open_job(store_common::walk_job("排隊", true)).unwrap();
    copies(&r.places, queued, created_at(&r.db, queued));
    move_to(&h, queued, Move::To(Shelf::ThisWeek), P).unwrap();
    let half = r.running();
    move_to(&h, half, Move::To(Shelf::Paused), P).unwrap();
    let paused = r.waiting();
    move_to(&h, paused, Move::To(Shelf::Paused), P).unwrap();
    let later = r.waiting();
    move_to(&h, later, Move::To(Shelf::Later), P).unwrap();
    let blocked = r.waiting();
    let seen = Connection::open(&r.db)
        .unwrap()
        .query_row("SELECT version FROM jobs WHERE id = ?1", [blocked], |r| {
            r.get(0)
        })
        .unwrap();
    let on = WaitOn::Outside("設備到貨".to_string());
    let job = blocked;
    h.wait(WaitWrite::Set { job, seen, on }).unwrap();
    // 照上面設等待會順便停下；這裡擺出「還按著開始、又在等」的，查詢自己也要擋。
    let dated = r.waiting();
    r.sql(
        "INSERT INTO waits (job_id, kind, until, set_by, at) VALUES (?1, 'date', 9999999999999, 'you', 0)",
        dated,
    );
    // 放棄了、收尾還沒存好：剛放棄、存好之後又卡住、存好之後又在再試（程式還沒存走，或存走後又出錯）。
    let given_up = r.dropped(false);
    let stuck = r.dropped(true);
    r.tidy(stuck, TidyState::Stuck);
    let retry = r.dropped(true);
    r.tidy(retry, TidyState::Retry);
    assert!(
        r.since(paused) < LONG_AFTER - IDLE,
        "暫停的那件還記著等的時間"
    );

    let lines = look(&mut r.sweep(), LONG_AFTER, Instant::now());
    assert_eq!(lines, [gate, broken, wrap].map(cleared));
    for job in [gate, broken, wrap] {
        assert_eq!(r.left(job), [false; 2], "{job}");
    }
    for (what, job) in [
        ("在跑", running),
        ("在跑又問了一題", asking),
        ("排隊", queued),
        ("做到一半被暫停", half),
        ("等你時被暫停", paused),
        ("等你時移到以後", later),
        ("等你又在等外部", blocked),
        ("等你又在等日期", dated),
        ("放棄了、收尾還沒存好", given_up),
        ("放棄了、存好後卡住", stuck),
        ("放棄了、存好後在再試", retry),
    ] {
        assert_eq!(r.left(job), [true; 2], "{what}");
    }
}

/// 一份有人用，兩份都不清；走了下一次就清。別件不受影響。
#[test]
fn a_program_inside_either_copy_keeps_both() {
    let r = rig("sweep-in-use");
    // AI 那份的上層整個是捷徑：系統給的是走到底的路徑。
    let real = r.dir.join("big-disk");
    std::fs::create_dir(&real).unwrap();
    symlink(&real, &r.places.work).unwrap();
    let (a, b, free) = (r.waiting(), r.waiting(), r.waiting());
    r.program("11", "cwd", &real.join(format!("j{a}/src")));
    // 編好的那支被重編換掉之後，還在跑的寫成這樣。
    let exe = r.places.control(b).join("target/debug/foreman (deleted)");
    r.program("12", "exe", &exe);
    // 名字開頭一樣的不是同一份；不是數字的不是程式。
    r.program("13", "cwd", &real.join(format!("j{free}0")));
    r.program("self", "cwd", &real.join(format!("j{free}")));
    let at = Instant::now();
    let mut s = r.sweep();
    assert_eq!(look(&mut s, LONG_AFTER, at), [cleared(free)]);
    assert_eq!([r.left(a), r.left(b)], [[true; 2]; 2]);

    std::fs::remove_dir_all(r.proc.join("11")).unwrap();
    assert_eq!(look(&mut s, LONG_AFTER, at + LOOK), [cleared(a)]);
    // 列不出有哪些程式：全部不清。
    let aside = r.dir.join("aside");
    std::fs::rename(&r.proc, &aside).unwrap();
    let said = look(&mut s, LONG_AFTER, at + LOOK * 2);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("看不出有沒有程式在用"), "{said:?}");
    assert_eq!(r.left(b), [true; 2]);
    std::fs::rename(&aside, &r.proc).unwrap();
    std::fs::remove_dir_all(r.proc.join("12")).unwrap();
    assert_eq!(look(&mut s, LONG_AFTER, at + LOOK * 3), [cleared(b)]);
}

/// 真的 `/proc`：一支真的程式待在裡面。
#[test]
fn a_real_program_inside_is_seen() {
    let r = rig("sweep-real-proc");
    let job = r.waiting();
    let inside = Command::new("sleep")
        .arg("600")
        .current_dir(r.places.control(job).join("src"))
        .spawn()
        .unwrap();
    let inside = Running(inside);
    let at = Instant::now();
    let mut s = BuildSweep::new(&r.db, r.places.clone());
    assert_eq!(look(&mut s, LONG_AFTER, at), NOTHING);
    assert_eq!(r.left(job), [true; 2]);
    inside.kill();
    assert_eq!(look(&mut s, LONG_AFTER, at + LOOK), [cleared(job)]);
}

/// 搬走當下原位就空了，馬上重編的不會被刪；上次沒刪完的，重開後第一次看就刪掉。
#[test]
fn a_new_build_in_the_same_place_survives() {
    let r = rig("sweep-trash");
    let job = r.waiting();
    for top in [&r.places.work, &r.places.repos] {
        write(&top.join(TRASH).join("j9-1-1/deps/old"), "上次剩的");
    }

    let (mut s, at) = (r.sweep(), Instant::now());
    let debug = r.places.ai(job).join("target/debug");
    // 先打開著：之後問系統它現在叫什麼，分得出是搬走再刪，還是在原位直接刪。
    let open = std::fs::File::open(&debug).unwrap();
    let mut lines = s.patrol(LONG_AFTER, at);
    let now = std::fs::read_link(format!("/proc/self/fd/{}", open.as_raw_fd())).unwrap();
    assert!(now.starts_with(r.places.work.join(TRASH)), "{now:?}");
    assert_eq!(r.left(job), [false; 2]);
    build_in(&debug);
    let new = fingerprint(&debug);
    lines.extend(look(&mut s, LONG_AFTER, at));
    assert_eq!(lines, [cleared(job)]);
    assert_eq!(r.trash(), 0);
    assert_eq!(fingerprint(&debug), new);
}

/// 認不出來的一律留著；認得出的不管在第幾層都清。
#[test]
fn only_recognised_builds_go() {
    let r = rig("sweep-recognise");
    let elsewhere = r.dir.join("elsewhere");
    type Setup<'a> = &'a dyn Fn(&Path, &Path);
    let keep: [(&str, Setup); 7] = [
        ("沒有記號", &|_, d| {
            std::fs::remove_file(d.join(".cargo-lock")).unwrap()
        }),
        ("記號是資料夾", &|_, d| {
            std::fs::remove_file(d.join(".cargo-lock")).unwrap();
            std::fs::create_dir(d.join(".cargo-lock")).unwrap();
        }),
        ("沒被略過", &|c, _| {
            std::fs::write(c.join(".gitignore"), "").unwrap()
        }),
        ("裡面有檔進了版控", &|c, _| {
            sh_git(c, &["add", "-f", "target/debug/deps/a.rlib"]);
        }),
        ("target 是捷徑", &|c, _| {
            std::fs::rename(c.join("target"), elsewhere.join("t")).unwrap();
            symlink(elsewhere.join("t"), c.join("target")).unwrap();
        }),
        ("debug 是捷徑", &|_, d| {
            std::fs::rename(d, elsewhere.join("d")).unwrap();
            symlink(elsewhere.join("d"), d).unwrap();
        }),
        ("整份是捷徑", &|c, _| {
            std::fs::rename(c, elsewhere.join("c")).unwrap();
            symlink(elsewhere.join("c"), c).unwrap();
        }),
    ];
    std::fs::create_dir(&elsewhere).unwrap();
    let mut jobs = Vec::new();
    for (what, setup) in keep {
        let job = r.waiting();
        let copy = r.places.control(job);
        setup(&copy, &copy.join("target/debug"));
        jobs.push((what, job));
    }
    let deep = r.waiting();
    let target = r.places.control(deep).join("target");
    let four = ["release", "x86/debug", "guard-compare/v1/debug", "a/b/c/d"];
    for d in four {
        build_in(&target.join(d));
    }
    build_in(&target.join("a/b/c/e/f"));
    // 記號直接放在 `target` 也不清整個：紀錄、截圖在裡面。
    write(&target.join(".cargo-lock"), "");

    let lines = look(&mut r.sweep(), LONG_AFTER, Instant::now());
    // AI 那份都沒動過手腳，清得到它那一份；進了版控的看的是同一份清單，兩份都留。
    let tracked = |what: &str| what == "裡面有檔進了版控";
    let mut want: Vec<String> = (jobs.iter())
        .filter(|(what, _)| !tracked(what))
        .map(|(_, j)| cleared(*j).replace("2 份", "1 份"))
        .collect();
    want.push(cleared(deep));
    assert_eq!(lines, want);
    for (what, job) in jobs {
        assert_eq!(r.left(job), [tracked(what), true], "{what}");
        let rlib = r.places.control(job).join("target/debug/deps/a.rlib");
        assert!(rlib.is_file(), "{what}");
    }
    for d in four {
        assert!(!target.join(d).exists(), "{d}");
    }
    assert!(target.join("a/b/c/e/f").exists(), "太深的不找");
    assert!(target.join("web-shots/a.png").is_file());
}

/// 換回較早的備份之後編號會重來，磁碟上同號的可能是舊工作的：記號對不上、沒有記號的都不碰。
#[test]
fn folders_of_an_older_job_with_the_same_number_stay() {
    let r = rig("sweep-owner");
    let (other, none, mine) = (r.waiting(), r.waiting(), r.waiting());
    own(&r.places, other, created_at(&r.db, other) - 1);
    std::fs::remove_file(r.places.work.join(format!("j{none}.owner"))).unwrap();
    let lines = look(&mut r.sweep(), LONG_AFTER, Instant::now());
    assert_eq!(lines, [cleared(mine)]);
    assert_eq!([r.left(other), r.left(none)], [[true; 2]; 2]);
}

/// 剛開好、還沒取回過的工作沒有 `foreman-ai-index`：編譯結果裡有檔進了版控照樣認得。
#[test]
fn a_tracked_file_is_seen_before_the_first_collect() {
    let s = site("sweep-fresh");
    build_in(&s.user.join("target/debug"));
    sh_git(&s.user, &["add", "-f", "target/debug/deps/a.rlib"]);
    sh_git(&s.user, &["commit", "-q", "-m", "產物進了版控"]);
    sh_git(&s.user, &["push", "-q", "origin", "main"]);
    let db = s.dir.join("db");
    let w = Writer::open(&db, ticking_clock()).unwrap();
    let job = w.handle().open_job(started_walk_job("示範", true)).unwrap();
    workspace_common::assert_passed(s.act(job, 1, "open-workspace"));
    let two = [s.ai(job), s.control(job)];
    own(&s.places, job, created_at(&db, job));
    assert!(!two[1].join(".git/foreman-ai-index").exists());
    for copy in &two {
        assert!(copy.join("target/debug/deps/a.rlib").is_file());
        build_in(&copy.join("target/debug"));
    }
    send(&w.handle(), job, passed(1, Some(Vec::new())), P).unwrap();
    let proc = s.dir.join("proc");
    std::fs::create_dir(&proc).unwrap();
    let mut sweep = BuildSweep::with(&db, s.places, &proc);
    assert_eq!(look(&mut sweep, LONG_AFTER, Instant::now()), NOTHING);
    for copy in two {
        assert!(copy.join("target/debug/deps/a.rlib").is_file());
    }
}

/// git 讀不了：那件不清、寫原因，同一句不重複印；別件照清。修好之後照常。
#[test]
fn a_broken_repo_is_said_once_and_only_stops_itself() {
    let r = rig("sweep-broken");
    let (bad, bare, good) = (r.waiting(), r.waiting(), r.waiting());
    let head = r.places.control(bad).join(".git/HEAD");
    let kept = std::fs::read(&head).unwrap();
    std::fs::remove_file(&head).unwrap();
    // 清單檔不在時 git 會當成一個檔都沒進版控。
    std::fs::remove_file(r.places.control(bare).join(".git/index")).unwrap();
    let at = Instant::now();
    let mut s = r.sweep();
    let said = look(&mut s, LONG_AFTER, at);
    assert_eq!(said.len(), 3, "{said:?}");
    assert_eq!(said[0], cleared(good));
    assert!(said[1].starts_with(&format!("{bad} 的編譯結果先不清：git check-ignore 失敗")));
    assert!(said[2].starts_with(&format!("{bare} 的編譯結果先不清：")));
    assert_eq!([r.left(bad), r.left(bare)], [[true; 2]; 2]);
    assert_eq!(look(&mut s, LONG_AFTER, at + LOOK), NOTHING);
    std::fs::write(&head, kept).unwrap();
    assert_eq!(look(&mut s, LONG_AFTER, at + LOOK * 2), [cleared(bad)]);
}

/// AI 碰得到 `.git`：設定檔換成沒人寫的管子，git 會一直等。時限是整輪一起算，輪到後面的件時已經用完，也不清、寫原因。
#[test]
fn a_hanging_git_does_not_hang_the_patrol() {
    let r = rig("sweep-hang");
    let (hung, next) = (r.waiting(), r.waiting());
    let config = r.places.control(hung).join(".git/config");
    std::fs::remove_file(&config).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(&config)
            .status()
            .unwrap()
            .success()
    );
    let said = look(&mut r.sweep(), LONG_AFTER, Instant::now());
    let late = |job| {
        format!(
            "{job} 的編譯結果先不清：git check-ignore 失敗（結束碼 -2）：git check-ignore -z --stdin 時間到了沒回"
        )
    };
    assert_eq!(said, [hung, next].map(late));
    assert_eq!([r.left(hung), r.left(next)], [[true; 2]; 2]);
}

/// 搬不走、讀不了資料檔：說原因、什麼都不少，同一句不重複印（時間變了也算同一句）；`.build-trash` 是捷徑時不進去刪。
#[test]
fn trouble_is_said_once_and_a_linked_trash_is_left_alone() {
    let r = rig("sweep-trouble");
    let job = r.waiting();
    let mine = r.dir.join("mine");
    write(&mine.join("a"), "你的");
    for top in [&r.places.work, &r.places.repos] {
        symlink(&mine, top.join(TRASH)).unwrap();
    }
    let at = Instant::now();
    let mut s = r.sweep();
    let said = look(&mut s, LONG_AFTER, at);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said.iter().all(|l| l.contains("的編譯結果搬不走：")));
    assert_eq!(look(&mut s, LONG_AFTER + 1, at + LOOK), NOTHING);
    assert_eq!(r.left(job), [true; 2]);
    assert_eq!(fingerprint(&mine).len(), 1);

    let mut lost = BuildSweep::with(&r.dir.join("no.db"), r.places.clone(), &r.proc);
    let said = look(&mut lost, LONG_AFTER, at);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("讀不了哪些工作停著等你"), "{said:?}");
    assert_eq!(look(&mut lost, LONG_AFTER, at + LOOK), NOTHING);
}

/// 這次測試自己的編譯資料夾裡有那個記號。編譯工具哪天換了名字，這支會紅，不會默默變成永遠不清。
#[test]
fn cargo_still_leaves_the_mark() {
    let debug = Path::new(env!("CARGO_BIN_EXE_foreman")).parent().unwrap();
    assert!(debug.join(".cargo-lock").is_file(), "{}", debug.display());
}

/// 真的起控制程式：3 小時前就停著等你的那件清掉，紀錄有那一行。
#[test]
fn foreman_run_clears_a_job_left_waiting() {
    let dir = store_common::temp_dir("sweep-run").canonicalize().unwrap();
    let db = dir.join("foreman.db");
    let ago = foreman::cmd_job::now() - 3 * 60 * 60 * 1000;
    let w = Writer::open(&db, Box::new(move || ago)).unwrap();
    let job = w.handle().open_job(started_walk_job("示範", true)).unwrap();
    send(&w.handle(), job, passed(1, Some(Vec::new())), P).unwrap();
    drop(w);
    store_common::wait_lock_released(&db);
    let places = Places::beside_work(&foreman::cmd_run::work_dir(&db));
    copies(&places, job, ago);
    let empty = dir.join("empty");
    std::fs::create_dir(&empty).unwrap();
    let log = dir.join("run.log");
    let file = std::fs::File::create(&log).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
    c.env("HOME", dir.join("home"))
        .env("FOREMAN_TEST_AS", "person")
        .env_remove("XDG_DATA_HOME")
        .env_remove("XDG_CONFIG_HOME")
        .current_dir(&empty)
        .stdin(Stdio::null())
        .stderr(file.try_clone().unwrap())
        .stdout(file)
        .args(["run", "--web-port", "0", "--every", "100", "--db"])
        .arg(&db)
        .arg("--tables")
        .arg(&empty);
    let run = Running(c.spawn().unwrap());
    let said = || std::fs::read_to_string(&log).unwrap();
    let line = cleared(job);
    wait_until_or(LIMIT, "印出那一行", || said().contains(&line), said);
    for copy in [places.ai(job), places.control(job)] {
        assert!(!copy.join("target/debug").exists());
        assert!(copy.join("target/web-shots/a.png").is_file());
    }
    run.stop();
}
