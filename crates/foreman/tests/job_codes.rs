//! 給人看的工作編號（`C1004`）：接著舊看板往下編、兩邊同時發不撞號、給了不變、舊看板用不了時先空著再補。
//!
//! 邊界：真的開資料檔、真的在暫存資料夾做一個假的舊看板（有鎖檔、編號資料夾、`archive/`）。舊看板那一側的發號
//! 用這裡照 `wf` 規則寫的一小段代替（`old_board_takes`：拿同一把鎖、掃資料夾名取最大加一、建資料夾放 `item.json`）；
//! 真的 `wf` 跟它一不一樣這裡看不出來。真的舊看板一律不碰。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::cmd_board::UNDONE;
use foreman::cmd_job::{Ctx, shown};
use foreman::store::codes::{letter, parse, with_codes};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{Actor, Changed, Edit, EditAct, JobId, NewJob, Read, StoreError, Words};
use std::collections::BTreeSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use store_common::{clock, dump, new_job, open_writer, temp_dir};

/// 假的舊看板：`names` 是活的，`archived` 在 `archive/`；每個資料夾裡放一份 `item.json`。
fn board(dir: &Path, names: &[&str], archived: &[&str]) -> PathBuf {
    let board = dir.join("board");
    std::fs::create_dir_all(board.join("archive")).unwrap();
    File::create(board.join(".board.lock")).unwrap();
    let each = (names.iter().map(|n| board.join(n)))
        .chain(archived.iter().map(|n| board.join("archive").join(n)));
    for dir in each {
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("item.json"), "{}").unwrap();
    }
    board
}

fn folders(board: &Path) -> BTreeSet<String> {
    (std::fs::read_dir(board).unwrap())
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

fn typed(title: &str, work_type: &str) -> NewJob {
    let mut job = new_job(title);
    job.brief.work_type = Some(work_type.to_string());
    job
}

fn moved(title: &str, from: &str) -> NewJob {
    let mut job = typed(title, "fix");
    job.moved_from = Words::new(from);
    job
}

/// 照內部數字排的每一件的編號。
fn codes(dir: &Path) -> Vec<Option<String>> {
    (Reader::open(&dir.join("foreman.db"))
        .unwrap()
        .jobs()
        .unwrap())
    .into_iter()
    .map(|r| match r {
        Read::Ok(r) => r.row.code,
        Read::Unreadable(u) => u.code,
    })
    .collect()
}

fn some(all: &[&str]) -> Vec<Option<String>> {
    all.iter().map(|c| Some((*c).to_string())).collect()
}

/// 隨便一次寫入：補號跟著任何一次寫入走。
fn any_write(w: &Writer, job: JobId, title: &str) {
    w.handle()
        .edit_job(EditAct::new(
            job,
            Edit::Title(Words::new(title).unwrap()),
            Actor::Program,
        ))
        .unwrap();
}

#[test]
fn each_kind_gets_its_letter() {
    let by_type = [
        ("feature", 'C'),
        ("fix", 'C'),
        ("topic", 'T'),
        ("measure", 'M'),
        ("document", 'P'),
    ];
    for (kind, want) in by_type {
        assert_eq!(letter(Some(kind), Some("upgrade")), want, "{kind}");
    }
    let by_table = [
        ("project-check", 'M'),
        ("upgrade", 'M'),
        ("redteam", 'M'),
        ("topic", 'T'),
        ("lead", 'P'),
        ("report", 'P'),
        ("small-fix", 'C'),
        ("code-change", 'C'),
    ];
    for (table, want) in by_table {
        assert_eq!(letter(None, Some(table)), want, "{table}");
    }
    assert_eq!(letter(None, None), 'C');
}

/// 沒指定類型的，類型與編號開頭照標題：每種步驟表各一件。之前發的編號一個都不變。
#[test]
fn the_title_decides_the_letter_only_for_code() {
    let dir = temp_dir("codes-by-title");
    let board = board(&dir, &["C10", "P10", "T10", "M10"], &[]);
    let w = open_writer(&dir);
    let h = w.handle();
    let of = |table: &str, kind: &str, title: &str, said: Option<&str>| {
        let kind = match kind {
            "" => String::new(),
            kind => format!("work_type = \"{kind}\"\n"),
        };
        let text = format!(
            "format = 16\nname = \"{table}\"\ntitle = \"x\"\n{kind}\n[[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"看\"\n"
        );
        let mut job = new_job(title);
        job.snapshot = store_common::snapshot_of(&text, "");
        job.given.clear();
        job.brief.work_type = said.map(str::to_string);
        h.open_job(job).unwrap()
    };
    // 以前開的：標題寫 docs，類型是步驟表的 fix。
    of("small-fix", "fix", "docs(x): 舊的", Some("fix"));
    h.number_jobs(Some(board)).unwrap();
    assert_eq!(codes(&dir), some(&["C11"]));
    let all = [
        ("small-fix", "fix", "docs(x): 說明", None, "document", "P11"),
        (
            "code-change",
            "feature",
            "docs(x): 說明",
            None,
            "document",
            "P12",
        ),
        (
            "small-fix",
            "fix",
            "feat(x): 多一格",
            None,
            "feature",
            "C12",
        ),
        ("code-change", "feature", "fix(x): 算錯", None, "fix", "C13"),
        ("small-fix", "fix", "chore(x): 整理", None, "fix", "C14"),
        ("code-change", "feature", "沒有開頭", None, "feature", "C15"),
        ("topic", "topic", "feat(x): 要不要做", None, "topic", "T11"),
        (
            "report",
            "",
            "feat(x): 量",
            Some("measure"),
            "measure",
            "M11",
        ),
        (
            "report",
            "",
            "feat(x): 寫",
            Some("document"),
            "document",
            "P13",
        ),
        ("lead", "", "docs(x): 統籌", None, "-", "P14"),
        ("project-check", "", "docs(x): 查", None, "-", "M12"),
        ("upgrade", "", "docs(x): 改版", None, "-", "M13"),
        (
            "small-fix",
            "fix",
            "docs(x): 指定的優先",
            Some("fix"),
            "fix",
            "C16",
        ),
    ];
    for (table, kind, title, said, want, code) in all {
        let id = of(table, kind, title, said);
        let row = Reader::open(&dir.join("foreman.db")).unwrap().job(id);
        let row = store_common::readable(row.unwrap().unwrap()).row;
        assert_eq!(
            row.work_type.as_deref().unwrap_or("-"),
            want,
            "{table} {title}"
        );
        assert_eq!(row.code.as_deref(), Some(code), "{table} {title}");
    }
    assert_eq!(codes(&dir)[0].as_deref(), Some("C11"), "已經發的不變");
}

#[test]
fn only_letter_and_number_is_a_code() {
    assert_eq!(parse("C1004"), Some(('C', 1004)));
    assert_eq!(parse("t7"), Some(('T', 7)));
    let bad = [
        "",
        "C",
        "27",
        "C0",
        "C007",
        "X3",
        "C1.bak",
        "old-42",
        "C-1",
        "C+1",
        "工1",
        "C99999999999999999999",
    ];
    for text in bad {
        assert_eq!(parse(text), None, "{text}");
    }
}

/// 接著舊看板與封存裡最大的往下編，照 `wf` 自己的算法；已經在的檔一個位元都沒動。
#[test]
fn numbers_go_on_from_the_old_board() {
    let dir = temp_dir("codes-go-on");
    let board = board(&dir, &["C5", "C989", "T414", "P3", "M2"], &["C990", "M200"]);
    std::fs::create_dir(board.join("C991.bak")).unwrap();
    // 大得離譜的不算：接著往下編會加到爆。
    std::fs::create_dir(board.join(format!("C{}", i64::MAX))).unwrap();
    std::fs::write(board.join("C5000"), "活的這邊只算資料夾").unwrap();
    std::fs::write(board.join("archive/P9.txt"), "封存那邊一般檔案也算").unwrap();
    let before = folders(&board);
    let w = open_writer(&dir);
    w.handle().number_jobs(Some(board.clone())).unwrap();
    for kind in ["fix", "topic", "measure", "document", "feature"] {
        w.handle().open_job(typed(kind, kind)).unwrap();
    }
    assert_eq!(codes(&dir), some(&["C992", "T415", "M201", "P10", "C993"]));
    let new: Vec<String> = folders(&board).difference(&before).cloned().collect();
    assert_eq!(new, ["C992", "C993", "M201", "P10", "T415"]);
    for name in &new {
        assert_eq!(folders(&board.join(name)).len(), 0, "{name} 要是空的");
    }
    assert_eq!(std::fs::read(board.join("C989/item.json")).unwrap(), b"{}");
    assert_eq!(
        std::fs::read_to_string(board.join("C5000")).unwrap(),
        "活的這邊只算資料夾"
    );
    assert_eq!(std::fs::read(board.join(".board.lock")).unwrap(), b"");
}

/// 同名的東西已經在：不動它，換下一號。
#[test]
fn a_name_already_there_is_skipped() {
    let dir = temp_dir("codes-taken-name");
    let board = board(&dir, &["C1"], &[]);
    std::fs::write(board.join("C2"), "一般檔案").unwrap();
    let w = open_writer(&dir);
    w.handle().number_jobs(Some(board.clone())).unwrap();
    w.handle().open_job(typed("a", "fix")).unwrap();
    assert_eq!(codes(&dir), some(&["C3"]));
    assert_eq!(
        std::fs::read_to_string(board.join("C2")).unwrap(),
        "一般檔案"
    );
}

/// 舊看板那一側照 `wf` 的規則發一號。
fn old_board_takes(board: &Path) -> String {
    let file = File::open(board.join(".board.lock")).unwrap();
    file.lock().unwrap();
    let max = (folders(board).iter())
        .chain(&folders(&board.join("archive")))
        .filter_map(|n| n.strip_prefix('C')?.parse::<i64>().ok())
        .max()
        .unwrap_or(0);
    let name = format!("C{}", max + 1);
    std::fs::create_dir(board.join(&name)).expect("舊看板發到已經有的號");
    std::fs::write(board.join(&name).join("item.json"), "{}").unwrap();
    file.unlock().unwrap();
    name
}

#[test]
fn both_sides_at_once_never_share_a_number() {
    let dir = temp_dir("codes-both");
    let board = board(&dir, &["C100"], &[]);
    let w = open_writer(&dir);
    w.handle().number_jobs(Some(board.clone())).unwrap();
    let theirs: Vec<String> = std::thread::scope(|s| {
        #[expect(
            clippy::needless_collect,
            reason = "先全部開起來再一起等；拿掉 collect 會變成一條做完才開下一條"
        )]
        let old: Vec<_> = (0..4)
            .map(|_| s.spawn(|| (0..40).map(|_| old_board_takes(&board)).collect::<Vec<_>>()))
            .collect();
        for _ in 0..4 {
            let h = w.handle();
            s.spawn(move || {
                for i in 0..40 {
                    h.open_job(typed(&format!("{i}"), "fix")).unwrap();
                }
            });
        }
        old.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    // 最後一件可能剛好碰到鎖被占著；再寫一次就補齊。
    any_write(&w, 1, "補齊");
    let ours: Vec<String> = codes(&dir).into_iter().map(Option::unwrap).collect();
    let all: BTreeSet<&String> = ours.iter().chain(&theirs).collect();
    assert_eq!((ours.len(), theirs.len(), all.len()), (160, 160, 320));
}

#[test]
fn old_jobs_are_numbered_in_order_and_reopening_changes_nothing() {
    let dir = temp_dir("codes-backfill");
    let board = board(&dir, &["C990", "M200"], &[]);
    let w = open_writer(&dir);
    for kind in ["fix", "measure", "fix"] {
        w.handle().open_job(typed(kind, kind)).unwrap();
    }
    assert_eq!(codes(&dir), [None, None, None], "沒打開發號就不發");
    let heard = w.handle().subscribe().unwrap();
    w.handle().number_jobs(Some(board.clone())).unwrap();
    let want = some(&["C991", "M201", "C992"]);
    assert_eq!(codes(&dir), want);
    let told: Vec<Changed> = heard.try_iter().collect();
    let each = [1, 2, 3].map(|job| Changed::Job { job, version: 1 });
    assert_eq!(told, each, "補到的每件都要通知畫面");
    // 改種類不換號。
    w.handle()
        .edit_job(EditAct::new(
            1,
            Edit::Type("topic".to_string()),
            Actor::Cli { seen: 1 },
        ))
        .unwrap();
    drop(w);
    let (names, rows) = (folders(&board), dump(&dir.join("foreman.db")));
    for _ in 0..2 {
        let w = open_writer(&dir);
        w.handle().number_jobs(Some(board.clone())).unwrap();
    }
    assert_eq!(codes(&dir), want);
    assert_eq!(folders(&board), names);
    assert_eq!(dump(&dir.join("foreman.db")), rows);
}

/// 搬來的用原號（活的、封存的都算）；兩件寫同一個，先開的拿；舊看板沒有的、格式怪的發新號。
#[test]
fn moved_jobs_keep_their_number() {
    let dir = temp_dir("codes-moved");
    let board = board(&dir, &["C5", "P7", "old-42"], &["C3"]);
    let w = open_writer(&dir);
    w.handle().number_jobs(Some(board.clone())).unwrap();
    for from in ["P7", "C3", "C5", "C5", "old-42", "C1020", "c5"] {
        w.handle().open_job(moved(from, from)).unwrap();
    }
    assert_eq!(
        codes(&dir),
        some(&["P7", "C3", "C5", "C6", "C7", "C8", "C9"])
    );
    assert!(!board.join("C3").exists(), "封存的不在活的那邊多建一個");
}

/// 整批退回舊看板、再搬一次：原號給新搬的，退掉的那件換新號，兩件都通知。
#[test]
fn a_job_moved_again_takes_the_number_back() {
    let dir = temp_dir("codes-again");
    let board = board(&dir, &["C5"], &[]);
    let w = open_writer(&dir);
    let h = w.handle();
    h.number_jobs(Some(board.clone())).unwrap();
    let first = h.open_job(moved("第一次", "C5")).unwrap();
    let other = h.open_job(moved("也寫 C5", "C5")).unwrap();
    store_common::drop_job(&h, first, UNDONE, Actor::Cli { seen: 1 }).unwrap();
    store_common::drop_job(&h, other, "不做了", Actor::Cli { seen: 1 }).unwrap();
    let heard = h.subscribe().unwrap();
    let again = h.open_job(moved("第二次", "C5")).unwrap();
    assert_eq!(codes(&dir), some(&["C7", "C6", "C5"]));
    let told: BTreeSet<JobId> = (heard.try_iter())
        .map(|c| match c {
            Changed::Job { job, .. } => job,
            Changed::Page => 0,
        })
        .collect();
    assert_eq!(told, BTreeSet::from([first, again]));
    assert!(board.join("C7").is_dir());
}

/// 最大號被同名的一般檔案占著：不越過去發指令認不得的號，編號空著、不建資料夾。
#[test]
fn a_number_past_the_last_one_is_never_given() {
    let dir = temp_dir("codes-last");
    let board = board(&dir, &["C999999998"], &[]);
    std::fs::write(board.join("C999999999"), "").unwrap();
    let before = folders(&board);
    let w = open_writer(&dir);
    w.handle().number_jobs(Some(board.clone())).unwrap();
    w.handle().open_job(typed("a", "fix")).unwrap();
    assert_eq!(codes(&dir), [None]);
    assert_eq!(folders(&board), before);
}

/// 自己放棄的（不是整批退回舊看板）不讓號：同一條再搬一次拿新號。
#[test]
fn a_dropped_job_keeps_its_number() {
    let dir = temp_dir("codes-dropped");
    let board = board(&dir, &["C5"], &[]);
    let w = open_writer(&dir);
    let h = w.handle();
    h.number_jobs(Some(board)).unwrap();
    let first = h.open_job(moved("第一次", "C5")).unwrap();
    store_common::drop_job(&h, first, "不做了", Actor::Cli { seen: 1 }).unwrap();
    h.open_job(moved("第二次", "C5")).unwrap();
    assert_eq!(codes(&dir), some(&["C5", "C6"]));
}

/// 資料夾建好了、提交才失敗：記住那個號，中間又有一件寫不進去也還記得，下一件先用它，不會多出資料夾。
/// 那個號後來被別件用原號拿走時，跳到舊看板現在最大的號後面，不踩到舊看板這段期間發的。
#[test]
fn a_number_whose_commit_failed_is_used_next() {
    for taken in [false, true] {
        let dir = temp_dir(&format!("codes-commit-{taken}"));
        let board = board(&dir, &["C5"], &[]);
        drop(open_writer(&dir));
        // 第 1 件到提交那一刻才失敗（外鍵延到提交才查），第 2 件寫列就失敗。
        let sql =
            "CREATE TABLE late (job INTEGER REFERENCES jobs(id) DEFERRABLE INITIALLY DEFERRED);
             CREATE TRIGGER late_one AFTER INSERT ON job_codes WHEN NEW.job_id = 1
             BEGIN INSERT INTO late VALUES (999999); END;
             CREATE TRIGGER broken BEFORE INSERT ON job_codes WHEN NEW.job_id = 2
             BEGIN SELECT RAISE(ABORT, '寫不進去'); END;";
        let conn = rusqlite::Connection::open(dir.join("foreman.db")).unwrap();
        conn.execute_batch(sql).unwrap();
        drop(conn);
        let w = open_writer(&dir);
        w.handle().number_jobs(Some(board.clone())).unwrap();
        for title in ["一", "二"] {
            w.handle().open_job(typed(title, "fix")).unwrap();
        }
        assert_eq!(codes(&dir), [None, None]);
        assert!(board.join("C6").is_dir());
        if taken {
            std::fs::create_dir(board.join("archive/C7")).unwrap();
            w.handle().open_job(moved("搬來的", "C6")).unwrap();
        }
        w.handle().open_job(typed("三", "fix")).unwrap();
        let got = codes(&dir).split_off(2);
        let want: &[&str] = if taken { &["C6", "C8"] } else { &["C6"] };
        assert_eq!(got, some(want));
        assert!(!board.join("C7").exists());
    }
}

/// 寫不進 `job_codes`：開工作照樣成功，資料夾一個都不多，開關幾次也一樣；好了之後重開就補上。
#[test]
fn when_the_table_cannot_be_written_no_folder_is_left() {
    let dir = temp_dir("codes-broken");
    let board = board(&dir, &["C5"], &[]);
    let db = dir.join("foreman.db");
    drop(open_writer(&dir));
    let sql = |text: &str| {
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute_batch(text)
            .unwrap();
    };
    sql(
        "CREATE TRIGGER broken BEFORE INSERT ON job_codes BEGIN SELECT RAISE(ABORT, '寫不進去'); END;",
    );
    let before = folders(&board);
    for round in 0..3 {
        let w = open_writer(&dir);
        w.handle().number_jobs(Some(board.clone())).unwrap();
        w.handle()
            .open_job(typed(&format!("{round}"), "fix"))
            .unwrap();
    }
    assert_eq!(codes(&dir), [None, None, None]);
    assert_eq!(folders(&board), before);
    sql("DROP TRIGGER broken;");
    let w = open_writer(&dir);
    w.handle().number_jobs(Some(board)).unwrap();
    assert_eq!(codes(&dir), some(&["C6", "C7", "C8"]));
}

/// 指到的不像舊看板：不發號、不建東西。
#[test]
fn a_folder_that_is_not_the_old_board_gives_no_numbers() {
    let dir = temp_dir("codes-wrong-folder");
    let empty = dir.join("empty");
    let only_lock = dir.join("only-lock");
    for d in [&empty, &only_lock] {
        std::fs::create_dir(d).unwrap();
    }
    File::create(only_lock.join(".board.lock")).unwrap();
    let no_lock = board(&dir, &["C5"], &[]);
    std::fs::remove_file(no_lock.join(".board.lock")).unwrap();
    for board in [&empty, &only_lock, &no_lock, &dir.join("not-there")] {
        let before = board.exists().then(|| folders(board));
        let w = open_writer(&dir);
        w.handle().number_jobs(Some(board.clone())).unwrap();
        w.handle().open_job(typed("a", "fix")).unwrap();
        drop(w);
        assert!(codes(&dir).iter().all(Option::is_none), "{board:?}");
        assert_eq!(board.exists().then(|| folders(board)), before, "{board:?}");
    }
}

/// 鎖被占住：工作照開、編號空著；放開後下一次寫入補上，畫面收到那件的通知。
#[test]
fn a_busy_board_is_filled_in_later() {
    let dir = temp_dir("codes-busy");
    let board = board(&dir, &["C5"], &[]);
    let w = open_writer(&dir);
    w.handle().number_jobs(Some(board.clone())).unwrap();
    let held = File::open(board.join(".board.lock")).unwrap();
    held.lock().unwrap();
    let job = w.handle().open_job(typed("a", "fix")).unwrap();
    assert_eq!(codes(&dir), [None]);
    held.unlock().unwrap();
    let heard = w.handle().subscribe().unwrap();
    // 不動工作的一次寫入：自己發一則整頁的，另一則是補號那件。
    w.handle().web_open().unwrap();
    assert_eq!(codes(&dir), some(&["C6"]));
    let told: Vec<Changed> = heard.try_iter().collect();
    assert_eq!(told, [Changed::Page, Changed::Job { job, version: 1 }]);
}

/// 舊看板一時不見：恢復後過一陣子的下一次寫入補上，不用重開。
#[test]
fn a_board_that_comes_back_is_used_again() {
    let dir = temp_dir("codes-back");
    let board = board(&dir, &["C5"], &[]);
    let away = dir.join("away");
    std::fs::rename(&board, &away).unwrap();
    let w = open_writer(&dir);
    w.handle().number_jobs(Some(board.clone())).unwrap();
    let job = w.handle().open_job(typed("a", "fix")).unwrap();
    std::fs::rename(&away, &board).unwrap();
    std::thread::sleep(Duration::from_millis(5_200));
    any_write(&w, job, "改標題");
    assert_eq!(codes(&dir), some(&["C6"]));
}

/// 佔號的資料夾被清掉：重開時補回來；原號那條被封存的，不在活的那邊多建。
#[test]
fn missing_folders_come_back_on_the_next_start() {
    let dir = temp_dir("codes-restore");
    let board = board(&dir, &["C5"], &[]);
    let w = open_writer(&dir);
    w.handle().number_jobs(Some(board.clone())).unwrap();
    w.handle().open_job(typed("a", "fix")).unwrap();
    w.handle().open_job(moved("b", "C5")).unwrap();
    drop(w);
    std::fs::remove_dir(board.join("C6")).unwrap();
    std::fs::rename(board.join("C5"), board.join("archive/C5")).unwrap();
    std::fs::create_dir(board.join("P1")).unwrap();
    let w = open_writer(&dir);
    w.handle().number_jobs(Some(board.clone())).unwrap();
    assert!(board.join("C6").is_dir());
    assert!(!board.join("C5").exists());
}

/// 沒給舊看板（測試、測試環境、開發版）：只看自己發過的，一個資料夾都不建。
#[test]
fn without_a_board_no_folder_is_made() {
    let dir = temp_dir("codes-no-board");
    let w = open_writer(&dir);
    let before = folders(&dir);
    w.handle().number_jobs(None).unwrap();
    for kind in ["fix", "topic", "fix"] {
        w.handle().open_job(typed(kind, kind)).unwrap();
    }
    assert_eq!(codes(&dir), some(&["C1", "T1", "C2"]));
    // 大得離譜的原號不照用，也不會讓後面的加到爆。
    let huge = format!("C{}", i64::MAX);
    w.handle().open_job(moved("打錯的", &huge)).unwrap();
    assert_eq!(codes(&dir)[3..], some(&["C3"]));
    // 用到認得的最大號就停：發出去的每一號，指令都要認得。
    w.handle().open_job(moved("最大", "C999999999")).unwrap();
    w.handle().open_job(typed("用完了", "fix")).unwrap();
    let last = [Some("C999999999".to_string()), None];
    assert_eq!(codes(&dir)[4..], last);
    assert_eq!(folders(&dir), before);
}

/// `job show`、`--after` 收編號（大小寫都行）與內部數字；`job list`、`job show` 印編號；沒編號的印數字。
#[test]
fn commands_take_and_print_the_number() {
    let dir = temp_dir("codes-cli");
    let board = board(&dir, &["C1003"], &[]);
    let w = open_writer(&dir);
    w.handle().number_jobs(Some(board)).unwrap();
    w.handle().open_job(typed("第一件", "fix")).unwrap();
    w.handle().open_job(typed("第二件", "fix")).unwrap();
    drop(w);
    let w = open_writer(&dir);
    w.handle().open_job(typed("還沒編號", "fix")).unwrap();
    drop(w);
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .arg("job")
            .args(args)
            .arg("--db")
            .arg(dir.join("foreman.db"))
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        (out.status.code().unwrap(), text)
    };
    for id in ["C1004", "c1004", "1"] {
        let (code, text) = run(&["show", id]);
        assert_eq!(code, 0, "{text}");
        assert!(text.starts_with("工作 C1004「第一件」"), "{id}：{text}");
    }
    let (_, list) = run(&["list"]);
    let heads: Vec<&str> = (list.lines())
        .map(|l| l.trim_start().split("  ").next().unwrap())
        .collect();
    assert_eq!(heads, ["C1004", "C1005", "3"], "{list}");
    let (code, text) = run(&["show", "C9"]);
    assert_eq!((code, text.trim()), (1, "沒有照做：工作 C9 不存在"));
    // 旗標寫在子指令前面也認得；不收編號的指令、旗標的值（標題）裡寫的編號不換。
    let (code, text) = run(&["--seen", "1", "show", "C1005"]);
    assert!(code == 2 && !text.contains("收到「C1005」"), "{text}");
    // 別的字打錯時講那個字，不怪編號。
    for (args, want) in [
        (&["lsit", "C77"][..], "job 底下沒有「lsit」這個指令"),
        (&["show", "C77", "--bogus"], "不認得 --bogus"),
    ] {
        let (code, text) = run(args);
        assert!(code == 2 && text.contains(want), "{text}");
    }
    // 資料檔壞了、還沒建，也跟給數字時同一句。
    std::fs::write(dir.join("bad.db"), "不是資料檔").unwrap();
    for (db, args, want) in [
        (
            "bad.db",
            &["lsit", "C77"][..],
            "job 底下沒有「lsit」這個指令",
        ),
        (
            "none.db",
            &["show", "C77"],
            "工作 C77 不存在（資料檔還沒建）",
        ),
    ] {
        let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
        c.arg("job").args(args).arg("--db").arg(dir.join(db));
        let out = c.output().unwrap();
        let text = [out.stdout, out.stderr].concat();
        let text = String::from_utf8_lossy(&text);
        assert!(text.contains(want), "{text}");
    }
    let (_, text) = run(&["list", "C1005"]);
    assert!(text.contains("收到「C1005」"), "{text}");
    let (_, text) = run(&["--title", "C77", "new", "/nonexistent.toml"]);
    assert!(!text.contains("C77 不存在"), "{text}");
    let wait = [
        "wait",
        "C1005",
        "--seen",
        "1",
        "--after",
        "c1004",
        "--why",
        "C1 做完才做",
    ];
    let (code, text) = run(&wait);
    assert_eq!(code, 0, "{text}");
    let reader = Reader::open(&dir.join("foreman.db")).unwrap();
    let Some(Read::Ok(second)) = reader.job(2).unwrap() else {
        panic!("讀不到第二件");
    };
    assert_eq!(second.row.waits, [1]);
}

/// 程式組的句子裡「工作 <數字>」與接工作的指令換成編號；數東西的、接件號的指令、查不到的不換。
#[test]
fn program_sentences_name_jobs_by_code() {
    let code = |id: JobId| (id == 82).then(|| "C1038".to_string());
    for (text, want) in [
        (
            "沒有照做：工作 82 現在是第 7 版；先 foreman job show 82 再決定",
            "沒有照做：工作 C1038 現在是第 7 版；先 foreman job show C1038 再決定",
        ),
        (
            "工作 82 件、工作 82件、工作 82 分",
            "工作 82 件、工作 82件、工作 82 分",
        ),
        (
            "工作 820、工作 82a、工作 8、工作 ",
            "工作 820、工作 82a、工作 8、工作 ",
        ),
        ("工作 820 件", "工作 820 件"),
        (
            "foreman job settle 82；foreman job switch-back 82；foreman job list 82",
            "foreman job settle 82；foreman job switch-back C1038；foreman job list 82",
        ),
        (
            "在統籌工作 82「工作 82」底下",
            "在統籌工作 C1038「工作 C1038」底下",
        ),
    ] {
        assert_eq!(with_codes(text, code), want);
    }
}

/// 指令回的話（被擋的原因、照抄的那行、做完的那句）寫編號；還沒編號的寫數字；使用者寫的標題照原樣。
#[test]
fn replies_name_jobs_by_code() {
    let dir = temp_dir("codes-reply");
    let board = board(&dir, &["C1003"], &[]);
    let w = open_writer(&dir);
    w.handle().number_jobs(Some(board)).unwrap();
    w.handle().open_job(typed("接著工作 2 做", "fix")).unwrap();
    w.handle().open_job(typed("第二件", "fix")).unwrap();
    drop(w);
    let w = open_writer(&dir);
    w.handle().open_job(typed("還沒編號", "fix")).unwrap();
    drop(w);
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .arg("job")
            .args(args)
            .arg("--db")
            .arg(dir.join("foreman.db"))
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        (out.status.code().unwrap(), text)
    };
    // 版本號不對：原因與照抄的那行都寫編號（`report` 與 `Ctx::cmd`）。
    let (code, text) = run(&["approve", "1", "--seen", "9"]);
    assert_eq!(code, 1, "{text}");
    assert!(
        text.starts_with("沒有照做：工作 C1004 現在是第 1 版")
            && text.contains("foreman job show C1004 --db"),
        "{text}"
    );
    let (_, text) = run(&["approve", "3", "--seen", "9"]);
    assert!(text.starts_with("沒有照做：工作 3 現在是第 1 版"), "{text}");
    // 使用者寫的標題裡的「工作 2」不換。
    let (_, text) = run(&["show", "C1004"]);
    assert!(text.starts_with("工作 C1004「接著工作 2 做」"), "{text}");
    // 直接印的照抄那行（`Ctx::cmd`，沒經過 `report`）：不在本週的，後面接「要它動先 foreman job start …」。
    let wait = [
        "wait",
        "C1005",
        "--seen",
        "1",
        "--after",
        "C1004",
        "--why",
        "先做完",
    ];
    let (code, text) = run(&wait);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("foreman job start C1005 --seen 2"), "{text}");
    // 做完的那句（`act.rs`）。
    let (code, text) = run(&["drop", "C1005", "--seen", "2", "--reason", "不做了"]);
    assert_eq!(
        (code, text.trim()),
        (0, "放棄了工作 C1005（第 3 版）：不做了")
    );
    // 錯誤那句：整句都是程式組的換；夾著別人寫的字的照原樣，不然會改到使用者原話、AI 引的句子。
    let ctx = Ctx {
        db: dir.join("foreman.db"),
        db_flag: None,
    };
    assert_eq!(shown(&ctx, &StoreError::NoSuchJob(1)), "工作 C1004 不存在");
    let said = "尚有 1 項未定案，暫不合併：（「工作 1 做完再合」）".to_string();
    assert_eq!(
        shown(&ctx, &StoreError::StillTalking(said.clone())),
        format!("{said}；資料檔沒有改")
    );
    let lane = StoreError::LaneRefused("沒有叫「工作 1 那條」的".to_string());
    assert_eq!(shown(&ctx, &lane), "沒有叫「工作 1 那條」的");
}

/// 正式版第一次補號之前，在副本上跑一次給人看：`FOREMAN_CODES_DB` 是資料檔的副本、`FOREMAN_CODES_BOARD` 是舊看板的
/// 複本（只要資料夾名、含 `archive/`、放一個空的 `.board.lock`）。只開檔、補號、印對照表，不起控制程式。
/// 兩個都要在 `/tmp` 底下：指到正式的那份就停。
#[test]
#[ignore = "手動跑：要給副本的路徑"]
fn show_the_first_fill_on_a_copy() {
    let path = |name: &str| {
        let p = PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("沒給 {name}")));
        let real = p.canonicalize().unwrap();
        assert!(real.starts_with("/tmp"), "{name} 要是 /tmp 底下的副本");
        real
    };
    let (db, board) = (path("FOREMAN_CODES_DB"), path("FOREMAN_CODES_BOARD"));
    let jobs = |sql: &str| -> Vec<String> {
        let conn = rusqlite::Connection::open(&db).unwrap();
        let mut stmt = conn.prepare(sql).unwrap();
        let n = stmt.column_count();
        let rows = stmt.query_map([], |r| {
            (0..n)
                .map(|i| Ok(format!("{:?}", r.get_ref(i)?)))
                .collect::<Result<Vec<_>, _>>()
        });
        rows.unwrap().map(|r| r.unwrap().join("|")).collect()
    };
    let columns: Vec<String> = {
        let conn = rusqlite::Connection::open(&db).unwrap();
        let mut stmt = conn
            .prepare("SELECT name FROM pragma_table_info('jobs')")
            .unwrap();
        let names = stmt.query_map([], |r| r.get(0)).unwrap();
        names.collect::<Result<_, _>>().unwrap()
    };
    // 升版前有的欄位，一欄都不能變。
    let sql = format!("SELECT {} FROM jobs ORDER BY id", columns.join(", "));
    let before = jobs(&sql);
    let names = folders(&board);
    let w = Writer::open(&db, clock()).unwrap();
    w.handle().number_jobs(Some(board.clone())).unwrap();
    drop(w);
    assert_eq!(jobs(&sql), before, "工作那張表變了");
    let reader = Reader::open(&db).unwrap();
    println!("| 原本 | 新編號 | 種類 | 標題 |\n|---|---|---|---|");
    for read in reader.jobs().unwrap() {
        let (id, code, kind, title) = match read {
            Read::Ok(r) => (r.row.id, r.row.code, r.row.work_type, r.row.title),
            Read::Unreadable(u) => (u.id, u.code, u.work_type, u.title),
        };
        println!(
            "| {id} | {} | {} | {title} |",
            code.expect("有一件沒編到"),
            kind.unwrap_or_default()
        );
    }
    let made: Vec<String> = folders(&board).difference(&names).cloned().collect();
    println!("新建的資料夾 {} 個：{}", made.len(), made.join(" "));
}
