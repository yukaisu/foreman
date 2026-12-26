//! 備份留下還沒推的改動（`backup_work::pack`）：刪掉兩份資料夾，只用打包檔與遠端的主分支拼得回來；壞一件只漏那一件，寫得出原因。
//!
//! 邊界：真的 git、真的資料夾（`workspace_common::site`）、真的資料檔（當成副本直接傳）；遠端是同一台機器上的空 repo。
//! 「備份途中控制程式動了」用 `pack_with` 的 `between` 演。放進備份資料夾那段在 `tests/backup.rs`，提醒什麼時候亮在 `tests/backup_daily.rs`。
//! 拿掉會紅的：再讀一次比對（記號、清單鎖、資料夾編號各一支）、只留提交的退路、
//! 收整組（`a_deadline_takes_down_what_git_started`）、滿了就不再收、已經在 GitHub 的判斷。
//! 拿掉不會紅的：指到內容的記號先包成提交（現在一定另有一顆提交，git 自己就認得出哪些主分支有）、開頭先看鎖（後面那次比對也擋得到）、
//! 做完再看一次過了時間沒有（要 git 剛好在讀記號那一刻卡住又回「沒有」，造不出來）。
//! 保護不到：真的硬碟滿；真的跟正在跑的控制程式搶（只演幾個時間點）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod workspace_common;

use foreman::backup_work::{
    JobNote, Kind, LeftOut, Limits, OnGithub, Only, Packed, alert, file_names, pack, pack_with,
};
use foreman::engine::program::workspace::rerun_mark;
use foreman::store::writer::Writer;
use foreman::store::{By, JobId};
use foreman::workspace::git::{Git, STUCK, until};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use store_common::{clock, new_job};
use workspace_common::{Site, fingerprint, sh_git, site};

const MB: u64 = 1024 * 1024;

struct Desk {
    site: Site,
    db: PathBuf,
    out: PathBuf,
}

/// `jobs` 件工作的資料檔，專案登記好；開到第 `open` 件的資料夾與分支。
fn desk(name: &str, jobs: usize, open: JobId) -> Desk {
    let site = site(&format!("backup-work-{name}"));
    let d = Desk {
        db: site.dir.join("db"),
        out: site.dir.join("packing"),
        site,
    };
    let w = Writer::open(&d.db, clock()).unwrap();
    for _ in 0..jobs {
        w.handle().open_job(new_job("一")).unwrap();
    }
    let mut project = d.site.project();
    project.name = "foreman".to_string();
    w.handle().set_project(project, By::Cli).unwrap();
    drop(w);
    for job in 1..=open {
        d.site.opened(job);
    }
    d
}

impl Desk {
    fn pack(&self, limits: Limits) -> Packed {
        self.pack_with(limits, &mut |_| {})
    }

    fn pack_with(&self, limits: Limits, between: &mut dyn FnMut(JobId)) -> Packed {
        let mut say = |line: &str| panic!("不該說話：{line}");
        pack_with(&self.db, &self.db, &self.out, limits, &mut say, between)
    }

    fn write(&self, job: JobId, name: &str, bytes: &[u8]) {
        let at = self.site.ai(job).join(name);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, bytes).unwrap();
    }

    /// 控制程式那份多一顆提交，AI 那份不動。
    fn commit(&self, job: JobId, name: &str, bytes: &[u8]) {
        let control = self.site.control(job);
        std::fs::write(control.join(name), bytes).unwrap();
        sh_git(&control, &["add", "-A"]);
        sh_git(&control, &["commit", "-q", "-m", name]);
    }

    fn note(&self, job: JobId) -> JobNote {
        let text = std::fs::read(self.out.join(&file_names(job)[1])).unwrap();
        serde_json::from_slice(&text).unwrap()
    }

    fn bundle_size(&self, job: JobId) -> u64 {
        let at = self.out.join(&file_names(job)[0]);
        at.metadata().unwrap().len()
    }

    /// 照 `backup_work.rs` 檔頭〈怎麼放回去〉拼一份控制程式那份，回它在哪與說明檔。
    fn rebuild(&self, job: JobId) -> (PathBuf, JobNote) {
        let note = self.note(job);
        let at = self.site.dir.join(format!("rebuilt-{job}"));
        std::fs::create_dir(&at).unwrap();
        sh_git(&at, &["init", "-q"]);
        let main = format!("refs/heads/{0}:refs/remotes/origin/{0}", note.main);
        let remote = self.site.remote.to_str().unwrap();
        sh_git(&at, &["fetch", "-q", remote, &main]);
        let bundle = self.out.join(&file_names(job)[0]);
        let bundle = bundle.to_str().unwrap();
        sh_git(&at, &["fetch", "-q", bundle, "refs/*:refs/unpacked/*"]);
        for r in &note.refs {
            sh_git(&at, &["update-ref", &r.name, &r.id]);
        }
        match &note.branch {
            Some(b) => sh_git(&at, &["symbolic-ref", "HEAD", b]),
            None => sh_git(&at, &["update-ref", "--no-deref", "HEAD", &note.head]),
        };
        sh_git(&at, &["reset", "-q", "--hard", &note.head]);
        (at, note)
    }

    /// 把一份內容倒進空的資料夾，回裡面每個檔。
    fn pour(&self, from: &Path, tree: &str, name: &str) -> BTreeMap<String, String> {
        let to = self.site.dir.join(name);
        std::fs::create_dir(&to).unwrap();
        let work = format!("--work-tree={}", to.display());
        sh_git(from, &[&work, "read-tree", "--empty"]);
        sh_git(from, &[&work, "read-tree", "-u", "--reset", tree]);
        content(&to)
    }
}

/// 資料夾裡 git 管得到的每一項（不含 `.git`、`target`）。權限 git 只記能不能執行，只比那一點。
fn content(dir: &Path) -> BTreeMap<String, String> {
    let mut all = fingerprint(dir);
    all.retain(|p, _| ![".git", "target"].contains(&p.split('/').next().unwrap()));
    for what in all.values_mut() {
        if let Some((mode, hash)) = what.strip_prefix("檔 ").and_then(|w| w.split_once(' ')) {
            let run = u32::from_str_radix(mode, 8).unwrap() & 0o100 != 0;
            *what = format!("{run} {hash}");
        }
    }
    all
}

fn marks(control: &Path) -> String {
    let all = [
        "for-each-ref",
        "refs/heads",
        "refs/foreman",
        "refs/remotes/origin/main",
    ];
    sh_git(control, &all) + &sh_git(control, &["symbolic-ref", "HEAD"])
}

/// 壓不小的內容。
fn noise(len: u64) -> Vec<u8> {
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let next = |_| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x.to_le_bytes()[3]
    };
    (0..len).map(next).collect()
}

fn small(job_max: u64) -> Limits {
    Limits {
        job_max,
        ..Limits::default()
    }
}

/// 沒留到的：（哪件, 為什麼, 漏了多少）。
fn left(packed: &Packed) -> Vec<(JobId, Kind, Only)> {
    let one = |l: &LeftOut| (l.job, l.kind, l.only);
    packed.left_out.iter().map(one).collect()
}

/// 提交、記號、AI 改了沒存的、舊份都拼得回來；沒改到的大檔不在裡面；兩份資料夾一個檔都沒被動到。
#[test]
fn everything_comes_back_from_the_bundle_and_main() {
    let d = desk("round", 1, 0);
    std::fs::write(d.site.user.join("big.bin"), noise(3 * MB)).unwrap();
    sh_git(&d.site.user, &["add", "-A"]);
    sh_git(&d.site.user, &["commit", "-q", "-m", "大檔"]);
    sh_git(&d.site.user, &["push", "-q", "origin", "main"]);
    d.site.opened(1);
    let (ai, control) = (d.site.ai(1), d.site.control(1));
    // 換新前改名留著的舊份：裡面有自己的改動。
    let kept = d.site.places.work.join("j1.kept-1700000000000");
    let copied = std::process::Command::new("cp")
        .arg("-a")
        .args([&ai, &kept])
        .status();
    assert!(copied.unwrap().success());
    std::fs::write(kept.join("舊份的.txt"), "舊").unwrap();
    d.commit(1, "存成提交的.txt", "提交".as_bytes());
    let head = sh_git(&control, &["rev-parse", "HEAD"]);
    let tree = sh_git(&control, &["rev-parse", "HEAD^{tree}"]);
    sh_git(
        &control,
        &["update-ref", "refs/foreman/entry/write-1", tree.trim()],
    );
    sh_git(
        &control,
        &["update-ref", "refs/foreman/merging", head.trim()],
    );
    std::fs::write(control.join(".git/foreman-rerun"), "foreman/x\n一\n二\n").unwrap();
    d.write(1, "新的 檔.txt", "新".as_bytes());
    d.write(1, "src/lib.rs", b"pub fn changed() {}\n");
    d.write(1, "target/out", b"ignored");
    std::fs::remove_file(ai.join("README.md")).unwrap();
    workspace_common::write_exec(&ai.join("tool.sh"), "#!/bin/sh\n");
    // 工人正在用控制程式那份：清單鎖在也不受影響。
    std::fs::write(control.join(".git/index.lock"), "").unwrap();

    let before = (fingerprint(&control), fingerprint(&ai), fingerprint(&kept));
    let packed = d.pack(Limits::default());
    let after = (fingerprint(&control), fingerprint(&ai), fingerprint(&kept));
    assert!(before == after, "備份動到了工作的資料夾");
    assert_eq!((left(&packed), &packed.jobs[..]), (vec![], &[1][..]));
    assert!(d.bundle_size(1) < 100 * 1024, "{}", d.bundle_size(1));
    let names = std::fs::read_dir(&d.out).unwrap().count();
    assert_eq!(names, 2, "替身沒清掉");

    let want = (marks(&control), content(&ai), content(&kept));
    for dir in [&control, &ai, &kept] {
        std::fs::remove_dir_all(dir).unwrap();
    }
    let (at, note) = d.rebuild(1);
    let now = note.ai.unwrap();
    let old = &note.kept[0];
    assert_eq!(marks(&at), want.0);
    assert_eq!(d.pour(&at, &now.tree, "ai"), want.1);
    assert_eq!(d.pour(&at, &old.tree, "kept"), want.2);
    assert_eq!(
        (now.name.as_str(), old.name.as_str()),
        ("j1", "j1.kept-1700000000000")
    );
    assert_eq!(note.rerun.as_deref(), Some("foreman/x\n一\n二\n"));
    assert_eq!(note.user_email.as_deref(), Some("me@example.com"));
    assert!(note.exclude.unwrap().contains(".foreman-main-"));
    assert!(want.1.contains_key("新的 檔.txt") && !want.1.contains_key("README.md"));
}

/// 專案的測試跑到一半、把分支與記號（連主分支那個）移走時備份：放回去之後照紀錄還原得了，還沒推的提交都在。
/// 第 2 件連 HEAD 都指不到提交。
#[test]
fn a_backup_taken_while_tests_move_things_still_restores() {
    let d = desk("checking", 2, 2);
    let mut want = Vec::new();
    for job in [1, 2] {
        let control = d.site.control(job);
        let git = |args: &[&str]| sh_git(&control, args);
        let start = git(&["rev-parse", "HEAD"]);
        // 被忽略、但進了版控的檔，AI 那份也有。
        for dir in [&control, &d.site.ai(job)] {
            std::fs::create_dir_all(dir.join("target")).unwrap();
            std::fs::write(dir.join("target/keep.txt"), "keep").unwrap();
        }
        git(&["add", "-f", "target/keep.txt"]);
        d.commit(job, "還沒推.txt", b"mine");
        // 只有記號指得到的內容。
        d.write(job, "取回過.txt", b"seen");
        let snap = foreman::workspace::snapshot(&control, &d.site.ai(job), "HEAD").unwrap();
        foreman::workspace::set_ref(&control, "refs/foreman/ai-tree", &snap.tree).unwrap();
        want.push(marks(&control));
        rerun_mark::write(&control, Some("main")).unwrap();

        // 測試把主分支記號移到還沒推的那顆，分支退回起點，記號刪掉。
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        git(&["reset", "-q", "--hard", start.trim()]);
        git(&["update-ref", "-d", "refs/foreman/ai-tree"]);
        if job == 2 {
            let branch = git(&["symbolic-ref", "HEAD"]);
            git(&["checkout", "-q", "--orphan", "tmp"]);
            git(&["update-ref", "-d", branch.trim()]);
        }
    }
    let packed = d.pack(Limits::default());
    assert_eq!((left(&packed), &packed.jobs[..]), (vec![], &[1, 2][..]));

    for (job, want) in [1, 2].into_iter().zip(want) {
        std::fs::remove_dir_all(d.site.control(job)).unwrap();
        let (at, note) = d.rebuild(job);
        std::fs::write(rerun_mark::note_of(&at), note.checking.unwrap()).unwrap();
        assert_eq!(rerun_mark::undo(&at), Ok(None));
        assert_eq!(marks(&at), want);
        assert_eq!(std::fs::read(at.join("還沒推.txt")).unwrap(), b"mine");
        let keep = format!("{}:target/keep.txt", note.ai.unwrap().tree);
        assert_eq!(sh_git(&at, &["cat-file", "-p", &keep]), "keep");
    }
}

/// 被忽略、但進了版控的檔要靠起點認得出來：測試把記號移到舊內容、刪掉時照紀錄，紀錄過期（又取回過一次）時照現在的記號。
#[test]
fn ignored_files_in_git_are_kept_whichever_mark_is_right() {
    const KEEP: [&str; 2] = ["keep.ign", "target/keep.txt"];
    let d = desk("start", 6, 6);
    for job in [1, 2, 3, 4, 5, 6] {
        let control = d.site.control(job);
        let git = |args: &[&str]| sh_git(&control, args);
        let info = control.join(".git/info/exclude");
        let ignore = std::fs::read_to_string(&info).unwrap() + "*.ign\ntarget/\n";
        std::fs::write(&info, ignore).unwrap();
        // 一個是檔名被忽略，一個是整個資料夾被忽略：後面那種點名交給 `git add -A` 會回結束碼 1。
        std::fs::create_dir_all(control.join("target")).unwrap();
        for name in KEEP {
            d.write(job, name, b"AI");
            std::fs::write(control.join(name), "old").unwrap();
            git(&["add", "-f", name]);
        }
        // HEAD 裡不留這兩個檔：起點挑錯時才看得出來。
        let not_in_head = || git(&["rm", "-q", "--cached", KEEP[0], KEEP[1]]);
        let new = git(&["write-tree"]);
        let old = git(&["rev-parse", "HEAD^{tree}"]);
        let ai_tree = |tree: &str| git(&["update-ref", "refs/foreman/ai-tree", tree.trim()]);
        if job == 1 {
            ai_tree(&new);
            rerun_mark::write(&control, Some("main")).unwrap();
            ai_tree(&old);
        } else if job == 3 {
            // 測試把記號全刪了。
            ai_tree(&new);
            rerun_mark::write(&control, Some("main")).unwrap();
            git(&["update-ref", "-d", "refs/foreman/ai-tree"]);
            git(&["update-ref", "-d", "refs/foreman/ai-head"]);
        } else if job == 4 {
            // 測試沒在跑，沒有紀錄：照現在的記號。
            ai_tree(&new);
            not_in_head();
        } else if job == 5 {
            // 測試刪掉「內容」那個記號、把「上次取回到哪」移走。
            ai_tree(&new);
            rerun_mark::write(&control, Some("main")).unwrap();
            not_in_head();
            git(&["commit", "-q", "--allow-empty", "-m", "別顆"]);
            git(&["update-ref", "-d", "refs/foreman/ai-tree"]);
            git(&["update-ref", "refs/foreman/ai-head", "HEAD"]);
        } else if job == 6 {
            // 測試把「內容」那個記號移到舊的、「上次取回到哪」變成捷徑。
            ai_tree(&new);
            rerun_mark::write(&control, Some("main")).unwrap();
            not_in_head();
            git(&["commit", "-q", "--allow-empty", "-m", "別顆"]);
            ai_tree(&old);
            let to = git(&["symbolic-ref", "HEAD"]);
            git(&["symbolic-ref", "refs/foreman/ai-head", to.trim()]);
        } else {
            ai_tree(&old);
            rerun_mark::write(&control, Some("main")).unwrap();
            not_in_head();
            git(&["commit", "-q", "--allow-empty", "-m", "又一輪"]);
            git(&["update-ref", "refs/foreman/ai-head", "HEAD"]);
            ai_tree(&new);
        }
    }
    let packed = d.pack(Limits::default());
    assert_eq!(
        (left(&packed), &packed.jobs[..]),
        (vec![], &[1, 2, 3, 4, 5, 6][..])
    );
    for job in [1, 2, 3, 4, 5, 6] {
        let (at, note) = d.rebuild(job);
        let tree = note.ai.unwrap().tree;
        for name in KEEP {
            let keep = format!("{tree}:{name}");
            let got = sh_git(&at, &["cat-file", "-p", &keep]);
            assert_eq!(got, "AI", "第 {job} 件的 {name}");
        }
    }
}

/// 太大、測試正在跑：看起來全推過也不算在 GitHub 上。測試可能把遠端的工作分支那個記號移到還沒推的那顆。
#[test]
fn what_tests_moved_is_not_taken_as_pushed() {
    let d = desk("checking-pushed", 1, 1);
    let control = d.site.control(1);
    let git = |args: &[&str]| sh_git(&control, args);
    d.commit(1, "a.txt", b"a");
    d.write(1, "a.txt", b"a");
    git(&["update-ref", "refs/foreman/ai-tree", "HEAD^{tree}"]);
    rerun_mark::write(&control, Some("main")).unwrap();
    let branch = git(&["symbolic-ref", "--short", "HEAD"]);
    let pushed = format!("refs/remotes/origin/{}", branch.trim());
    git(&["update-ref", &pushed, "HEAD"]);
    let packed = d.pack(small(0));
    assert_eq!(left(&packed), [(1, Kind::BranchTooBig, Only::Nothing)]);

    // 跑完、紀錄收掉之後照平常的認。
    std::fs::remove_file(rerun_mark::note_of(&control)).unwrap();
    let packed = d.pack(small(0));
    assert_eq!((left(&packed), packed.on_github.len()), (vec![], 1));
}

/// 打包途中記號動了：重做，留下的是新的；每次都動就說一直在變，不留半新半舊的。
#[test]
fn marks_that_move_while_packing_are_read_again() {
    let d = desk("moving", 1, 1);
    let mut n = 0;
    let packed = d.pack_with(Limits::default(), &mut |_| {
        n += 1;
        if n == 1 {
            d.commit(1, "途中.txt", b"x");
        }
    });
    let head = sh_git(&d.site.control(1), &["rev-parse", "HEAD"]);
    assert_eq!((n, left(&packed)), (2, vec![]));
    assert_eq!(d.note(1).head, head.trim());

    let packed = d.pack_with(Limits::default(), &mut |_| {
        n += 1;
        d.commit(1, "途中.txt", n.to_string().as_bytes());
    });
    assert_eq!(left(&packed), [(1, Kind::Changing, Only::Nothing)]);
    assert!(packed.jobs.is_empty());
    assert_eq!(std::fs::read_dir(&d.out).unwrap().count(), 0, "留下半份");
}

/// 記號沒動、AI 那份的檔在換：換完整份的重做；換到一半的只留提交，不把半新半舊的當成好的。上次被砍留下的舊鎖不擋。
#[test]
fn files_swapped_while_packing_are_not_kept_half_way() {
    let d = desk("swap", 1, 1);
    d.write(1, "a.txt", b"old");
    let ai = d.site.ai(1);
    let mut n = 0;
    let packed = d.pack_with(Limits::default(), &mut |_| {
        n += 1;
        if n == 1 {
            let aside = d.site.dir.join("aside");
            std::fs::rename(&ai, &aside).unwrap();
            let copied = std::process::Command::new("cp")
                .arg("-a")
                .args([&aside, &ai])
                .status();
            assert!(copied.unwrap().success());
            d.write(1, "a.txt", b"new");
        }
    });
    assert_eq!((n, left(&packed)), (2, vec![]));
    let (at, note) = d.rebuild(1);
    let spec = format!("{}:a.txt", note.ai.unwrap().tree);
    assert_eq!(sh_git(&at, &["cat-file", "-p", &spec]), "new");

    let lock = d.site.control(1).join(".git/foreman-ai-index.lock");
    let file = std::fs::File::create(&lock).unwrap();
    let packed = d.pack(Limits::default());
    assert_eq!(left(&packed), [(1, Kind::Changing, Only::Commits)]);
    assert_eq!((packed.jobs.len(), d.note(1).ai), (1, None));
    file.set_modified(SystemTime::now() - Duration::from_secs(660))
        .unwrap();
    assert_eq!(left(&d.pack(Limits::default())), []);
}

/// 各種沒留到：每列都只漏那一件（第 2 件照樣留到），原因分得出來，已經存成提交的能留就留。
#[test]
fn one_bad_job_only_loses_itself() {
    type Break = fn(&Desk);
    let rows: &[(&str, Break, Kind, Only)] = &[
        (
            "pending",
            |d| d.write(1, "x.bin", &noise(400_000)),
            Kind::PendingTooBig,
            Only::Commits,
        ),
        (
            "branch",
            |d| d.commit(1, "x.bin", &noise(400_000)),
            Kind::BranchTooBig,
            Only::Nothing,
        ),
        (
            "both",
            |d| {
                d.commit(1, "x.bin", &noise(150_000));
                let more: Vec<u8> = noise(300_000).split_off(150_000);
                d.write(1, "y.bin", &more);
            },
            Kind::TogetherTooBig,
            Only::Commits,
        ),
        (
            "link",
            |d| {
                let away = d.site.dir.join("away");
                std::fs::rename(d.site.ai(1), &away).unwrap();
                std::os::unix::fs::symlink(&away, d.site.ai(1)).unwrap();
            },
            Kind::Unreadable,
            Only::Commits,
        ),
        (
            "old",
            |d| std::os::unix::fs::symlink("/", d.site.places.work.join("j1.kept-1")).unwrap(),
            Kind::Unreadable,
            Only::NoOld,
        ),
        (
            "file",
            |d| {
                let file = std::fs::File::create(d.site.ai(1).join("big.bin")).unwrap();
                file.set_len(70 * MB).unwrap();
            },
            Kind::FileTooBig,
            Only::FewFiles,
        ),
        (
            "project",
            |d| {
                let conn = rusqlite::Connection::open(&d.db).unwrap();
                conn.execute(
                    "UPDATE jobs SET project = '沒登記', version = version + 1 WHERE id = 1",
                    [],
                )
                .unwrap();
            },
            Kind::NoProject,
            Only::Nothing,
        ),
    ];
    // 暫存資料夾要在測試自己的執行緒建。
    let desks: Vec<Desk> = rows.iter().map(|(name, ..)| desk(name, 2, 2)).collect();
    std::thread::scope(|scope| {
        for ((name, broken, kind, only), d) in rows.iter().zip(&desks) {
            scope.spawn(move || {
                d.commit(1, "提交.txt", b"x");
                let head = sh_git(&d.site.control(1), &["rev-parse", "HEAD"]);
                broken(d);
                let packed = d.pack(small(250_000));
                assert_eq!(left(&packed), [(1, *kind, *only)], "{name}：{packed:?}");
                let whole = *only == Only::Nothing;
                assert_eq!(
                    packed.jobs,
                    if whole { vec![2] } else { vec![1, 2] },
                    "{name}"
                );
                if !whole {
                    let (at, note) = d.rebuild(1);
                    assert_eq!(note.ai.is_none(), *only == Only::Commits, "{name}");
                    sh_git(&at, &["merge-base", "--is-ancestor", head.trim(), "HEAD"]);
                }
                if *name == "file" {
                    let l = &packed.left_out[0];
                    assert_eq!(
                        (&l.files[..], l.files_all, l.bytes),
                        (&["big.bin".to_string()][..], 1, 70 * MB)
                    );
                }
            });
        }
    });
}

/// 被換成管道、git 一直等：時間到就連它起的一起收掉，別件照做；換回來再做一次會成。
#[test]
fn a_git_that_never_answers_is_cut_off() {
    let rows = [
        ("ignore", ".gitignore", true),
        ("attributes", ".gitattributes", true),
        ("config", ".git/config", false),
    ];
    let desks: Vec<Desk> = rows.iter().map(|(name, ..)| desk(name, 2, 2)).collect();
    std::thread::scope(|scope| {
        for ((name, file, in_ai), d) in rows.into_iter().zip(&desks) {
            scope.spawn(move || {
                let at = if in_ai {
                    d.site.ai(1)
                } else {
                    d.site.control(1)
                }
                .join(file);
                let good = std::fs::read(&at).ok();
                let _ = std::fs::remove_file(&at);
                let made = std::process::Command::new("mkfifo")
                    .arg(&at)
                    .status()
                    .unwrap();
                assert!(made.success());
                // 機器忙時「只留提交」那半也要來得及做完，所以不用更短的。
                let limits = Limits {
                    job_time: Duration::from_secs(12),
                    ..Limits::default()
                };
                let packed = d.pack(limits);
                let only = if in_ai { Only::Commits } else { Only::Nothing };
                assert_eq!(
                    left(&packed),
                    [(1, Kind::GitStuck, only)],
                    "{name}：{packed:?}"
                );
                assert_eq!(packed.jobs.last(), Some(&2), "{name}");
                assert_eq!(gits_under(&d.site.dir), Vec::<String>::new(), "{name}");
                std::fs::remove_file(&at).unwrap();
                if let Some(good) = good {
                    std::fs::write(&at, good).unwrap();
                }
                assert_eq!(left(&d.pack(Limits::default())), [], "{name}");
            });
        }
    });
}

/// 指令裡提到 `dir`、還在跑的 git（剛被砍的給它一點時間消失）。
fn gits_under(dir: &Path) -> Vec<String> {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let found: Vec<String> = (std::fs::read_dir("/proc").unwrap().flatten())
            .filter_map(|p| std::fs::read(p.path().join("cmdline")).ok())
            .map(|c| String::from_utf8_lossy(&c).replace('\0', " "))
            .filter(|c| c.starts_with("git ") && c.contains(dir.to_str().unwrap()))
            .collect();
        if found.is_empty() || Instant::now() > end {
            return found;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// 太大、但全部已經推上工作分支的，不算沒留到；多改一個檔、有帶不走的大檔、有舊份就算。整份滿了之後的也一樣分兩種。
#[test]
fn what_is_already_on_github_is_not_missing() {
    let d = desk("pushed", 5, 5);
    for job in 1..=4 {
        // 照正式的順序：AI 改、取回存成提交、推。
        d.write(job, "x.bin", &noise(400_000));
        workspace_common::assert_passed(d.site.act(job, 3, "collect-changes"));
        d.site.push(job);
    }
    d.write(2, "再改.txt", b"x");
    let big = std::fs::File::create(d.site.ai(3).join("big.bin")).unwrap();
    big.set_len(60 * MB).unwrap();
    let kept = d.site.places.work.join("j4.kept-1");
    copy_dir(&d.site.ai(4), &kept);
    std::fs::write(kept.join("舊份的.txt"), "舊").unwrap();
    let branch = foreman::workspace::branch(&d.site.control(1))
        .unwrap()
        .unwrap();
    let on = [OnGithub { job: 1, branch }];
    let packed = d.pack(small(250_000));
    assert_eq!(packed.on_github, on);
    let want = [2, 3, 4].map(|job| (job, Kind::BranchTooBig, Only::Nothing));
    assert_eq!(left(&packed), want);
    assert_eq!(packed.jobs, [5]);

    // 第 1 件就放不下：後面的都沒輪到，只有推過的那件不算。
    let limits = Limits {
        all_max: 1_000,
        ..Limits::default()
    };
    let packed = d.pack(limits);
    assert_eq!(packed.on_github, on);
    let want = [2, 3, 4, 5].map(|job| (job, Kind::NoTurn, Only::Nothing));
    assert_eq!(left(&packed), want);
    assert!(packed.jobs.is_empty());
    let limits = Limits {
        all_time: Duration::ZERO,
        ..Limits::default()
    };
    assert_eq!(left(&d.pack(limits)).len(), 5);
}

fn copy_dir(from: &Path, to: &Path) {
    let copied = std::process::Command::new("cp")
        .arg("-a")
        .args([from, to])
        .status();
    assert!(copied.unwrap().success());
}

/// 大的是以前進格的記號、或換新前的舊份：只少那一樣，AI 現在的內容照留，原因不怪到它頭上。
#[test]
fn only_the_big_part_is_left_out() {
    let d = desk("parts", 3, 3);
    for job in [1, 2, 3] {
        d.commit(job, "提交.bin", &noise(150_000));
        d.write(job, "現在.txt", b"now");
    }
    // 第 1、3 件：AI 進格時有過大檔，第 1 件後來刪了、第 3 件還在。照工人記的方式記。
    let entry = foreman::workspace::entry_ref("write", 1);
    for job in [1, 3] {
        let (ai, control) = (d.site.ai(job), d.site.control(job));
        d.write(job, "big.bin", &noise(600_000));
        let snap = foreman::workspace::snapshot(&control, &ai, "HEAD").unwrap();
        foreman::workspace::set_ref(&control, &entry, &snap.tree).unwrap();
    }
    std::fs::remove_file(d.site.ai(1).join("big.bin")).unwrap();
    // 第 2 件：舊份自己放得下，跟提交合起來才太大。
    let kept = d.site.places.work.join("j2.kept-1");
    copy_dir(&d.site.ai(2), &kept);
    std::fs::write(kept.join("old.bin"), noise(300_000).split_off(150_000)).unwrap();

    let packed = d.pack(small(250_000));
    let want = [
        (1, Kind::PendingTooBig, Only::NoEntries),
        (2, Kind::TogetherTooBig, Only::NoOld),
        (3, Kind::PendingTooBig, Only::NoEntries),
        (3, Kind::PendingTooBig, Only::Commits),
    ];
    assert_eq!(
        (left(&packed), &packed.jobs[..]),
        (want.to_vec(), &[1, 2, 3][..])
    );
    // 第 3 件 AI 現在的也沒留到：不能有哪一行說留到了。
    assert!(packed.left_out.iter().all(|l| !l.say().contains("有留到")));
    for job in [1, 2] {
        let (at, note) = d.rebuild(job);
        let spec = format!("{}:現在.txt", note.ai.unwrap().tree);
        assert_eq!(sh_git(&at, &["cat-file", "-p", &spec]), "now");
        assert!(note.kept.is_empty() && !note.refs.iter().any(|r| r.name == entry));
    }
    // 以前進格的內容不上首頁：沒有事可做。
    assert_eq!(alert(&packed.left_out[..1], 0, false), None);
    assert!(
        alert(&packed.left_out, 0, false)
            .unwrap()
            .contains("第 2 件（少留換新前的舊份")
    );
}

/// 打開暫停的卡會另存一個帶著 AI 沒存改動的提交：太大時只能少那部分，還沒推的提交照留。平常、測試在跑時都一樣。
#[test]
fn opening_a_paused_card_does_not_cost_the_commits() {
    let d = desk("paused-card", 1, 1);
    d.commit(1, "a.bin", &noise(150_000));
    let control = d.site.control(1);
    for (mark, rev) in [("ai-head", "HEAD"), ("ai-tree", "HEAD^{tree}")] {
        let id = sh_git(&control, &["rev-parse", rev]);
        sh_git(
            &control,
            &["update-ref", &format!("refs/foreman/{mark}"), id.trim()],
        );
    }
    d.write(1, "a.bin", &noise(150_000));
    d.write(1, "big.bin", &noise(600_000));
    let before = left(&d.pack(small(250_000)));
    assert_eq!(before, [(1, Kind::PendingTooBig, Only::Commits)]);
    let seen = foreman::paused_work::read(&d.site.places, 1, &d.site.project(), false);
    assert!(
        matches!(seen, Some(foreman::paused_work::PausedWork::Ready(_))),
        "{seen:?}"
    );
    assert_eq!(left(&d.pack(small(250_000))), before);
    std::fs::remove_file(d.site.ai(1).join("big.bin")).unwrap();
    rerun_mark::write(&control, Some("main")).unwrap();
    assert_eq!(left(&d.pack(small(250_000))), []);
}

/// 讀不到不能當成收尾了：放程式碼的資料夾進不去時，每件都說。
#[test]
fn what_cannot_be_read_is_not_taken_as_gone() {
    let d = desk("denied", 2, 2);
    let mode = |m| {
        std::fs::set_permissions(&d.site.places.repos, std::fs::Permissions::from_mode(m)).unwrap()
    };
    mode(0o600);
    let packed = d.pack(Limits::default());
    mode(0o700);
    let want = [1, 2].map(|job| (job, Kind::Unreadable, Only::Nothing));
    assert_eq!(left(&packed), want);
}

/// 剛好收尾、或抄完資料檔才新開的：不留，也不說沒留到。
#[test]
fn jobs_that_just_ended_or_just_began_are_not_missing() {
    let d = desk("ended", 3, 3);
    let conn = rusqlite::Connection::open(&d.db).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DELETE FROM jobs WHERE id = 3")
        .unwrap();
    drop(conn);
    std::fs::rename(d.site.ai(1), d.site.places.work.join("j1.drop-cleanup")).unwrap();
    let packed = d.pack_with(Limits::default(), &mut |job| {
        assert_eq!(job, 2, "正在收尾、剛開的也打包了");
        std::fs::remove_dir_all(d.site.control(2)).unwrap();
    });
    assert_eq!((left(&packed), packed.jobs.len()), (vec![], 0));
    assert_eq!(packed.on_github, []);
}

/// 截止時間只管 `until` 裡面，出來就沒有；包兩層取較早的；過了的連起都不起。
#[test]
fn a_deadline_ends_with_its_block() {
    let dir = store_common::temp_dir("backup-until");
    let ask = || Git::local(&dir).arg("version").output().unwrap().code;
    let (past, later) = (Instant::now(), Instant::now() + Duration::from_secs(600));
    assert_eq!(until(past, || until(later, ask)), STUCK);
    assert_eq!(until(later, || (until(past, ask), ask())), (STUCK, 0));
    assert_eq!(ask(), 0);
}

/// 時間到時，git 自己另起的程式也一起收掉：只砍 git 的話，打包到一半的那支會留著繼續跑。
#[test]
fn a_deadline_takes_down_what_git_started() {
    let dir = store_common::temp_dir("backup-group");
    let mark = dir.join("started");
    // 印出自己的編號再睡：等得到它真的起來了才算數。
    let alias = format!("alias.x=!echo $$ > '{}'; sleep 300; true", mark.display());
    let at = Instant::now() + Duration::from_secs(3);
    let ask = || {
        Git::local(&dir)
            .args(["-c", &alias, "x"])
            .output()
            .unwrap()
            .code
    };
    assert_eq!(until(at, ask), STUCK);
    let pid = std::fs::read_to_string(&mark).unwrap();
    let state = || {
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", pid.trim())).ok()?;
        // 已經結束、還沒被收走的（Z）不算在跑。
        let state = stat.rsplit(") ").next()?.chars().next()?;
        (state != 'Z').then_some(state)
    };
    let end = Instant::now() + Duration::from_secs(10);
    while state().is_some() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(state(), None, "git 起的程式還在跑");
}

fn lost(job: JobId, kind: Kind, only: Only) -> LeftOut {
    LeftOut {
        job,
        kind,
        only,
        bytes: 0,
        files: Vec::new(),
        files_all: 0,
        detail: String::new(),
    }
}

/// 給人看的句子：大小進位、檔名截短，首頁那則不放原文、再多也不超過 600 字；不認得的種類讀得懂。
#[test]
fn what_people_read() {
    let mut big = lost(15, Kind::PendingTooBig, Only::Commits);
    big.bytes = 333 * MB;
    let mut file = lost(16, Kind::FileTooBig, Only::FewFiles);
    (file.bytes, file.files, file.files_all) = (71 * MB, vec!["data/big.bin".into()], 1);
    let mut stuck = lost(17, Kind::GitStuck, Only::Nothing);
    stuck.detail = "原文".into();
    assert_eq!(
        [&big, &file, &stuck].map(LeftOut::say),
        [
            "第 15 件只留到已經存成提交的：AI 還沒交的改動合起來約 340 MB，超過 200 MB",
            "第 16 件少留 1 個檔：data/big.bin 約 80 MB，超過 50 MB",
            "第 17 件沒留到：那件的 git 太久沒回（原文）",
        ]
    );
    assert_eq!(alert(&[], 0, false), None);
    assert_eq!(
        alert(&[big, file.clone(), stuck], 0, false).unwrap(),
        "今天的備份做好了，但有還沒推的改動沒留到：第 15 件（只留到已經存成提交的：AI 還沒交的改動合起來約 340 MB，超過 200 MB）、\
         第 16 件（data/big.bin 約 80 MB，超過 50 MB）、第 17 件（那件的 git 太久沒回）。\
         硬碟壞掉的話這些會不見，怎麼辦看 README〈備份與還原〉的〈沒留到時〉。"
    );
    (file.files, file.files_all) = (vec!["長".repeat(200); 5], 1_000);
    let many: Vec<LeftOut> = (1_000..1_200)
        .flat_map(|job| {
            let mut old = lost(job, Kind::PendingTooBig, Only::NoOld);
            old.bytes = 90_000 * MB;
            [
                LeftOut {
                    job,
                    ..file.clone()
                },
                old,
            ]
        })
        .collect();
    let said = alert(&many, 7, false).unwrap();
    assert!(
        said.contains("等 207 件") && said.chars().count() <= 600,
        "{}：{said}",
        said.chars().count()
    );
    let new = r#"{"job":1,"kind":"以後才有的","only":"commits","bytes":0,"files":[],"files_all":0,"detail":""}"#;
    let read: LeftOut = serde_json::from_str(new).unwrap();
    assert_eq!((read.kind, read.only), (Kind::Other, Only::Commits));
}

/// 正式的入口：列不出有哪些工作（不是資料夾、捷徑指到的硬碟沒掛上）時記下來、首頁會亮，不當成沒有工作。
#[test]
fn a_folder_that_cannot_be_listed_is_said() {
    let d = desk("unlisted", 1, 0);
    let repos = &d.site.places.repos;
    let check = |what: &str| {
        let mut said = Vec::new();
        let packed = pack(&d.db, &d.db, &d.out, Limits::default(), &mut |l| {
            said.push(l.to_string())
        });
        assert!(
            packed.jobs.is_empty() && packed.unlisted.is_some(),
            "{what}"
        );
        assert!(
            said.len() == 1 && said[0].contains("列不出"),
            "{what}：{said:?}"
        );
    };
    std::fs::write(repos, "不是資料夾").unwrap();
    check("一般檔");
    std::fs::remove_file(repos).unwrap();
    std::os::unix::fs::symlink("/沒掛上的硬碟/repos", repos).unwrap();
    check("捷徑");
    assert!(alert(&[], 0, true).unwrap().contains("全部沒留到"));
}
