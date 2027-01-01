//! 停電：對外的事（這裡是假的對外動作，記進流水帳）做之前，「決定要做它」那筆紀錄已經在磁碟上，
//! 停電重開後每件對外的事都剛好做一次。
//!
//! 怎麼模擬：寫入那支每次「等磁碟」時，把資料檔（含 `-wal`）整份複製一份，當作停電後磁碟上真的剩下的；
//! 停電就把資料檔換回那一份再重開。流水帳本身是外面的世界（PR 開了就是開了），停電不倒回。
//! 每做一次對外的事之前，查磁碟那份有沒有這把鑰匙對應的「進了這一格第幾次」（`Note::Entered`），沒有就記一筆錯。
//! 模擬不了的：磁碟自己亂序寫、寫一半——這部分靠 SQLite 在 WAL＋`synchronous=NORMAL` 下搬日誌與日誌檔頭照樣等磁碟。
//!
//! 守的是 `engine/mod.rs` 檔頭「列完清單後等一次磁碟」：拿掉 `tick` 裡那次 `flush`，三支都紅；
//! 搬到列清單之前，`a_write_right_after_the_flush_waits_for_the_next_round` 紅；
//! 寫入那支開檔時當成沒寫過，`killed_then_power_loss` 紅。
//! 另守 `worker/watch.rs` 的 `tidy_round` 第 7 步「派收尾之前先等一次磁碟」：拿掉那次 `flush`，
//! `tidy_worker_is_started_only_after_the_drop_is_on_disk` 紅（收尾工人做的對外的事由假系統在起的那一刻當場演）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{
    CRASH5, MAX_ROUNDS, at, key_counts, log_path, settle, settled, started, tables_dir,
};
use foreman::engine::outside::{AppendLog, Outside};
use foreman::engine::{Dispatch, Engine, Hand, Store};
use foreman::store::read::Reader;
use foreman::store::writer::{DiskHooks, Handle, SyncWal, Writer};
use foreman::store::{
    Act, Actor, Applied, By, EffectId, JobId, Millis, MoveAct, NewJob, OpenChildren, Opened,
    Opening, ProcId, Project, Read, StoreError, UpgradeDone, UpgradeWrite,
};
use foreman::worker::service::{ServiceError, Services, Started, WorkerCommand};
use foreman::worker::watch::{Config, Watcher};
use foreman_core::criteria::Report as AiReport;
use foreman_core::decide::{Event, Note, Status};
use foreman_core::place::Place;
use foreman_core::table::Body;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use store_common::{drop_job, temp_dir, ticking_clock};

/// 複製磁碟那份的時候不讓別人同時讀它（全測試共用）。
static IMAGE: Mutex<()> = Mutex::new(());

/// 三件五格工作，每件兩個 AI 格、三個對外動作格：乾淨跑完流水帳剛好九把鑰匙。
const KEYS: usize = 9;

fn with_tail(p: &Path, tail: &str) -> PathBuf {
    PathBuf::from(format!("{}{tail}", p.display()))
}

/// 把 `from` 的資料檔與 `-wal` 複製成 `to`（`-shm` 不複製：重開時 SQLite 照 `-wal` 重建）。
fn copy_db(from: &Path, to: &Path) {
    for tail in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(with_tail(to, tail));
        if tail != "-shm" && with_tail(from, tail).exists() {
            std::fs::copy(with_tail(from, tail), with_tail(to, tail)).unwrap();
        }
    }
}

/// 假的等磁碟：把資料檔複製到 `disk`。`killed` 設了就不更新（程式被砍時不會再等磁碟）。
fn keep(db: &Path, disk: &Path, killed: Arc<AtomicBool>) -> DiskHooks {
    let (db, disk) = (db.to_path_buf(), disk.to_path_buf());
    let sync: SyncWal = Box::new(move |_| {
        if killed.load(Ordering::SeqCst) {
            return Ok(());
        }
        // 寫完到真的進磁碟隔一下：沒等它就去做對外的事，才看得出來。
        std::thread::sleep(std::time::Duration::from_millis(10));
        let _one = IMAGE.lock().unwrap();
        copy_db(&db, &disk);
        Ok(())
    });
    DiskHooks {
        sync,
        checkpoint: DiskHooks::real().checkpoint,
    }
}

fn alive() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

/// 磁碟上那份查不查得到這把鑰匙（「工作:格子名:第幾次進這一格」）對應的「進了這一格第幾次」。
fn on_disk(disk: &Path, key: &str) -> bool {
    if !disk.exists() {
        return false;
    }
    let look = disk.with_file_name("look.db");
    {
        let _one = IMAGE.lock().unwrap();
        copy_db(disk, &look);
    }
    let parts: Vec<&str> = key.split(':').collect();
    let (job, entry): (JobId, u32) = (parts[0].parse().unwrap(), parts[2].parse().unwrap());
    let r = Reader::open(&look).unwrap();
    let Some(Read::Ok(row)) = r.job(job).unwrap() else {
        return false;
    };
    let frozen = r.frozen(&row.row.fingerprint).unwrap();
    r.history(job).unwrap().iter().any(|h| {
        matches!(&h.note, Note::Entered { step, entry: e, .. }
            if *e == entry && frozen.table.steps[*step].id == parts[1])
    })
}

/// 流水帳包一層：做之前查磁碟那份、第 `off_at` 次做完就停電（之後什麼都做不了）。
struct Checked {
    inner: AppendLog,
    disk: PathBuf,
    count: Rc<Cell<usize>>,
    off_at: Option<usize>,
    off: Rc<Cell<bool>>,
    bad: Rc<RefCell<Vec<String>>>,
}

impl Outside for Checked {
    fn done(&self, key: &str) -> Result<bool, String> {
        if self.off.get() {
            return Err("停電了".into());
        }
        self.inner.done(key)
    }
    fn record(&mut self, key: &str) -> Result<(), String> {
        if self.off.get() {
            return Err("停電了".into());
        }
        if !on_disk(&self.disk, key) {
            self.bad
                .borrow_mut()
                .push(format!("{key} 沒記在磁碟上就做了"));
        }
        self.inner.record(key)?;
        self.count.set(self.count.get() + 1);
        if self.off_at == Some(self.count.get()) {
            self.off.set(true);
            return Err("停電了".into());
        }
        Ok(())
    }
}

/// 交回 `jobs` 裡停在 AI 格子、在跑的那幾件（「過」，程式身分）。
fn pass_running_ai(h: &Handle, db: &Path, jobs: &[JobId]) {
    let r = Reader::open(db).unwrap();
    for &job in jobs {
        let Some(Read::Ok(x)) = r.job(job).unwrap() else {
            continue;
        };
        let Status::Running { step, run } = x.row.job.status else {
            continue;
        };
        if !x
            .table
            .as_ref()
            .is_some_and(|t| matches!(t.steps[step].body, Body::Ai { .. }))
        {
            continue;
        }
        let event = Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report: AiReport::default(),
        };
        let actor = Actor::Program;
        h.apply(Act::new(job, event, actor)).unwrap();
    }
}

/// 工人做完了、結果檔在磁碟上：每輪把在跑的 AI 格子交回「過」。自己不記任何東西，停電後照資料檔再交一次。
struct Results {
    h: Handle,
    db: PathBuf,
    jobs: Vec<JobId>,
    off: Rc<Cell<bool>>,
}

impl Hand for Results {
    fn start(&mut self, _: Millis, _: JobId, _: usize, _: u64, _: u32) -> Dispatch {
        Dispatch::Done
    }
    fn stop(&mut self, _: Millis, _: JobId, _: u64) -> Dispatch {
        Dispatch::Done
    }
    fn tick(&mut self, _: Millis) {
        if !self.off.get() {
            pass_running_ai(&self.h, &self.db, &self.jobs);
        }
    }
}

struct Run {
    db: PathBuf,
    disk: PathBuf,
    jobs: Vec<JobId>,
    count: Rc<Cell<usize>>,
    off: Rc<Cell<bool>>,
    bad: Rc<RefCell<Vec<String>>>,
}

impl Run {
    fn engine(&self, w: &Writer, off_at: Option<usize>) -> Engine<Handle, Results, Checked> {
        let hand = Results {
            h: w.handle(),
            db: self.db.clone(),
            jobs: self.jobs.clone(),
            off: Rc::clone(&self.off),
        };
        let outside = Checked {
            inner: AppendLog::new(log_path(&self.db)),
            disk: self.disk.clone(),
            count: Rc::clone(&self.count),
            off_at,
            off: Rc::clone(&self.off),
            bad: Rc::clone(&self.bad),
        };
        Engine::new(
            w.handle(),
            Reader::open(&self.db).unwrap(),
            hand,
            outside,
            tables_dir(&self.db),
        )
    }

    /// 巡到停電或全部結束，回巡了幾輪。
    fn until_off(&self, e: &mut Engine<Handle, Results, Checked>) -> i64 {
        let mut round = 0;
        while !self.off.get() && !settled(&self.db, &self.jobs) && round < MAX_ROUNDS {
            e.tick(at(round)).unwrap();
            round += 1;
        }
        round
    }

    /// 停電：把資料檔換回磁碟那份、重開，巡到全部結束；回所有的錯（沒在磁碟上就做、做了不只一次）。
    fn power_back(
        &self,
        writer: Writer,
        e: Engine<Handle, Results, Checked>,
        round: i64,
    ) -> Vec<String> {
        let at_off = self.db.with_file_name("at-off.db");
        {
            let _one = IMAGE.lock().unwrap();
            copy_db(&self.disk, &at_off);
        }
        drop(e);
        drop(writer);
        copy_db(&at_off, &self.db);
        self.off.set(false);
        let writer = Writer::open_with(
            &self.db,
            ticking_clock(),
            keep(&self.db, &self.disk, alive()),
        )
        .unwrap();
        let mut e = self.engine(&writer, None);
        settle(&mut e, &self.db, &self.jobs, round + 1);
        self.check_log()
    }

    fn check_log(&self) -> Vec<String> {
        let counts = key_counts(&self.db);
        let mut bad = self.bad.borrow().clone();
        bad.extend(
            counts
                .iter()
                .filter(|(_, n)| **n != 1)
                .map(|(k, n)| format!("{k} 做了 {n} 次")),
        );
        if counts.len() != KEYS {
            bad.push(format!(
                "流水帳該有 {KEYS} 把鑰匙，有 {}：{counts:?}",
                counts.len()
            ));
        }
        bad
    }
}

fn prepare(name: &str) -> (Run, Writer) {
    prepare_with(name, alive())
}

/// 同 `prepare`，`killed` 設了之後這一支寫入不再更新磁碟那份（演被砍）。
fn prepare_with(name: &str, killed: Arc<AtomicBool>) -> (Run, Writer) {
    let dir = temp_dir(name);
    let (db, disk) = (dir.join("foreman.db"), dir.join("disk.db"));
    let writer = Writer::open_with(&db, ticking_clock(), keep(&db, &disk, killed)).unwrap();
    let run = Run {
        db,
        disk,
        jobs: Vec::new(),
        count: Rc::default(),
        off: Rc::default(),
        bad: Rc::default(),
    };
    (run, writer)
}

/// 三件人開的工作（人按的會等磁碟，開好的停電後還在）。
fn open_three(h: &Handle, by: By) -> Vec<JobId> {
    ["一", "二", "三"]
        .iter()
        .map(|t| {
            h.open_job(NewJob {
                by,
                opening: Opening::StartNow,
                ..started(CRASH5, t)
            })
            .unwrap()
        })
        .collect()
}

/// 乾淨跑一次（`off_at` 是 `None`），或在第 `off_at` 次對外的事做完就停電；回（對外的事做了幾次, 錯）。
fn scenario(name: &str, off_at: Option<usize>) -> (usize, Vec<String>) {
    let (mut run, writer) = prepare(name);
    run.jobs = open_three(&writer.handle(), By::Cli);
    let mut e = run.engine(&writer, off_at);
    let round = run.until_off(&mut e);
    let done = run.count.get();
    if off_at.is_some() {
        assert!(run.off.get(), "第 {off_at:?} 次對外的事沒走到");
        (done, run.power_back(writer, e, round))
    } else {
        assert!(settled(&run.db, &run.jobs));
        drop(e);
        (done, run.check_log())
    }
}

#[test]
fn power_loss_after_every_action() {
    let (n, mut all) = scenario("power-clean", None);
    assert_eq!(n, KEYS);
    for k in 1..=n {
        let (_, bad) = scenario(&format!("power-{k}"), Some(k));
        all.extend(bad.into_iter().map(|b| format!("第 {k} 次停電：{b}")));
    }
    assert!(all.is_empty(), "{}", all.join("\n"));
}

/// 等完磁碟的那一刻，別的執行緒（指令通道）剛好寫進一筆：`flush` 做完立刻用程式身分交回在跑的 AI 格子。
/// 等磁碟在列清單之後：那一筆帶出來的新要做的事不在這一輪的清單上，下一輪才做（那時已經等過）。
struct Sneaky {
    h: Handle,
    db: PathBuf,
    jobs: Vec<JobId>,
}

impl Store for Sneaky {
    fn apply(&self, act: Act) -> Result<Applied, StoreError> {
        self.h.apply(act)
    }
    fn mark_done(&self, effect: EffectId) -> Result<(), StoreError> {
        self.h.mark_done(effect)
    }
    fn open_children(&self, req: OpenChildren) -> Result<Opened, StoreError> {
        self.h.open_children(req)
    }
    fn move_job(&self, act: MoveAct) -> Result<Applied, StoreError> {
        self.h.move_job(act)
    }
    fn upgrade(&self, w: UpgradeWrite) -> Result<UpgradeDone, StoreError> {
        self.h.upgrade(w)
    }
    fn flush(&self) -> Result<(), StoreError> {
        self.h.flush()?;
        pass_running_ai(&self.h, &self.db, &self.jobs);
        Ok(())
    }
    fn flush_soon(&self) {
        self.h.flush_soon();
    }
    fn held(&self, w: foreman::store::HeldWrite) -> Result<foreman::store::HeldDone, StoreError> {
        self.h.held(w)
    }
    fn question(
        &self,
        w: foreman::store::QuestionWrite,
    ) -> Result<foreman::store::QuestionDone, StoreError> {
        self.h.question(w)
    }
    fn wait(&self, w: foreman::store::WaitWrite) -> Result<foreman::store::WaitDone, StoreError> {
        self.h.wait(w)
    }
    fn open_ask(
        &self,
        job: JobId,
        table: foreman_core::snapshot::Snapshot,
    ) -> Result<Option<JobId>, StoreError> {
        self.h.open_ask(job, table)
    }
    fn leftover(
        &self,
        w: foreman::store::LeftoverWrite,
    ) -> Result<foreman::store::LeftoverDone, StoreError> {
        self.h.leftover(w)
    }
}

/// AI 格子交給 `Sneaky` 交回，這裡什麼都不做。
struct Idle;

impl Hand for Idle {
    fn start(&mut self, _: Millis, _: JobId, _: usize, _: u64, _: u32) -> Dispatch {
        Dispatch::Done
    }
    fn stop(&mut self, _: Millis, _: JobId, _: u64) -> Dispatch {
        Dispatch::Done
    }
    fn tick(&mut self, _: Millis) {}
}

#[test]
fn a_write_right_after_the_flush_waits_for_the_next_round() {
    let (mut run, writer) = prepare("power-sneak");
    run.jobs = open_three(&writer.handle(), By::Cli);
    let store = Sneaky {
        h: writer.handle(),
        db: run.db.clone(),
        jobs: run.jobs.clone(),
    };
    let outside = Checked {
        inner: AppendLog::new(log_path(&run.db)),
        disk: run.disk.clone(),
        count: Rc::clone(&run.count),
        off_at: None,
        off: Rc::clone(&run.off),
        bad: Rc::clone(&run.bad),
    };
    let reader = Reader::open(&run.db).unwrap();
    let mut e = Engine::new(store, reader, Idle, outside, tables_dir(&run.db));
    let mut round = 0;
    while !settled(&run.db, &run.jobs) && round < MAX_ROUNDS {
        e.tick(at(round)).unwrap();
        round += 1;
    }
    assert_eq!(run.count.get(), KEYS, "巡了 {round} 輪");
    let bad = run.check_log();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn killed_then_power_loss() {
    let killed = alive();
    let (mut run, writer) = prepare_with("power-killed", Arc::clone(&killed));
    // 程式開的不等磁碟：開好的三件停在第一格（對外的事），還沒進磁碟。
    run.jobs = open_three(&writer.handle(), By::Program);
    killed.store(true, Ordering::SeqCst);
    drop(writer);
    assert!(
        !run.disk.exists(),
        "被砍之前不該等過磁碟（不然這支驗不到開檔那次）"
    );
    // 被砍後在現有的檔上重開（作業系統還在，沒進磁碟的照樣讀得到），做完第一件對外的事就停電。
    let writer =
        Writer::open_with(&run.db, ticking_clock(), keep(&run.db, &run.disk, alive())).unwrap();
    let mut e = run.engine(&writer, Some(1));
    let round = run.until_off(&mut e);
    assert!(run.off.get(), "沒走到第一件對外的事");
    let bad = run.power_back(writer, e, round);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// 假系統：起收尾工人時當場演它做的對外的事——刪 AI 那份資料夾、把 PR 關掉（記進 `pr` 這個檔）。
/// 跟流水帳一樣是外面的世界，停電不倒回。只看著一件工作。
struct TidySys {
    ai: PathBuf,
    pr: PathBuf,
    starts: Rc<RefCell<Vec<String>>>,
}

impl Services for TidySys {
    fn start(&self, unit: &str, _: &WorkerCommand) -> Result<Started, ServiceError> {
        self.starts.borrow_mut().push(unit.to_string());
        if unit.ends_with("-rtidy.service") {
            std::fs::remove_dir_all(&self.ai).unwrap();
            std::fs::write(&self.pr, "closed").unwrap();
        }
        Ok(Started::Started)
    }
    fn stop(&self, _: &str) -> Result<(), ServiceError> {
        Ok(())
    }
    fn kill(&self, _: &str) -> Result<(), ServiceError> {
        Ok(())
    }
    fn alive(&self, _: &str) -> Result<Vec<String>, ServiceError> {
        Ok(Vec::new())
    }
    fn procs(&self, _: &str) -> Result<BTreeMap<String, ProcId>, ServiceError> {
        Ok(BTreeMap::new())
    }
}

/// 程式放棄一件工作（不等磁碟），同一輪看著工人的就輪到派收尾，然後停電。收尾工人做的事（關 PR、刪資料夾）停電不倒回，
/// 所以派之前放棄那一筆要已經在磁碟上：重開後讀到的工作不是放棄的，PR 就要還開著、資料夾還在。
/// 守 `worker/watch.rs` 的 `tidy_round` 第 7 步「派之前先等一次磁碟」：拿掉那次 `flush` 這支紅。
#[test]
fn tidy_worker_is_started_only_after_the_drop_is_on_disk() {
    let (run, writer) = prepare("power-tidy");
    let h = writer.handle();
    let job = h
        .open_job(NewJob {
            by: By::Cli,
            opening: Opening::StartNow,
            ..started(CRASH5, "收尾")
        })
        .unwrap();
    let (runs, work) = (run.db.with_file_name("runs"), run.db.with_file_name("work"));
    std::fs::create_dir_all(&runs).unwrap();
    let created_at = match Reader::open(&run.db).unwrap().job(job).unwrap() {
        Some(Read::Ok(r)) => r.row.created_at,
        other => panic!("工作 {job} 讀不回來：{other:?}"),
    };
    let ai = work.join(format!("j{job}"));
    std::fs::create_dir_all(&ai).unwrap();
    std::fs::write(
        work.join(format!("j{job}.owner")),
        format!(r#"{{"format":1,"created_at":{created_at}}}"#),
    )
    .unwrap();
    // 專案是人登記的（等磁碟），放棄之前已經在磁碟上。
    h.set_project(
        Project {
            name: "foreman".to_string(),
            path: "/srv/repo".to_string(),
            remote: None,
            branch: "main".to_string(),
            checks: None,
            pick: None,
            ui_paths: None,
            lessons: None,
            pr_title: None,
            keep_running: None,
            only_you: None,
            merge_behind: false,
        },
        By::Cli,
    )
    .unwrap();
    drop_job(&h, job, "不做了", Actor::Program).unwrap();
    let pr = run.db.with_file_name("pr");
    std::fs::write(&pr, "open").unwrap();
    let starts = Rc::new(RefCell::new(Vec::new()));
    let sys = TidySys {
        ai: ai.clone(),
        pr: pr.clone(),
        starts: Rc::clone(&starts),
    };
    let config = Config::new(
        runs,
        work,
        vec!["/opt/foreman".into(), "worker".into()],
        vec!["/opt/foreman".to_string(), "fake-ai".to_string()],
    );
    let mut w = Watcher::new(h, Reader::open(&run.db).unwrap(), sys, config).unwrap();
    let unit = w.names().tidy_unit(job);
    w.tick(at(0));
    assert_eq!(*starts.borrow(), vec![unit], "這一輪該派收尾（不然驗不到）");

    // 停電：資料檔換回磁碟上那份。
    let at_off = run.db.with_file_name("at-off.db");
    {
        let _one = IMAGE.lock().unwrap();
        copy_db(&run.disk, &at_off);
    }
    drop(w);
    drop(writer);
    copy_db(&at_off, &run.db);
    let place = match Reader::open(&run.db).unwrap().job(job).unwrap() {
        Some(Read::Ok(r)) => r.row.place,
        other => panic!("重開後工作 {job} 讀不回來：{other:?}"),
    };
    if place != Place::Dropped {
        assert!(
            ai.exists() && std::fs::read_to_string(&pr).unwrap() == "open",
            "重開後工作 {job} 不是放棄的（{place:?}），收尾工人卻已經關了 PR、刪了資料夾"
        );
    }
}
