//! 把備份裡還沒推的改動放回工作的資料夾（`backup_put_back::put_back`）：放回的跟刪之前一樣、壞一件只漏那一件、對不上就什麼都不寫。
//!
//! 邊界：真的 git、真的資料檔、真的備份（`backup::make`）；GitHub 是同一台機器上的光禿 repo。「刪光」是刪兩個放資料夾的上層、
//! 換回備份的資料檔與歸屬記號，跟 README 貼的那幾段做的一樣（照貼那幾段在 `tests/cli_backup.rs`）。
//! 「被砍」讓 `put_back_with` 的 `mark` 在第 k 步回錯、什麼都不收拾。
//! 拿掉會紅的：控制程式那份最後換名、`fits` 的三道、往上找大工作、抓之前看主分支那顆在不在、暫名的清理、歸屬記號那道。
//! 保護不到：真的 GitHub（登入、斷線到一半）；真的停電。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod workspace_common;

use foreman::backup::{self, Kind, Note};
use foreman::backup_put_back::{Done, Order, Refused, put_back_with};
use foreman::backup_work::{self, JobNote, LeftOut, Limits, file_names};
use foreman::cmd_run::{runs_dir, work_dir};
use foreman::engine::program::workspace::{rerun_mark, tidy};
use foreman::store::writer::{Writer, beside};
use foreman::store::{Actor, By, JobId, Project, schema};
use foreman::worker::watch::claim_work;
use foreman_core::snapshot::fingerprint as sha;
use rusqlite::{Connection, params};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use store_common::{NOW, bring_in_and_start, clock, drop_job, new_job, snapshot_of};
use workspace_common::{Site, act_with, assert_passed, fingerprint, sh_git, site, write_exec};

struct Desk {
    site: Site,
    db: PathBuf,
    to: PathBuf,
}

/// `jobs` 件工作，專案登記好；前 `open` 件的資料夾與分支開好了。
fn desk(name: &str, jobs: JobId, open: JobId) -> Desk {
    let site = site(&format!("put-back-{name}"));
    std::fs::create_dir(site.dir.join("disk")).unwrap();
    let d = Desk {
        db: site.dir.join("db"),
        to: site.dir.join("disk/b"),
        site,
    };
    let w = Writer::open(&d.db, clock()).unwrap();
    for _ in 0..jobs {
        w.handle().open_job(new_job("一")).unwrap();
    }
    w.handle().set_project(d.project(), By::Cli).unwrap();
    drop(w);
    for job in 1..=open {
        d.open(job);
    }
    d
}

impl Desk {
    fn project(&self) -> Project {
        Project {
            name: "foreman".to_string(),
            ..self.site.project()
        }
    }

    fn open(&self, job: JobId) {
        claim_work(&work_dir(&self.db), &runs_dir(&self.db), job, NOW).unwrap();
        self.site.opened(job);
    }

    fn sql(&self, sql: &str) {
        Connection::open(&self.db)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }

    fn with(&self, f: impl FnOnce(&foreman::store::writer::Handle)) {
        let w = Writer::open(&self.db, clock()).unwrap();
        f(&w.handle());
    }

    fn drop(&self, job: JobId) {
        self.with(|h| {
            drop_job(h, job, "不做了", Actor::Program).unwrap();
        });
    }

    fn write(&self, job: JobId, name: &str, text: &str) {
        let at = self.site.ai(job).join(name);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }

    fn commit(&self, job: JobId, name: &str, text: &str) {
        let control = self.site.control(job);
        std::fs::write(control.join(name), text).unwrap();
        sh_git(&control, &["add", "-A"]);
        sh_git(&control, &["commit", "-q", "-m", name]);
    }

    fn backup_with(&self, limits: Limits, at: i64) -> PathBuf {
        let order = backup::Order {
            db: &self.db,
            to: &self.to,
            kind: Kind::Manual,
            now: NOW + at * 1000,
            program: &[],
            limits,
            config: None,
        };
        backup::make(&order, &mut |_| {}).unwrap().dir
    }

    fn backup(&self) -> PathBuf {
        self.backup_with(Limits::default(), 0)
    }

    /// 兩份資料夾全沒了，只換回備份的資料檔與歸屬記號。
    fn lose(&self, from: &Path) {
        for dir in [&self.site.places.work, &self.site.places.repos] {
            std::fs::remove_dir_all(dir).unwrap();
        }
        self.swap_db(from);
        std::fs::create_dir(&self.site.places.work).unwrap();
        for e in std::fs::read_dir(from.join("talks")).unwrap() {
            let e = e.unwrap();
            std::fs::copy(e.path(), self.site.places.work.join(e.file_name())).unwrap();
        }
    }

    fn swap_db(&self, from: &Path) {
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(beside(&self.db, suffix));
        }
        std::fs::copy(from.join("foreman.db"), &self.db).unwrap();
        self.with(|_| {});
    }

    fn put_with(
        &self,
        from: &Path,
        mark: &mut dyn FnMut(JobId, &str) -> Result<(), String>,
    ) -> (Result<Done, Refused>, String) {
        let mut said = String::new();
        let order = Order { from, db: &self.db };
        let got = put_back_with(&order, &mut |l| said += &format!("{l}\n"), mark);
        (got, said)
    }

    fn put(&self, from: &Path) -> (Done, String) {
        let (got, said) = self.put_with(from, &mut |_, _| Ok(()));
        (got.unwrap_or_else(|e| panic!("{e:?}\n{said}")), said)
    }

    /// 整個停下、兩個放資料夾的地方一個檔都沒變。
    fn refused(&self, from: &Path) -> String {
        let look = || {
            let places = &self.site.places;
            [&places.work, &places.repos].map(|d| d.exists().then(|| fingerprint(d)))
        };
        let before = look();
        let (got, said) = self.put_with(from, &mut |_, _| Ok(()));
        assert!(before == look(), "動到了資料夾：{said}");
        assert_eq!(said, "");
        match got {
            Err(Refused::BadInput(why) | Refused::Busy(why)) => why,
            other => panic!("該停下：{other:?}"),
        }
    }

    /// 兩個放資料夾的地方有哪些名字。
    fn names(&self) -> Vec<String> {
        let places = &self.site.places;
        let mut all: Vec<String> = [&places.work, &places.repos]
            .into_iter()
            .filter_map(|d| std::fs::read_dir(d).ok())
            .flatten()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        all.sort();
        all
    }

    fn state(&self, job: JobId) -> State {
        let control = self.site.control(job);
        State {
            marks: marks(&control),
            control: content(&control),
            ai: content(&self.site.ai(job)),
        }
    }

    fn collect(&self, job: JobId, run: u64) {
        assert_passed(self.site.act(job, run, "collect-changes"));
    }

    /// 主分支那邊壞掉或修好。
    fn hide_remote(&self, hide: bool) {
        let (at, away) = (&self.site.remote, self.site.dir.join("away.git"));
        let (from, to) = if hide { (at, &away) } else { (&away, at) };
        std::fs::rename(from, to).unwrap();
    }
}

#[derive(Debug, PartialEq, Eq, Clone)]
struct State {
    marks: String,
    control: BTreeMap<String, String>,
    ai: BTreeMap<String, String>,
}

/// 控制程式那份的全部記號、切在哪、姓名。
fn marks(control: &Path) -> String {
    let all = [
        "for-each-ref",
        "refs/heads",
        "refs/foreman",
        "refs/unpacked",
        "refs/remotes/origin/main",
    ];
    sh_git(control, &all)
        + &sh_git(control, &["rev-parse", "--symbolic-full-name", "HEAD"])
        + &sh_git(control, &["rev-parse", "HEAD"])
        + &sh_git(control, &["config", "--local", "user.name"])
        + &std::fs::read_to_string(control.join(".git/info/exclude")).unwrap()
}

/// git 管得到的每一項；權限只比能不能執行。
fn content(dir: &Path) -> BTreeMap<String, String> {
    let mut all = fingerprint(dir);
    all.retain(|p, _| p.split('/').next() != Some(".git"));
    for what in all.values_mut() {
        if let Some((mode, hash)) = what.strip_prefix("檔 ").and_then(|w| w.split_once(' ')) {
            let run = u32::from_str_radix(mode, 8).unwrap() & 0o100 != 0;
            *what = format!("{run} {hash}");
        }
    }
    all
}

/// 一件有還沒推的提交、舊份、以前進格的內容，AI 那份新增、改過、刪掉、可執行、被忽略但進了版控的都有。
fn busy(d: &Desk, job: JobId) {
    let control = d.site.control(job);
    for dir in [&control, &d.site.ai(job)] {
        std::fs::write(dir.join("keep.ign"), "一").unwrap();
    }
    let info = control.join(".git/info/exclude");
    let text = std::fs::read_to_string(&info).unwrap() + "*.ign\n";
    std::fs::write(&info, text).unwrap();
    sh_git(&control, &["add", "-f", "keep.ign"]);
    sh_git(&control, &["commit", "-q", "-m", "進了版控"]);
    sh_git(&control, &["update-ref", "refs/foreman/ai-head", "HEAD"]);
    sh_git(
        &control,
        &["update-ref", "refs/foreman/ai-tree", "HEAD^{tree}"],
    );
    d.write(job, "取回過.txt", "一輪\n");
    d.collect(job, 3);
    let kept = d
        .site
        .places
        .work
        .join(format!("j{job}.kept-1700000000000"));
    let copied = std::process::Command::new("cp")
        .arg("-a")
        .args([&d.site.ai(job), &kept])
        .status();
    assert!(copied.unwrap().success());
    std::fs::write(kept.join("舊份的.txt"), "舊").unwrap();
    let tree = sh_git(&control, &["rev-parse", "HEAD^{tree}"]);
    sh_git(
        &control,
        &["update-ref", "refs/foreman/entry/write-1", tree.trim()],
    );
    d.write(job, "新的 檔.txt", "新");
    d.write(job, "src/lib.rs", "pub fn changed() {}\n");
    d.write(job, "keep.ign", "二");
    std::fs::remove_file(d.site.ai(job).join("README.md")).unwrap();
    write_exec(&d.site.ai(job).join("tool.sh"), "#!/bin/sh\n");
}

/// 刪光再放回：分支、記號、每個檔、舊份都一樣，接著取回也過；再跑一次什麼都不動；備份沒被動到。
#[test]
fn everything_comes_back_and_the_job_goes_on() {
    let d = desk("round", 2, 2);
    busy(&d, 1);
    // 第 2 件：交給 AI 解衝突中、沒切在分支上。
    let two = d.site.control(2);
    d.commit(2, "b.txt", "b");
    sh_git(&two, &["update-ref", "refs/foreman/merging", "HEAD"]);
    sh_git(&two, &["checkout", "-q", "--detach"]);
    let from = d.backup();
    let kept = d.site.places.work.join("j1.kept-1700000000000");
    let want = (d.state(1), d.state(2), content(&kept));
    let backup = fingerprint(&from);
    d.lose(&from);

    let (done, said) = d.put(&from);
    assert_eq!((done.back, done.all()), (2, true), "{said}");
    assert!(
        said.contains("第 1 件：抓主分支…\n第 1 件放回去了（分支 foreman/1217-1）\n"),
        "{said}"
    );
    assert!(said.contains("第 2 件放回去了（沒切在分支上）"), "{said}");
    assert!(want == (d.state(1), d.state(2), content(&kept)));
    assert!(backup == fingerprint(&from), "備份被動到");
    let names = [
        "j1",
        "j1",
        "j1.kept-1700000000000",
        "j1.owner",
        "j2",
        "j2",
        "j2.owner",
    ];
    assert_eq!(d.names(), names);

    let (done, said) = d.put(&from);
    assert_eq!((done.back, done.no_need), (0, 2), "{said}");
    assert!(said.contains("第 1 件的資料夾還在，沒動"), "{said}");

    let commits = d.site.commits(1);
    d.collect(1, 9);
    assert_eq!(d.site.commits(1), commits + 1);
    let files = d.site.branch_files(1);
    assert_eq!(files["keep.ign"].1, "二");
    assert_eq!(files["tool.sh"].0, "100755");
    assert!(files.contains_key("新的 檔.txt") && !files.contains_key("README.md"));
    d.collect(1, 10);
    assert_eq!(d.site.commits(1), commits + 1, "同一格多了一個提交");
}

/// 資料檔抄完之後又取回兩輪才打包：程式碼比資料檔新，重做第一輪取回照樣過、內容是最新的。
#[test]
fn code_newer_than_the_database_still_goes_on() {
    let d = desk("newer", 1, 1);
    let from = d.backup();
    for (run, text) in [(3, "一\n"), (4, "二\n")] {
        d.write(1, "a.txt", text);
        d.collect(1, run);
    }
    let out = d.site.dir.join("packing");
    let packed = backup_work::pack(&d.db, &d.db, &out, Limits::default(), &mut |_| {});
    assert_eq!(packed.jobs, [1]);
    change(&from, |note| {
        for name in file_names(1) {
            std::fs::copy(out.join(&name), from.join("unpushed").join(&name)).unwrap();
        }
        rehash(&from, note);
    });
    d.lose(&from);
    assert_eq!(d.put(&from).0.back, 1);
    d.collect(1, 3);
    assert_eq!(d.site.branch_files(1)["a.txt"].1, "二\n");
}

/// 備份時專案的測試正把分支與記號移走：放回後照紀錄還原得了。
#[test]
fn a_job_caught_in_its_tests_can_be_undone() {
    let d = desk("checking", 1, 1);
    let start = sh_git(&d.site.control(1), &["rev-parse", "HEAD"]);
    d.commit(1, "a.txt", "a");
    let control = d.site.control(1);
    let want = marks(&control);
    rerun_mark::write(&control, Some("main")).unwrap();
    sh_git(
        &control,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    sh_git(&control, &["reset", "-q", "--hard", start.trim()]);
    sh_git(&control, &["update-ref", "-d", "refs/foreman/ai-tree"]);
    let from = d.backup();
    d.lose(&from);
    assert_eq!(d.put(&from).0.back, 1);
    assert_ne!(marks(&control), want);
    assert_eq!(rerun_mark::undo(&control), Ok(None));
    assert_eq!(marks(&control), want);
    assert_eq!(std::fs::read(control.join("a.txt")).unwrap(), b"a");
}

/// 還原後收掉的不放，收尾時不會把舊的半成品推回 GitHub；備份時就收掉、還沒收完的照放。
/// 收掉大工作，底下兩層都不放；只收掉一件子工作，大工作照放。
#[test]
fn what_you_closed_after_restoring_stays_closed() {
    let d = desk("closed", 6, 6);
    for job in 1..=6 {
        d.write(job, "半成品.txt", "x");
    }
    // 3 的大工作是 2、4 的是 3；6 的是 5。
    d.sql("UPDATE jobs SET parent_job = id - 1, version = version + 1 WHERE id IN (3, 4, 6);");
    d.drop(1);
    let from = d.backup();
    d.lose(&from);
    d.drop(2);
    d.drop(6);
    let before = sh_git(&d.site.remote, &["for-each-ref"]);
    let (done, said) = d.put(&from);
    assert_eq!(
        (done.back, done.no_need, done.all()),
        (2, 4, true),
        "{said}"
    );
    for want in [
        "第 1 件放回去了",
        "第 2 件你在還原後收掉了，不用放",
        "第 3 件的大工作（第 2 件）你在還原後收掉了，不用放",
        "第 4 件的大工作（第 2 件）你在還原後收掉了，不用放",
        "第 5 件放回去了",
        "第 6 件你在還原後收掉了",
    ] {
        assert!(said.contains(want), "少了「{want}」：{said}");
    }
    let mut order = d.site.gh_order(2, 20, tidy::ACTION, None, &[]);
    order.sets = Vec::new();
    tidy::run(&order, &mut |_| Ok(())).unwrap();
    assert_eq!(sh_git(&d.site.remote, &["for-each-ref"]), before);
}

/// 改備份的 `backup.json`。
fn change(from: &Path, f: impl FnOnce(&mut Note)) {
    let at = from.join("backup.json");
    let mut note: Note = serde_json::from_slice(&std::fs::read(&at).unwrap()).unwrap();
    f(&mut note);
    std::fs::write(at, serde_json::to_vec(&note).unwrap()).unwrap();
}

fn rehash(from: &Path, note: &mut Note) {
    for kept in &mut note.unpushed {
        let [bundle, about] = file_names(kept.job)
            .map(|n| sha(&std::fs::read(from.join("unpushed").join(n)).unwrap()));
        (kept.bundle_sha256, kept.note_sha256) = (bundle, about);
    }
}

/// 改一件的說明檔，指紋跟著對。
fn change_job(from: &Path, job: JobId, f: impl FnOnce(&mut JobNote)) {
    let at = from.join("unpushed").join(&file_names(job)[1]);
    let mut about: JobNote = serde_json::from_slice(&std::fs::read(&at).unwrap()).unwrap();
    f(&mut about);
    std::fs::write(at, serde_json::to_vec(&about).unwrap()).unwrap();
    change(from, |note| rehash(from, note));
}

/// 一件有問題只漏那一件、說得出是哪一種、不留半份，別件照放；可以再試的，修好再跑補得完。
#[test]
fn one_bad_job_only_loses_itself() {
    type Do = fn(&Desk, &Path);
    let rows: &[(&str, Do, &str, Option<Do>)] = &[
        (
            "flip",
            |_, from| {
                let at = from.join("unpushed/j1.bundle");
                let mut bytes = std::fs::read(&at).unwrap();
                *bytes.last_mut().unwrap() ^= 1;
                std::fs::write(at, bytes).unwrap();
            },
            "放不回來，要收掉：備份裡的",
            None,
        ),
        (
            "gone",
            |_, from| change_job(from, 1, |n| n.main_at = Some("1".repeat(40))),
            "放不回來，要收掉：主分支 main 上已經沒有備份那時的那一版",
            None,
        ),
        (
            "owner",
            |d, _| std::fs::remove_file(d.site.places.work.join("j1.owner")).unwrap(),
            "這次沒放成，修好再跑一次：歸屬記號",
            Some(|d, from| {
                let to = d.site.places.work.join("j1.owner");
                std::fs::copy(from.join("talks/j1.owner"), to).unwrap();
            }),
        ),
        (
            "format",
            |_, from| change_job(from, 1, |n| n.format = 99),
            "這次沒放成，修好再跑一次：它的備份格式",
            Some(|_, from| change_job(from, 1, |n| n.format = backup_work::FORMAT)),
        ),
        (
            "half",
            // 做到一半的：說明檔寫的內容不在打包檔裡。
            |_, from| change_job(from, 1, |n| n.ai.as_mut().unwrap().tree = "2".repeat(40)),
            "這次沒放成，修好再跑一次：",
            None,
        ),
        (
            "renamed",
            |d, _| sh_git(&d.site.remote, &["branch", "-m", "main", "trunk"]).clear(),
            "沒有登記的主分支 main（改名或刪掉了）",
            Some(|d, _| {
                let mut p = d.project();
                p.branch = "trunk".to_string();
                d.with(|h| h.set_project(p, By::Cli).unwrap());
            }),
        ),
    ];
    for (name, spoil, want, fix) in rows {
        let d = desk(&format!("bad-{name}"), 2, 2);
        d.write(1, "a.txt", "a");
        // 第 2 件是另一個專案的，遠端也是另一個。
        let other = d.site.dir.join("other.git");
        sh_git(
            &d.site.dir,
            &["clone", "-q", "--bare", "remote.git", "other.git"],
        );
        d.with(|h| {
            let mut p = d.project();
            p.name = "other".to_string();
            p.remote = Some(other.to_str().unwrap().to_string());
            h.set_project(p, By::Cli).unwrap();
        });
        d.sql("UPDATE jobs SET project = 'other', version = version + 1 WHERE id = 2;");
        let from = d.backup();
        let state = d.state(1);
        d.lose(&from);
        spoil(&d, &from);
        let (done, said) = d.put(&from);
        assert_eq!(
            (done.back, done.never + done.not_now),
            (1, 1),
            "{name}：{said}"
        );
        assert!(said.contains(want), "{name} 要有「{want}」：{said}");
        assert!(said.contains("第 2 件放回去了"), "{name}：{said}");
        let left: Vec<String> = d.names();
        assert!(
            !left.iter().any(|n| n.contains("putback")),
            "{name}：{left:?}"
        );
        assert!(
            !d.site.control(1).exists() && !d.site.ai(1).exists(),
            "{name}"
        );
        if let Some(fix) = fix {
            fix(&d, &from);
            let (done, said) = d.put(&from);
            assert_eq!((done.back, done.all()), (1, true), "{name}：{said}");
            assert_eq!(d.state(1).ai, state.ai, "{name}");
        }
    }
}

/// 連不上：兩件同一個遠端只等一次，連得上之後補得完。真的等三次重試，約 25 秒。
#[test]
fn an_unreachable_remote_is_waited_for_once() {
    let d = desk("offline", 2, 2);
    let from = d.backup();
    d.lose(&from);
    d.hide_remote(true);
    let began = Instant::now();
    let (done, said) = d.put(&from);
    assert!(began.elapsed() < Duration::from_secs(45), "等了兩次");
    assert_eq!((done.not_now, done.back), (2, 0), "{said}");
    assert!(
        said.contains("第 1 件這次沒放成，修好再跑一次：連不上"),
        "{said}"
    );
    assert!(said.contains("這件沒再等"), "{said}");
    d.hide_remote(false);
    assert_eq!(d.put(&from).0.back, 2);
}

/// 沒設遠端、你電腦上的 repo 也不見：放不回來，叫你先找 repo。
#[test]
fn no_remote_and_no_repo_cannot_come_back() {
    let d = desk("no-repo", 1, 1);
    let from = d.backup();
    d.lose(&from);
    let mut p = d.project();
    p.remote = None;
    d.with(|h| h.set_project(p, By::Cli).unwrap());
    std::fs::rename(&d.site.user, d.site.dir.join("away")).unwrap();
    let (done, said) = d.put(&from);
    assert_eq!((done.never, done.all()), (1, false), "{said}");
    assert!(said.contains("先把 repo 從別處找回原位再跑"), "{said}");
    std::fs::rename(d.site.dir.join("away"), &d.site.user).unwrap();
    assert_eq!(d.put(&from).0.back, 1);
}

/// 只留到一部分的照樣放回，說得出少了哪一樣；整件沒留到的才放不回來。
#[test]
fn what_was_only_partly_kept_comes_back_and_says_what_is_missing() {
    let d = desk("partly", 4, 4);
    let big = vec![0; 51 * 1024 * 1024];
    std::fs::write(d.site.ai(2).join("big.bin"), &big).unwrap();
    d.commit(1, "a.txt", "a");
    // 上次同步之後 AI 又改的，等一下當成沒留到。
    d.write(1, "還沒交.txt", "x");
    let control = d.site.control(1);
    let snap = foreman::workspace::snapshot(&control, &d.site.ai(1), "HEAD").unwrap();
    foreman::workspace::set_ref(&control, "refs/foreman/ai-tree", &snap.tree).unwrap();
    d.write(1, "還沒交.txt", "y");
    let from = d.backup();
    // 其他三種直接寫進備份的紀錄：怎麼會漏在 tests/backup_work.rs 驗過。
    let left = |job, only: &str, kind: &str| -> LeftOut {
        serde_json::from_value(serde_json::json!({
            "job": job, "kind": kind, "only": only, "bytes": 340 * 1024 * 1024,
            "files": [], "files_all": 0, "detail": ""
        }))
        .unwrap()
    };
    change_job(&from, 1, |n| n.ai = None);
    change_job(&from, 3, |n| {
        let mut bad = n.ai.clone().unwrap();
        bad.name = "j3.kept-../../x".to_string();
        n.kept.push(bad);
    });
    change(&from, |note| {
        note.left_out.push(left(1, "commits", "pending_too_big"));
        note.left_out.push(left(3, "no_old", "changing"));
        note.left_out.push(left(3, "no_entries", "changing"));
        note.left_out.push(left(4, "nothing", "branch_too_big"));
        note.unpushed.retain(|k| k.job != 4);
    });
    assert!(d.site.ai(2).join("big.bin").exists());
    d.lose(&from);
    let (done, said) = d.put(&from);
    assert_eq!((done.back, done.never), (3, 1), "{said}");
    for want in [
        "第 1 件放回去了（分支 foreman/1217-1），但只留到已經存成提交的：AI 還沒交的改動合起來約 340 MB，超過 200 MB\n",
        "第 2 件放回去了（分支 foreman/1217-2），但少留 1 個檔：big.bin 約 60 MB，超過 50 MB\n",
        "第 3 件有一份舊份的名字不對，沒放",
        "第 3 件放回去了（分支 foreman/1217-3），但少留換新前留著的舊份：備份時一直在變\n",
        "第 4 件放不回來，要收掉：工作分支上的改動約 340 MB，超過 200 MB，備份時就沒留\n",
        "放回還沒推的改動：放回 3 件、不用放 0 件、放不回來 1 件、這次沒放成 0 件\n",
    ] {
        assert!(said.contains(want), "少了「{want}」：{said}");
    }
    // 沒留到 AI 那份的：照上次同步的樣子（不是分支現在的），之後取回不會多出假的改動。
    let ai = std::fs::read_to_string(d.site.ai(1).join("還沒交.txt")).unwrap();
    assert_eq!(ai, "x");
}

/// 只剩 AI 那份、而且比備份新：改名留著，內容都在；空的那種（派工前先建的）直接用掉。
#[test]
fn a_newer_ai_folder_is_kept_aside() {
    let d = desk("newer-ai", 2, 2);
    d.write(1, "a.txt", "備份時");
    let from = d.backup();
    d.write(1, "a.txt", "之後");
    let newer = content(&d.site.ai(1));
    std::fs::remove_dir_all(&d.site.places.repos).unwrap();
    std::fs::remove_dir_all(d.site.ai(2)).unwrap();
    std::fs::create_dir(d.site.ai(2)).unwrap();
    let (done, said) = d.put(&from);
    assert_eq!(done.back, 2, "{said}");
    assert!(said.contains("第 1 件原本的 AI 資料夾改名留在"), "{said}");
    assert!(!said.contains("第 2 件原本"), "{said}");
    let names = d.names();
    let kept = names.iter().find(|n| n.starts_with("j1.kept-")).unwrap();
    assert_eq!(content(&d.site.places.work.join(kept)), newer);
    assert_eq!(
        std::fs::read(d.site.ai(1).join("a.txt")).unwrap(),
        "備份時".as_bytes()
    );
}

/// 備份途中才新開的不擋別件；備份時列不出有哪些工作的，說一聲、不算放好。
#[test]
fn jobs_the_backup_could_not_know_do_not_block_others() {
    let d = desk("unknown", 1, 1);
    let from = d.backup();
    d.lose(&from);
    change(&from, |note| note.repos.push("j9".to_string()));
    let (done, said) = d.put(&from);
    assert_eq!(
        (done.back, done.no_need, done.all()),
        (1, 1, true),
        "{said}"
    );
    assert!(said.contains("第 9 件備份途中才新開"), "{said}");

    change(&from, |note| note.unlisted = Some("讀不到".to_string()));
    let (done, said) = d.put(&from);
    assert!(
        !done.all() && said.contains("這份沒有東西可放（讀不到）"),
        "{said}"
    );
}

/// 資料檔對不上這份備份：說得出是哪一種，一個檔都不寫。
#[test]
fn a_database_from_elsewhere_stops_before_writing_anything() {
    let start = |d: &Desk, job| d.with(|h| drop(bring_in_and_start(h, job)));
    let open_new = |d: &Desk| {
        d.with(|h| {
            h.open_job(new_job("新")).unwrap();
        })
    };

    let d = desk("not-a-backup", 1, 1);
    assert!(d.refused(&d.site.dir).contains("不是一份備份"));
    let from = d.backup();
    let lock = Writer::open(&d.db, clock()).unwrap();
    assert!(d.refused(&from).contains("控制程式還開著"));
    drop(lock);

    // 換回之後控制程式開過：第 2 件往前走了一格（備份時還沒開程式碼資料夾）。
    let d = desk("moved", 2, 1);
    let old = d.backup();
    d.lose(&old);
    start(&d, 2);
    let why = d.refused(&old);
    assert!(why.contains("第 2 件的進度跟這份備份不一樣"), "{why}");

    // 用了較舊的備份：舊的都結束了，又多了新的。
    let d = desk("older", 1, 1);
    let old = d.backup();
    d.drop(1);
    open_new(&d);
    d.open(2);
    let new = d.backup_with(Limits::default(), 5);
    d.lose(&new);
    let why = d.refused(&old);
    assert!(why.contains("第 2 件不在這份備份裡"), "{why}");
    // 換回之後自己新開的，收掉就能放。
    d.swap_db(&old);
    open_new(&d);
    assert!(d.refused(&old).contains("先收掉它再跑"));
    d.drop(2);
    assert_eq!(d.put(&old).0.back, 1);

    // 別套的：編號一樣、建立時間不同。
    let d = desk("other-set", 1, 1);
    let from = d.backup();
    d.lose(&from);
    std::fs::remove_file(&d.db).unwrap();
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(beside(&d.db, suffix));
    }
    let w = Writer::open(&d.db, Box::new(|| NOW + 1)).unwrap();
    w.handle().open_job(new_job("別的")).unwrap();
    drop(w);
    assert!(d.refused(&from).contains("不是從這份備份換回來的"));
}

/// 改專案登記會自己多開一件查專案的：不擋。
#[test]
fn a_project_check_opened_meanwhile_does_not_block() {
    let d = desk("probe", 1, 1);
    let from = d.backup();
    d.lose(&from);
    d.with(|h| {
        let mut job = new_job("查專案");
        let table = store_common::WALK.replace("name = \"walk\"", "name = \"project-check\"");
        job.snapshot = snapshot_of(&table, "查");
        job.given = BTreeMap::from([("ui".to_string(), foreman_core::table::Value::Bool(false))]);
        h.open_job(job).unwrap();
    });
    assert_eq!(d.put(&from).0.back, 1);
}

/// 備份是較舊的結構，升級途中有一號會把每件的 `version` 加一：照樣對得上。
#[test]
fn a_backup_with_an_older_structure_still_matches() {
    let d = desk("old-structure", 1, 1);
    d.write(1, "a.txt", "a");
    let from = d.backup();
    let old = from.join("foreman.db");
    std::fs::remove_file(&old).unwrap();
    let mut conn = Connection::open(&old).unwrap();
    schema::migrate(&mut conn, &schema::steps()[..3]).unwrap();
    let snap = store_common::demo_snapshot("做一件事");
    conn.execute(
        "INSERT INTO snapshots (fingerprint, body, created_at) VALUES (?1, ?2, ?3)",
        params![snap.fingerprint, snap.body.as_bytes(), NOW],
    )
    .unwrap();
    let state: String = Connection::open(&d.db)
        .unwrap()
        .query_row("SELECT state FROM jobs", [], |r| r.get(0))
        .unwrap();
    conn.execute(
        "INSERT INTO jobs (version, project, title, fingerprint, state, created_at, updated_at) \
         VALUES (1, 'foreman', '一', ?1, ?2, ?3, ?3)",
        params![snap.fingerprint, state, NOW],
    )
    .unwrap();
    drop(conn);
    let backup = fingerprint(&from);
    d.lose(&from);
    let version = |db: &Path| -> i64 {
        let conn = Connection::open(db).unwrap();
        conn.query_row("SELECT version FROM jobs", [], |r| r.get(0))
            .unwrap()
    };
    assert!(version(&d.db) > 1, "升級沒有加 version，這支就驗不到東西");
    d.with(|h| h.set_project(d.project(), By::Cli).unwrap());
    assert_eq!(d.put(&from).0.back, 1);
    assert!(backup == fingerprint(&from), "備份被動到");
}

/// 在每一個換名步驟被砍、再跑一次：結果跟沒被砍一樣，AI 的改動在正式那份；多出來的只有改名留著的。
#[test]
fn killed_at_any_step_the_next_run_finishes_the_same() {
    let d = desk("killed", 1, 1);
    busy(&d, 1);
    rerun_mark::write(&d.site.control(1), Some("main")).unwrap();
    let from = d.backup();
    let want = d.state(1);
    let mut steps = 0;
    for k in 1.. {
        d.lose(&from);
        // 放資料夾的地方本來就有比備份新的 AI 那份。
        d.write(1, "更新的.txt", "x");
        let mut n = 0;
        let (got, said) = d.put_with(&from, &mut |_, at| {
            n += 1;
            if n == k { Err(at.to_string()) } else { Ok(()) }
        });
        if n < k {
            assert!(got.unwrap().all());
            break;
        }
        steps += 1;
        assert!(matches!(got, Err(Refused::NotMade(_))), "{got:?}");
        let (done, again) = d.put(&from);
        assert!(done.all(), "第 {k} 步：{said}{again}");
        assert_eq!(d.state(1), want, "第 {k} 步");
        assert!(rerun_mark::has_note(&d.site.control(1)), "第 {k} 步");
        let names = d.names();
        assert!(!names.iter().any(|n| n.contains("putback")), "{names:?}");
        let newer = (names.iter().filter(|n| n.starts_with("j1.kept-")))
            .any(|n| d.site.places.work.join(n).join("更新的.txt").exists());
        assert!(newer, "第 {k} 步：比備份新的那份不見了 {names:?}");
        assert!(names.contains(&"j1.kept-1700000000000".to_string()));
    }
    assert_eq!(steps, 6);
    // 放好之後照常接著做。
    let order = d.site.order(1, 9, "collect-changes");
    assert_passed(act_with(&order, &mut |_| Ok(())).unwrap());
}

/// 主分支上沒有備份那時的那一版，但修得好的兩種：登記成別條、沒設遠端而你的 repo 還沒更新。不能叫人收掉。
#[test]
fn a_main_branch_that_can_be_fixed_is_not_given_up() {
    let d = desk("behind", 1, 0);
    sh_git(&d.site.user, &["branch", "old"]);
    sh_git(&d.site.user, &["push", "-q", "origin", "old"]);
    sh_git(
        &d.site.user,
        &["commit", "-q", "--allow-empty", "-m", "新的"],
    );
    sh_git(&d.site.user, &["push", "-q", "origin", "main"]);
    d.open(1);
    let from = d.backup();
    d.lose(&from);
    let set = |p: Project| d.with(|h| h.set_project(p, By::Cli).unwrap());
    let mut wrong = d.project();
    wrong.branch = "old".to_string();
    set(wrong);
    let (done, said) = d.put(&from);
    assert_eq!((done.not_now, done.never), (1, 0), "{said}");
    assert!(said.contains("看是不是登記錯了"), "{said}");

    let mut local = d.project();
    local.remote = None;
    set(local);
    sh_git(&d.site.user, &["reset", "-q", "--hard", "HEAD~1"]);
    let (done, said) = d.put(&from);
    assert_eq!((done.not_now, done.never), (1, 0), "{said}");
    assert!(said.contains("先把它更新到那之後"), "{said}");
    sh_git(&d.site.user, &["merge", "-q", "--ff-only", "origin/main"]);
    assert_eq!(d.put(&from).0.back, 1);
}

/// 放到一半備份那顆硬碟被拔掉：後面的件是這次沒放成，不是壞了。
#[test]
fn a_backup_disk_that_goes_away_is_not_a_broken_job() {
    let d = desk("unplugged", 2, 2);
    let from = d.backup();
    d.lose(&from);
    let away = d.site.dir.join("unplugged");
    let (got, said) = d.put_with(&from, &mut |_, at| {
        if at == "control" {
            std::fs::rename(&from, &away).unwrap();
        }
        Ok(())
    });
    let done = got.unwrap();
    assert_eq!((done.back, done.not_now, done.never), (1, 1, 0), "{said}");
    assert!(said.contains("那顆硬碟可能沒接上"), "{said}");
    std::fs::rename(&away, &from).unwrap();
    assert!(d.put(&from).0.all());
}

/// 備份時就收掉、還沒收尾完的：沒留到的不叫人再收一次；留到的照放，之後收掉它的大工作也一樣。
#[test]
fn jobs_closed_before_the_backup_never_ask_to_be_closed() {
    let d = desk("closed-before", 3, 3);
    d.sql("UPDATE jobs SET parent_job = 2, version = version + 1 WHERE id = 3;");
    d.drop(1);
    d.drop(3);
    let from = d.backup();
    change(&from, |note| note.unpushed.retain(|k| k.job != 1));
    d.lose(&from);
    d.drop(2);
    let (done, said) = d.put(&from);
    assert_eq!(
        (done.back, done.no_need, done.all()),
        (1, 2, true),
        "{said}"
    );
    assert!(said.contains("第 1 件備份時就已經結束了，不用收"), "{said}");
    assert!(said.contains("第 3 件放回去了"), "{said}");

    // 留到了、打包檔卻壞了的也一樣。
    std::fs::remove_dir_all(d.site.control(3)).unwrap();
    std::fs::remove_file(from.join("unpushed/j3.bundle")).unwrap();
    let (done, said) = d.put(&from);
    assert_eq!((done.never, done.all()), (0, true), "{said}");
    assert!(said.contains("第 3 件備份時就已經結束了，不用收"), "{said}");
    let third = said.lines().find(|l| l.starts_with("第 3 件")).unwrap();
    assert!(third.contains("開控制程式之前先試前一份備份"), "{said}");
    assert!(!third.contains("收掉"), "{said}");
}

/// 沒設遠端、repo 也不見，備份時就收掉的：說怎麼救，不叫人收；找回 repo 就放得回來。
#[test]
fn a_closed_job_without_its_repo_says_how_to_save_it() {
    let d = desk("closed-no-repo", 1, 1);
    d.drop(1);
    let mut p = d.project();
    p.remote = None;
    d.with(|h| h.set_project(p, By::Cli).unwrap());
    let from = d.backup();
    d.lose(&from);
    let away = d.site.dir.join("away");
    std::fs::rename(&d.site.user, &away).unwrap();
    let (done, said) = d.put(&from);
    assert_eq!((done.no_need, done.all()), (1, true), "{said}");
    assert!(
        said.contains("開控制程式之前先把 repo 從別處找回原位"),
        "{said}"
    );
    assert!(!said.contains("收掉"), "{said}");
    std::fs::rename(&away, &d.site.user).unwrap();
    assert_eq!(d.put(&from).0.back, 1);
}

/// 舊的測試前紀錄不留給新的那份；AI 那份是捷徑就不動它。
#[test]
fn stale_notes_go_and_links_are_left_alone() {
    let d = desk("stale", 2, 2);
    let from = d.backup();
    d.lose(&from);
    std::fs::create_dir(&d.site.places.repos).unwrap();
    std::fs::write(rerun_mark::note_of(&d.site.control(1)), "舊的").unwrap();
    std::os::unix::fs::symlink(&d.site.user, d.site.ai(2)).unwrap();
    let (done, said) = d.put(&from);
    assert_eq!((done.back, done.not_now), (1, 1), "{said}");
    assert!(!rerun_mark::has_note(&d.site.control(1)));
    assert!(said.contains("變成捷徑了"), "{said}");
    assert!(d.site.ai(2).is_symlink() && !d.site.control(2).exists());
}

/// 兩個路徑都給相對的也放得回，不會建到別處。真的在那裡跑指令：換工作位置會影響別支測試。
#[test]
fn relative_paths_work() {
    let d = desk("relative", 1, 1);
    let from = d.backup();
    d.lose(&from);
    let name = from.strip_prefix(&d.site.dir).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["backup", "put-back", "--db", "db", "--from"])
        .arg(name)
        .current_dir(&d.site.dir)
        .env("HOME", &d.site.dir)
        .env("FOREMAN_TEST_AS", "editor")
        .output()
        .unwrap();
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    assert_eq!(out.status.code(), Some(0), "{said}");
    assert!(said.contains("第 1 件放回去了"), "{said}");
    assert_eq!(d.names(), ["j1", "j1", "j1.owner"]);
}

/// 中間那層備份前就收掉：最底層照放，跟最上層後來收掉無關。
#[test]
fn looking_up_stops_at_what_was_already_closed() {
    let d = desk("three-levels", 3, 3);
    d.sql("UPDATE jobs SET parent_job = id - 1, version = version + 1 WHERE id IN (2, 3);");
    d.drop(2);
    let from = d.backup();
    d.lose(&from);
    d.drop(1);
    let (done, said) = d.put(&from);
    assert_eq!((done.back, done.no_need), (2, 1), "{said}");
    assert!(said.contains("第 1 件你在還原後收掉了"), "{said}");
}

/// 登記的遠端跟備份那時不同、又比較舊：改回去就放得回來，不能叫人收掉。
#[test]
fn a_different_remote_is_not_given_up() {
    let d = desk("other-remote", 1, 0);
    sh_git(
        &d.site.dir,
        &["clone", "-q", "--bare", "remote.git", "older.git"],
    );
    sh_git(
        &d.site.user,
        &["commit", "-q", "--allow-empty", "-m", "新的"],
    );
    sh_git(&d.site.user, &["push", "-q", "origin", "main"]);
    d.open(1);
    let from = d.backup();
    d.lose(&from);
    let mut older = d.project();
    older.remote = Some(d.site.dir.join("older.git").to_str().unwrap().to_string());
    d.with(|h| h.set_project(older, By::Cli).unwrap());
    let (done, said) = d.put(&from);
    assert_eq!((done.not_now, done.never), (1, 0), "{said}");
    assert!(said.contains("登記的遠端跟備份那時不同"), "{said}");
    d.with(|h| h.set_project(d.project(), By::Cli).unwrap());
    assert_eq!(d.put(&from).0.back, 1);
}

/// 問得到分支卻抓不下來：不說連不上，同一個遠端的別件照試，修好補得完。
#[test]
fn a_failed_fetch_does_not_skip_the_others() {
    let d = desk("fetch-fails", 2, 2);
    let from = d.backup();
    d.lose(&from);
    let (objects, away) = (d.site.remote.join("objects"), d.site.dir.join("objects"));
    std::fs::rename(&objects, &away).unwrap();
    for dir in ["pack", "info"] {
        std::fs::create_dir_all(objects.join(dir)).unwrap();
    }
    let (done, said) = d.put(&from);
    assert_eq!(done.not_now, 2, "{said}");
    assert_eq!(said.matches("主分支抓不下來").count(), 2, "{said}");
    std::fs::remove_dir_all(&objects).unwrap();
    std::fs::rename(&away, &objects).unwrap();
    assert_eq!(d.put(&from).0.back, 2);
}

/// 上面那件的編號比較大（先開的工作收進後開的統籌工作）照樣找得到；用手改成一圈的資料檔也走得完，當成沒有收掉。
#[test]
fn looking_up_does_not_need_smaller_numbers_above() {
    let d = desk("parent-later", 4, 4);
    d.sql("UPDATE jobs SET parent_job = 2, version = version + 1 WHERE id = 1;");
    d.sql("UPDATE jobs SET parent_job = 7 - id, version = version + 1 WHERE id IN (3, 4);");
    let from = d.backup();
    d.lose(&from);
    d.drop(2);
    let (done, said) = d.put(&from);
    assert_eq!((done.back, done.no_need), (2, 2), "{said}");
    assert!(
        said.contains("第 1 件的大工作（第 2 件）你在還原後收掉了"),
        "{said}"
    );
}
