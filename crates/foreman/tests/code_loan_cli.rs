//! 拿程式到編輯器改的指令那頭（`cmd_job/loan.rs`）：拿過來整理好資料夾、記 `lent`；交還、沒改到就放手、收進 stash 不收；
//! 不改了先列、另存、還原、找得回；同一件兩道同時跑第二道不動；被砍在中間再下同一行接得上；換分頁後舊分頁交還不了。
//!
//! 邊界：真的資料檔、寫入的執行緒、兩份資料夾與使用者的 repo，工作照一份小表由真的巡查、工人、假 AI 走到合併關
//! （要能用 `systemctl --user`，同 `workspace_flow.rs`）。指令的三支函式直接叫，下指令的是誰由測試給（`Caller`），
//! 送的路直接接 `inbox::loan::loan`：認前台分頁讀測試造的 Claude Code 設定資料夾（登記成開著的分頁用這支測試自己的程式）。
//! 「AI 停好了沒」傳假的，被砍用 `Mark` 在指定那步回錯。
//! 保護不到：`who::allowed` 照 `Kind::Loan` 擋人（`readme_who.rs` 守）；控制程式開著、從通道進來那條（跟 `job press` 同一套，
//! `spoken_press.rs` 驗過）；正式的「問系統這件還有沒有工人」；拿走期間放棄、收尾拿不到鎖晚點再收（`tidy.rs` 那段只有審查）；
//! 解衝突到一半被拿過來（退回那支 `undo_handing` 由 `wait_conflict` 的測試守，這裡只驗叫到它之前的順序）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod workspace_common;

use foreman::cmd_job::loan::{
    Caller, Fail, Returned, drop_code, hand_back_code, lent_line, list_code, take_code,
};
use foreman::cmd_job::{self, Ctx};
use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::inbox::loan::{From, loan};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{By, JobId, Loan, NewJob, Opening, Read};
use foreman::who::Asker;
use foreman::worker::editor::proc_start;
use foreman::worker::message::{read_order, write_order};
use foreman::worker::service::{ServiceError, Services, Started, Systemd, WorkerCommand};
use foreman::worker::watch::{Config, Watcher};
use foreman::workspace::{REF_DROPPED, REF_LENT, read_ref};
use foreman_core::decide::{Status, Why};
use foreman_core::snapshot::freeze;
use foreman_core::table::FileError;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use workspace_common::{Site, sh_git, site};

const TABLE: &str = r#"title = "拿去改"
name = "loan-cli"
format = 4

[facts.changed_lines]
type = "int"
set_by = "collect"

[[step]]
id = "open-workspace"
kind = "program"
action = "open-workspace"

[[step]]
id = "open-branch"
kind = "program"
action = "open-branch"

[[step]]
id = "implement"
kind = "ai"
prompt = "p/a.md"
keeps_changes = true

[[step]]
id = "collect"
kind = "program"
action = "collect-changes"
sets = ["changed_lines"]
on_fail = { back_to = "implement", max = 2 }

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "approve"
kind = "gate"
title = "核准合併"
"#;

/// 兩個開著的編輯器分頁。
const TAB_A: &str = "aaaa1111-2222-3333-4444-555566667777";
const TAB_B: &str = "bbbb1111-2222-3333-4444-555566667777";

/// 起工人前把派工單的題目換成這一格這一次的劇本，其餘交給真的 systemd。
#[derive(Clone)]
struct Scripted {
    inner: Systemd,
    scripts: Rc<RefCell<BTreeMap<(String, u32), String>>>,
    asked: Rc<RefCell<Vec<(String, u32)>>>,
}

impl Services for Scripted {
    fn start(&self, unit: &str, cmd: &WorkerCommand) -> Result<Started, ServiceError> {
        let dir = PathBuf::from(cmd.argv.last().unwrap());
        if let Ok(Some(mut order)) = read_order(&dir) {
            let key = (order.step_name.clone(), order.entry);
            let script = self.scripts.borrow().get(&key).cloned();
            let script = script.unwrap_or_else(|| panic!("劇本沒寫 {key:?}"));
            order.prompt = format!("{}\n{script}\n", order.prompt);
            write_order(&dir, &order).unwrap();
            self.asked.borrow_mut().push(key);
        }
        self.inner.start(unit, cmd)
    }
    fn stop(&self, unit: &str) -> Result<(), ServiceError> {
        self.inner.stop(unit)
    }
    fn kill(&self, unit: &str) -> Result<(), ServiceError> {
        self.inner.kill(unit)
    }
    fn alive(&self, prefix: &str) -> Result<Vec<String>, ServiceError> {
        self.inner.alive(prefix)
    }
    fn procs(
        &self,
        prefix: &str,
    ) -> Result<BTreeMap<String, foreman::store::ProcId>, ServiceError> {
        self.inner.procs(prefix)
    }
}

struct Rig {
    site: Site,
    db: PathBuf,
    /// 假的 Claude Code 設定資料夾：兩個分頁都登記成開著的前台分頁。
    home: PathBuf,
    sys: Scripted,
    prefix: String,
    h: Handle,
    engine: Engine<Handle, Watcher<Scripted>, AppendLog>,
    _writer: Writer,
}

impl Rig {
    /// 走到合併關停下：實作寫了 `code.txt`，取回、審過。
    fn at_gate(name: &str) -> (Rig, JobId) {
        let site = site(name);
        let db = site.dir.join("db");
        let runs = foreman::cmd_run::runs_dir(&db);
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::create_dir_all(site.dir.join("tables")).unwrap();
        let names = foreman::worker::name::Names::new(&runs).unwrap();
        let exe = env!("CARGO_BIN_EXE_foreman");
        let mut config = Config::new(
            runs,
            site.places.work.clone(),
            vec![exe.into(), "worker".into()],
            vec![exe.to_string(), "fake-ai".to_string()],
        );
        config.beat_every = Duration::from_millis(200);
        let writer = Writer::open(&db, cmd_job::clock()).unwrap();
        let h = writer.handle();
        h.set_project(site.project(), By::Program).unwrap();
        store_common::mark_checked(&db, "demo");
        let sys = Scripted {
            inner: Systemd::default(),
            scripts: Rc::default(),
            asked: Rc::default(),
        };
        let watcher =
            Watcher::new(h.clone(), Reader::open(&db).unwrap(), sys.clone(), config).unwrap();
        let engine = Engine::new(
            h.clone(),
            Reader::open(&db).unwrap(),
            watcher,
            AppendLog::new(site.dir.join("outside.log")),
            site.dir.join("tables"),
        );
        let home = site.dir.join("claude");
        std::fs::create_dir_all(home.join("sessions")).unwrap();
        let pid = std::process::id();
        for (i, tab) in [TAB_A, TAB_B].iter().enumerate() {
            let sign = serde_json::json!({
                "sessionId": tab, "pid": pid, "procStart": proc_start(pid).unwrap(),
                "entrypoint": "claude-vscode", "kind": "interactive",
            });
            std::fs::write(home.join(format!("sessions/{i}.json")), sign.to_string()).unwrap();
        }
        let mut rig = Rig {
            site,
            db,
            home,
            sys,
            prefix: names.all_prefix(),
            h,
            engine,
            _writer: writer,
        };
        rig.script(
            "implement",
            1,
            &[
                "fake: sh echo 第一段 > code.txt",
                &files(&[("code.txt", "added")]),
            ],
        );
        rig.script("review", 1, &[&files(&[])]);
        let job = rig.open();
        let stopped = rig.until_it_stops(job);
        assert!(
            matches!(stopped, Status::WaitingYou { why: Why::Gate, .. }),
            "該停在核准合併：{stopped:?}"
        );
        (rig, job)
    }

    fn script(&self, step: &str, entry: u32, lines: &[&str]) {
        self.sys
            .scripts
            .borrow_mut()
            .insert((step.to_string(), entry), lines.join("\n"));
    }

    fn open(&self) -> JobId {
        let read = |path: &str| match path {
            "p/a.md" => Ok("照下面做。\n".to_string()),
            _ => Err(FileError::Missing),
        };
        let new = NewJob {
            stream: None,
            project: "demo".to_string(),
            title: "拿去改".to_string(),
            snapshot: freeze(TABLE, &read).unwrap().0,
            given: BTreeMap::new(),
            after: Vec::new(),
            not_before: None,
            moved_from: None,
            by: By::Program,
            opening: Opening::StartNow,
            brief: Default::default(),
        };
        self.h.open_job(new).unwrap()
    }

    fn status(&self, job: JobId) -> Status {
        match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => r.row.job.status,
            other => panic!("工作 {job} 讀不出來：{other:?}"),
        }
    }

    /// 一輪一輪巡到停下等你或做完。
    fn until_it_stops(&mut self, job: JobId) -> Status {
        let began = Instant::now();
        loop {
            let s = self.status(job);
            if !matches!(s, Status::Running { .. } | Status::Ready { .. }) {
                return s;
            }
            // 秒數只防卡死：等假 AI 與程式格子走到合併關
            assert!(began.elapsed() < Duration::from_secs(90), "一直沒停：{s:?}");
            let report = self.engine.tick(cmd_job::now()).unwrap();
            assert!(report.errors.is_empty(), "{:?}", report.errors);
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn ctx(&self) -> Ctx {
        Ctx {
            db: self.db.clone(),
            db_flag: None,
        }
    }

    /// 下指令的人：`tab` 是哪個分頁（你本人、工作裡的 AI 也照樣帶，看它們被擋），`background` 是環境像不像背景對話。
    fn caller(&self, asker: Asker, tab: Option<&str>, background: bool) -> Caller<'static> {
        let (h, db, home) = (self.h.clone(), self.db.clone(), self.home.clone());
        let talk = tab.map(str::to_string);
        let who = asker.clone();
        let sent = talk.clone();
        Caller {
            asker,
            talk,
            send: Box::new(move |ask| {
                let from = From {
                    asker: &who,
                    talk: sent.as_deref(),
                    background,
                    config: Some(&home),
                };
                loan(&h, &db, &from, &ask)
            }),
        }
    }

    fn editor(&self, tab: &str) -> Caller<'static> {
        self.caller(editor_ai(), Some(tab), false)
    }

    fn loans(&self, job: JobId) -> Vec<Loan> {
        Reader::open(&self.db).unwrap().loans(job).unwrap()
    }

    fn control(&self, job: JobId) -> PathBuf {
        self.site.control(job)
    }

    fn take(&self, me: &Caller, job: JobId) -> Result<foreman::cmd_job::loan::Taken, Fail> {
        take_code(
            &self.ctx(),
            me,
            job,
            false,
            &stopped,
            Duration::ZERO,
            &mut |_| Ok(()),
        )
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Ok(units) = self.sys.inner.alive(&self.prefix) {
            for unit in units {
                let _ = self.sys.inner.kill(&unit);
            }
        }
    }
}

fn editor_ai() -> Asker {
    Asker::EditorAi {
        why: "測試".to_string(),
    }
}

/// 假的「這件還有沒有工人」：沒有。
fn stopped(_: JobId) -> Result<bool, String> {
    Ok(false)
}

/// AI 交的改檔清單（`fake: files`）。
fn files(list: &[(&str, &str)]) -> String {
    let rows: Vec<String> = list
        .iter()
        .map(|(p, c)| format!(r#"{{"path":"{p}","change":"{c}"}}"#))
        .collect();
    format!(
        r#"fake: files {{"did":"照題目做了","files":[{}]}}"#,
        rows.join(",")
    )
}

/// 資料夾底下每個檔（不含 `.git`）與內容。
fn tree(dir: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if e.file_name() == ".git" {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p.strip_prefix(dir).unwrap().to_string_lossy().into_owned();
                out.insert(rel, std::fs::read_to_string(&p).unwrap_or_default());
            }
        }
    }
    out
}

fn open_loan(rig: &Rig, job: JobId) -> Option<Loan> {
    rig.loans(job).into_iter().find(|l| l.ended_at.is_none())
}

fn no(r: Result<impl std::fmt::Debug, Fail>) -> String {
    match r {
        Err(Fail::No(why)) => why,
        other => panic!("該不收：{other:?}"),
    }
}

/// 前台分頁拿過來、改、交還：資料夾整理好、記了 `lent`；交還後從取回那步接著走，改的進了分支，實作沒有再叫 AI。
/// 背景對話、工作裡的 AI、你本人下拿過來都不收，什麼都沒寫。
#[test]
fn the_front_tab_takes_and_hands_back() {
    let (mut rig, job) = Rig::at_gate("loan-cli-take");
    for (who, why) in [
        (rig.caller(editor_ai(), Some(TAB_A), true), "背景"),
        (
            rig.caller(
                Asker::JobAi {
                    why: "測試".to_string(),
                },
                Some(TAB_A),
                false,
            ),
            "工作裡的 AI",
        ),
        (
            rig.caller(
                editor_ai(),
                Some("cccc1111-2222-3333-4444-555566667777"),
                false,
            ),
            "沒登記的分頁",
        ),
    ] {
        let r = rig.take(&who, job);
        assert!(matches!(r, Err(Fail::Store(_))), "{why} 該擋：{r:?}");
    }
    let person = rig.caller(Asker::Person, None, false);
    no(rig.take(&person, job));
    assert!(rig.loans(job).is_empty(), "不收的什麼都不該寫");

    let a = rig.editor(TAB_A);
    let t = rig.take(&a, job).unwrap();
    assert!(t.fresh);
    assert_eq!(t.ai, rig.site.ai(job));
    assert!(
        read_ref(&rig.control(job), &format!("{REF_LENT}/{}", t.n))
            .unwrap()
            .is_some()
    );
    // 同一個分頁再下一次：還在手上，不重拿、不重整理。
    let again = rig.take(&a, job).unwrap();
    assert!(!again.fresh);
    assert_eq!(again.n, t.n);

    // `job show`、`job talk` 存完多印的那行：拿著時有，交還後沒有。
    let lent = |rig: &Rig| lent_line(&Reader::open(&rig.db).unwrap(), job).unwrap();
    assert!(
        lent(&rig).is_some_and(|l| l.contains("還沒交還")),
        "{:?}",
        lent(&rig)
    );
    std::fs::write(rig.site.ai(job).join("edited.txt"), "編輯器改的\n").unwrap();
    rig.script("review", 2, &[&files(&[])]);
    let back = hand_back_code(&rig.ctx(), &a, job, "多一個檔").unwrap();
    assert_eq!(back, Returned::HandedBack);
    assert!(open_loan(&rig, job).is_none());
    assert_eq!(lent(&rig), None);
    let stopped = rig.until_it_stops(job);
    assert!(
        matches!(stopped, Status::WaitingYou { why: Why::Gate, .. }),
        "{stopped:?}"
    );
    let to = |s: &str, e: u32| (s.to_string(), e);
    assert_eq!(
        *rig.sys.asked.borrow(),
        [to("implement", 1), to("review", 1), to("review", 2)],
        "交還後從取回接著走、重審，不再叫實作"
    );
    let branch = rig.site.branch_files(job);
    assert_eq!(branch["edited.txt"].1, "編輯器改的\n");
    assert_eq!(branch["code.txt"].1, "第一段\n");
    // 已經交還過：不改了不收。
    no(drop_code(&rig.ctx(), &a, job, &mut |_| Ok(())));
}

/// 沒改到就交還：關掉那筆、照拿走前的地方接著走（還在合併關），不重審。
/// 收進 stash 再交還不收、什麼都沒動；不改了照收。
#[test]
fn unchanged_lets_go_and_stash_is_refused() {
    let (mut rig, job) = Rig::at_gate("loan-cli-unchanged");
    let a = rig.editor(TAB_A);
    rig.take(&a, job).unwrap();
    let back = hand_back_code(&rig.ctx(), &a, job, "看過了沒改").unwrap();
    assert_eq!(back, Returned::Unchanged);
    assert!(open_loan(&rig, job).is_none());
    let stopped = rig.until_it_stops(job);
    assert!(
        matches!(stopped, Status::WaitingYou { why: Why::Gate, .. }),
        "{stopped:?}"
    );
    assert_eq!(rig.sys.asked.borrow().len(), 2, "沒改到不該重審");

    // 第二次拿：改了一個檔、收進 stash（從沒用過 stash 的資料夾開始）。AI 那份的 git 只追蹤主分支上就有的檔，
    // 實作新加的 `code.txt` 不算，所以改 `README.md`。
    let t = rig.take(&a, job).unwrap();
    assert_eq!(t.n, 2);
    let ai = rig.site.ai(job);
    assert!(!ai.join(".git/logs/refs/stash").exists());
    std::fs::write(ai.join("README.md"), "編輯器改的\n").unwrap();
    sh_git(&ai, &["stash", "-q"]);
    assert_eq!(
        std::fs::read_to_string(ai.join("README.md")).unwrap(),
        "示範 repo\n"
    );
    let why = no(hand_back_code(&rig.ctx(), &a, job, "改了"));
    assert!(why.contains("git stash pop"), "{why}");
    assert!(open_loan(&rig, job).is_some(), "不收時那列該還開著");
    let r = drop_code(&rig.ctx(), &a, job, &mut |_| Ok(())).unwrap();
    assert_eq!(
        r,
        Returned::Dropped { saved: None },
        "資料夾看起來沒改，沒有要另存的"
    );
    assert!(open_loan(&rig, job).is_none());
}

/// 不改了：先列出改過的檔（foreman 的 AI 停下前寫的不算），還原成拿過來時的樣子，丟掉的另存一份、用印的那行找得回；
/// 你本人在終端機下也收。另存後被砍、再下同一行，不多存一份。
#[test]
fn drop_lists_restores_and_keeps_a_copy() {
    let (rig, job) = Rig::at_gate("loan-cli-drop");
    let a = rig.editor(TAB_A);
    let t = rig.take(&a, job).unwrap();
    let ai = rig.site.ai(job);
    let before = tree(&ai);
    std::fs::write(ai.join("code.txt"), "改壞了\n").unwrap();
    std::fs::write(ai.join("new.txt"), "新的\n").unwrap();
    std::fs::remove_file(ai.join("README.md")).unwrap();
    let listed = list_code(&rig.ctx(), &a, job).unwrap();
    assert_eq!(
        listed,
        ["刪掉　README.md", "改過　code.txt", "新增　new.txt"],
        "{listed:?}"
    );
    let person = rig.caller(Asker::Person, None, false);
    let cut = drop_code(&rig.ctx(), &person, job, &mut |m| {
        if m == "loan:saved" {
            Err("學被砍".to_string())
        } else {
            Ok(())
        }
    });
    assert!(cut.is_err(), "{cut:?}");
    let saved = read_ref(&rig.control(job), &format!("{REF_DROPPED}/{}", t.n))
        .unwrap()
        .unwrap();
    let r = drop_code(&rig.ctx(), &person, job, &mut |_| Ok(())).unwrap();
    let name = format!("{REF_DROPPED}/{}", t.n);
    assert_eq!(
        r,
        Returned::Dropped {
            saved: Some(name.clone())
        }
    );
    assert_eq!(
        read_ref(&rig.control(job), &name).unwrap().unwrap(),
        saved,
        "另存之後被砍再跑，不該多存一份"
    );
    assert_eq!(tree(&ai), before, "還原成拿過來時的樣子");
    assert!(open_loan(&rig, job).is_none());
    let back = rig.site.dir.join("found");
    std::fs::create_dir_all(&back).unwrap();
    let git_dir = rig.control(job).join(".git");
    let found = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!(
            "git --git-dir={} archive {name} | tar -x -C {}",
            git_dir.display(),
            back.display()
        ))
        .status()
        .unwrap();
    assert!(found.success());
    let got = tree(&back);
    assert_eq!(got["code.txt"], "改壞了\n");
    assert_eq!(got["new.txt"], "新的\n");
    assert!(!got.contains_key("README.md"));
}

/// 同一件兩道同時跑：第一道停在整理到一半（清過 git 留下的鎖之後）時起第二道，第二道回「另一道還在跑」、什麼都不動；
/// 第一道被砍在那裡，再下同一行接得上（沒重拿）。不改了停在還原前起第二道也一樣。
#[test]
fn a_second_run_waits_and_a_rerun_picks_up() {
    let (rig, job) = Rig::at_gate("loan-cli-twice");
    let a = rig.editor(TAB_A);
    let ctx = rig.ctx();
    let mut second = None;
    let cut = take_code(&ctx, &a, job, false, &stopped, Duration::ZERO, &mut |m| {
        if m == "loan:undo" {
            second = Some(take_code(
                &ctx,
                &a,
                job,
                false,
                &stopped,
                Duration::ZERO,
                &mut |_| Ok(()),
            ));
            return Err("學被砍".to_string());
        }
        Ok(())
    });
    assert!(cut.is_err(), "{cut:?}");
    assert!(matches!(second, Some(Err(Fail::Later(_)))), "{second:?}");
    let n = open_loan(&rig, job).unwrap().n;
    assert!(
        read_ref(&rig.control(job), &format!("{REF_LENT}/{n}"))
            .unwrap()
            .is_none()
    );
    let t = rig.take(&a, job).unwrap();
    assert_eq!(t.n, n);
    assert!(!t.fresh, "被砍後再下是同一次拿");
    assert!(
        read_ref(&rig.control(job), &format!("{REF_LENT}/{n}"))
            .unwrap()
            .is_some()
    );

    std::fs::write(rig.site.ai(job).join("code.txt"), "改了\n").unwrap();
    let mut second = None;
    let cut = drop_code(&ctx, &a, job, &mut |m| {
        if m == "loan:saved" {
            second = Some(list_code(&ctx, &a, job));
            return Err("學被砍".to_string());
        }
        Ok(())
    });
    assert!(cut.is_err());
    assert!(matches!(second, Some(Err(Fail::Later(_)))), "{second:?}");
    assert_eq!(
        std::fs::read_to_string(rig.site.ai(job).join("code.txt")).unwrap(),
        "改了\n"
    );
    // 還原之後、關掉之前被砍：再下同一行做完。
    let cut = drop_code(&ctx, &a, job, &mut |m| {
        if m == "loan:restored" {
            Err("學被砍".to_string())
        } else {
            Ok(())
        }
    });
    assert!(cut.is_err());
    assert!(open_loan(&rig, job).is_some());
    drop_code(&ctx, &a, job, &mut |_| Ok(())).unwrap();
    assert!(open_loan(&rig, job).is_none());
    assert_eq!(
        std::fs::read_to_string(rig.site.ai(job).join("code.txt")).unwrap(),
        "第一段\n"
    );
}

/// 換分頁：另一個分頁不帶 `--move` 不收；帶了就換過去，舊分頁交還、不改了都不收。
/// foreman 的 AI 還沒停好：回晚點再下（結束碼 3 那種），已經拿到的那列留著。
#[test]
fn a_moved_tab_locks_out_the_old_one() {
    let (rig, job) = Rig::at_gate("loan-cli-move");
    let (a, b) = (rig.editor(TAB_A), rig.editor(TAB_B));
    let busy = |_| Ok(true);
    let r = take_code(
        &rig.ctx(),
        &a,
        job,
        false,
        &busy,
        Duration::ZERO,
        &mut |_| Ok(()),
    );
    assert!(matches!(r, Err(Fail::Later(_))), "{r:?}");
    assert!(open_loan(&rig, job).is_some());
    rig.take(&a, job).unwrap();
    no(rig.take(&b, job));
    take_code(
        &rig.ctx(),
        &b,
        job,
        true,
        &stopped,
        Duration::ZERO,
        &mut |_| Ok(()),
    )
    .unwrap();
    assert_eq!(open_loan(&rig, job).unwrap().talk, TAB_B);
    std::fs::write(rig.site.ai(job).join("code.txt"), "改了\n").unwrap();
    no(hand_back_code(&rig.ctx(), &a, job, "舊分頁"));
    no(drop_code(&rig.ctx(), &a, job, &mut |_| Ok(())));
    assert_eq!(
        hand_back_code(&rig.ctx(), &b, job, "新分頁").unwrap(),
        Returned::HandedBack
    );
}

/// 剛拿到就被砍、再下同一行接得上；不改了開始還原後被砍，同一個分頁再下拿過來不收、只能把還原做完；
/// 只加一個存不下來的大檔：`--list` 另列「找不回」，交還算改到（不是放手）。
#[test]
fn a_cut_take_a_half_drop_and_a_big_file() {
    let (rig, job) = Rig::at_gate("loan-cli-big");
    let a = rig.editor(TAB_A);
    let ctx = rig.ctx();
    let cut = take_code(&ctx, &a, job, false, &stopped, Duration::ZERO, &mut |m| {
        if m == "loan:taken" {
            Err("學被砍".to_string())
        } else {
            Ok(())
        }
    });
    assert!(cut.is_err(), "{cut:?}");
    let t = rig.take(&a, job).unwrap();
    assert!(!t.fresh, "被砍後再下是同一次拿");
    assert!(
        read_ref(&rig.control(job), &format!("{REF_LENT}/{}", t.n))
            .unwrap()
            .is_some()
    );

    let cut = drop_code(&ctx, &a, job, &mut |m| {
        if m == "loan:drop-begun" {
            Err("學被砍".to_string())
        } else {
            Ok(())
        }
    });
    assert!(cut.is_err(), "{cut:?}");
    let why = no(rig.take(&a, job));
    assert!(why.contains("drop-code"), "{why}");
    // 另一個分頁帶 `--move`：換過去了，照實說，但一樣只能把還原做完。
    let b = rig.editor(TAB_B);
    let moved = take_code(&ctx, &b, job, true, &stopped, Duration::ZERO, &mut |_| {
        Ok(())
    });
    assert!(
        matches!(&moved, Err(Fail::Moved(w)) if w.starts_with("換到這個分頁了")),
        "{moved:?}"
    );
    let a = b;
    assert_eq!(
        drop_code(&ctx, &a, job, &mut |_| Ok(())).unwrap(),
        Returned::Dropped { saved: None }
    );

    let t = rig.take(&a, job).unwrap();
    assert_eq!(t.n, 2);
    let big = std::fs::File::create(rig.site.ai(job).join("big.bin")).unwrap();
    big.set_len(51 * 1024 * 1024).unwrap();
    let listed = list_code(&ctx, &a, job).unwrap();
    assert!(listed.iter().any(|l| l.contains("找不回")), "{listed:?}");
    assert!(listed.iter().any(|l| l.contains("big.bin")), "{listed:?}");
    assert_eq!(
        hand_back_code(&ctx, &a, job, "加了大檔").unwrap(),
        Returned::HandedBack
    );
}
