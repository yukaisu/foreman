//! 做一份備份（`backup::make`）：內容、權限、件數對；做到一半不會留下看起來像好的一份；只刪自己超過份數的。
//!
//! 邊界：直接叫函式，時間用傳的；資料檔是真的 SQLite、放在測試自己的暫存資料夾，「另一顆硬碟」是同一個暫存區裡的
//! 另一個資料夾。「寫到這裡沒空間了」用 `make_with` 的 `before` 讓那一步回錯；出錯時程式不收拾，留下的樣子跟在那裡
//! 被砍一樣，所以兩種一起驗。
//! 拿掉會紅的：上一層檢查（「上一層不在」）、`integrity`（「必填的欄位是空的」）、改名前重讀比對（「寫好之後被改掉」）、
//! `prune` 看名字、看 `db`、留著剛做好的那份三樣、每種各自的鎖、清暫存看種類；設定檔挑名字的規則（`foreman.`、`foreman-` 開頭）。
//! 保護不到：真的停電、真的拔硬碟；副本剛複製好就開不了時 `make` 回哪一種（造不出來，只驗 `read::integrity` 分得對）；副本件數對不上（要在複製的那一刻把資料檔弄少，造不出來）；`prune` 先改名再刪
//! 這個順序（要真的砍在刪到一半）；指令那一層（結束碼、認人、逾時）與還原在 `tests/cli_backup.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod exec_file;
mod store_common;
mod workspace_common;

use foreman::backup::{
    Failed, KEEP_DAILY, KEEP_MANUAL, Kind, Made, Note, Order, make, make_with, newest, without_name,
};
use foreman::backup_work::{Kind as Why, LeftOut, Limits, Only};
use foreman::store::By;
use foreman::store::read::{self, CopyError};
use foreman::store::writer::{Writer, beside};
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use store_common::{NOW, clock, new_job, temp_dir};

/// `NOW` 的台北時間。
const NAME: &str = "20261209-080000-manual";

struct Site {
    dir: PathBuf,
    db: PathBuf,
    /// 放備份的資料夾；上一層在、它自己還沒建。
    to: PathBuf,
}

impl Site {
    /// 有兩件工作的資料檔。
    fn new(test: &str) -> Site {
        let dir = temp_dir(&format!("backup-{test}")).canonicalize().unwrap();
        std::fs::create_dir(dir.join("disk")).unwrap();
        let s = Site {
            db: dir.join("foreman.db"),
            to: dir.join("disk/backups"),
            dir,
        };
        let w = Writer::open(&s.db, clock()).unwrap();
        for title in ["一", "二"] {
            w.handle().open_job(new_job(title)).unwrap();
        }
        s
    }

    fn order<'a>(&'a self, program: &'a [PathBuf]) -> Order<'a> {
        Order {
            db: &self.db,
            to: &self.to,
            kind: Kind::Manual,
            now: NOW,
            program,
            limits: Limits::default(),
            config: None,
        }
    }

    fn make(&self) -> Result<Made, Failed> {
        make(&self.order(&[]), &mut |_| {})
    }

    fn not_made(&self, want: &str) {
        match self.make() {
            Err(Failed::NotMade(why)) => assert!(why.contains(want), "要有「{want}」：{why}"),
            other => panic!("要沒做成（{want}）：{other:?}"),
        }
    }

    fn damaged(&self) {
        let got = self.make();
        assert!(matches!(got, Err(Failed::Damaged(_))), "{got:?}");
    }

    /// 放備份的資料夾裡現在有哪些名字。
    fn names(&self) -> BTreeSet<String> {
        names(&self.to)
    }
}

fn names(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect()
}

/// 底下每個檔與資料夾的（相對路徑, 權限）。
fn tree(root: &Path) -> Vec<(String, u32)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, u32)>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            let meta = path.symlink_metadata().unwrap();
            let rel = path.strip_prefix(root).unwrap().to_str().unwrap();
            out.push((rel.to_string(), meta.permissions().mode() & 0o777));
            if meta.is_dir() {
                walk(&path, root, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

fn sha(path: &Path) -> String {
    foreman_core::snapshot::fingerprint(&std::fs::read(path).unwrap())
}

fn jobs(db: &Path) -> i64 {
    let conn = Connection::open(db).unwrap();
    conn.query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))
        .unwrap()
}

/// 寫入的那一支開著、另一條執行緒一直開新工作時做一份：東西剛好是那幾樣、權限、件數、SHA、測試環境記號都對。
#[test]
fn a_backup_has_everything_even_while_jobs_keep_coming() {
    let s = Site::new("whole");
    std::fs::remove_file(&s.db).unwrap();
    let w = Writer::create_marked(&s.db, clock(), 0x5354_4731, 100).unwrap();
    for title in ["一", "二"] {
        w.handle().open_job(new_job(title)).unwrap();
    }
    let (runs, work) = (beside(&s.db, "-runs"), beside(&s.db, "-work"));
    let repos = beside(&s.db, "-repos");
    for dir in [
        runs.join("j1-r1"),
        work.join("j1"),
        work.join("j2"),
        repos.join("j1"),
    ] {
        std::fs::create_dir_all(dir).unwrap();
    }
    for (path, text) in [
        (runs.join("j1-talks.json"), "對話一"),
        (runs.join("j12-talks.json"), "對話十二"),
        (runs.join("jx-talks.json"), "不是工作編號"),
        (runs.join("別的.json"), "不收"),
        (work.join("j1.owner"), "歸屬一"),
        (work.join("j1.owner.bak"), "不收"),
        (work.join("j1/成品.txt"), "工作資料夾的內容不備份"),
    ] {
        std::fs::write(path, text).unwrap();
    }
    // 不是一般檔的跳過並說一聲：捷徑、管道、太大的。
    std::os::unix::fs::symlink(&s.db, runs.join("j3-talks.json")).unwrap();
    let ok = std::process::Command::new("mkfifo")
        .arg(runs.join("j4-talks.json"))
        .status()
        .unwrap();
    assert!(ok.success());
    std::fs::write(work.join("j5.owner"), vec![b'x'; 1024 * 1024 + 1]).unwrap();
    let program = [s.dir.join("foreman"), s.dir.join("foreman.service")];
    exec_file::write(&program[0], "#!/bin/sh\n");
    std::fs::write(&program[1], "[Service]\n").unwrap();

    let stop = AtomicBool::new(false);
    let mut said = Vec::new();
    let (first, made, last) = std::thread::scope(|scope| {
        let busy = scope.spawn(|| {
            while !stop.load(Ordering::SeqCst) {
                w.handle().open_job(new_job("一直來")).unwrap();
            }
        });
        // 真的有在開了才做：不然驗的是沒人在寫的樣子。
        while jobs(&s.db) < 4 {
            std::thread::yield_now();
        }
        let first = jobs(&s.db);
        let made = make(&s.order(&program), &mut |l| said.push(l.to_string()));
        let last = jobs(&s.db);
        stop.store(true, Ordering::SeqCst);
        busy.join().unwrap();
        (first, made.unwrap(), last)
    });

    assert_eq!(made.dir, s.to.join(NAME));
    assert_eq!(s.names(), BTreeSet::from([NAME.to_string()]));
    let want = [
        ("backup.json", 0o600),
        ("foreman.db", 0o600),
        ("program", 0o700),
        ("program/foreman", 0o700),
        ("program/foreman.service", 0o600),
        ("talks", 0o700),
        ("talks/j1-talks.json", 0o600),
        ("talks/j1.owner", 0o600),
        ("talks/j12-talks.json", 0o600),
    ];
    assert_eq!(tree(&made.dir), want.map(|(p, m)| (p.to_string(), m)));
    for dir in [&s.to, &made.dir] {
        let mode = std::fs::metadata(dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "{}", dir.display());
    }
    let text = std::fs::read(made.dir.join("backup.json")).unwrap();
    let note: Note = serde_json::from_slice(&text).unwrap();
    assert_eq!(note, made.note);
    let copy = made.dir.join("foreman.db");
    assert_eq!(note.sha256, sha(&copy));
    assert_eq!(note.jobs, jobs(&copy));
    assert!(
        first <= note.jobs && note.jobs <= last && last > first,
        "{first} ≤ {} ≤ {last}",
        note.jobs
    );
    assert_eq!(
        (note.format, note.kind.as_str(), note.at),
        (1, "manual", NOW)
    );
    assert_eq!(note.db, s.db.to_str().unwrap());
    assert_eq!(note.work, ["j1", "j2"]);
    assert_eq!(note.repos, ["j1"]);
    assert_eq!(read::mark(&copy), Some(0x5354_4731), "測試環境記號不見了");
    assert_eq!(
        std::fs::read_to_string(made.dir.join("talks/j1.owner")).unwrap(),
        "歸屬一"
    );
    said.sort();
    assert_eq!(said.len(), 3, "{said:?}");
    for (line, name) in said
        .iter()
        .zip(["j3-talks.json", "j4-talks.json", "j5.owner"])
    {
        assert!(line.starts_with("跳過") && line.contains(name), "{said:?}");
    }
    // 本機暫放的那份收掉了，只剩鎖檔。
    let aside = beside(&s.db, ".backup");
    assert_eq!(names(&aside), BTreeSet::from(["backup.lock".to_string()]));
}

/// 設定檔照原本的位置進 `settings/`，能執行的照樣能執行；別的服務、測試環境的不收；捷徑、太大的、子資料夾跳過並說是哪個。
/// 資料夾列不出來也說一聲，備份照樣做成。
#[test]
fn settings_go_in_where_they_were() {
    let s = Site::new("settings");
    let config = s.dir.join("config");
    let units = config.join("systemd/user");
    for dir in [
        config.join("foreman/子資料夾"),
        units.join("foreman.service.d"),
        units.join("stage-foreman.service.d"),
    ] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let kept = [
        "foreman/guard.toml",
        "systemd/user/foreman-batch.timer",
        "systemd/user/foreman.down.service",
        "systemd/user/foreman.service",
        "systemd/user/foreman.service.d/path.conf",
    ];
    let not_ours = [
        "systemd/user/stage-foreman.service",
        "systemd/user/stage-foreman.service.d/path.conf",
        "systemd/user/別的.service",
        "systemd/user/foremanx.service",
        "別的程式.toml",
    ];
    for name in kept.iter().chain(&not_ours) {
        std::fs::write(config.join(name), format!("{name} 的內容")).unwrap();
    }
    exec_file::write(&config.join("foreman/batch-tell"), "#!/bin/sh\n");
    // 指到別處的捷徑：跟過去會把那個檔抄進備份。
    let secret = s.dir.join("別處的金鑰");
    std::fs::write(&secret, "不能進備份").unwrap();
    std::os::unix::fs::symlink(&secret, config.join("foreman/link.toml")).unwrap();
    std::fs::write(
        units.join("foreman-big.service"),
        vec![b'x'; 1024 * 1024 + 1],
    )
    .unwrap();

    let make_from = |now, config: &Path| {
        let mut said = Vec::new();
        let order = Order {
            now,
            config: Some(config),
            ..s.order(&[])
        };
        let made = make(&order, &mut |l| said.push(l.to_string())).unwrap();
        said.sort();
        (made.dir, said)
    };
    let (dir, said) = make_from(NOW, &config);
    let want = [
        ("foreman", 0o700),
        ("foreman/batch-tell", 0o700),
        ("foreman/guard.toml", 0o600),
        ("systemd", 0o700),
        ("systemd/user", 0o700),
        ("systemd/user/foreman-batch.timer", 0o600),
        ("systemd/user/foreman.down.service", 0o600),
        ("systemd/user/foreman.service", 0o600),
        ("systemd/user/foreman.service.d", 0o700),
        ("systemd/user/foreman.service.d/path.conf", 0o600),
    ];
    let settings = dir.join("settings");
    assert_eq!(tree(&settings), want.map(|(p, m)| (p.to_string(), m)));
    let mode = std::fs::metadata(&settings).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    for name in kept {
        let text = std::fs::read_to_string(settings.join(name)).unwrap();
        assert_eq!(text, format!("{name} 的內容"));
    }
    assert_eq!(said.len(), 3, "{said:?}");
    for name in ["link.toml", "子資料夾", "foreman-big.service"] {
        let one = |l: &&String| l.starts_with("跳過") && l.contains(name);
        assert_eq!(said.iter().filter(one).count(), 1, "{name}：{said:?}");
    }

    // 沒有設定資料夾、或裡面沒有要收的：沒有 `settings/`，也不說話。
    let empty = s.dir.join("沒有要收的");
    std::fs::create_dir_all(empty.join("別的程式")).unwrap();
    for (n, config) in [(1, s.dir.join("不在")), (2, empty)] {
        let (dir, said) = make_from(NOW + n * 1_000, &config);
        assert!(!dir.join("settings").exists(), "{}", config.display());
        assert!(dir.join("backup.json").exists());
        assert_eq!(said, Vec::<String>::new());
    }

    // 列不出來（這裡是一個檔佔了那個名字）：說一聲，其他的照抄。
    std::fs::remove_dir_all(config.join("foreman")).unwrap();
    std::fs::write(config.join("foreman"), "不是資料夾").unwrap();
    let (dir, said) = make_from(NOW + 3_000, &config);
    assert!(said.iter().any(|l| l.contains("列不出來")), "{said:?}");
    assert!(dir.join("settings/systemd/user/foreman.service").exists());

    // 名字不是 UTF-8 的兩個檔，換成文字會變成同一個名字：各抄各的。
    let odd = s.dir.join("怪名字");
    std::fs::create_dir_all(odd.join("foreman")).unwrap();
    for name in [b"a\xff", b"a\xfe"] {
        std::fs::write(odd.join("foreman").join(OsStr::from_bytes(name)), "x").unwrap();
    }
    let (dir, _) = make_from(NOW + 4_000, &odd);
    let got = std::fs::read_dir(dir.join("settings/foreman")).unwrap();
    assert_eq!(got.count(), 2);
}

/// 放不了的幾種都回錯、不留東西；參數錯與等一下再試分得開。
#[test]
fn a_place_that_cannot_take_it_is_an_error() {
    let mut s = Site::new("place");
    let good = s.to.clone();
    // 上一層不在（硬碟沒接上）：不可以一路建下去，不然會寫在沒掛載的空資料夾裡。
    s.to = s.dir.join("沒接上/ivan/backups");
    s.not_made("上一層不在");
    assert!(
        !s.dir.join("沒接上").exists(),
        "把沒接上的硬碟的位置建出來了"
    );
    s.to = PathBuf::from("backups");
    assert!(matches!(s.make(), Err(Failed::BadInput(_))));
    s.to = good;
    let missing = [s.dir.join("沒有這個檔")];
    let r = make(&s.order(&missing), &mut |_| {});
    assert!(matches!(r, Err(Failed::BadInput(_))), "{r:?}");
    assert!(!s.to.exists(), "參數錯也建了資料夾");
    assert!(
        !beside(&s.db, ".backup").exists(),
        "參數錯也建了暫放的資料夾"
    );

    let mode = |m| std::fs::set_permissions(&s.to, std::fs::Permissions::from_mode(m)).unwrap();
    std::fs::create_dir(&s.to).unwrap();
    mode(0o500);
    s.not_made("建不了資料夾");
    mode(0o700);
    assert!(s.names().is_empty());

    let lock = std::fs::File::open(beside(&s.db, ".backup").join("backup.lock")).unwrap();
    lock.lock().unwrap();
    s.not_made("另一個備份正在跑");
    // 明確放掉、不靠關檔：別的測試剛好在起子程序時，子程序手上還有這個檔。
    lock.unlock().unwrap();
    s.make().unwrap();
    // 同一秒再做一份：不蓋過好的那份。
    let before = sha(&s.to.join(NAME).join("backup.json"));
    s.not_made("已經在了");
    assert_eq!(before, sha(&s.to.join(NAME).join("backup.json")));
}

/// 每一步（每個檔、最後改名）各出錯一次：留下的都只叫 `.tmp-`，下一次會清掉。
#[test]
fn a_half_made_one_never_looks_good() {
    let s = Site::new("half");
    std::fs::create_dir_all(beside(&s.db, "-runs")).unwrap();
    std::fs::write(beside(&s.db, "-runs").join("j1-talks.json"), "一").unwrap();
    let program = [s.dir.join("foreman.service")];
    std::fs::write(&program[0], "[Service]\n").unwrap();
    let config = s.dir.join("config");
    std::fs::create_dir_all(config.join("foreman")).unwrap();
    std::fs::write(config.join("foreman/guard.toml"), "format = 1\n").unwrap();
    let mut stopped_at = Vec::new();
    for n in 0.. {
        let (mut calls, mut at) = (0, None);
        let order = Order {
            config: Some(&config),
            ..s.order(&program)
        };
        let r = make_with(&order, &mut |_| {}, &mut |path| {
            calls += 1;
            if calls <= n {
                return Ok(());
            }
            at = path.file_name().map(|f| f.to_string_lossy().into_owned());
            Err(std::io::Error::from(std::io::ErrorKind::StorageFull))
        });
        let Some(at) = at else {
            r.unwrap();
            break;
        };
        assert!(matches!(r, Err(Failed::NotMade(_))), "{at}：{r:?}");
        let left = s.names();
        assert_eq!(left.len(), 1, "{at}：{left:?}");
        assert!(
            left.iter().all(|n| n.starts_with(".tmp-")),
            "{at}：{left:?}"
        );
        stopped_at.push(at);
    }
    assert_eq!(
        stopped_at,
        [
            "foreman.db",
            "j1-talks.json",
            "guard.toml",
            "foreman.service",
            "backup.json",
            NAME
        ]
    );
    assert_eq!(s.names(), BTreeSet::from([NAME.to_string()]));
}

/// 還沒推的改動放進 `unpushed/`：只有本人讀得到、指紋對；每一步（含那兩個檔）寫不進去，留下的都只叫 `.tmp-`；
/// 寫好之後被改掉的不算做成；本機暫放的收乾淨。
#[test]
fn unpushed_work_goes_in_with_the_same_care() {
    let ws = workspace_common::site("backup-unpushed");
    let db = ws.dir.join("db");
    let w = Writer::open(&db, clock()).unwrap();
    w.handle().open_job(new_job("一")).unwrap();
    let mut project = ws.project();
    project.name = "foreman".to_string();
    w.handle().set_project(project, By::Cli).unwrap();
    drop(w);
    ws.opened(1);
    std::fs::create_dir(ws.dir.join("disk")).unwrap();
    let to = ws.dir.join("disk/backups");
    let order = |now| Order {
        db: &db,
        to: &to,
        kind: Kind::Manual,
        now,
        program: &[],
        limits: Limits::default(),
        config: None,
    };
    let made = make(&order(NOW), &mut |l| panic!("{l}")).unwrap();
    let dir = made.dir.join("unpushed");
    let want = [("j1.bundle", 0o600), ("j1.json", 0o600)];
    assert_eq!(tree(&dir), want.map(|(p, m)| (p.to_string(), m)));
    let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    let kept = &made.note.unpushed[0];
    assert_eq!(
        (kept.job, &kept.bundle_sha256, &kept.note_sha256),
        (1, &sha(&dir.join("j1.bundle")), &sha(&dir.join("j1.json")))
    );
    assert!(made.note.left_out.is_empty() && made.note.unpushed.len() == 1);
    let clean = BTreeSet::from(["backup.lock".to_string()]);
    assert_eq!(names(&beside(&db, ".backup")), clean);

    for stop in ["j1.bundle", "j1.json", "backup.json"] {
        let r = make_with(&order(NOW + 1_000), &mut |_| {}, &mut |path| {
            if path.ends_with(stop) {
                return Err(std::io::Error::from(std::io::ErrorKind::StorageFull));
            }
            Ok(())
        });
        assert!(matches!(r, Err(Failed::NotMade(_))), "{stop}：{r:?}");
        let odd = |n: &String| *n != NAME && !n.starts_with(".tmp-");
        assert_eq!(names(&to).into_iter().find(odd), None, "{stop}");
        let aside = names(&beside(&db, ".backup"));
        assert!(!aside.contains("packing"), "{stop}：{aside:?}");
    }
    let r = make_with(&order(NOW + 1_000), &mut |_| {}, &mut |path| {
        if path.ends_with("backup.json") {
            std::fs::write(path.with_file_name("unpushed").join("j1.bundle"), "壞了")?;
        }
        Ok(())
    });
    match r {
        Err(Failed::NotMade(why)) => assert!(why.contains("j1.bundle"), "{why}"),
        other => panic!("{other:?}"),
    }
}

/// 沒留到的很多、原因很長時 `backup.json` 還讀得回來（不然刪舊的會不認得它）；沒有新欄位的舊備份讀得懂、照樣刪得到。
#[test]
fn the_note_stays_readable() {
    let s = Site::new("note");
    let repos = beside(&s.db, "-repos");
    // 專案沒登記：每件都沒留到。
    let w = Writer::open(&s.db, clock()).unwrap();
    for _ in 0..300 {
        w.handle().open_job(new_job("多")).unwrap();
    }
    drop(w);
    for job in 1..=302 {
        std::fs::create_dir_all(repos.join(format!("j{job}"))).unwrap();
    }
    let made = s.make().unwrap();
    assert_eq!(
        (made.note.left_out.len(), made.note.left_out_more),
        (200, 102)
    );
    let first = LeftOut {
        job: 1,
        kind: Why::NoProject,
        only: Only::Nothing,
        bytes: 0,
        files: Vec::new(),
        files_all: 0,
        detail: String::new(),
    };
    assert_eq!(made.note.left_out[0], first);

    // 每一筆都長到底：先丟原文，還太大再丟檔名。
    let long = LeftOut {
        files: vec!["\u{1}長".repeat(100); 5],
        detail: "長".repeat(200),
        ..first
    };
    let mut note = Note {
        left_out: vec![long; 200],
        ..made.note.clone()
    };
    let text = foreman::backup::note_text(&mut note).unwrap();
    assert!(text.len() <= 512 * 1024, "{}", text.len());
    assert_eq!(serde_json::from_str::<Note>(&text).unwrap(), note);

    let mut old: serde_json::Value =
        serde_json::from_slice(&std::fs::read(made.dir.join("backup.json")).unwrap()).unwrap();
    for key in ["unpushed", "left_out", "left_out_more", "on_github"] {
        assert!(old.as_object_mut().unwrap().remove(key).is_some(), "{key}");
    }
    for i in 1..=KEEP_MANUAL {
        let dir = s.to.join(format!("202601{i:02}-000000-manual"));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("backup.json"), old.to_string()).unwrap();
    }
    let mut order = s.order(&[]);
    order.now = NOW + 1_000;
    make(&order, &mut |_| {}).unwrap();
    let left = s.names();
    assert_eq!(left.len(), KEEP_MANUAL);
    assert!(!left.contains("20260102-000000-manual"), "{left:?}");
}

/// 放備份的地方寫不進去：還沒開始打包就停。
#[test]
fn nothing_is_packed_when_the_place_is_full() {
    let s = Site::new("full");
    std::fs::create_dir_all(beside(&s.db, "-repos").join("j1")).unwrap();
    std::fs::create_dir(&s.to).unwrap();
    let mode = |m| std::fs::set_permissions(&s.to, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o500);
    // 上次留下的還在＝這次沒走到打包（打包一開始就會清它）。
    let packing = beside(&s.db, ".backup").join("packing");
    std::fs::create_dir_all(&packing).unwrap();
    s.not_made("建不了資料夾");
    assert!(packing.exists(), "寫不進去還是打包了");
    mode(0o700);
    s.make().unwrap();
    assert!(!packing.exists());
}

/// 檢查副本查不下去時分兩種：副本開不了不能說成資料檔壞了，不然首頁會叫人先不要關控制程式。
#[test]
fn a_copy_that_cannot_be_opened_is_not_called_damaged() {
    let dir = temp_dir("backup-unreadable");
    let got = read::integrity(&dir.join("不在.db"));
    assert!(matches!(got, Err(CopyError::Copy(_))), "{got:?}");
    let junk = dir.join("junk.db");
    std::fs::write(&junk, [0xA5; 8192]).unwrap();
    let got = read::integrity(&junk);
    assert!(matches!(got, Err(CopyError::Damaged(_))), "{got:?}");
}

/// 副本壞的不算做成：必填的欄位是空的（複製照抄，只有檢查看得出來）、整頁被蓋掉、寫好之後被改掉。
#[test]
fn a_damaged_copy_is_not_a_backup() {
    let s = Site::new("damaged");
    let conn = Connection::open(&s.db).unwrap();
    // 把資料表的規定改成「從哪搬來」必填：現有的兩件都是空的。
    conn.execute_batch(
        "PRAGMA writable_schema = ON; \
         UPDATE sqlite_master SET sql = replace(sql, 'moved_from    TEXT', 'moved_from    TEXT NOT NULL') \
         WHERE name = 'jobs'; PRAGMA writable_schema = OFF;",
    )
    .unwrap();
    let sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'jobs'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(sql.contains("moved_from    TEXT NOT NULL"), "{sql}");
    drop(conn);
    s.damaged();
    assert!(s.names().is_empty(), "檢查沒過還是寫了");

    let s = Site::new("damaged-page");
    // 蓋掉歷史那張表的第一頁：數件數讀不到它，複製時才會碰到。
    let page: i64 = Connection::open(&s.db)
        .unwrap()
        .query_row(
            "SELECT rootpage FROM sqlite_master WHERE name = 'history'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let page = usize::try_from(page).unwrap();
    let mut bytes = std::fs::read(&s.db).unwrap();
    bytes[(page - 1) * 4096..page * 4096].fill(0xA5);
    std::fs::write(&s.db, bytes).unwrap();
    s.damaged();
    assert!(s.names().is_empty(), "資料檔壞了還是寫了");
    // 壞在數件數會用到的那頁：一樣指到還原那節。
    let s = Site::new("damaged-index");
    let page: i64 = Connection::open(&s.db)
        .unwrap()
        .query_row(
            "SELECT rootpage FROM sqlite_master WHERE name = 'jobs_by_project'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let page = usize::try_from(page).unwrap();
    let mut bytes = std::fs::read(&s.db).unwrap();
    bytes[(page - 1) * 4096..page * 4096].fill(0xA5);
    std::fs::write(&s.db, bytes).unwrap();
    s.damaged();
    // 從頭就讀不懂的、不在的：算原檔開不了。
    std::fs::write(&s.db, "不是資料檔".repeat(500)).unwrap();
    assert!(matches!(s.make(), Err(Failed::Source(_))));
    std::fs::remove_file(&s.db).unwrap();
    assert!(matches!(s.make(), Err(Failed::Source(_))));

    let s = Site::new("damaged-later");
    let r = make_with(&s.order(&[]), &mut |_| {}, &mut |path| {
        if path.ends_with("backup.json") {
            let db = path.with_file_name("foreman.db");
            let mut bytes = std::fs::read(&db)?;
            bytes[5000] ^= 0xFF;
            std::fs::write(db, bytes)?;
        }
        Ok(())
    });
    match r {
        Err(Failed::NotMade(why)) => assert!(why.contains("讀回來的不一樣"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(s.names().iter().all(|n| n.starts_with(".tmp-")));
}

/// 只刪自己最舊、超過份數的那一份；長得像的別人的東西、別份資料檔的備份與暫存都不碰。
#[test]
fn only_its_own_oldest_is_pruned() {
    let s = Site::new("prune");
    let first = s.make().unwrap();
    let text = std::fs::read_to_string(first.dir.join("backup.json")).unwrap();
    let put = |name: &str, text: &str| {
        std::fs::create_dir(s.to.join(name)).unwrap();
        std::fs::write(s.to.join(name).join("backup.json"), text).unwrap();
    };
    // 自己的：加上剛做的那份剛好滿。
    let old = |i: usize| format!("202601{:02}-000000-manual", i + 1);
    for i in 0..KEEP_MANUAL - 1 {
        put(&old(i), &text);
    }
    // 名字都比自己最舊的還舊。
    let other = text.replace("/foreman.db\"", "/別份.db\"");
    assert_ne!(other, text);
    put("20250101-000000-manual", &other);
    put("20250101-000000-daily", &text);
    put("20250101-000000-manual-留著", &text);
    put("2025011-000000-manual", &text);
    put("20250102-000000-manual", "讀不懂");
    put(".tmp-00000000-20250101-000000-manual", &text);
    std::fs::write(s.to.join("20250103-000000-manual"), "一般檔").unwrap();
    std::os::unix::fs::symlink(&first.dir, s.to.join("20250104-000000-manual")).unwrap();
    let mut want = s.names();

    // 還沒超過份數就不刪：同一份資料檔再做一份才會超過一份。
    let mut order = s.order(&[]);
    order.now = NOW + 1_000;
    let mut said = Vec::new();
    let made = make(&order, &mut |l| said.push(l.to_string())).unwrap();
    assert!(want.remove(&old(0)));
    want.insert(made.dir.file_name().unwrap().to_str().unwrap().to_string());
    assert_eq!(s.names(), want);
    assert_eq!(said, Vec::<String>::new());

    // 系統時間倒退過、剛做的那份排在最舊：留著它，刪的是別的裡面最舊的。
    order.now = NOW - 400 * 86_400_000;
    let early = make(&order, &mut |_| {}).unwrap();
    assert!(early.dir.join("foreman.db").exists(), "說做好了卻自己刪掉");
    assert!(want.remove(&old(1)));
    want.insert(early.dir.file_name().unwrap().to_str().unwrap().to_string());
    assert_eq!(s.names(), want);

    // 另一份資料檔也備份到同一個資料夾：各算各的，也不清對方做到一半的。
    let two = Site::new("prune-two");
    let mut order = two.order(&[]);
    order.to = &s.to;
    order.now = NOW + 2_000;
    let made = make(&order, &mut |_| {}).unwrap();
    want.insert(made.dir.file_name().unwrap().to_str().unwrap().to_string());
    assert_eq!(s.names(), want);
}

/// 每天那份與下指令那份互不相干：各自的鎖、各自清暫存、各自算份數。
#[test]
fn the_two_kinds_do_not_touch_each_other() {
    let s = Site::new("kinds");
    let daily = |now| Order {
        kind: Kind::Daily,
        now,
        ..s.order(&[])
    };
    let first = make(&daily(NOW), &mut |_| {}).unwrap();
    assert!(first.dir.ends_with("20261209-080000-daily"));
    // 每天那份還卡著（拿著它的鎖）：下指令那份照做。反過來也是。
    let held = |aside: &str| {
        let lock = std::fs::File::create(beside(&s.db, aside).join("backup.lock")).unwrap();
        lock.lock().unwrap();
        lock
    };
    let lock = held(".backup-daily");
    let again = make(&daily(NOW + 1_000), &mut |_| {});
    assert!(matches!(again, Err(Failed::NotMade(_))), "{again:?}");
    // 另一種做到一半的不清，自己的才清。
    let code = {
        let mut seen = None;
        let _ = make_with(&s.order(&[]), &mut |_| {}, &mut |path| {
            let dir = path.parent().unwrap().file_name().unwrap();
            seen = Some(dir.to_string_lossy()[".tmp-".len()..][..8].to_string());
            Err(std::io::Error::other("停"))
        });
        seen.unwrap()
    };
    let half = |kind: &str| s.to.join(format!(".tmp-{code}-20261209-070000-{kind}"));
    for kind in ["daily", "manual"] {
        std::fs::create_dir(half(kind)).unwrap();
    }
    s.make().unwrap();
    assert!(half("daily").exists(), "把每天那份做到一半的刪了");
    assert!(!half("manual").exists());
    lock.unlock().unwrap();
    let _lock = held(".backup");
    make(&daily(NOW + 1_000), &mut |_| {}).unwrap();
    assert!(!half("daily").exists());

    // 份數各算各的：每天那份滿了只刪自己最舊的。
    let text = std::fs::read_to_string(first.dir.join("backup.json")).unwrap();
    let put = |name: &str| {
        std::fs::create_dir(s.to.join(name)).unwrap();
        std::fs::write(s.to.join(name).join("backup.json"), &text).unwrap();
    };
    put("20250101-000000-manual");
    for day in 1..=KEEP_DAILY - 2 {
        put(&format!("202601{day:02}-000000-daily"));
    }
    make(&daily(NOW + 2_000), &mut |_| {}).unwrap();
    let left = s.names();
    let count = |kind: &str| left.iter().filter(|n| n.ends_with(kind)).count();
    assert_eq!(count("-daily"), KEEP_DAILY, "{left:?}");
    assert!(!left.contains("20260101-000000-daily") && left.contains("20260102-000000-daily"));
    assert!(left.contains("20250101-000000-manual"), "{left:?}");
}

/// 最新的一份看名字與是不是同一份資料檔；原因裡拿得掉這一次的資料夾名字。
#[test]
fn the_newest_one_and_the_reason_without_its_name() {
    let s = Site::new("newest");
    assert_eq!(newest(&s.to, &s.db, None), None, "資料夾還不在");
    s.make().unwrap();
    assert_eq!(newest(&s.to, &s.db, None), Some(NOW));
    assert_eq!(newest(&s.to, &s.db, Some(Kind::Daily)), None);
    assert_eq!(newest(&s.to, Path::new("/別份.db"), None), None);
    let reason = |now| {
        let order = Order {
            kind: Kind::Daily,
            now,
            ..s.order(&[])
        };
        let full = |_: &Path| Err(std::io::Error::from(std::io::ErrorKind::StorageFull));
        match make_with(&order, &mut |_| {}, &mut { full }) {
            Err(Failed::NotMade(why)) => (without_name(&why, &s.db, Kind::Daily, now), why),
            other => panic!("{other:?}"),
        }
    };
    let ((one, raw), (two, _)) = (reason(NOW), reason(NOW + 1_800_000));
    assert!(raw.contains("20261209-080000-daily"), "{raw}");
    assert_eq!(one, two, "同一個原因寫出來不一樣");
    assert!(one.contains(s.to.to_str().unwrap()), "{one}");
}
