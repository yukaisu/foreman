//! `foreman outputs show|move|back` 整支跑起來：搬到哪、不搬的原因、碼對不上不搬、每個中途點停掉再下一次接得完、搬回。
//!
//! 邊界：真的起編好的執行檔、真的資料檔與暫存資料夾裡的真檔案；工作與產出資料夾由測試行程用 `Writer` 造（還沒編號，
//! 名字是 `工作<內部數字>-<短名>`）。中途點照 `steps.rs` 說的樣子由測試自己擺出來（記錄檔、捷徑、資料檔），
//! 不去砍執行到一半的程式。控制程式沒開，寫資料檔走自己拿寫入權那條路（通道那條見 tests/inbox_wire.rs 的樣本）。
//! 保護不到：真的在對調的那一瞬間被砍（對調是檔案系統的一個動作，前後兩種樣子都有測）；跨磁碟（測試只有一顆）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::writer::Writer;
use foreman::store::{JobId, Ledger, LedgerAct, OutputsMove, OutputsMoved};
use foreman::worker::outputs::dir_name;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use store_common::{clock, new_job, temp_dir};

struct Out {
    code: Option<i32>,
    out: String,
    err: String,
}

struct Site {
    dir: PathBuf,
    db: PathBuf,
    /// 設給 foreman 專案的產出位置底下的 `lines/`。
    lines: PathBuf,
}

/// 一件有產出資料夾的工作：編號、舊位置、該搬去的位置。
struct Made {
    job: JobId,
    old: PathBuf,
    new: PathBuf,
}

fn site(name: &str) -> Site {
    let dir = temp_dir(&format!("outputs-move-{name}"));
    let home = dir.join("tooling-outputs");
    std::fs::create_dir_all(home.join("lines")).unwrap();
    let w = Writer::open(&dir.join("foreman.db"), clock()).unwrap();
    w.handle()
        .project_outputs("foreman", Some(home.to_str().unwrap()))
        .unwrap();
    Site {
        db: dir.join("foreman.db"),
        lines: home.join("lines"),
        dir,
    }
}

impl Site {
    fn writer(&self) -> Writer {
        Writer::open(&self.db, clock()).unwrap()
    }

    /// 開一件工作，在舊的上層 `out/` 造它的產出資料夾（兩個檔、一個子資料夾裡的檔）並記進資料檔。
    fn made(&self, title: &str) -> Made {
        let w = self.writer();
        let h = w.handle();
        let job = h.open_job(new_job(title)).unwrap();
        let old = self.dir.join("out").join(format!("{job}-{title}"));
        std::fs::create_dir_all(old.join("mockups/1")).unwrap();
        std::fs::write(old.join("報告.md"), format!("{title} 的報告")).unwrap();
        std::fs::write(old.join("mockups/1/a.png"), "圖").unwrap();
        let write = Ledger::OutputDir {
            dir: old.to_str().unwrap().to_string(),
        };
        h.ledger(LedgerAct { job, run: 1, write }).unwrap();
        let new = self.lines.join(dir_name(job, None, title));
        Made { job, old, new }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
        cmd.args(args)
            .arg("--db")
            .arg(&self.db)
            .env("HOME", &self.dir)
            .env("XDG_DATA_HOME", &self.dir)
            .env_remove("FOREMAN_JOB")
            .env_remove("FOREMAN_RUN")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    fn run(&self, args: &[&str]) -> Out {
        let o = self.command(args).output().unwrap();
        Out {
            code: o.status.code(),
            out: String::from_utf8(o.stdout).unwrap(),
            err: String::from_utf8(o.stderr).unwrap(),
        }
    }

    /// `show` 印的碼。
    fn code(&self) -> String {
        let o = self.run(&["outputs", "show"]);
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
        let at = o.out.find("--code ").expect(&o.out) + "--code ".len();
        o.out[at..].split_whitespace().next().unwrap().to_string()
    }

    fn moved(&self) -> Out {
        let code = self.code();
        self.run(&["outputs", "move", "--code", &code])
    }

    /// 資料檔記的（位置, 搬之前在哪）。
    fn row(&self, job: JobId) -> (String, Option<String>) {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let sql = "SELECT dir, was FROM outputs WHERE job_id = ?1";
        conn.query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    }

    fn journal(&self) -> PathBuf {
        self.dir.join("foreman.db.outputs-move.json")
    }

    /// 擺一筆記錄檔，跟程式寫的同一個樣子。
    fn note(&self, m: &Made, back: bool) {
        let text = format!(
            r#"{{"moves":[{{"job":{},"back":{back},"old":"{}","new":"{}","files":2,"bytes":{}}}]}}"#,
            m.job,
            m.old.display(),
            m.new.display(),
            bytes(&m.old.join("報告.md")) + 3
        );
        std::fs::write(self.journal(), text).unwrap();
    }

    fn running(&self, job: JobId) {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let sql = "INSERT INTO runs (job_id, run, step, entry, started_at) VALUES (?1, 1, 0, 1, 0)";
        conn.execute(sql, [job]).unwrap();
    }

    fn ended(&self, job: JobId) {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let sql = "UPDATE runs SET ended_at = 1, result = 'passed' WHERE job_id = ?1";
        conn.execute(sql, [job]).unwrap();
    }
}

fn bytes(p: &Path) -> u64 {
    std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

/// 搬好的樣子：新位置是真的資料夾、檔都在；舊位置是指到新位置的捷徑、從那裡讀得到；資料檔記新位置、was 記舊位置。
fn moved_ok(s: &Site, m: &Made) {
    let real = std::fs::symlink_metadata(&m.new).unwrap();
    assert!(real.is_dir(), "{} 要是真的資料夾", m.new.display());
    assert_eq!(std::fs::read_link(&m.old).unwrap(), m.new);
    assert!(m.old.join("mockups/1/a.png").is_file(), "從舊路徑讀不到");
    assert!(m.new.join("報告.md").is_file());
    let want = (
        m.new.to_str().unwrap().into(),
        m.old.to_str().map(Into::into),
    );
    assert_eq!(s.row(m.job), want);
}

/// 搬回的樣子：舊位置是真的資料夾、新位置不在、資料檔記舊位置、was 清掉。
fn back_ok(s: &Site, m: &Made) {
    assert!(std::fs::symlink_metadata(&m.old).unwrap().is_dir());
    assert!(std::fs::symlink_metadata(&m.new).is_err(), "新位置要清掉");
    assert!(m.old.join("mockups/1/a.png").is_file());
    assert_eq!(s.row(m.job), (m.old.to_str().unwrap().into(), None));
}

#[test]
fn show_moves_with_the_code_and_back_puts_it_back() {
    let s = site("all");
    let a = s.made("feat(web):-介面用字改成正式的軟體用語");
    let b = s.made("plan(test-time):-盤點");
    let o = s.run(&["outputs", "show"]);
    assert_eq!(o.code, Some(0), "{}", o.err);
    assert!(o.out.contains("會搬 2 件"), "{}", o.out);
    assert!(
        o.out.contains(&format!("到 {}", a.new.display())),
        "{}",
        o.out
    );
    assert!(o.out.contains("2 個檔"), "{}", o.out);
    assert!(
        !a.new.to_string_lossy().contains(['(', ':']),
        "名字不能有括號冒號"
    );

    let o = s.run(&["outputs", "move"]);
    assert_eq!(o.code, Some(1), "沒帶碼要不搬：{}", o.out);
    let o = s.run(&["outputs", "move", "--code", "00000000"]);
    assert_eq!(o.code, Some(1), "{}", o.out);
    assert!(o.out.contains("對不上"), "{}", o.out);
    assert!(
        std::fs::symlink_metadata(&a.old).unwrap().is_dir(),
        "碼不對還搬了"
    );

    let o = s.moved();
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(o.out.contains("搬好了 2 件"), "{}", o.out);
    moved_ok(&s, &a);
    moved_ok(&s, &b);
    assert!(!s.journal().exists(), "做完記錄檔要刪掉");
    let o = s.run(&["outputs", "show"]);
    assert!(o.out.contains("沒有要搬的"), "{}", o.out);
    assert!(o.out.contains("之前搬過 2 件"), "{}", o.out);

    let o = s.run(&["outputs", "back", &a.job.to_string()]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    back_ok(&s, &a);
    moved_ok(&s, &b);
    let o = s.run(&["outputs", "back", &a.job.to_string()]);
    assert_eq!(o.code, Some(1), "沒搬過的不能搬回：{}", o.out);
    assert!(o.out.contains("沒搬過"), "{}", o.out);
}

#[test]
fn ones_that_cannot_move_say_why_and_the_rest_move() {
    let s = site("stay");
    let ok = s.made("照搬");
    let run = s.made("正在跑");
    s.running(run.job);
    let gone = s.made("不在了");
    std::fs::remove_dir_all(&gone.old).unwrap();
    let taken = s.made("被占");
    std::fs::create_dir_all(&taken.new).unwrap();
    std::fs::write(taken.new.join("別人的.md"), "別人").unwrap();

    let o = s.run(&["outputs", "show"]);
    assert!(o.out.contains("會搬 1 件"), "{}", o.out);
    assert!(o.out.contains("不搬 3 件"), "{}", o.out);
    assert!(o.out.contains("正在跑"), "{}", o.out);
    assert!(o.out.contains("不在"), "{}", o.out);
    assert!(o.out.contains("已經有東西"), "{}", o.out);
    let o = s.moved();
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    moved_ok(&s, &ok);
    assert!(std::fs::symlink_metadata(&run.old).unwrap().is_dir());
    assert_eq!(
        std::fs::read_to_string(taken.new.join("別人的.md")).unwrap(),
        "別人",
        "新位置原有的不能動"
    );
}

#[test]
fn a_list_changed_after_seen_is_not_moved() {
    let s = site("changed");
    let a = s.made("看過又變");
    let code = s.code();
    std::fs::write(a.old.join("新的.md"), "多一個").unwrap();
    let o = s.run(&["outputs", "move", "--code", &code]);
    assert_eq!(o.code, Some(1), "{}", o.out);
    assert!(std::fs::symlink_metadata(&a.old).unwrap().is_dir());
}

/// 每一個中途點：照記錄接著做，結果跟一次做完一樣。
#[test]
fn every_stop_on_the_way_resumes() {
    for at in ["noted", "placed", "swapped", "recorded"] {
        let s = site(&format!("resume-{at}"));
        let m = s.made("搬到一半");
        s.note(&m, false);
        if at != "noted" {
            std::os::unix::fs::symlink(&m.new, &m.new).unwrap();
        }
        if at == "swapped" || at == "recorded" {
            std::fs::remove_file(&m.new).unwrap();
            std::fs::rename(&m.old, &m.new).unwrap();
            std::os::unix::fs::symlink(&m.new, &m.old).unwrap();
        }
        if at == "recorded" {
            let w = s.writer();
            let done = w.handle().move_outputs(OutputsMove {
                job: m.job,
                from: m.old.to_str().unwrap().into(),
                to: m.new.to_str().unwrap().into(),
                was: m.old.to_str().map(Into::into),
            });
            assert_eq!(done.unwrap(), OutputsMoved::Done);
        }
        let o = s.run(&["outputs", "show"]);
        assert!(o.out.contains("上次停在"), "{at}：{}", o.out);
        let o = s.moved();
        assert_eq!(o.code, Some(0), "{at}：{}{}", o.out, o.err);
        moved_ok(&s, &m);
        assert!(!s.journal().exists(), "{at}：記錄檔要刪掉");
    }
}

/// 搬回先改資料檔再對調：停在資料檔改好（還沒對調）、對調好（還沒刪捷徑）都接得完。停在資料檔改好時，
/// 資料檔記的舊位置是指到新位置的捷徑，正在跑的照樣放得進去；接著做時以現在的檔數為準。
/// 把搬回改回先對調、後改資料檔，「recorded」那一輪的樣子判不出來、會紅。
#[test]
fn a_stopped_back_resumes() {
    for at in ["recorded", "swapped"] {
        let s = site(&format!("back-{at}"));
        let m = s.made("搬回一半");
        assert_eq!(s.moved().code, Some(0));
        s.note(&m, true);
        {
            let w = s.writer();
            let done = w.handle().move_outputs(OutputsMove {
                job: m.job,
                from: m.new.to_str().unwrap().into(),
                to: m.old.to_str().unwrap().into(),
                was: None,
            });
            assert_eq!(done.unwrap(), OutputsMoved::Done);
        }
        if at == "recorded" {
            let at_row = PathBuf::from(s.row(m.job).0);
            std::fs::write(at_row.join("停下時放的.md"), "放得進去").unwrap();
        } else {
            std::fs::remove_file(&m.old).unwrap();
            std::fs::rename(&m.new, &m.old).unwrap();
            std::os::unix::fs::symlink(&m.new, &m.new).unwrap();
        }
        let o = s.run(&["outputs", "show"]);
        assert!(o.out.contains("搬回停在一半"), "{at}：{}", o.out);
        let o = s.run(&["outputs", "back", &m.job.to_string()]);
        assert_eq!(o.code, Some(0), "{at}：{}{}", o.out, o.err);
        back_ok(&s, &m);
        assert!(!s.journal().exists());
        if at == "recorded" {
            assert!(o.out.contains("以現在為準"), "{}", o.out);
            assert!(m.old.join("停下時放的.md").is_file());
        }
    }
}

/// 正在跑時下搬回：寫資料檔那一步擋下，資料夾、資料檔、記錄檔都沒動；跑完再下一次搬得回。
/// 把搬回改成先對調、後改資料檔，擋下時新位置已經變成指向自己的捷徑、紅。
#[test]
fn a_running_job_is_not_moved_back() {
    let s = site("back-running");
    let m = s.made("跑的時候搬回");
    assert_eq!(s.moved().code, Some(0));
    s.running(m.job);
    let o = s.run(&["outputs", "back", &m.job.to_string()]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(o.out.contains("還沒搬回"), "{}", o.out);
    moved_ok(&s, &m);
    assert!(!s.journal().exists(), "擋下時不留記錄");
    s.ended(m.job);
    let o = s.run(&["outputs", "back", &m.job.to_string()]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    back_ok(&s, &m);

    // 搬過去停在核對（記錄檔還留著那筆）時在跑、下搬回：被擋下，原本那筆照樣留著。
    let s = site("back-running-kept");
    let m = s.made("停在核對");
    assert_eq!(s.moved().code, Some(0));
    s.note(&m, false);
    let kept = std::fs::read_to_string(s.journal()).unwrap();
    s.running(m.job);
    let o = s.run(&["outputs", "back", &m.job.to_string()]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    let now: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(s.journal()).unwrap()).unwrap();
    let was: serde_json::Value = serde_json::from_str(&kept).unwrap();
    assert_eq!(now, was, "原本那筆要放回去");
}

/// 搬過去停在還沒對調（還沒動任何資料夾）：`back` 拿掉占位與記錄，舊資料夾沒動，之後照樣搬得了。
/// 停在對調好、資料檔還沒改的不收搬回，要先搬完。
#[test]
fn a_move_not_yet_swapped_can_be_cancelled() {
    let s = site("cancel");
    let m = s.made("搬過去一半");
    s.note(&m, false);
    std::os::unix::fs::symlink(&m.new, &m.new).unwrap();
    let o = s.run(&["outputs", "back", &m.job.to_string()]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(o.out.contains("還沒搬過去"), "{}", o.out);
    assert!(std::fs::symlink_metadata(&m.old).unwrap().is_dir());
    assert!(std::fs::symlink_metadata(&m.new).is_err(), "占位要拿掉");
    assert!(!s.journal().exists());
    assert_eq!(s.moved().code, Some(0));
    moved_ok(&s, &m);

    let s = site("cancel-late");
    let m = s.made("對調好了");
    s.note(&m, false);
    std::fs::rename(&m.old, &m.new).unwrap();
    std::os::unix::fs::symlink(&m.new, &m.old).unwrap();
    let o = s.run(&["outputs", "back", &m.job.to_string()]);
    assert_eq!(o.code, Some(1), "{}", o.out);
    assert!(
        o.out.contains("先下 foreman outputs move 搬完"),
        "{}",
        o.out
    );
    assert!(s.journal().exists());
}

/// 記下之後、占位之前，新位置被別人放了真的資料夾：看不出停在哪，列成不搬，兩邊都不動。
/// 拿掉 `stage` 裡「出發處要是指到新位置的捷徑」那半，會把別人的資料夾當成對調好、紅。
#[test]
fn someone_elses_folder_at_the_new_spot_is_left_alone() {
    let s = site("other");
    let m = s.made("被別人占了");
    s.note(&m, false);
    std::fs::create_dir_all(&m.new).unwrap();
    std::fs::write(m.new.join("別人的.md"), "別人").unwrap();
    let o = s.run(&["outputs", "show"]);
    assert!(o.out.contains("看不出停在哪"), "{}", o.out);
    let o = s.run(&["outputs", "move", "--code", "00000000"]);
    assert_eq!(o.code, Some(0), "沒有要搬的：{}", o.out);
    assert!(std::fs::symlink_metadata(&m.old).unwrap().is_dir());
    assert_eq!(
        std::fs::read_to_string(m.new.join("別人的.md")).unwrap(),
        "別人"
    );
    assert_eq!(s.row(m.job), (m.old.to_str().unwrap().into(), None));
}

/// 編了號的工作：產出資料夾已經在 `lines/C12-舊短名`、之後改了標題，同一層那個同編號的就是它自己，不列；
/// 同一層另有別的 `C12-…` 資料夾時列成不搬、寫是哪一個。拿掉「同編號就是自己」或「同編號的不搬」任一道都會紅。
#[test]
fn a_folder_with_the_same_code_is_itself_or_keeps_it_from_moving() {
    let s = site("same-code");
    let m = s.made("新標題");
    let own = s.lines.join("C12-舊短名");
    std::fs::rename(&m.old, &own).unwrap();
    {
        let conn = rusqlite::Connection::open(&s.db).unwrap();
        let sql = "INSERT INTO job_codes (job_id, letter, num) VALUES (?1, 'C', 12)";
        conn.execute(sql, [m.job]).unwrap();
        let sql = "UPDATE outputs SET dir = ?2 WHERE job_id = ?1";
        conn.execute(sql, rusqlite::params![m.job, own.to_str().unwrap()])
            .unwrap();
    }
    let o = s.run(&["outputs", "show"]);
    assert!(o.out.contains("沒有要搬的"), "{}", o.out);
    assert!(!o.out.contains("同編號"), "{}", o.out);

    let other = s.lines.join("C12-a");
    std::fs::create_dir_all(&other).unwrap();
    let o = s.run(&["outputs", "show"]);
    assert!(o.out.contains("不搬 1 件"), "{}", o.out);
    let want = format!("同編號的 {}", other.display());
    assert!(o.out.contains(&want), "{}", o.out);
}

/// 記錄檔裡停在記下、還沒對調的那件正在跑：列成不搬，`move` 不放占位、不對調。拿掉那道判斷會紅。
#[test]
fn a_half_move_not_yet_swapped_waits_while_running() {
    let s = site("half-running");
    let m = s.made("停在記下又在跑");
    s.note(&m, false);
    s.running(m.job);
    let o = s.run(&["outputs", "show"]);
    assert!(
        o.out.contains("正在跑，跑完再看一次（上次停在"),
        "{}",
        o.out
    );
    let o = s.run(&["outputs", "move", "--code", "00000000"]);
    assert_eq!(o.code, Some(0), "沒有要搬的：{}{}", o.out, o.err);
    assert!(std::fs::symlink_metadata(&m.new).is_err(), "不能放占位");
    assert!(std::fs::symlink_metadata(&m.old).unwrap().is_dir());
    s.ended(m.job);
    assert_eq!(s.moved().code, Some(0));
    moved_ok(&s, &m);
}

/// 對調好之後這件剛好開始跑：資料檔不改、停在這一步，舊路徑照樣讀得到、放得進去；跑完再下一次，以現在的檔數為準接完。
/// 拿掉寫資料檔那道「有還沒結束的執行」，這支會紅；拿掉接著做時重數，會一直停在「檔數不一樣」、紅。
#[test]
fn a_running_job_is_not_recorded_until_it_ends() {
    let s = site("running");
    let m = s.made("正在跑的不搬");
    s.note(&m, false);
    std::fs::rename(&m.old, &m.new).unwrap();
    std::os::unix::fs::symlink(&m.new, &m.old).unwrap();
    s.running(m.job);
    let o = s.moved();
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(o.out.contains("剛好開始跑了"), "{}", o.out);
    assert_eq!(s.row(m.job), (m.old.to_str().unwrap().into(), None));
    assert!(m.old.join("報告.md").is_file(), "舊路徑要讀得到");
    std::fs::write(m.old.join("跑的時候放的.md"), "AI 交的").unwrap();
    s.ended(m.job);
    let o = s.moved();
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(o.out.contains("以現在為準"), "{}", o.out);
    assert!(o.out.contains("3 個檔"), "{}", o.out);
    moved_ok(&s, &m);
    assert!(m.new.join("跑的時候放的.md").is_file());
}

#[test]
fn ai_started_by_a_worker_cannot_move() {
    let s = site("ai");
    let m = s.made("工作裡的 AI");
    let code = s.code();
    let mut cmd = s.command(&["outputs", "move", "--code", &code]);
    cmd.env_remove("FOREMAN_TEST_AS").env("FOREMAN_JOB", "3");
    let o = cmd.output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(
        std::fs::symlink_metadata(&m.old).unwrap().is_dir(),
        "被擋了還搬"
    );
    assert!(!s.journal().exists());
}
