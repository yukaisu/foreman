//! 小修那份正式步驟表（`tables/small-fix.toml`）從頭走到尾：順利時只等你按〔開始〕與〔合併〕；
//! 另走一般工作那份正式的表（`tables/code-change.toml`）：改到 `.github/` 每次推之前都停下給你看（看過的沒變不再問）、
//! 只收網頁按的；開著〔做到好〕也停，改到登記的檢查腳本停在合併。換版前開的停在推上去那格。
//! 按了〔做到好〕的小修只停在〔開始〕，之後自己合（你說的話還沒有 AI 照做時停下；等檢查時跟主分支衝突也一樣，解完重審才合）。
//! 改超過 150 行問一次；改到畫面的拍過兩張才往下走（少了停在那格，GitHub 上看不到分支），開工前說不用畫示意圖的多停一次合併；
//! 改到 `.github/` 或專案登記的檢查腳本停下、換版前開的小修改到畫面也停下、GitHub 上看不到分支；沒登記哪些檔算畫面會停下、印得出照貼就好的指令。
//! 一般工作改到畫面也拍（`big_shots_` 開頭的幾支）：推之前拍、少了停、退回重拍、跟 `.github/` 與〔做到好〕一起、舊表換新表與換回舊表。
//! 一般工作裡你中途說過的話，後面哪些格子的題目有、哪些沒有（`general_words_` 開頭的幾支）。
//! 別人直接往 PR 推的提交（`others_commit_` 開頭的幾支）：收進來、重跑檢查、重審過才走到合併；收不進來的、收進來又被拿掉的停在哪、
//! 照停下的字做走不走得完；舊的表照舊只列出來。金鑰、逐步砍掉重來在 `github_others.rs`、`github_crash.rs`。
//!
//! 邊界：步驟表、題目、資料檔、巡查、派工單、程式格子、網頁按鈕那段判斷都是真的；AI 是測試給的函式（在 AI 那份真的改檔），
//! GitHub 是假的（`github/fake.rs`）、遠端是本機資料夾。
//! 保護不到：真的 AI 照不照題目寫、真的瀏覽器畫面、真的 GitHub（合併後在測試環境走四件）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;
mod workspace_common;

use flow_common::{Answer, FakeSystem, full, query, two_images, without_sorting};
use foreman::cmd_job;
use foreman::cmd_table::read_under;
use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::engine::program::workspace::rerun_mark;
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Actor, AnswerHow, Brief, By, GrantAct, GrantWhat, JobId, NewJob, Opening, Project, Publish,
    QuestionWrite, Read, StoreError, SwitchAct, SwitchHow, Words,
};
use foreman::web::data;
use foreman::web::press::{self, table};
use foreman::web::source::Ask;
use foreman::worker::collect::{Collector, GitChanged};
use foreman::worker::message::Order;
use foreman::worker::watch::{Config, GithubMode, Watcher};
use foreman::workspace::read_ref;
use foreman_core::criteria::Verdict;
use foreman_core::decide::{Event, Status, Why};
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::Value as Fact;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::{Duration, Instant};
use store_common::send;
use workspace_common::{Site, sh_git, site};

const CHECK: &str = "#!/bin/sh\nprintf '{\"format\":1,\"total\":1,\"red\":[],\"skipped\":[]}' > \"$FOREMAN_REPORT\"\n";
const CRITERION: &str = "匯出一次，第三欄標題是「完成日」";
const WF: &str = ".github/workflows/x.yml";

fn small_fix(title: &str) -> Snapshot {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let text = std::fs::read_to_string(dir.join("small-fix.toml")).unwrap();
    let text = text.replacen("title = \"小修：", &format!("title = \"{title}："), 1);
    freeze(&text, &|rel| read_under(&dir, rel)).unwrap().0
}

/// 換版前（格式 8）的小修：沒有示意圖、拍圖那三格與它們的兩筆資料。
fn old_small_fix() -> Snapshot {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let text = std::fs::read_to_string(dir.join("small-fix.toml")).unwrap();
    let gone = ["id = \"mockup\"", "id = \"mockup-ok\"", "id = \"shots\""];
    let mut parts: Vec<&str> = text.split("[[step]]").collect();
    parts.retain(|p| !gone.iter().any(|g| p.contains(g)));
    let text = parts.join("[[step]]");
    let mut facts: Vec<&str> = text.split("[facts.").collect();
    facts.retain(|f| !f.starts_with("needs_mockup]") && !f.starts_with("ui_changed]"));
    let joined = facts.join("[facts.");
    let text = no_board_marks(&joined).replace("format = 16", "format = 8");
    assert_ne!(text, joined, "沒換到格式號的話，測的會是新表");
    let text = text
        .replace("\nfresh_after = 6\n", "\n")
        .replace("sets = [\"needs_mockup\"]\n", "")
        .replace(", \"ui_changed\"]", "]");
    freeze(&text, &|rel| read_under(&dir, rel)).unwrap().0
}

/// 拿掉格式 16 才有的三個看板用的欄位。
fn no_board_marks(text: &str) -> String {
    let marks = ["work_type = ", "column = ", "card = "];
    let kept = (text.lines()).filter(|l| !marks.iter().any(|m| l.starts_with(m)));
    kept.map(|l| format!("{l}\n")).collect()
}

/// 每格照要求交；`change` 是實作那格做的事（AI 那份的資料夾、第幾次進格）。
fn ai(change: impl Fn(&Path, u32) + 'static) -> impl FnMut(&Order) -> Answer + 'static {
    move |o| {
        let mut a = Answer::passed(full(o));
        match o.step_name.as_str() {
            "brief" | "plan" => a.criteria = Some(vec![CRITERION.to_string()]),
            "implement" => change(o.ai.cwd.as_ref().unwrap(), o.entry),
            "code-review" => a.verdict = Some(Verdict::Met),
            "mockup" => a.mockups = two_images('a'),
            "shots" => a.mockups = two_images('b'),
            "handoff" if o.checks_criteria => a.verdict = Some(Verdict::Met),
            _ => {}
        }
        a
    }
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// 新檔 `n` 行：改了剛好 `n` 行。
fn lines(n: usize) -> String {
    (0..n).map(|i| format!("第 {i} 行\n")).collect()
}

struct Rig {
    site: Site,
    db: PathBuf,
    h: Handle,
    sys: FakeSystem,
    engine: Engine<Handle, Watcher<FakeSystem>, AppendLog>,
    _writer: Writer,
}

/// 專案登記好（`ui` 是哪些檔算畫面）、小修的表發布過。
fn rig(name: &str, ui: Option<&[&str]>, ai: impl FnMut(&Order) -> Answer + 'static) -> Rig {
    let s = site(&format!("small-{name}"));
    let files: [(&str, Option<&[u8]>); 3] = [
        ("scripts/check.sh", Some(CHECK.as_bytes())),
        ("web/index.html", Some(b"<p>1</p>\n")),
        ("static/app.css", Some(b"p{}\n")),
    ];
    s.on_main("base", &files);
    sh_git(&s.user, &["pull", "-q", "origin", "main"]);
    let r = attach(s, ai);
    let project = Project {
        checks: Some("./scripts/check.sh".to_string()),
        ui_paths: ui.map(|u| u.iter().map(|p| (*p).to_string()).collect()),
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        ..r.site.project()
    };
    r.h.set_project(project, By::Cli).unwrap();
    store_common::mark_checked(&r.db, "demo");
    r.publish("小修");
    r
}

/// 起控制程式那幾塊（重開時同一個場地再起一次）。
fn attach(site: Site, ai: impl FnMut(&Order) -> Answer + 'static) -> Rig {
    let db = site.dir.join("db");
    let runs = foreman::cmd_run::runs_dir(&db);
    std::fs::create_dir_all(&runs).unwrap();
    std::fs::create_dir_all(site.dir.join("tables")).unwrap();
    let mut config = Config::new(
        runs,
        site.places.work.clone(),
        vec!["/opt/foreman".into(), "worker".into()],
        vec!["/opt/foreman".to_string(), "fake-ai".to_string()],
    );
    config.github = GithubMode::Fake { state: site.hub() };
    config.github_poll_ms = Some(10);
    config.github_no_checks_ms = Some(2_000);
    config.outbound = Some(workspace_common::fake_gitleaks::spec(&site.gitleaks()));
    config.editor_sessions = Some(site.dir.join("sessions"));
    // 放棄的資料夾不留一天：存好之後下一輪就比過、刪掉，等「資料夾收掉」的測試才等得到。留一天那段在 `drop_tidy_flow.rs` 測。
    config.tidy_keep = Duration::ZERO;
    let writer = Writer::open(&db, cmd_job::clock()).unwrap();
    let h = writer.handle();
    let sys = FakeSystem::new(ai);
    let reader = || Reader::open(&db).unwrap();
    let watcher = Watcher::new(h.clone(), reader(), sys.clone(), config).unwrap();
    let engine = Engine::new(
        h.clone(),
        reader(),
        watcher,
        AppendLog::new(site.dir.join("outside.log")),
        site.dir.join("tables"),
    );
    Rig {
        site,
        db,
        h,
        sys,
        engine,
        _writer: writer,
    }
}

impl Rig {
    /// 關掉控制程式（放開資料檔的寫入權），場地留著。
    fn close(self) -> (Site, PathBuf) {
        (self.site, self.db)
    }

    fn publish(&self, title: &str) -> i64 {
        self.publish_this(small_fix(title))
    }

    fn publish_this(&self, snapshot: Snapshot) -> i64 {
        let publish = Publish {
            snapshot,
            trial: false,
            why: Words::new("測試").unwrap(),
        };
        self.h.publish_table(publish, By::Cli).unwrap().version
    }

    fn open(&self) -> JobId {
        self.open_as(small_fix("小修"), Default::default())
    }

    fn open_as(&self, snapshot: Snapshot, given: BTreeMap<String, Fact>) -> JobId {
        self.open_with(snapshot, given, Brief::default())
    }

    fn open_with(&self, snapshot: Snapshot, given: BTreeMap<String, Fact>, brief: Brief) -> JobId {
        self.h
            .open_job(NewJob {
                stream: None,
                project: "demo".to_string(),
                title: "匯出的欄名寫錯".to_string(),
                snapshot,
                given,
                after: Vec::new(),
                not_before: None,
                moved_from: None,
                by: By::Cli,
                opening: Opening::StartNow,
                brief,
            })
            .unwrap()
    }

    fn read(&self, job: JobId) -> foreman::store::Readable {
        match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => *r,
            other => panic!("工作 {job} 讀不出來：{other:?}"),
        }
    }

    fn tick(&mut self) {
        let report = self.engine.tick(cmd_job::now()).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
    }

    /// 巡到停下或結束：回（停在哪一格, 為什麼停）；做完是 `None`。
    fn stop(&mut self, job: JobId) -> Option<(String, Why)> {
        let began = Instant::now();
        loop {
            let r = self.read(job);
            match r.row.job.status {
                Status::Running { .. } | Status::Ready { .. } => {}
                Status::Done => return None,
                Status::WaitingYou { step, why, .. } => {
                    return Some((r.table.unwrap().steps[step].id.clone(), why));
                }
                other => panic!("沒想到的狀態：{other:?}"),
            }
            assert!(began.elapsed() < Duration::from_secs(60), "60 秒還沒停");
            self.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn until_gate(&mut self, job: JobId, gate: &str) {
        assert_eq!(self.stop(job), Some((gate.to_string(), Why::Gate)));
    }

    /// 開一件、按〔開始〕。
    fn started(&mut self) -> JobId {
        self.started_as(small_fix("小修"))
    }

    fn started_as(&mut self, snapshot: Snapshot) -> JobId {
        let job = self.open_as(snapshot, Default::default());
        self.until_gate(job, "start-ok");
        self.press(job, "B57", Value::Null);
        job
    }

    fn on_web(&self, job: JobId) -> Value {
        let home = data::home(&Reader::open(&self.db).unwrap(), cmd_job::now()).unwrap();
        let jobs = home["jobs"].as_array().unwrap();
        jobs.iter().find(|j| j["id"] == job).unwrap().clone()
    }

    /// 面板摘要的 `scope`。
    fn scope(&self, job: JobId) -> Value {
        self.panel(job)["summary"]["scope"].clone()
    }

    fn panel(&self, job: JobId) -> Value {
        let reader = Reader::open(&self.db).unwrap();
        let got = data::panel(&reader, Ask::Job(job), cmd_job::now());
        got.unwrap_or_else(|_| panic!("面板讀不出來"))["panel"].clone()
    }

    /// 停在合併時（做完之後也一樣），合併卡「控制程式量到的」固定那幾列都有值，審查是審程式的那份。
    fn measured(&self, job: JobId, lines: i64, latest: bool) {
        let p = self.panel(job);
        let want = json!({
            "changed_lines": lines, "review": {"times": 1, "last": "passed", "stale": false, "latest": latest},
            "returned": [], "defaulted": [], "only_you": {"listed": false, "files": [], "total": 0},
        });
        assert_eq!(p["facts"], want);
        assert_eq!(p["tests"]["total"], 1);
        assert_eq!(p["review"]["of"], "code");
        assert_eq!(
            p["summary"]["review_note"],
            "code-review第 1 次寫的review_note"
        );
    }

    /// 面板的 `ci_files`（程式算的 `.github/` 改動）。
    fn ci(&self, job: JobId) -> Value {
        self.panel(job)["ci_files"].clone()
    }

    /// 網頁上這顆按不按得動。
    fn can(&self, job: JobId, button: &str) -> bool {
        self.on_web(job)["buttons"][button]["can"] == true
    }

    /// 照網頁送的按一次，要收下。
    fn press(&self, job: JobId, button: &str, input: Value) {
        let seen = self.on_web(job);
        assert!(self.can(job, button), "{button} 按不動：{seen}");
        let check = &seen["buttons"][button]["check"];
        let reply = self.send(job, button, check, input);
        assert_eq!(reply["ok"], true, "按 {button}：{reply}");
    }

    /// 照網頁送的寫法送一次，比對值自己給；停在推上去前看一眼時 B73、B77 是那一關的動作。
    fn send(&self, job: JobId, button: &str, check: &Value, input: Value) -> Value {
        let seen = self.on_web(job);
        let of = |ci: bool| {
            let mut rows = table::ROWS.iter().filter(|r| r.button == button);
            rows.find(|r| r.action.starts_with("ci_") == ci)
        };
        let row = (of(true).filter(|_| seen["you"]["kind"] == "ci_files"))
            .or_else(|| of(false))
            .unwrap();
        let all = json!({
            "format": 4, "button": button, "action": row.action, "job": job, "version": seen["version"],
            "check": check, "input": input,
        });
        press::once(&self.db, &self.h, &all, cmd_job::now()).0
    }

    /// 指令核准（你本人在終端機下的也一樣）。
    fn approve_by_command(&self, job: JobId) -> Result<(), StoreError> {
        let row = self.read(job).row;
        let run = row.job.status.run().unwrap();
        let cli = Actor::Cli { seen: row.version };
        send(&self.h, job, Event::Approve { run }, cli).map(|_| ())
    }

    fn rows(&self, job: JobId) -> Vec<String> {
        query(
            &self.db,
            &format!("SELECT version, state, place FROM jobs WHERE id = {job}"),
        )
    }

    fn branch(&self, job: JobId) -> String {
        let b = sh_git(&self.site.control(job), &["branch", "--show-current"]);
        b.trim().to_string()
    }

    fn times(&self, step: &str) -> usize {
        let asked = self.sys.asked.borrow();
        asked.iter().filter(|(s, _, _)| s == step).count()
    }

    /// GitHub 收到幾次合併。
    fn merged(&self) -> usize {
        let calls = self.site.hub_state().calls;
        calls.iter().filter(|c| c.starts_with("merged ")).count()
    }

    fn asked(&self, step: &str, entry: u32) -> String {
        let asked = self.sys.asked.borrow();
        let one = asked.iter().find(|(s, e, _)| s == step && *e == entry);
        one.unwrap_or_else(|| panic!("沒叫過 {step} 第 {entry} 次"))
            .2
            .clone()
    }

    fn show(&self, job: JobId) -> String {
        foreman_says(&[
            "job",
            "show",
            &job.to_string(),
            "--db",
            self.db.to_str().unwrap(),
        ])
    }
}

fn foreman_says(args: &[&str]) -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(args)
        .output()
        .unwrap();
    assert!(o.status.success(), "{args:?}：{o:?}");
    String::from_utf8(o.stdout).unwrap()
}

/// 只改 1 行也審程式、照鎖住的條件逐條判；等你按的只有〔開始〕與〔合併〕；沒有剩下的事就自己結束。
#[test]
fn a_small_fix_waits_for_two_presses_and_is_always_reviewed() {
    let mut r = rig(
        "ok",
        Some(&["web/"]),
        ai(|dir, _| write(dir, "docs/.github/x", "一行\n")),
    );
    let job = r.started();
    r.until_gate(job, "approve-merge");
    assert_eq!(r.times("code-review"), 1);
    assert!(r.asked("code-review", 1).contains(CRITERION));
    // 不能改的檢查腳本是哪一支，題目裡要寫：AI 看不到專案的登記。
    for step in ["brief", "implement", "code-review"] {
        let text = r.asked(step, 1);
        assert!(
            text.contains("這個專案登記的檢查腳本：./scripts/check.sh\n"),
            "{step}"
        );
    }
    assert_eq!(r.times("plan"), 0);
    r.measured(job, 1, true);
    r.press(job, "B24", Value::Null);
    // 步驟表寫了要交說明卡、AI 沒交：不退回、不多做一次，照樣走到結束；看板拿得到類型與欄，字是空的。
    let card = r.on_web(job)["card"].clone();
    assert_eq!(
        (&card["type"], &card["column"], &card["guessed"]),
        (&json!("fix"), &json!("result"), &json!(false))
    );
    assert_eq!(
        (&card["name"], &card["incomplete"]),
        (&Value::Null, &json!(false))
    );
    assert_eq!(["brief", "implement"].map(|s| r.times(s)), [1, 1]);
    assert_eq!(r.stop(job), None, "沒有剩下的事要自己結束");
    assert!(!r.site.control(job).exists(), "資料夾沒收");
}

/// 沒記類型、沒標欄的舊小修停在〔開始〕，換到新的表接著走：類型一起補上，不會從「找答案」跳回「定目標」。
#[test]
fn an_old_small_fix_gets_its_type_when_it_moves_to_the_new_table() {
    let mut r = rig("typed-on-switch", Some(&["web/"]), ai(|_, _| {}));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let text = std::fs::read_to_string(dir.join("small-fix.toml")).unwrap();
    let text = no_board_marks(&text).replace("\nformat = 16", "\nformat = 14");
    let old = freeze(&text, &|rel| read_under(&dir, rel)).unwrap().0;
    r.publish_this(old.clone());
    let feature = Brief {
        work_type: Some("feature".to_string()),
        ..Brief::default()
    };
    let chosen = r.open_with(old.clone(), Default::default(), feature);
    r.until_gate(chosen, "start-ok");
    let job = r.open_as(old, Default::default());
    r.until_gate(job, "start-ok");
    let card = |r: &Rig| {
        let c = r.on_web(job)["card"].clone();
        (c["type"].clone(), c["column"].clone(), c["guessed"].clone())
    };
    let guessed = card(&r).2;
    assert_eq!((card(&r).0, guessed), (Value::Null, json!(true)));
    let to = r.publish("小修");
    for job in [job, chosen] {
        r.h.switch_table(SwitchAct {
            job,
            to,
            how: SwitchHow::MoveOn,
            why: Words::new("換版").unwrap(),
            seen: r.read(job).row.version,
            by: By::Cli,
        })
        .unwrap();
    }
    assert_eq!(card(&r), (json!("fix"), json!("answer"), json!(false)));
    // 開的時候自己講過的不蓋掉。
    assert_eq!(r.on_web(chosen)["card"]["type"], "feature");
}

/// 按〔做到好〕：〔開始〕照樣等你按這一次，之後審過程式就自己合、自己結束。沒按的停在合併，GitHub 收到 0 次合併。
#[test]
fn a_small_fix_with_through_merges_by_itself() {
    for on in [true, false] {
        let change = |d: &Path, _: u32| write(d, "a.txt", "1\n");
        let mut r = rig(&format!("through-{on}"), Some(&["web/"]), ai(change));
        let job = r.open();
        r.until_gate(job, "start-ok");
        if on {
            let ahead = r.on_web(job)["buttons"]["B83"]["ahead"].clone();
            assert_eq!(ahead, json!(["confirm_start"]), "說了不用畫示意圖");
            r.press(job, "B83", json!({"on": true}));
            r.until_gate(job, "start-ok");
        }
        r.press(job, "B57", Value::Null);
        let want = (!on).then(|| ("approve-merge".to_string(), Why::Gate));
        assert_eq!(r.stop(job), want, "按了：{on}");
        assert_eq!(r.times("code-review"), 1);
        assert_eq!(r.merged(), usize::from(on), "按了：{on}");
    }
}

const WORDS: &str = "按鈕改成藍色";

/// 寫程式的 AI 第一次交件那一刻你說一句，開著〔做到好〕走到停下；`refused` 是審程式第一次說不過。
fn said_while_handing_in(name: &str, refused: bool) -> (Rig, JobId, Option<(String, Why)>) {
    let change = ai(|d, n| write(d, "a.txt", &format!("{n}\n")));
    said_while(name, refused, change)
}

fn said_while(
    name: &str,
    refused: bool,
    hand_in: impl FnMut(&Order) -> Answer + 'static,
) -> (Rig, JobId, Option<(String, Why)>) {
    said_while_as(name, refused, true, hand_in)
}

/// 同上，`through` 是假時不按〔做到好〕、只按〔開始〕。
fn said_while_as(
    name: &str,
    refused: bool,
    through: bool,
    mut hand_in: impl FnMut(&Order) -> Answer + 'static,
) -> (Rig, JobId, Option<(String, Why)>) {
    let db = Rc::new(RefCell::new(PathBuf::new()));
    let place = db.clone();
    let mut r = rig(name, Some(&["web/"]), move |o| {
        if o.step_name == "implement" && o.entry == 1 {
            let c = rusqlite::Connection::open(&*place.borrow()).unwrap();
            let sql = "INSERT INTO chat (job_id, who, text, at) VALUES (?1, 'you', ?2, ?3)";
            c.execute(sql, rusqlite::params![o.job, WORDS, cmd_job::now()])
                .unwrap();
        }
        if refused && o.step_name == "code-review" && o.entry == 1 {
            let mut a = Answer::failed("少一個測試", full(o));
            a.verdict = Some(Verdict::NotMet);
            return a;
        }
        hand_in(o)
    });
    db.replace(r.db.clone());
    let job = r.open();
    r.until_gate(job, "start-ok");
    if through {
        r.press(job, "B83", json!({"on": true}));
    }
    r.press(job, "B57", Value::Null);
    let stop = r.stop(job);
    (r, job, stop)
}

/// 你說的那句送到了沒（`chat.delivered_at`）。
fn unheard(r: &Rig) -> Vec<String> {
    let sql = "SELECT text FROM chat WHERE who = 'you' AND delivered_at IS NULL";
    query(&r.db, sql)
}

/// 審查的 AI 看得到你的話、但不算收到。開著〔做到好〕：停在合併時程式自己退回寫程式那格（不關〔做到好〕），
/// 寫程式的 AI 拿得到那句，重審過才自己合一次。沒開〔做到好〕：停在合併、列得出那句；按〔退回去修〕，寫程式的 AI 拿得到那句。
#[test]
fn your_words_said_before_the_review_stop_the_merge_and_go_back_to_the_coder() {
    let (r, job, stop) = said_while_handing_in("words-stop", false);
    assert_eq!(stop, None, "要自己合、自己結束");
    assert!(r.asked("code-review", 1).contains(WORDS), "只列給它看");
    assert!(
        r.asked("implement", 2).contains(WORDS),
        "程式自己退回，寫程式的拿得到"
    );
    assert!(unheard(&r).is_empty());
    let sql = format!("SELECT note FROM history WHERE job_id = {job} AND kind = 'auto_returned'");
    let auto = query(&r.db, &sql);
    assert_eq!(auto.len(), 1, "{auto:?}");
    assert!(auto[0].contains("words_waiting"), "{auto:?}");
    assert_eq!((r.times("code-review"), r.merged()), (2, 1));

    let change = ai(|d, n| write(d, "a.txt", &format!("{n}\n")));
    let (mut r, job, stop) = said_while_as("words-stop-plain", false, false, change);
    assert_eq!(stop, Some(("approve-merge".to_string(), Why::Gate)));
    assert_eq!(unheard(&r), [WORDS], "審查的 AI 讀走了");
    assert_eq!(r.merged(), 0);
    let words = r.on_web(job)["words"].clone();
    assert_eq!(words.as_array().map(Vec::len), Some(1), "{words}");
    r.press(job, "B26", json!({"reason": "照我說的改"}));
    r.until_gate(job, "approve-merge");
    assert!(r.asked("implement", 2).contains(WORDS));
    assert!(unheard(&r).is_empty());
}

/// 審查第一次說不過：退回寫程式的 AI 時帶著那句，改完重審過了照樣自己合一次。
/// 寫程式的 AI 讀到之後，重審的題目照樣列著它（不列的話，照它改的會被當成多做）：每份題目只印一次。
#[test]
fn your_words_go_with_a_refused_review_and_it_still_merges_by_itself() {
    let (r, _, stop) = said_while_handing_in("words-back", true);
    assert_eq!(stop, None, "要自己合、自己結束");
    assert!(r.asked("code-review", 1).contains(WORDS));
    assert!(r.asked("implement", 2).contains(WORDS));
    let again = r.asked("code-review", 2);
    assert_eq!(without_sorting(&again).matches(WORDS).count(), 1, "{again}");
    assert!(again.contains(&format!("- {WORDS}\n這些話優先於「要改什麼」與完成條件")));
    assert_eq!((r.times("code-review"), r.merged()), (2, 1));
}

/// 沒畫示意圖的小修：〔開始〕之後說的，寫程式的先讀走，審程式的照樣看得到、只印一次；
/// 〔開始〕之前就被寫「要改什麼」的 AI 讀走的，已經寫在那段字裡，不再印。
#[test]
fn words_said_after_the_start_reach_the_reviewer_without_a_drawing() {
    const EARLY: &str = "標題短一點";
    let mut r = rig(
        "words-start",
        Some(&["web/"]),
        ai(|d, n| write(d, "a.txt", &format!("{n}\n"))),
    );
    let job = r.open();
    r.until_gate(job, "start-ok");
    r.press(job, "B37", json!({"text": EARLY}));
    r.press(job, "B58", json!({"text": "重寫"}));
    r.until_gate(job, "start-ok");
    assert!(r.asked("brief", 2).contains(EARLY), "寫要改什麼的讀走了");
    r.press(job, "B37", json!({"text": WORDS}));
    r.press(job, "B57", Value::Null);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.times("mockup"), 0);
    for step in ["implement", "code-review"] {
        let text = r.asked(step, 1);
        assert_eq!(
            without_sorting(&text).matches(WORDS).count(),
            1,
            "{step}：{text}"
        );
        assert!(!without_sorting(&text).contains(EARLY), "{step}：{text}");
    }
}

/// 按了〔做到好〕，等檢查時主分支改了同一段：AI 解完、重新審過，自己合一次。
#[test]
fn a_small_fix_with_through_solves_a_conflict_and_merges() {
    let mut one = ai(|d, n| write(d, "README.md", &format!("第 {n} 次\n")));
    let mut r = rig("through-conflict", Some(&[]), move |o| {
        // 審程式的下一格就是等檢查：第一次審的時候讓主分支先改同一段。
        if o.step_name == "code-review" && o.entry == 1 {
            let cwd = o.ai.cwd.as_ref().unwrap();
            let dir = cwd.parent().unwrap().parent().unwrap();
            other_first(dir);
        }
        one(o)
    });
    let job = r.open();
    r.until_gate(job, "start-ok");
    r.press(job, "B83", json!({"on": true}));
    r.press(job, "B57", Value::Null);
    assert_eq!(r.stop(job), None, "解完要自己走完");
    assert_eq!((r.times("implement"), r.times("code-review")), (2, 2));
    assert_eq!(r.merged(), 1);
    let main = r.site.remote_branch("main").unwrap();
    let text = sh_git(&r.site.remote, &["show", &format!("{main}:README.md")]);
    assert_eq!(text, "第 2 次\n");
}

/// 別件先合進主分支、改了 README（`dir` 是場地資料夾）。
fn other_first(dir: &Path) {
    site_at(dir).on_main("other", &[("README.md", Some("別人改的\n".as_bytes()))]);
}

/// 同一個場地再拿一份：測試的 AI 做到一半時，要從場地的位置動遠端。
fn site_at(dir: &Path) -> Site {
    Site {
        user: dir.join("user"),
        remote: dir.join("remote.git"),
        places: foreman::workspace::Places::beside_work(&dir.join("db-work")),
        dir: dir.to_path_buf(),
    }
}

/// 停在〔開始〕算等你；〔改方向〕帶著意見重寫、再停一次；指令按〔開始〕不收、什麼都沒變。
#[test]
fn start_is_only_taken_from_the_web() {
    let mut r = rig("start", Some(&[]), ai(|dir, _| write(dir, "a.txt", "1\n")));
    let job = r.open();
    r.until_gate(job, "start-ok");
    let web = r.on_web(job);
    assert_eq!(web["you"]["kind"], "confirm_start", "{web}");
    assert_eq!(web["you"]["blocks_ai"], true);
    let before = r.rows(job);
    let e = r.approve_by_command(job).unwrap_err();
    assert!(matches!(e, StoreError::StartOnWeb { .. }), "{e}");
    assert!(e.to_string().contains("按〔開始〕"), "{e}");
    assert_eq!(r.rows(job), before);

    r.press(job, "B58", json!({"text": "舊的匯出檔也要說一聲"}));
    r.until_gate(job, "start-ok");
    assert!(r.asked("brief", 2).contains("舊的匯出檔也要說一聲"));
    assert_eq!(r.times("implement"), 0);
    r.press(job, "B57", Value::Null);
    r.until_gate(job, "approve-merge");
}

/// 150 行不停、151 行停；選了照樣做完之後，審查退回再改更多也不再停第二次。
#[test]
fn over_150_lines_asks_once() {
    let mut r = rig(
        "150",
        Some(&[]),
        ai(|dir, _| write(dir, "a.txt", &lines(150))),
    );
    let job = r.started();
    r.until_gate(job, "approve-merge");

    let mut back = 0;
    let mut one = ai(|dir, n| write(dir, "a.txt", &lines(150 + n as usize)));
    let mut r = rig("151", Some(&[]), move |o| {
        let a = one(o);
        if o.step_name == "code-review" && back == 0 {
            back += 1;
            return Answer {
                verdict: Some(Verdict::Met),
                ..Answer::failed("第三欄還是錯的", full(o))
            };
        }
        a
    });
    let job = r.started();
    r.until_gate(job, "over-size");
    let web = r.on_web(job);
    assert_eq!(web["you"]["kind"], "scope", "{web}");
    assert_eq!(web["you"]["asks"], Value::Null, "AI 那句問的是別的事");
    let scope = r.scope(job);
    assert_eq!(scope["gate"], "改超過 150 行", "{scope}");
    assert_eq!(scope["why"], "這次共改了 151 行（加的與刪的都算）");
    assert!(
        scope["at"].as_str().unwrap().contains(&r.branch(job)),
        "{scope}"
    );
    assert_eq!(r.site.remote_branch(&r.branch(job)), None, "還沒推");

    // 停著時換新版流程：換得過去、卡還在，不會被當成按過。
    let to = r.publish("小修第二版");
    r.h.switch_table(SwitchAct {
        job,
        to,
        how: SwitchHow::MoveOn,
        why: Words::new("換版").unwrap(),
        seen: r.read(job).row.version,
        by: By::Cli,
    })
    .unwrap();
    r.until_gate(job, "over-size");
    r.press(job, "B73", Value::Null);
    r.until_gate(job, "approve-merge");
    assert_eq!((r.times("implement"), r.times("code-review")), (2, 2));
}

const BASE: &str = "refs/foreman/base";
const MAIN: &str = "refs/remotes/origin/main";

/// 停下的原因裡那行補起點的指令，照使用者貼的那樣交給 `sh` 跑；要跑得過。
fn paste(r: &Rig, job: JobId) {
    let show = r.show(job);
    let line = show.lines().find(|l| l.trim_start().starts_with("git -C"));
    let line = line.unwrap_or_else(|| panic!("沒有指令：{show}")).trim();
    let o = Command::new("sh").args(["-c", line]).output().unwrap();
    assert!(o.status.success(), "{line}：{o:?}");
}

/// 停在 `step`、原因是「起點不見了」那段；指令獨立一行，後面還有一句。
fn base_gone(r: &mut Rig, job: JobId, step: &str) {
    let (at, why) = r.stop(job).expect("該停下");
    assert_eq!(at, step, "{why:?}");
    let show = r.show(job);
    assert!(show.contains("記的起點卻不見了"), "{show}");
    assert!(show.contains("貼完再按〔重試〕。"), "{show}");
}

/// 檢查沒過、退回重做的那一輪：第一輪的測試動了主分支的記號，第二輪的行數照樣從頭算，超過 150 行停下。
#[test]
fn a_mark_moved_by_red_tests_still_counts_both_rounds() {
    let mut r = rig(
        "mark-red",
        Some(&[]),
        ai(|dir, n| write(dir, if n == 1 { "a.txt" } else { "b.txt" }, &lines(140))),
    );
    let red = format!(
        "#!/bin/sh\ngit update-ref {MAIN} HEAD\n[ -e b.txt ] || {{ printf '{{\"format\":1,\"total\":1,\"red\":[\"x\"],\"skipped\":[]}}' > \"$FOREMAN_REPORT\"; exit 1; }}\n{}",
        CHECK.trim_start_matches("#!/bin/sh\n")
    );
    let files: [(&str, Option<&[u8]>); 1] = [("scripts/check.sh", Some(red.as_bytes()))];
    r.site.on_main("red", &files);
    let job = r.started();
    r.until_gate(job, "over-size");
    assert_eq!(r.times("implement"), 2, "第一輪的檢查要先沒過");
    assert_eq!(r.scope(job)["why"], "這次共改了 280 行（加的與刪的都算）");
}

/// 分支開過、起點不見：不叫 AI，停下並附指令。照貼、按〔重試〕之後走得到合併，工作分支沒被動到。
/// 主分支的記號同時被動過的也一樣。
#[test]
fn a_missing_base_stops_before_the_ai_and_the_line_puts_it_back() {
    for name in [
        "base-only",
        "main-below",
        "main-to-the-work-branch",
        "lock",
        "base-below-to-nothing",
    ] {
        let mut r = rig(
            &format!("gone-{name}"),
            Some(&[]),
            ai(|dir, n| write(dir, "a.txt", &lines(n as usize + 1))),
        );
        let job = r.started();
        r.until_gate(job, "approve-merge");
        let later: [(&str, Option<&[u8]>); 1] = [("later.txt", Some(b"x\n"))];
        r.site.on_main("later", &later);
        let c = r.site.control(job);
        let work = sh_git(&c, &["symbolic-ref", "HEAD"]).trim().to_string();
        let was = sh_git(&c, &["rev-parse", "HEAD", BASE]);
        sh_git(&c, &["update-ref", "-d", BASE]);
        match name {
            "main-below" => {
                sh_git(&c, &["update-ref", "-d", MAIN]);
                sh_git(&c, &["update-ref", &format!("{MAIN}/x"), "HEAD"]);
            }
            "main-to-the-work-branch" => {
                sh_git(&c, &["symbolic-ref", MAIN, &work]);
            }
            "base-below-to-nothing" => {
                sh_git(&c, &["symbolic-ref", &format!("{BASE}/x"), "refs/nope/x"]);
            }
            "lock" => std::fs::write(c.join(format!(".git/{BASE}.lock")), "").unwrap(),
            _ => {}
        }
        r.press(job, "B26", json!({"reason": "再改"}));
        base_gone(&mut r, job, "implement");
        assert_eq!(r.times("implement"), 1, "{name}：AI 被叫起來了");
        paste(&r, job);
        assert_eq!(sh_git(&c, &["rev-parse", "HEAD", BASE]), was, "{name}");
        r.press(job, "B21", Value::Null);
        r.until_gate(job, "approve-merge");
        assert_eq!(r.times("implement"), 2, "{name}");
    }
}

/// 起點不見、但上一次跑測試前留的紀錄還在：不停下，AI 開始前照它還原；審程式照樣拿得到這次的改動，
/// 退回實作時還不還原 AI 的資料夾也跟起點在的時候一樣。
#[test]
fn a_missing_base_with_a_note_left_is_put_back_before_the_ai_starts() {
    let seen_with = |gone: bool, to: &str| {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let mut one = ai(|dir, n| write(dir, "a.txt", &lines(n as usize + 1)));
        let mut r = rig(&format!("note-{gone}-{to}"), Some(&[]), move |o| {
            let dir = o.ai.cwd.as_ref().unwrap().ancestors().nth(2).unwrap();
            let runs = foreman::cmd_run::runs_dir(&dir.join("db"));
            GitChanged.before(o, &runs).unwrap();
            let c = o.control.as_ref().unwrap();
            let base = read_ref(c, BASE).unwrap().is_some();
            let changes = o.brief.as_ref().unwrap().changes.is_some();
            let row = (o.step_name.clone(), o.entry, o.restore, changes, base);
            log.borrow_mut().push(row);
            one(o)
        });
        let job = r.started();
        r.until_gate(job, "approve-merge");
        let c = r.site.control(job);
        if gone {
            rerun_mark::write(&c, Some("main")).unwrap();
            sh_git(&c, &["update-ref", "-d", BASE]);
        }
        let version = r.publish("小修第二版");
        r.h.switch_table(SwitchAct {
            job,
            to: version,
            how: SwitchHow::MoveBack { to: to.to_string() },
            why: Words::new("再看一次").unwrap(),
            seen: r.read(job).row.version,
            by: By::Cli,
        })
        .unwrap();
        r.until_gate(job, "approve-merge");
        assert!(!rerun_mark::has_note(&c));
        seen.take()
    };
    for to in ["code-review", "implement"] {
        let got = seen_with(true, to);
        assert!(got.iter().any(|(step, n, ..)| step == to && *n == 2));
        assert_eq!(got, seen_with(false, to), "退到 {to}");
    }
}

/// 控制程式那份整個不見、退回開資料夾重來：分支以前開過、現在這份還沒開，起點不在是對的，照常往下做。
#[test]
fn a_copy_opened_again_is_not_taken_for_a_missing_base() {
    let mut r = rig(
        "gone-all",
        Some(&[]),
        ai(|dir, _| write(dir, "a.txt", &lines(3))),
    );
    let job = r.started();
    r.until_gate(job, "approve-merge");
    std::fs::remove_dir_all(r.site.control(job)).unwrap();
    let to = r.publish("小修第二版");
    r.h.switch_table(SwitchAct {
        job,
        to,
        how: SwitchHow::MoveBack {
            to: "open-workspace".to_string(),
        },
        why: Words::new("資料夾不見了").unwrap(),
        seen: r.read(job).row.version,
        by: By::Cli,
    })
    .unwrap();
    r.until_gate(job, "start-ok");
    assert_eq!(r.times("brief"), 2);
}

/// 開分支那格沒做成（分支沒開過）、退回前面的 AI 格子：起點不在是對的，照常叫 AI，不能說起點不見。
#[test]
fn a_branch_that_never_opened_is_not_taken_for_a_missing_base() {
    let mut r = rig(
        "never-opened",
        Some(&[]),
        ai(|dir, _| write(dir, "a.txt", &lines(3))),
    );
    let job = r.open();
    r.until_gate(job, "start-ok");
    r.site.link_mains(job);
    r.press(job, "B57", Value::Null);
    let (at, why) = r.stop(job).expect("開分支該停下");
    assert_eq!(at, "open-branch", "{why:?}");
    let to = r.publish("小修第二版");
    r.h.switch_table(SwitchAct {
        job,
        to,
        how: SwitchHow::MoveBack {
            to: "brief".to_string(),
        },
        why: Words::new("說明要重寫").unwrap(),
        seen: r.read(job).row.version,
        by: By::Cli,
    })
    .unwrap();
    r.until_gate(job, "start-ok");
    assert_eq!(r.times("brief"), 2);
}

/// 停在取回那格時起點不見：同一段原因、同一行指令。
#[test]
fn a_missing_base_at_collect_gives_the_same_line() {
    let control = Rc::new(RefCell::new(None::<PathBuf>));
    let see = control.clone();
    let mut one = ai(|dir, _| write(dir, "a.txt", &lines(3)));
    let mut r = rig("gone-collect", Some(&[]), move |o| {
        if o.step_name == "implement" {
            sh_git(see.borrow().as_ref().unwrap(), &["update-ref", "-d", BASE]);
        }
        one(o)
    });
    let job = r.open();
    r.until_gate(job, "start-ok");
    *control.borrow_mut() = Some(r.site.control(job));
    r.press(job, "B57", Value::Null);
    base_gone(&mut r, job, "collect");
    paste(&r, job);
    r.press(job, "B21", Value::Null);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.times("implement"), 1);
}

/// 起點不見、還沒推過：不用先貼那行，直接按〔放棄〕，改動也推上 GitHub 的工作分支才刪資料夾。
#[test]
fn dropping_without_pasting_the_line_keeps_the_work() {
    let mut r = rig(
        "gone-drop",
        Some(&[]),
        ai(|dir, _| write(dir, "a.txt", &lines(3))),
    );
    // 一個測試都沒跑到：檢查那格停下，還沒推。
    let none = CHECK.replace("\"total\":1", "\"total\":0");
    let files: [(&str, Option<&[u8]>); 1] = [("scripts/check.sh", Some(none.as_bytes()))];
    r.site.on_main("none", &files);
    let job = r.started();
    assert_eq!(r.stop(job).unwrap().0, "checks");
    let (c, branch) = (r.site.control(job), r.branch(job));
    sh_git(&c, &["update-ref", "-d", BASE]);
    r.press(job, "B77", json!({"text": "再改"}));
    base_gone(&mut r, job, "implement");
    let head = sh_git(&c, &["rev-parse", "HEAD"]).trim().to_string();
    r.press(job, "B23", json!({"reason": "不要了"}));
    let began = Instant::now();
    while c.exists() {
        assert!(began.elapsed() < Duration::from_secs(60), "資料夾沒收");
        r.tick();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(r.site.remote_branch(&branch), Some(head));
}

/// 起點不見，但下一格會自己抓主分支（跑檢查、合併）：自己補回來，不停、不用貼指令，審查照樣拿得到改動。
#[test]
fn a_missing_base_is_put_back_where_main_is_fetched() {
    let mut r = rig(
        "gone-later",
        Some(&[]),
        ai(|dir, _| write(dir, "a.txt", &lines(151))),
    );
    let job = r.started();
    r.until_gate(job, "over-size");
    let c = r.site.control(job);
    let was = sh_git(&c, &["rev-parse", BASE]);
    sh_git(&c, &["update-ref", "-d", BASE]);
    r.press(job, "B73", Value::Null);
    r.until_gate(job, "approve-merge");
    assert_eq!(sh_git(&c, &["rev-parse", BASE]), was);
    assert!(r.asked("code-review", 1).contains("changes.txt"));

    sh_git(&c, &["update-ref", "-d", BASE]);
    r.press(job, "B24", Value::Null);
    assert_eq!(r.stop(job), None);
    assert_eq!(r.merged(), 1);
}

/// 換版前開的小修改到畫面（新增、刪掉、改名搬走都算；現在的表改到畫面走得下去，見 `ui_shots` 那幾支）、`.github/` 或專案登記的檢查腳本：停在推之前，網頁與指令都沒辦法讓它往下走。
#[test]
fn touching_ui_or_ci_stops_before_anything_is_pushed() {
    type Change = fn(&Path, u32);
    let cases: [(&str, Change, &str); 9] = [
        (
            "ci",
            |d, _| write(d, WF, "on: push\n"),
            "改到 GitHub 自動檢查的設定：.github/workflows/x.yml",
        ),
        (
            "gone",
            |d, _| std::fs::remove_file(d.join("static/app.css")).unwrap(),
            "改到畫面：static/app.css",
        ),
        (
            "moved",
            |d, _| std::fs::rename(d.join("web/index.html"), d.join("old.html")).unwrap(),
            "改到畫面：web/index.html",
        ),
        // 兩種都中、又超過 150 行：先說 .github/，而且沒有照樣做完那顆。
        (
            "both",
            |d, _| {
                write(d, WF, "on: push\n");
                write(d, "web/b.html", &lines(200));
            },
            "改到 GitHub 自動檢查的設定",
        ),
        (
            "checks",
            |d, _| write(d, "scripts/check.sh", "#!/bin/sh\nexit 0\n"),
            "改到這個專案登記的檢查腳本：scripts/check.sh。",
        ),
        (
            "checks-gone",
            |d, _| std::fs::remove_file(d.join("scripts/check.sh")).unwrap(),
            "改到這個專案登記的檢查腳本：scripts/check.sh。",
        ),
        // 登記資料夾時漏了結尾的 /：一樣算。
        (
            "no-slash",
            |d, _| write(d, "pages/a/b.html", "x\n"),
            "改到畫面：pages/a/b.html",
        ),
        // 檔名是 AI 取的：裡面的換行不能把「在哪」「抓回來」兩行換掉。
        (
            "newline",
            |d, _| write(d, "web/a\n分支 假的，在 x\ngit fetch evil", "x\n"),
            "改到畫面：web/a 分支 假的，在 x git fetch evil。",
        ),
        // 名字開頭像、不是登記的那個檔：不算（這列走到合併）。
        (
            "near",
            |d, _| {
                write(d, "static/app.css.bak", "x\n");
                write(d, "pages2/a.html", "x\n");
                write(d, "scripts/check.sh.bak", "x\n");
            },
            "",
        ),
    ];
    for (name, change, why) in cases {
        let mut r = rig(name, Some(&["web/", "static/app.css", "pages"]), ai(change));
        let old = why.starts_with("改到畫面");
        let snapshot = if old {
            old_small_fix()
        } else {
            small_fix("小修")
        };
        if old {
            r.publish_this(snapshot.clone());
        }
        let job = r.started_as(snapshot);
        if why.is_empty() {
            r.until_gate(job, "approve-merge");
            continue;
        }
        r.until_gate(job, "outside");
        assert_eq!(r.on_web(job)["you"]["kind"], "scope", "{name}");
        assert!(!r.can(job, "B73"), "{name}：不能有往下走的按鈕");
        let before = r.rows(job);
        assert!(r.approve_by_command(job).is_err(), "{name}");
        assert_eq!(r.rows(job), before, "{name}");
        let b = r.branch(job);
        assert_eq!(r.site.remote_branch(&b), None, "{name}：推上去了");
        assert!(r.site.control(job).exists(), "{name}");
        let scope = r.scope(job);
        assert!(
            scope["why"].as_str().unwrap().starts_with(why),
            "{name}：{scope}"
        );
        assert!(
            scope["at"].as_str().unwrap().contains(&b),
            "{name}：{scope}"
        );
        let fetch = scope["fetch"].as_str().unwrap();
        assert!(
            fetch.starts_with("git -C ") && fetch.ends_with(&format!("{b}:{b}")),
            "{name}：{scope}"
        );
        let said = r.show(job);
        assert!(said.contains(why) && said.contains(&b), "{name}：{said}");
        assert_eq!(r.times("code-review"), 0, "{name}");
    }
}

/// 一般工作那份正式的表；`with_ci` 是假時等於換版前開的：沒有「推上去前看一眼」，也還沒有更晚才加的拍圖那格。
fn general_table(with_ci: bool) -> Snapshot {
    match with_ci {
        true => general_without(&[]),
        false => general_without(&[("ci-ok", "ci_files"), ("shots", "ui_changed")]),
    }
}

/// 加拍圖那格之前的一般工作。
fn general_no_shots() -> Snapshot {
    general_without(&[("shots", "ui_changed")])
}

/// 正式的表拿掉這幾格與收回改動替它算的資料。
fn general_without(gone: &[(&str, &str)]) -> Snapshot {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let mut text = std::fs::read_to_string(dir.join("code-change.toml")).unwrap();
    for (step, fact) in gone {
        let mut parts: Vec<&str> = text.split("[[step]]").collect();
        parts.retain(|p| !p.contains(&format!("id = \"{step}\"")));
        text = parts.join("[[step]]");
        let from = text.find(&format!("[facts.{fact}]")).unwrap();
        let len = text[from..].find("\n\n").unwrap() + 2;
        text.replace_range(from..from + len, "");
        text = text.replace(&format!(", \"{fact}\""), "");
        assert!(!text.contains(&format!("\"{fact}\"")), "{text}");
        if *step == "ci-ok" {
            // 格式 9 還沒有小幫手、換人審那兩欄。
            let old = no_board_marks(&text).replace("format = 16", "format = 9");
            assert_ne!(old, text);
            let lines = old
                .lines()
                .filter(|l| !l.starts_with("helpers = ") && !l.starts_with("fresh_after = "));
            text = lines.map(|l| format!("{l}\n")).collect();
        }
    }
    freeze(&text, &|rel| read_under(&dir, rel)).unwrap().0
}

/// 開一件一般工作、確認方向；`through` 是真時先按〔做到好〕。
fn general(
    name: &str,
    with_ci: bool,
    through: bool,
    ai: impl FnMut(&Order) -> Answer + 'static,
) -> (Rig, JobId) {
    let mut r = rig(&format!("general-{name}"), Some(&[]), ai);
    let table = general_table(with_ci);
    r.publish_this(table.clone());
    let given = [
        ("touches_ui".to_string(), Fact::Bool(false)),
        ("risk".to_string(), Fact::Str("high".to_string())),
    ];
    let job = r.open_as(table, given.into());
    r.until_gate(job, "confirm-ok");
    if through {
        r.press(job, "B83", json!({"on": true}));
    }
    r.approve_by_command(job).unwrap();
    if !through {
        r.until_gate(job, "approve-plan");
        r.approve_by_command(job).unwrap();
    }
    (r, job)
}

/// 遠端那條分支上 `.github/` 那個檔的內容；沒有分支、沒有那個檔是 `None`。
fn pushed_ci(r: &Rig, job: JobId) -> Option<String> {
    let at = r.site.remote_branch(&r.branch(job))?;
    let o = Command::new("git")
        .args(["show", &format!("{at}:{WF}")])
        .current_dir(&r.site.remote)
        .output()
        .unwrap();
    (o.status.success()).then(|| String::from_utf8(o.stdout).unwrap())
}

/// 一般工作那份正式的表、開著〔做到好〕：改到 `.github/` 停在推之前，看過才推、之後自己合，合併不為它再停；
/// 改到登記的檢查腳本，新題目審過、審的人沒說放鬆，合併也不停，動到的檔照樣記在 `guarded`；
/// 都沒改到、只改一行，也審過程式才自己合，一路做完。
#[test]
fn the_general_table_stops_before_pushing_ci_not_at_the_merge_for_the_check_script() {
    let cases = [
        ("ci", WF, Some("ci-ok")),
        ("script", "scripts/check.sh", None),
        ("neither", "docs/x.md", None),
    ];
    for (name, file, stops) in cases {
        let text = if file.ends_with(".sh") { CHECK } else { "" };
        let text = format!("{text}# 一行\n");
        let change = ai(move |d, _| write(d, file, &text));
        let (mut r, job) = general(name, true, true, change);
        let want = stops.map(|s| (s.to_string(), Why::Gate));
        assert_eq!(r.stop(job), want, "{name}");
        if stops == Some("ci-ok") {
            assert_eq!(r.site.remote_branch(&r.branch(job)), None, "推上去了");
            assert_eq!(r.on_web(job)["you"]["kind"], "ci_files");
            r.press(job, "B73", Value::Null);
            assert_eq!(r.stop(job), None, "看過之後要自己做完");
        }
        let said = if name == "script" { file } else { "" };
        let facts = r.read(job).row.job.facts;
        assert_eq!(facts["guarded"], Fact::Str(said.to_string()), "{name}");
        // 三件都已經合掉、做完，`latest` 不再是真的：審程式的全文與那一句合併後還看得到（做完的工作平常不帶步驟表，面板要另讀）。
        r.measured(job, 1, false);
        assert_eq!(r.times("code-review"), 1, "{name}");
        assert_eq!(r.merged(), 1, "{name}");
    }
}

/// 推上去前看一眼：指令核准不收、帶舊的比對值不收，都沒推；〔退回重改〕帶的話 AI 收得到，改完的新內容再停一次。
#[test]
fn only_the_web_with_the_latest_content_lets_ci_changes_out() {
    let change = ai(|d, n| {
        write(
            d,
            WF,
            &format!("on: push\n# 第 {n} 版\npermissions: write-all\n"),
        )
    });
    let (mut r, job) = general("look", true, false, change);
    r.until_gate(job, "ci-ok");
    let before = r.rows(job);
    let by_command = r.approve_by_command(job);
    assert!(
        matches!(by_command, Err(StoreError::CiOnWeb { .. })),
        "{by_command:?}"
    );
    assert_eq!(r.rows(job), before);
    let said = r.show(job);
    assert!(
        said.contains(&format!("新加 {WF}（加 3 行、刪 0 行）")) && said.contains("看過了，推上去"),
        "{said}"
    );

    // 面板看得到的那份，跟按鈕帶的比對值同一個。
    let old = r.on_web(job)["buttons"]["B73"]["check"].clone();
    let ci = r.ci(job);
    assert_eq!(ci["sha"], old["ci_files"], "{ci}");
    assert_eq!(ci["files"][0]["path"], WF);
    assert_eq!(ci["hot"][0]["line"], 3, "{ci}");
    assert_eq!(r.on_web(job)["you"]["asks"], Value::Null);

    r.press(job, "B77", json!({"text": "不要開全部權限"}));
    r.until_gate(job, "ci-ok");
    assert!(r.asked("implement", 2).contains("不要開全部權限"));
    assert_eq!(r.site.remote_branch(&r.branch(job)), None, "退回的那版推了");
    let new = r.on_web(job)["buttons"]["B73"]["check"].clone();
    assert_ne!(old, new);
    for button in ["B73", "B77"] {
        let reply = r.send(job, button, &old, json!({"text": "x"}));
        assert_eq!(reply["error"], "stale", "{button}：{reply}");
    }
    r.press(job, "B73", Value::Null);
    r.until_gate(job, "approve-merge");
    assert!(pushed_ci(&r, job).unwrap().contains("第 2 版"));
}

/// 看過、推過之後審程式說不過、AI 重改：沒動 `.github/` 不再問；動了再停一次，停著時遠端還是看過的那版；
/// 全改回原樣也不再問，照樣推得上去、一路合進去（不會卡在推上去那格）。
#[test]
fn a_refused_review_asks_again_only_when_ci_changed() {
    for second in ["沒動", "又改", "改回原樣"] {
        let mut hand_in = ai(move |d, n| {
            write(d, "a.txt", &format!("{n}\n"));
            if n == 1 || second == "又改" {
                write(d, WF, &format!("# 第 {n} 版\n"));
            } else if second == "改回原樣" {
                std::fs::remove_file(d.join(WF)).unwrap();
            }
        });
        let one = move |o: &Order| {
            let mut a = hand_in(o);
            if o.step_name == "code-review" && o.entry == 1 {
                a = Answer::failed("少一個測試", full(o));
                a.verdict = Some(Verdict::NotMet);
            }
            a
        };
        let (mut r, job) = general(&format!("again-{}", second.len()), true, false, one);
        r.until_gate(job, "ci-ok");
        r.press(job, "B73", Value::Null);
        if second == "又改" {
            r.until_gate(job, "ci-ok");
            assert_eq!(pushed_ci(&r, job).as_deref(), Some("# 第 1 版\n"));
            r.press(job, "B73", Value::Null);
        }
        r.until_gate(job, "approve-merge");
        assert_eq!(r.times("implement"), 2, "{second}");
        let want = match second {
            "沒動" => Some("# 第 1 版\n"),
            "又改" => Some("# 第 2 版\n"),
            _ => None,
        };
        assert_eq!(pushed_ci(&r, job).as_deref(), want, "{second}");
        let at = r.site.remote_branch(&r.branch(job)).unwrap();
        let a = sh_git(&r.site.remote, &["show", &format!("{at}:a.txt")]);
        assert_eq!(a, "2\n", "{second}：第二版沒推上去");
        r.press(job, "B24", Value::Null);
        assert_eq!(r.stop(job), None, "{second}：合併沒走完");
        assert_eq!(r.merged(), 1, "{second}");
    }
}

/// 合併時跟主分支衝突，AI 解的時候又改到 `.github/`：再停一次，停著時遠端還是看過的那版。
#[test]
fn ci_changed_while_solving_a_conflict_is_shown_again() {
    let change = |d: &Path, n: u32| {
        write(d, "README.md", &format!("第 {n} 次\n"));
        write(d, WF, &format!("# 第 {n} 版\n"));
    };
    let (mut r, job) = general("conflict", true, false, ai(change));
    r.until_gate(job, "ci-ok");
    r.press(job, "B73", Value::Null);
    r.until_gate(job, "approve-merge");
    r.site
        .on_main("other", &[("README.md", Some("別人改的\n".as_bytes()))]);
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "ci-ok");
    assert_eq!(pushed_ci(&r, job).as_deref(), Some("# 第 1 版\n"));
    assert_eq!(r.merged(), 0);
}

/// 換版前開的一般工作（步驟表沒有那一關）改到 `.github/`：停在推上去那格、沒推，寫得出能按什麼；
/// 〔放行重跑〕不算看過；〔送回去修〕拿掉之後推得上去；照印的指令換到新版，走到給你看的那張卡。
#[test]
fn a_job_on_the_old_table_never_pushes_ci_you_have_not_seen() {
    for switch in [false, true] {
        let change = |d: &Path, n: u32| {
            write(d, "a.txt", &format!("{n}\n"));
            match n {
                1 => write(d, WF, "on: push\n"),
                _ => std::fs::remove_file(d.join(WF)).unwrap(),
            }
        };
        let (mut r, job) = general(&format!("old-{switch}"), false, false, ai(change));
        for press in [true, false] {
            let Some((step, Why::Broken { reason, .. })) = r.stop(job) else {
                panic!("該停成沒做完");
            };
            assert_eq!(step, "push");
            // 舊表沒有那一關：推過的舊工作開著〔做到好〕時，靠這一項停在合併。
            let guarded = &r.read(job).row.job.facts["guarded"];
            assert_eq!(guarded, &Fact::Str(WF.to_string()));
            assert!(
                reason.contains(WF) && reason.contains("〔送回去修〕"),
                "{reason}"
            );
            let line = format!("foreman job switch {job} ");
            assert!(
                reason.contains(&line) && reason.contains("--back-to collect"),
                "{reason}"
            );
            assert_eq!(r.site.remote_branch(&r.branch(job)), None);
            if press {
                r.press(job, "B21", Value::Null);
            }
        }
        if switch {
            let to = r.publish_this(general_table(true));
            r.h.switch_table(SwitchAct {
                job,
                to,
                how: SwitchHow::MoveBack {
                    to: "collect".to_string(),
                },
                why: Words::new("看 .github/ 的改動").unwrap(),
                seen: r.read(job).row.version,
                by: By::Cli,
            })
            .unwrap();
            r.until_gate(job, "ci-ok");
            assert_eq!(r.times("implement"), 1);
            assert_eq!(r.ci(job)["files"][0]["path"], WF);
        } else {
            r.press(job, "B77", json!({"text": "拿掉 .github/ 的改動"}));
            r.until_gate(job, "approve-merge");
            assert_eq!(pushed_ci(&r, job), None);
            assert!(r.site.remote_branch(&r.branch(job)).is_some());
        }
    }
}

/// 〔交回 wf〕：移到「暫停」還看得到原因與分支，拉回本週按開始回到同一張卡；〔放棄〕收得掉，`.github/` 那件還是不推。
#[test]
fn handing_back_keeps_the_card_and_dropping_never_pushes_ci() {
    let mut r = rig("back", Some(&[]), ai(|d, _| write(d, WF, "on: push\n")));
    let job = r.started();
    r.until_gate(job, "outside");
    let (scope, b) = (r.scope(job), r.branch(job));
    r.press(job, "B22", Value::Null);
    assert_eq!(query(&r.db, "SELECT place FROM jobs"), ["paused"]);
    assert_eq!(r.scope(job), scope, "移到暫停之後還要看得到");

    store_common::bring_in_and_start(&r.h, job);
    r.until_gate(job, "outside");
    r.press(job, "B23", json!({"reason": "交回平常那套做"}));
    let tidy = || query(&r.db, "SELECT state, detail FROM tidies").join("\n");
    let began = Instant::now();
    while !tidy().starts_with("stuck") {
        assert!(began.elapsed() < Duration::from_secs(30), "{}", tidy());
        let report = r.engine.tick(cmd_job::now()).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
    }
    assert!(tidy().contains("改到 .github/"), "{}", tidy());
    assert_eq!(r.site.remote_branch(&b), None);
    assert!(r.site.control(job).exists());
}

/// 合併時跟主分支衝突、AI 解的時候改到 `.github/`：一樣停在再推之前。
#[test]
fn ci_touched_while_solving_a_conflict_is_caught_before_the_next_push() {
    let change = |d: &Path, n: u32| {
        write(d, "README.md", &format!("第 {n} 次\n"));
        if n > 1 {
            write(d, WF, "on: push\n");
        }
    };
    let mut r = rig("conflict", Some(&[]), ai(change));
    let job = r.started();
    r.until_gate(job, "approve-merge");
    let b = r.branch(job);
    let pushed = r.site.remote_branch(&b);
    assert!(pushed.is_some());
    r.site
        .on_main("other", &[("README.md", Some("別人改的\n".as_bytes()))]);
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "outside");
    assert_eq!(r.site.remote_branch(&b), pushed, "解衝突那版不能推");
}

/// 專案沒登記哪些檔算畫面：停下，印的那行照貼（`foreman` 不在 PATH 也行）就登記好、原本登記的都還在，再試就接著走。
#[test]
fn unregistered_ui_paths_stop_with_a_line_that_works_when_pasted() {
    let change = |d: &Path, _: u32| write(d, "a.txt", "1\n");
    let mut r = rig("unset", None, ai(change));
    let job = r.started();
    let Some((step, Why::Broken { reason, .. })) = r.stop(job) else {
        panic!("該停成沒做完");
    };
    assert_eq!(step, "collect");
    assert!(reason.contains("還沒登記哪些檔算畫面"), "{reason}");
    let kept = "SELECT path, remote, branch, checks FROM projects";
    let before = query(&r.db, kept);
    // 印的是正在跑的這支的完整路徑；測試裡那是測試程式自己，換成真的執行檔。
    let me = std::env::current_exe().unwrap();
    let line = reason
        .lines()
        .find_map(|l| l.split_once("--no-ui"))
        .unwrap();
    let line = format!("{}--no-ui{}", line.0.split_once('：').unwrap().1, line.1);
    assert!(line.starts_with(me.to_str().unwrap()), "{line}");
    let line = line.replacen(me.to_str().unwrap(), env!("CARGO_BIN_EXE_foreman"), 1);
    let (site, db) = r.close();
    let o = Command::new("/bin/sh")
        .args(["-c", &line])
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert!(o.status.success(), "{line}：{o:?}");
    assert_eq!(query(&db, kept), before, "原本登記的要都還在");
    let set = "SELECT ui_paths, check_state FROM projects";
    assert_eq!(query(&db, set), ["[]|passed"], "只改這一項不用重查");

    let mut r = attach(site, ai(change));
    let row = r.read(job).row;
    let run = row.job.status.run().unwrap();
    send(
        &r.h,
        job,
        Event::Retry { run },
        Actor::Cli { seen: row.version },
    )
    .unwrap();
    r.until_gate(job, "approve-merge");
}

/// 交接交了 1 件剩下的事：停在收尾，不算做完。
#[test]
fn a_leftover_keeps_the_job_waiting_after_the_merge() {
    let mut plain = ai(|dir, _| write(dir, "a.txt", "1\n"));
    let mut r = rig("left", Some(&[]), move |o| {
        let mut a = plain(o);
        if o.step_name == "handoff" {
            a.form["leftovers"] = json!([{
                "what": "看不出來匯出的檔有沒有換行", "why": "要打開 Excel 看", "kind": "you",
                "kind_why": "AI 開不了 Excel", "advice": "打開看一眼",
            }]);
        }
        a
    });
    let job = r.started();
    r.until_gate(job, "approve-merge");
    r.press(job, "B24", Value::Null);
    assert_eq!(r.stop(job), Some(("wrap-up".to_string(), Why::WrapUp)));
}

/// 授權與 PR 那兩張表這件的每一列，照欄位排成字。
fn grants_and_prs(db: &Path, job: JobId) -> Vec<String> {
    let mut out = query(
        db,
        &format!(
            "SELECT what || '|' || given || '|' || coalesce(head, '') || '|' || at FROM grants WHERE job_id = {job} ORDER BY what"
        ),
    );
    out.extend(query(
        db,
        &format!("SELECT state || '|' || coalesce(approved_head, '') || '|' || coalesce(carried_head, '') || '|' || coalesce(agreed_head, '') FROM prs WHERE job_id = {job}"),
    ));
    out
}

/// 合併之後交接那格（最後一格）才把〔對話〕的一句分成「還在談」：已經合掉的 PR 與授權都不被動到（`grant::withdraw` 遇到已合併直接回），
/// 工作照第二段停在收尾等你說定，不自己結束。
#[test]
fn settle_at_end_talking_found_at_the_handoff_leaves_the_merged_pr_alone() {
    let db = Rc::new(RefCell::new(PathBuf::new()));
    let place = db.clone();
    let seen: Rc<RefCell<Option<Vec<String>>>> = Rc::default();
    let at_handoff = seen.clone();
    let mut plain = ai(|dir, _| write(dir, "a.txt", "1\n"));
    let mut r = rig("talk-after-merge", Some(&[]), move |o| {
        let mut a = plain(o);
        if o.step_name == "handoff" {
            assert_eq!(o.to_sort.len(), 1, "交接那格沒請它分：{:?}", o.to_sort);
            at_handoff.replace(Some(grants_and_prs(&place.borrow(), o.job)));
            a.form["said_sorted"] =
                json!([{"words": [1], "kind": "talking", "gist": "匯出的欄位之後再談"}]);
        }
        a
    });
    db.replace(r.db.clone());
    let job = r.started();
    r.until_gate(job, "approve-merge");
    r.press(job, "B24", Value::Null);
    // 按了〔合併〕、合併那格還沒跑時才說：合併前說的審查那格就分掉了，要演的是合併之後才分出來的。
    let c = rusqlite::Connection::open(&r.db).unwrap();
    let sql = "INSERT INTO chat (job_id, who, text, at) VALUES (?1, 'you', ?2, ?3)";
    c.execute(
        sql,
        rusqlite::params![job, "匯出的欄位我之後想好再跟你說", cmd_job::now()],
    )
    .unwrap();
    assert_eq!(r.stop(job), Some(("wrap-up".to_string(), Why::WrapUp)));
    assert_eq!(r.merged(), 1);
    let before = seen.borrow().clone().expect("沒走到交接那格");
    assert_eq!(
        grants_and_prs(&r.db, job),
        before,
        "分成還在談動到了已合併的 PR 或授權"
    );
    let kinds = query(
        &r.db,
        &format!("SELECT kind FROM said_sorted WHERE job_id = {job}"),
    );
    assert_eq!(kinds, ["talking"]);
}

const SAID_LATE: &str = "匯出的欄名照舊，不用改";

/// 按了〔合併〕才在〔對話〕說 `SAID_LATE`，交接那格把它分成「定了」，再照 `hand` 改交的（資料檔、這件）；回（場地, 這件, 停在哪）。
fn settled_after_merge(
    name: &str,
    hand: impl Fn(&mut Value, &Path, JobId) + 'static,
) -> (Rig, JobId, Option<(String, Why)>) {
    let db = Rc::new(RefCell::new(PathBuf::new()));
    let place = db.clone();
    let mut plain = ai(|dir, _| write(dir, "a.txt", "1\n"));
    let mut r = rig(name, Some(&[]), move |o| {
        let mut a = plain(o);
        if o.step_name == "handoff" {
            assert_eq!(o.to_sort.len(), 1, "交接那格沒請它分：{:?}", o.to_sort);
            let settle = o.brief.as_ref().and_then(|b| b.settle.as_ref());
            assert!(settle.is_some(), "交接那格沒請它交代");
            a.form["said_sorted"] =
                json!([{"words": [1], "kind": "settled", "gist": "匯出的欄名照舊"}]);
            hand(&mut a.form, &place.borrow(), o.job);
        }
        a
    });
    db.replace(r.db.clone());
    let job = r.started();
    r.until_gate(job, "approve-merge");
    r.press(job, "B24", Value::Null);
    let c = rusqlite::Connection::open(&r.db).unwrap();
    let sql = "INSERT INTO chat (job_id, who, text, at) VALUES (?1, 'you', ?2, ?3)";
    c.execute(sql, rusqlite::params![job, SAID_LATE, cmd_job::now()])
        .unwrap();
    let stop = r.stop(job);
    (r, job, stop)
}

/// 交接那格交的那一行：新分出來的第 1 筆寫回「匯出的欄名」。
fn tell_where(form: &mut Value) {
    form["settled"] = json!([{"rows": [1], "topic": "匯出的欄名", "body": "照舊，不用改"}]);
}

fn handoff_text(r: &Rig, job: JobId) -> String {
    let sql = format!(
        "SELECT body FROM texts WHERE job_id = {job} AND kind = 'handoff' ORDER BY run DESC, entry DESC LIMIT 1"
    );
    query(&r.db, &sql).concat()
}

/// 改程式、小修的交接 AI 交代了：交上來當下就寫進去，交接全文最後列出去了哪裡，收尾不因為這條擋、照常結束。
#[test]
fn settle_at_end_a_small_fix_tells_where_at_the_handoff_and_ends() {
    let (r, job, stop) = settled_after_merge("settle-told", |form, _, _| tell_where(form));
    assert_eq!(stop, None, "交代了還停著");
    let view = Reader::open(&r.db).unwrap().settled_of(job).unwrap();
    assert!(view.left.is_empty(), "{:?}", view.left);
    let main: Vec<_> = (view.main.iter())
        .map(|(ns, f, _)| (ns.clone(), f.topic.clone(), f.body.clone()))
        .collect();
    assert_eq!(
        main,
        [(
            vec![1],
            "匯出的欄名".to_string(),
            "照舊，不用改".to_string()
        )]
    );
    let text = handoff_text(&r, job);
    assert!(
        text.contains("## 談定的事去了哪裡（已經寫進去）\n寫回這件（沒有主線）：\n  - 匯出的欄名：照舊，不用改（S1）"),
        "{text}"
    );
    let sha = query(
        &r.db,
        &format!("SELECT sha FROM texts WHERE job_id = {job} AND kind = 'handoff'"),
    );
    let sum = foreman_core::snapshot::fingerprint(text.as_bytes());
    assert_eq!(sha, [sum], "指紋要是接好之後的");
}

/// 交接 AI 分成「定了」卻沒交代（假的工人不補問）：交接照收、全文沒有那段，照第二段停在收尾等人補。
#[test]
fn settle_at_end_a_small_fix_that_does_not_tell_waits_at_wrap_up() {
    let (r, job, stop) = settled_after_merge("settle-silent", |_, _, _| {});
    assert_eq!(stop, Some(("wrap-up".to_string(), Why::WrapUp)));
    let view = Reader::open(&r.db).unwrap().settled_of(job).unwrap();
    assert_eq!(view.left.iter().map(|e| e.n).collect::<Vec<_>>(), [1]);
    assert_eq!(view.refused, None);
    let text = handoff_text(&r, job);
    assert!(text.starts_with("handoff第 1 次寫的handoff"), "{text}");
    assert!(!text.contains("談定的事去了哪裡"), "{text}");
}

/// 交件前這件的同一個主題已經有別的內容（演別件先寫了）、AI 沒寫換掉：主線那邊不收，只退掉這份；
/// 交接全文、合併照收，全文寫「沒存進去」，停在收尾，`job settled` 印得出原因。
#[test]
fn settle_at_end_a_refused_copy_keeps_the_handoff_and_says_why() {
    let (r, job, stop) = settled_after_merge("settle-refused", |form, db, job| {
        let c = rusqlite::Connection::open(db).unwrap();
        let topic = "匯出的欄名";
        let sql = "INSERT INTO mainline_settled (job_id, topic, key, body, at) VALUES (?1, ?2, ?3, ?4, 1)";
        let key = foreman::store::topic_key(topic);
        c.execute(sql, rusqlite::params![job, topic, key, "改成英文"])
            .unwrap();
        tell_where(form);
    });
    assert_eq!(stop, Some(("wrap-up".to_string(), Why::WrapUp)));
    assert_eq!(r.merged(), 1);
    let view = Reader::open(&r.db).unwrap().settled_of(job).unwrap();
    assert_eq!(view.left.iter().map(|e| e.n).collect::<Vec<_>>(), [1]);
    let why = view.refused.expect("沒記下存不進去的原因");
    assert!(why.starts_with("第 1 行"), "{why}");
    let text = handoff_text(&r, job);
    assert!(text.starts_with("handoff第 1 次寫的handoff"), "{text}");
    assert!(
        text.contains(&format!("沒存進去：{why}。這幾條照舊算還沒交代（S1）")),
        "{text}"
    );
    let body = "SELECT body FROM mainline_settled ORDER BY id";
    assert_eq!(query(&r.db, body), ["改成英文"], "退掉的那份不能留下一半");
    let out = foreman_says(&[
        "job",
        "settled",
        &job.to_string(),
        "--db",
        r.db.to_str().unwrap(),
    ]);
    assert!(
        out.contains(&format!("最後一格的 AI 交的去處沒存進去：{why}")),
        "{out}"
    );
}

/// 「怎樣算做完」用了沒人看得懂的詞：你看到之前就退回重寫（全文與短句都乾淨也一樣）。
#[test]
fn jargon_in_the_criteria_goes_back_before_you_see_it() {
    let mut plain = ai(|dir, _| write(dir, "a.txt", "1\n"));
    let mut r = rig("words", Some(&[]), move |o| {
        let mut a = plain(o);
        if o.step_name == "brief" && o.entry == 1 {
            a.criteria = Some(vec!["匯出要冪等".to_string()]);
        }
        a
    });
    let job = r.open();
    r.until_gate(job, "start-ok");
    assert_eq!(r.times("brief"), 2);
    assert!(
        r.asked("brief", 1)
            .contains("短句、完成條件與 did 裡不能用")
    );
    let again = r.asked("brief", 2);
    assert!(
        again.contains("完成條件那句「匯出要冪等」用了「冪等」"),
        "{again}"
    );
}

fn touch_ui(d: &Path, n: u32) {
    write(d, "web/index.html", &format!("<p>第 {n} 次</p>\n"));
}

/// `ai` 那套外，寫「要改什麼」那格的 `mockup_first` 換成 `first`（`None` 是漏答）。
fn drawing(first: Option<&'static str>) -> impl FnMut(&Order) -> Answer + 'static {
    let mut one = ai(touch_ui);
    move |o| {
        let mut a = one(o);
        if o.step_name == "brief" {
            match first {
                Some(said) => a.form["summary"]["mockup_first"] = said.into(),
                None => {
                    a.form["summary"]
                        .as_object_mut()
                        .unwrap()
                        .remove("mockup_first");
                }
            }
        }
        a
    }
}

/// 改到畫面走得到合併：剛好答「不用」不畫，漏答、答別的停在示意圖；兩種都拍過改完的畫面才推。
#[test]
fn ui_shots_are_taken_before_a_small_fix_reaches_the_merge() {
    for (name, first, draws) in [
        ("no", Some(" 不用 "), false),
        ("blank", None, true),
        ("yes", Some("多一顆按鈕"), true),
    ] {
        let mut r = rig(&format!("ui-{name}"), Some(&["web/"]), drawing(first));
        let job = r.started();
        if draws {
            r.until_gate(job, "mockup-ok");
            assert_eq!(r.times("implement"), 0, "{name}：點頭前不能動手");
            r.press(job, "B17", Value::Null);
        }
        r.until_gate(job, "approve-merge");
        let kinds = query(&r.db, "SELECT n, kind FROM mockups ORDER BY n");
        let want: &[&str] = if draws {
            &["1|mockup", "2|shots"]
        } else {
            &["1|shots"]
        };
        assert_eq!(kinds, want, "{name}");
        assert_eq!(
            (r.times("mockup"), r.times("shots")),
            (usize::from(draws), 1)
        );
    }
}

/// 拍的 AI 沒做完（少了圖）：停在那格、GitHub 上沒有分支；〔重試〕只重拍，寫程式的沒有多叫。
#[test]
fn ui_shots_missing_stop_before_the_push_and_retry_only_takes_them_again() {
    let mut one = drawing(Some("不用"));
    let mut r = rig("ui-short", Some(&["web/"]), move |o| {
        let mut a = one(o);
        if o.step_name == "shots" && o.entry == 1 && !o.retried {
            let reason = "少了改完的畫面：手機寬度那張\n拍的 AI 說：打不開".to_string();
            a.outcome = foreman::worker::message::Outcome::Broken { reason };
        }
        a
    });
    let job = r.started();
    let Some((step, Why::Broken { reason, .. })) = r.stop(job) else {
        panic!("該停成沒做完");
    };
    assert_eq!(step, "shots");
    assert!(reason.contains("拍的 AI 說：打不開"), "{reason}");
    assert_eq!(r.site.remote_branch(&r.branch(job)), None, "推上去了");
    r.press(job, "B21", Value::Null);
    r.until_gate(job, "approve-merge");
    assert_eq!((r.times("implement"), r.times("shots")), (1, 2));
}

/// 拍的 AI 說畫面壞了：退回實作、題目帶原因，改完重拍。
#[test]
fn ui_shots_of_a_broken_page_go_back_to_the_coder() {
    let mut one = drawing(Some("不用"));
    let mut r = rig("ui-bad", Some(&["web/"]), move |o| {
        if o.step_name == "shots" && o.entry == 1 {
            return Answer::failed("手機寬度那顆按鈕跑出畫面", full(o));
        }
        one(o)
    });
    let job = r.started();
    r.until_gate(job, "approve-merge");
    assert_eq!((r.times("implement"), r.times("shots")), (2, 2));
    assert!(r.asked("implement", 2).contains("手機寬度那顆按鈕跑出畫面"));
}

/// 開著〔做到好〕：說不用畫示意圖、結果改到畫面，停在合併；畫過示意圖的自己合。
#[test]
fn ui_shots_never_seen_stop_the_merge_even_with_through() {
    for (first, stops) in [("不用", true), ("多一顆按鈕", false)] {
        let mut r = rig(
            &format!("ui-through-{stops}"),
            Some(&["web/"]),
            drawing(Some(first)),
        );
        let job = r.open();
        r.until_gate(job, "start-ok");
        r.press(job, "B83", json!({"on": true}));
        r.press(job, "B57", Value::Null);
        let want = stops.then(|| ("approve-merge".to_string(), Why::Gate));
        assert_eq!(r.stop(job), want, "{first}");
        assert_eq!(r.merged(), usize::from(!stops), "{first}");
        if stops {
            let why = r.on_web(job)["through"]["stopped"]["why"].clone();
            assert_eq!(why, "ui_not_seen");
        }
    }
}

/// 畫示意圖那段時間說的話，實作與審程式都拿得到原文：〔對話〕打的（畫圖的 AI 先讀走）、〔送意見〕送的；
/// 示意圖那關他自己按過或〔做到好〕代過都一樣。
#[test]
fn ui_shots_words_said_while_drawing_reach_the_coder_and_the_reviewer() {
    for (name, through, comment) in [
        ("chat-through", true, false),
        ("chat-press", false, false),
        ("comment-through", true, true),
    ] {
        let mut r = rig(&format!("ui-{name}"), Some(&["web/"]), drawing(None));
        let job = r.open();
        r.until_gate(job, "start-ok");
        if comment {
            r.press(job, "B57", Value::Null);
            r.until_gate(job, "mockup-ok");
            r.press(job, "B18", json!({"text": WORDS}));
            r.until_gate(job, "mockup-ok");
            r.press(job, "B83", json!({"on": true}));
        } else {
            r.press(job, "B37", json!({"text": WORDS}));
            if through {
                r.press(job, "B83", json!({"on": true}));
            }
            r.press(job, "B57", Value::Null);
            if !through {
                r.until_gate(job, "mockup-ok");
                r.press(job, "B17", Value::Null);
            }
        }
        let stop = r.stop(job);
        assert_eq!(stop.is_none(), through, "{name}：{stop:?}");
        assert!(
            r.asked("mockup", if comment { 2 } else { 1 })
                .contains(WORDS)
        );
        for step in ["implement", "code-review"] {
            let text = r.asked(step, 1);
            assert!(
                text.contains(&format!("- {WORDS}\n這些話優先於")),
                "{name} {step}：{text}"
            );
        }
        assert!(r.asked("code-review", 1).contains("那條填看不出來"));
        // 〔做到好〕代過的不算他看過那張圖：題目照這個決定兩邊不同時照哪個（`prompt_parts.rs`）。
        let talk = Reader::open(&r.db).unwrap();
        let talk = talk.mockup_talk(&r.read(job).row, false).unwrap();
        assert_eq!(talk.by_you, Some(!through), "{name}");
    }
}

/// 後來改口的那句也要印：先送意見、看到新圖又在〔對話〕反悔，審程式的與重做的都拿到兩句、舊的在前。
/// 只印舊的那句的話，審程式會照它退回、寫程式的照它改回去，然後自己合。合併那關退回時寫的一樣。
#[test]
fn ui_shots_changing_your_mind_later_reaches_the_reviewer_too() {
    const BACK: &str = "那行說明還是加回來";
    const LAST: &str = "標題也要大一點";
    let mut one = drawing(None);
    let mut r = rig("ui-later", Some(&["web/"]), move |o| {
        if o.step_name == "code-review" && o.entry == 1 {
            return Answer::failed("說明沒有加", full(o));
        }
        one(o)
    });
    let job = r.started();
    r.until_gate(job, "mockup-ok");
    r.press(job, "B18", json!({"text": WORDS}));
    r.until_gate(job, "mockup-ok");
    r.press(job, "B37", json!({"text": BACK}));
    r.press(job, "B17", Value::Null);
    r.until_gate(job, "approve-merge");
    let both = format!("- {WORDS}\n- {BACK}\n");
    for (step, entry) in [("code-review", 1), ("implement", 2), ("code-review", 2)] {
        let text = r.asked(step, entry);
        assert!(text.contains(&both), "{step} 第 {entry} 次：{text}");
    }
    r.press(job, "B26", json!({"reason": LAST}));
    r.until_gate(job, "approve-merge");
    let text = r.asked("code-review", 3);
    assert!(
        text.contains(&format!("{both}- {LAST}\n這些話優先於")),
        "{text}"
    );
}

/// 改完成條件也是改主意，照時間排在早先那句後面：看圖那關改的，與審程式填「看不出來」停下後改的。
/// 不印的話，題目叫 AI 拿早先那句蓋過他剛改的條件，第二種會一直停在同一個地方。
#[test]
fn ui_shots_changed_criteria_come_after_what_you_said_before() {
    const NEW: &str = "搜尋頁看得到那行說明";
    let say = |why: &str| {
        format!(
            "- {WORDS}\n- 改完成條件：拿掉「{CRITERION}」、加上「{NEW}」，原因：{why}\n這些話優先於"
        )
    };
    for unsure in [false, true] {
        let mut one = drawing(None);
        let mut r = rig(
            &format!("ui-criteria-{unsure}"),
            Some(&["web/"]),
            move |o| {
                let mut a = one(o);
                if unsure && o.step_name == "code-review" && o.entry == 1 {
                    a.verdict = Some(Verdict::CantTell);
                }
                a
            },
        );
        let job = r.started();
        r.until_gate(job, "mockup-ok");
        r.press(job, "B18", json!({"text": WORDS}));
        r.until_gate(job, "mockup-ok");
        let change = json!({"items": [NEW], "reason": "還是要"});
        if !unsure {
            r.press(job, "B71", change.clone());
        }
        r.press(job, "B17", Value::Null);
        if unsure {
            let stop = r.stop(job).expect("看不出來要停下").0;
            assert_eq!(stop, "code-review");
            r.press(job, "B71", change);
            r.press(job, "B21", Value::Null);
        }
        r.until_gate(job, "approve-merge");
        let last = r.times("code-review") as u32;
        let text = r.asked("code-review", last);
        assert!(text.contains(&say("還是要")), "{unsure}：{text}");
        if !unsure {
            assert!(r.asked("implement", 1).contains(&say("還是要")));
        }
    }
}

/// 送來的完成條件一定是整份：他沒動的那條不算他剛說的話，不然題目照比較晚的，會反過來蓋掉他先前的意見。
/// 只換順序、多寫一條一樣的，也留得下原因、不列條文。
#[test]
fn ui_shots_criteria_you_did_not_touch_are_not_your_words() {
    const OLD: [&str; 2] = ["搜尋頁的按鈕是紅的", "按鈕上寫「清除」"];
    const NEW: &str = "按鈕上寫「清除條件」";
    let mut one = drawing(None);
    let mut r = rig("ui-criteria-one", Some(&["web/"]), move |o| {
        let mut a = one(o);
        if o.step_name == "brief" {
            a.criteria = Some(OLD.map(str::to_string).to_vec());
        }
        a
    });
    let job = r.started();
    r.until_gate(job, "mockup-ok");
    r.press(job, "B18", json!({"text": WORDS}));
    r.until_gate(job, "mockup-ok");
    for (items, reason) in [
        (vec![OLD[0], NEW], "字要寫完整"),
        (vec![NEW, OLD[0]], "先看字"),
        (vec![NEW, OLD[0], NEW], "多貼一行"),
    ] {
        r.press(job, "B71", json!({"items": items, "reason": reason}));
    }
    r.press(job, "B17", Value::Null);
    r.until_gate(job, "approve-merge");
    let want = format!(
        "- {WORDS}\n- 改完成條件：拿掉「{}」、加上「{NEW}」，原因：字要寫完整\n- 改了完成條件的順序或重複的條目，原因：先看字\n- 改了完成條件的順序或重複的條目，原因：多貼一行\n這些話優先於",
        OLD[1]
    );
    for step in ["implement", "code-review"] {
        let text = r.asked(step, 1);
        assert!(text.contains(&want), "{step}：{text}");
    }
}

/// 拍圖的 AI 問的題，答案也給寫程式與審程式的：只有拍圖的看得到的話，它不改程式，選了也沒人照做就自己合。沒畫示意圖的也一樣。
#[test]
fn ui_shots_answer_to_the_photographer_reaches_the_coder_and_the_reviewer() {
    let mut one = drawing(Some("不用"));
    let mut r = rig("ui-shots-ask", Some(&["web/"]), move |o| {
        if o.step_name == "shots" && o.entry == 1 {
            if o.answers.is_empty() {
                let pick = |key: &str, best: bool| json!({"key": key, "text": key, "outcome": "做成這樣", "recommended": best});
                let q = json!({"text": "按鈕換到第二行可以嗎？", "options": [pick("可以", true), pick("要同一行", false)],
                               "default": "可以", "due_hours": 12, "undoable": true, "needs_you": false});
                return Answer::asking(
                    json!({"summary": {"asks": "要問一件事"}, "questions": [q]}),
                );
            }
            return Answer::failed("使用者要同一行", full(o));
        }
        one(o)
    });
    let job = r.started();
    let began = Instant::now();
    while query(&r.db, "SELECT count(*) FROM questions") != ["1"] {
        assert!(began.elapsed() < Duration::from_secs(60), "60 秒還沒問");
        r.tick();
    }
    r.h.question(QuestionWrite::Answer(foreman::store::Answer {
        job,
        question: 1,
        key: "要同一行".to_string(),
        how: AnswerHow::Chosen(By::Web),
        text: Some("按鈕換到第二行可以嗎？".to_string()),
    }))
    .unwrap();
    r.until_gate(job, "approve-merge");
    for (step, entry) in [("implement", 2), ("code-review", 1)] {
        let text = r.asked(step, entry);
        let want = "- 問「按鈕換到第二行可以嗎？」，答「要同一行」\n這些話優先於";
        assert!(text.contains(want), "{step} 第 {entry} 次：{text}");
    }
}

/// 拍圖的 AI 不收你的話（它不改程式，讀走了沒人照做）：寫程式的交件那刻說的，先存著；停在合併時開著〔做到好〕，
/// 程式自己退回寫程式那格照做，重審過才合。
#[test]
fn ui_shots_step_does_not_take_your_words() {
    // 畫過示意圖，停下的原因才會是「還有話沒人照做」。
    let (r, job, stop) = said_while("ui-words", false, drawing(None));
    assert_eq!(stop, None, "自動退回、重審過自己合");
    assert!(!r.asked("shots", 1).contains(WORDS));
    assert!(unheard(&r).is_empty());
    assert_eq!(r.merged(), 1);
    let sql = format!("SELECT note FROM history WHERE job_id = {job} AND kind = 'auto_returned'");
    let auto = query(&r.db, &sql);
    assert!(
        auto.len() == 1 && auto[0].contains("words_waiting"),
        "{auto:?}"
    );
    // 還沒有人照做時列在「還沒有人照做的話」，寫程式的讀到之後改列在「中途說過的話」：每一份題目只印一次，不漏也不重複。
    let printed = |r: &Rig, step: &str, entry| {
        let text = without_sorting(&r.asked(step, entry));
        text.matches(WORDS).count()
    };
    assert_eq!(printed(&r, "code-review", 1), 1);
    for (step, times) in [("implement", 1), ("shots", 0), ("code-review", 1)] {
        assert_eq!(printed(&r, step, 2), times, "{step}");
    }
}

/// 看示意圖那關改得了完成條件（〔開始〕時就鎖了）：改了之後，寫程式的與審程式的拿到的只有新的。
#[test]
fn ui_shots_criteria_can_be_changed_at_the_drawing_gate() {
    const NEW: &str = "搜尋沒結果時看得到一顆〔清除條件〕";
    let mut r = rig("ui-criteria", Some(&["web/"]), drawing(None));
    let job = r.started();
    r.until_gate(job, "mockup-ok");
    r.press(job, "B71", json!({"items": [NEW], "reason": "看圖改主意"}));
    r.press(job, "B17", Value::Null);
    r.until_gate(job, "approve-merge");
    for step in ["implement", "code-review"] {
        let text = r.asked(step, 1);
        assert!(text.contains(NEW), "{step}：{text}");
        assert!(!text.contains(&format!("1. {CRITERION}")), "{step}：{text}");
    }
}

/// 畫示意圖那段時間說的三種話：〔對話〕打的、答畫圖的 AI 問的題、〔送意見〕送的，照時間排；到期照預設的那題不是他說的，不算。
#[test]
fn ui_shots_everything_said_while_drawing_is_kept_in_order() {
    let question = |text: &str| {
        let one = |key: &str, best: bool| json!({"key": key, "text": key, "outcome": "做成這樣", "recommended": best});
        json!({"text": text, "options": [one("上面", true), one("下面", false)],
               "default": "上面", "due_hours": 12, "undoable": true, "needs_you": false})
    };
    let mut one = drawing(None);
    let mut r = rig("ui-order", Some(&["web/"]), move |o| {
        if o.step_name == "mockup" && o.entry == 1 && o.answers.is_empty() {
            let two = [question("按鈕放哪？"), question("說明放哪？")];
            return Answer::asking(json!({"summary": {"asks": "要問兩件事"}, "questions": two}));
        }
        one(o)
    });
    let job = r.open();
    r.until_gate(job, "start-ok");
    r.press(job, "B37", json!({"text": WORDS}));
    r.press(job, "B57", Value::Null);
    let count = "SELECT count(*) FROM questions";
    let began = Instant::now();
    while query(&r.db, count) != ["2"] {
        assert!(began.elapsed() < Duration::from_secs(60), "60 秒還沒問");
        r.tick();
    }
    let answer = |question, key: &str, text: &str, how| {
        r.h.question(QuestionWrite::Answer(foreman::store::Answer {
            job,
            question,
            key: key.to_string(),
            how,
            text: Some(text.to_string()),
        }))
        .unwrap();
    };
    answer(1, "下面", "按鈕放哪？", AnswerHow::Chosen(By::Web));
    answer(2, "上面", "說明放哪？", AnswerHow::Default);
    r.until_gate(job, "mockup-ok");
    r.press(job, "B18", json!({"text": "字再大一點"}));
    r.until_gate(job, "mockup-ok");
    r.press(job, "B17", Value::Null);
    r.until_gate(job, "approve-merge");
    let want = format!("- {WORDS}\n- 問「按鈕放哪？」，答「下面」\n- 字再大一點\n這些話優先於");
    for step in ["implement", "code-review"] {
        let text = r.asked(step, 1);
        assert!(text.contains(&want), "{step}：{text}");
        // 照預設答掉的那題不算使用者說的話，只列在「AI 先替使用者選的」那段。
        let from = text.find(&format!("- {WORDS}\n")).unwrap();
        let said = &text[from..from + text[from..].find("這些話優先於").unwrap()];
        assert!(!said.contains("說明放哪"), "{step}：{text}");
        assert!(
            text.contains("- 說明放哪？ → 上面（照建議，使用者還沒改）"),
            "{step}：{text}"
        );
    }
}

const TALK: &str = "使用者中途說過的話（舊的在前）：\n";

/// 開一件一般工作，停在〔方向對嗎〕；碰不碰畫面、風險高低由測試給。
fn general_at(
    name: &str,
    ui: bool,
    risk: &str,
    ai: impl FnMut(&Order) -> Answer + 'static,
) -> (Rig, JobId) {
    general_on(general_table(true), name, ui, risk, ai)
}

fn general_on(
    table: Snapshot,
    name: &str,
    ui: bool,
    risk: &str,
    ai: impl FnMut(&Order) -> Answer + 'static,
) -> (Rig, JobId) {
    let mut r = rig(&format!("words-{name}"), Some(&["web/"]), ai);
    r.publish_this(table.clone());
    let job = open_general(&mut r, table, ui, risk);
    (r, job)
}

/// 照這份表開一件一般工作，停在〔方向對嗎〕。
fn open_general(r: &mut Rig, table: Snapshot, ui: bool, risk: &str) -> JobId {
    let given = [
        ("touches_ui".to_string(), Fact::Bool(ui)),
        ("risk".to_string(), Fact::Str(risk.to_string())),
    ];
    let brief = Brief {
        risk_why: Some(Words::new("只改一行字").unwrap()),
        ..Brief::default()
    };
    let job = r.open_with(table, given.into(), brief);
    r.until_gate(job, "confirm-ok");
    job
}

fn plain() -> impl FnMut(&Order) -> Answer + 'static {
    ai(|d, n| write(d, "a.txt", &format!("{n}\n")))
}

impl Rig {
    /// 〔對話〕打一句。
    fn say(&self, job: JobId, text: &str) {
        self.press(job, "B37", json!({"text": text}));
    }

    /// 勾〔計畫審過就直接做〕。
    fn pass_plan(&self, job: JobId) {
        let seen = self.read(job).row.version;
        let act = GrantAct {
            job,
            what: GrantWhat::Plan,
            on: true,
            head: None,
            actor: Actor::Cli { seen },
            check: None,
        };
        self.h.grant(act).unwrap();
    }

    /// 記一個產出資料夾：示意圖放得進題目。
    fn set_outputs(&self, job: JobId) {
        let c = rusqlite::Connection::open(&self.db).unwrap();
        let dir = self.site.dir.join("out");
        let sql = "INSERT INTO outputs (job_id, dir, at) VALUES (?1, ?2, ?3)";
        let row = rusqlite::params![job, dir.to_str().unwrap(), cmd_job::now()];
        c.execute(sql, row).unwrap();
    }

    /// 停在核准計畫時退回重寫。
    fn reject_plan(&self, job: JobId, note: &str) {
        let row = self.read(job).row;
        let run = row.job.status.run().unwrap();
        let note = note.to_string();
        let cli = Actor::Cli { seen: row.version };
        send(&self.h, job, Event::Reject { run, note }, cli).unwrap();
    }

    /// `step` 第 `entry` 次的題目裡「使用者中途說過的話」剛好是 `said` 這幾句，後面接「這些話優先於`over`」。
    fn told(&self, step: &str, entry: u32, said: &[&str], over: &str) {
        let text = self.asked(step, entry);
        let lines: String = said.iter().map(|s| format!("- {s}\n")).collect();
        let want = format!("{TALK}{lines}這些話優先於{over}，照它改");
        assert!(text.contains(&want), "{step} 第 {entry} 次：{text}");
    }

    /// `step` 第 `entry` 次的題目沒有這一段，也沒有這幾句。交接那格問「以後怎麼防」時會列途中出過的事，那一段不算。
    fn not_told(&self, step: &str, entry: u32, said: &[&str]) {
        let text = self.asked(step, entry);
        // 只拿掉那一段（中間沒有空行），後面的照查。
        let text = match text.split_once(foreman::worker::prevent::ASK_TITLE) {
            Some((head, rest)) => {
                format!(
                    "{head}{}",
                    rest.split_once("\n\n").map_or("", |(_, tail)| tail)
                )
            }
            None => text,
        };
        for s in said.iter().chain([&TALK]) {
            assert!(!text.contains(s), "{step} 第 {entry} 次有「{s}」：{text}");
        }
    }
}

/// 核准計畫之後答 AI 的一題、在〔對話〕說的一句：寫程式的讀走之後，審程式與交接的題目都有，照先後。
#[test]
fn general_words_after_the_plan_reach_the_reviewer_and_the_handoff() {
    const ASK: &str = "日期用哪種格式？";
    let mut one = plain();
    let (mut r, job) = general_at("after", false, "high", move |o| {
        if o.step_name == "implement" && o.answers.is_empty() {
            let pick = |key: &str, best: bool| json!({"key": key, "text": key, "outcome": "做成這樣", "recommended": best});
            let q = json!({"text": ASK, "options": [pick("2026-12-25", false), pick("12/25", true)],
                           "default": "12/25", "due_hours": 12, "undoable": true, "needs_you": false});
            return Answer::asking(json!({"summary": {"asks": "要問一件事"}, "questions": [q]}));
        }
        one(o)
    });
    r.approve_by_command(job).unwrap();
    r.until_gate(job, "approve-plan");
    r.press(job, "B14", Value::Null);
    let began = Instant::now();
    while query(&r.db, "SELECT count(*) FROM questions") != ["1"] {
        assert!(began.elapsed() < Duration::from_secs(60), "60 秒還沒問");
        r.tick();
    }
    r.h.question(QuestionWrite::Answer(foreman::store::Answer {
        job,
        question: 1,
        key: "2026-12-25".to_string(),
        how: AnswerHow::Chosen(By::Web),
        text: Some(ASK.to_string()),
    }))
    .unwrap();
    r.say(job, WORDS);
    r.until_gate(job, "approve-merge");
    let picked = format!("問「{ASK}」，答「2026-12-25」");
    let said = [picked.as_str(), WORDS];
    r.told("code-review", 1, &said, "核准的計畫與完成條件");
    assert!(r.asked("code-review", 1).contains("那條填看不出來"));
    r.press(job, "B24", Value::Null);
    assert_eq!(r.stop(job), None);
    r.told("handoff", 1, &said, "計畫與完成條件");
}

/// 計畫是你自己按核准的：核准之前說的（退回示意圖的意見、畫圖的 AI 讀走的話、停在核准計畫時改的完成條件、退回計畫的原因）
/// 寫計畫與審計畫的都有；你看過計畫才按，所以實作、審程式、交接的沒有。
#[test]
fn general_words_before_you_approve_the_plan_stop_at_the_plan() {
    const CHAT: &str = "標題短一點";
    const NEW: &str = "搜尋頁看得到那行說明";
    const MORE: &str = "手機上也看得到";
    const BACK: &str = "計畫少寫一段";
    // 第二次交的草稿跟第一次不同、頭尾帶空白：比的要是最新那份、空白不算動過。
    const REDO: &str = "匯出兩次，內容一樣";
    let mut one = plain();
    let (mut r, job) = general_at("before", true, "high", move |o| {
        let mut a = one(o);
        if o.step_name == "plan" && o.entry == 2 {
            a.criteria = Some(vec![format!("\u{3000}{REDO} ")]);
        }
        a
    });
    r.approve_by_command(job).unwrap();
    r.until_gate(job, "approve-mockup");
    r.say(job, CHAT);
    r.press(job, "B18", json!({"text": WORDS}));
    r.until_gate(job, "approve-mockup");
    assert!(r.asked("mockup", 2).contains(CHAT), "畫圖的 AI 讀走了");
    r.press(job, "B17", Value::Null);
    r.until_gate(job, "approve-plan");
    // 這個場地沒設產出資料夾，圖放不進題目：有圖時多的「與示意圖」由 `prompt_parts.rs` 比。
    let over = "確認過的方向";
    for step in ["plan", "plan-review"] {
        r.told(step, 1, &[CHAT, WORDS], over);
    }
    // 每次只列他動到的：沒動的印了，會變成他比較晚說的話，蓋過先前真的說過的。
    for (items, reason) in [
        (vec![CRITERION, NEW], "還是要"),
        (vec![CRITERION, NEW, MORE], "再多一條"),
    ] {
        r.press(job, "B71", json!({"items": items, "reason": reason}));
    }
    r.reject_plan(job, BACK);
    r.until_gate(job, "approve-plan");
    let first = format!("改完成條件：加上「{NEW}」，原因：還是要");
    let more = format!("改完成條件：加上「{MORE}」，原因：再多一條");
    for step in ["plan", "plan-review"] {
        r.told(step, 2, &[CHAT, WORDS, &first, &more, BACK], over);
    }
    // 寫計畫的 AI 又交了一份新草稿：跟新的那份比，拿他上次改的來比會寫成他拿掉了幾條。
    const LAST: &str = "平板上也看得到";
    r.press(
        job,
        "B71",
        json!({"items": [REDO, LAST], "reason": "換一條"}),
    );
    let talk = Reader::open(&r.db).unwrap();
    let talk = talk.mockup_talk(&r.read(job).row, true).unwrap();
    let last = format!("改完成條件：加上「{LAST}」，原因：換一條");
    assert_eq!(talk.said.last().map(|(_, text)| text), Some(&last));
    r.press(job, "B14", Value::Null);
    r.until_gate(job, "approve-merge");
    r.press(job, "B24", Value::Null);
    assert_eq!(r.stop(job), None);
    for step in ["implement", "code-review", "handoff"] {
        r.not_told(step, 1, &[CHAT, WORDS, NEW, BACK]);
    }
    // 你退回計畫那句，交接只在「途中出過的事」看到，要它交代以後怎麼防。
    let asked = r.asked("handoff", 1);
    let (_, setbacks) = asked
        .split_once(foreman::worker::prevent::ASK_TITLE)
        .unwrap();
    assert!(setbacks.contains(BACK), "{setbacks}");
}

/// 計畫不是你按的三種（風險低不停、〔計畫審過就直接做〕、〔做到好〕）：程式分不出你看過計畫沒有，核准前說的一路帶到交接。
#[test]
fn general_words_go_all_the_way_when_you_did_not_approve_the_plan() {
    for how in ["low", "plan", "through"] {
        let risk = if how == "low" { "low" } else { "high" };
        let (mut r, job) = general_at(how, false, risk, plain());
        r.say(job, WORDS);
        match how {
            "plan" => r.pass_plan(job),
            "through" => r.press(job, "B83", json!({"on": true})),
            _ => {}
        }
        r.approve_by_command(job).unwrap();
        if how != "through" {
            // 停在合併之前沒有停在核准計畫：不是你按的。
            r.until_gate(job, "approve-merge");
            r.press(job, "B24", Value::Null);
        }
        assert_eq!(r.stop(job), None, "{how}");
        assert!(r.asked("plan", 1).contains(WORDS), "寫計畫的 AI 讀走了");
        for step in ["implement", "code-review"] {
            r.told(step, 1, &[WORDS], "核准的計畫與完成條件");
        }
        r.told("handoff", 1, &[WORDS], "計畫與完成條件");
    }
}

/// 核准計畫前打的、核准之後才有 AI 讀到的那句：計畫裡沒有它，審程式的要看得到。
#[test]
fn general_words_read_after_the_approval_still_count() {
    let (mut r, job) = general_at("late", false, "high", plain());
    r.approve_by_command(job).unwrap();
    r.until_gate(job, "approve-plan");
    r.say(job, WORDS);
    r.press(job, "B14", Value::Null);
    r.until_gate(job, "approve-merge");
    assert!(r.asked("implement", 1).contains(WORDS));
    r.told("code-review", 1, &[WORDS], "核准的計畫與完成條件");
}

/// 核准過之後又退回寫計畫（做不出來自己退一次，第二次停下、換版退回）：之前說的話，寫計畫與審計畫的照樣看得到；再核准一次，後面的又看不到。
#[test]
fn general_words_come_back_when_the_plan_is_written_again() {
    let mut one = plain();
    let (mut r, job) = general_at("again", false, "high", move |o| {
        if o.step_name == "implement" && o.entry <= 2 {
            return Answer::failed("照計畫做不出來", full(o));
        }
        one(o)
    });
    r.say(job, WORDS);
    r.approve_by_command(job).unwrap();
    r.until_gate(job, "approve-plan");
    r.press(job, "B14", Value::Null);
    r.until_gate(job, "approve-plan");
    r.not_told("implement", 1, &[WORDS]);
    for step in ["plan", "plan-review"] {
        r.told(step, 2, &[WORDS], "確認過的方向");
    }
    r.press(job, "B14", Value::Null);
    assert_eq!(r.stop(job).expect("要停在實作").0, "implement");
    r.not_told("implement", 2, &[WORDS]);
    let to = r.publish_this(general_table(false));
    r.h.switch_table(SwitchAct {
        job,
        to,
        how: SwitchHow::MoveBack {
            to: "plan".to_string(),
        },
        why: Words::new("計畫要重寫").unwrap(),
        seen: r.read(job).row.version,
        by: By::Cli,
    })
    .unwrap();
    r.until_gate(job, "approve-plan");
    for step in ["plan", "plan-review"] {
        r.told(step, 3, &[WORDS], "確認過的方向");
    }
    r.press(job, "B14", Value::Null);
    r.until_gate(job, "approve-merge");
    r.not_told("code-review", 1, &[WORDS]);
}

/// 小修的交接也拿得到：〔開始〕之後說的，寫程式的讀走了，交接那格照樣列著、講的是「要改什麼」。
#[test]
fn general_words_reach_the_handoff_of_a_small_fix_too() {
    let mut r = rig("words-handoff", Some(&["web/"]), plain());
    let job = r.open();
    r.until_gate(job, "start-ok");
    r.say(job, WORDS);
    r.press(job, "B57", Value::Null);
    r.until_gate(job, "approve-merge");
    r.press(job, "B24", Value::Null);
    assert_eq!(r.stop(job), None);
    r.told("handoff", 1, &[WORDS], "「要改什麼」與完成條件");
}

/// 沒有〔方向對〕那一關的表，從核准計畫之後算起：你自己按、授權代過、風險低跳過都一樣，合併退回時寫的審程式看得到。
#[test]
fn general_words_count_from_the_plan_without_a_direction_gate() {
    const BACK: &str = "再加一行說明";
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let text = std::fs::read_to_string(dir.join("code-change.toml")).unwrap();
    let text = text.replace("ask = \"confirm_direction\"\n", "");
    assert!(!text.contains("confirm_direction"), "沒拿掉〔方向對〕");
    for how in ["press", "plan", "low"] {
        let table = freeze(&text, &|rel| read_under(&dir, rel)).unwrap().0;
        let risk = if how == "low" { "low" } else { "high" };
        let (mut r, job) = general_on(table, &format!("nodir-{how}"), false, risk, plain());
        if how == "plan" {
            r.pass_plan(job);
        }
        r.approve_by_command(job).unwrap();
        if how == "press" {
            r.until_gate(job, "approve-plan");
            r.press(job, "B14", Value::Null);
        }
        r.until_gate(job, "approve-merge");
        r.press(job, "B26", json!({"reason": BACK}));
        r.until_gate(job, "approve-merge");
        r.told("code-review", 2, &[BACK], "核准的計畫與完成條件");
    }
}

/// 示意圖那句不跟著變：一般工作的計畫寫在示意圖之後，實作照舊「畫面照它做」；
/// 小修的交接已經合併，也不改成小修實作看的「跟要改什麼不同時照哪個」。
#[test]
fn general_words_leave_the_drawing_line_alone() {
    const LINE: &str = "在 foreman-from-user/mockups/，畫面照它做\n";
    let (mut r, job) = general_at("drawn", true, "high", plain());
    r.approve_by_command(job).unwrap();
    r.until_gate(job, "approve-mockup");
    r.press(job, "B17", Value::Null);
    r.until_gate(job, "approve-plan");
    r.set_outputs(job);
    r.press(job, "B14", Value::Null);
    r.until_gate(job, "approve-merge");
    assert!(r.asked("implement", 1).contains(LINE));

    let mut r = rig("words-drawn-small", Some(&["web/"]), drawing(None));
    let job = r.started();
    r.until_gate(job, "mockup-ok");
    r.press(job, "B17", Value::Null);
    r.until_gate(job, "approve-merge");
    r.set_outputs(job);
    r.press(job, "B24", Value::Null);
    assert_eq!(r.stop(job), None);
    assert!(r.asked("handoff", 1).contains(LINE));
}

/// 按到開始寫程式：`through` 是真時先按〔做到好〕，只按方向；不然示意圖、計畫都自己按。
fn big_go(r: &mut Rig, job: JobId, drawn: bool, through: bool) {
    if through {
        r.press(job, "B83", json!({"on": true}));
    }
    r.approve_by_command(job).unwrap();
    if through {
        return;
    }
    if drawn {
        r.until_gate(job, "approve-mockup");
        r.press(job, "B17", Value::Null);
    }
    r.until_gate(job, "approve-plan");
    r.press(job, "B14", Value::Null);
}

/// 開一件一般工作，走到開始寫程式。
fn big(
    name: &str,
    (drawn, through): (bool, bool),
    ai: impl FnMut(&Order) -> Answer + 'static,
) -> (Rig, JobId) {
    let (mut r, job) = general_at(&format!("big-{name}"), drawn, "high", ai);
    big_go(&mut r, job, drawn, through);
    (r, job)
}

/// 每次拍的圖寬度都不一樣，認得出是哪一次的：第 1 次 390 與 1280，第 2 次各多 1；拍的當下 GitHub 上還沒有這次的改動。
fn shooting(
    change: impl Fn(&Path, u32) + 'static,
    refuse_first: bool,
) -> impl FnMut(&Order) -> Answer + 'static {
    let mut one = ai(change);
    move |o| {
        let mut a = one(o);
        if o.step_name == "shots" {
            let s = site_of(o);
            let head = sh_git(&s.places.control(1), &["rev-parse", "HEAD"]);
            let pushed = s.remote_branch(&branch_of(&s));
            assert_ne!(pushed.as_deref(), Some(head.trim()), "拍之前就推上去了");
            a.mockups = two_images('b');
            a.mockups.iter_mut().for_each(|i| i.w += o.entry - 1);
        }
        if refuse_first && o.step_name == "code-review" && o.entry == 1 {
            a = Answer::failed("按鈕對不齊", full(o));
            a.verdict = Some(Verdict::NotMet);
        }
        a
    }
}

/// 合併卡「改完的畫面」是哪兩張：沒有是空的。
fn on_card(r: &Rig, job: JobId) -> Vec<String> {
    let shots = r.panel(job)["shots"]["images"].clone();
    let list = shots.as_array().cloned().unwrap_or_default();
    (list.iter())
        .map(|i| format!("{} {}", i["name"].as_str().unwrap(), i["w"]))
        .collect()
}

/// 換到第 `to` 版、退到收回改動。
fn back_to_collect(r: &Rig, job: JobId, to: i64) {
    r.h.switch_table(SwitchAct {
        job,
        to,
        how: SwitchHow::MoveBack {
            to: "collect".to_string(),
        },
        why: Words::new("換一版").unwrap(),
        seen: r.read(job).row.version,
        by: By::Cli,
    })
    .unwrap();
}

/// 一般工作改到畫面：推上 GitHub 之前拍一次，合併卡有手機、桌機兩張；沒改到的一次都沒叫拍的 AI、卡上沒有圖。
/// 看的是改到哪些檔，不是開工作時說會不會動到畫面。
#[test]
fn big_shots_are_taken_before_the_push_only_when_the_screen_changed() {
    for ui in [true, false] {
        let change = move |d: &Path, n: u32| match ui {
            true => touch_ui(d, n),
            false => write(d, "a.txt", "1\n"),
        };
        let (mut r, job) = big(&format!("ok-{ui}"), (!ui, false), shooting(change, false));
        r.until_gate(job, "approve-merge");
        assert_eq!(r.times("shots"), usize::from(ui));
        let want: &[&str] = if ui {
            &["phone.png 390", "desktop.png 1280"]
        } else {
            &[]
        };
        assert_eq!(on_card(&r, job), want, "改到畫面：{ui}");
    }
}

/// 少一張：停在拍圖那格、GitHub 上沒有這件的分支；〔重試〕只重拍，寫程式的沒有多叫。
#[test]
fn big_shots_missing_stop_before_the_push_and_retry_only_takes_them_again() {
    let mut one = ai(touch_ui);
    let (mut r, job) = big("short", (false, false), move |o| {
        let mut a = one(o);
        if o.step_name == "shots" && !o.retried {
            let reason = "少了改完的畫面：桌機寬度那張".to_string();
            a.outcome = foreman::worker::message::Outcome::Broken { reason };
        }
        a
    });
    let end = r.stop(job);
    let (step, reason) = broken_at(end);
    assert_eq!(step, "shots");
    assert!(reason.contains("桌機寬度那張"), "{reason}");
    assert_eq!(r.site.remote_branch(&r.branch(job)), None, "推上去了");
    r.press(job, "B21", Value::Null);
    r.until_gate(job, "approve-merge");
    assert_eq!((r.times("implement"), r.times("shots")), (1, 2));
}

/// 審查說不過、程式又改了：重拍，合併卡給的是第二次那兩張。
#[test]
fn big_shots_are_taken_again_after_a_refused_review() {
    let (mut r, job) = big("again", (false, false), shooting(touch_ui, true));
    r.until_gate(job, "approve-merge");
    assert_eq!((r.times("implement"), r.times("shots")), (2, 2));
    assert_eq!(on_card(&r, job), ["phone.png 391", "desktop.png 1281"]);
}

/// 開著〔做到好〕、同時改到 `.github/` 與畫面：先拍，再停在推上去前看一眼，按了就推、不會再退回去拍；
/// 沒畫過示意圖的另外停在合併，畫過的自己合。
#[test]
fn big_shots_come_before_the_ci_look_and_unseen_ones_stop_the_merge() {
    for drawn in [false, true] {
        let change = |d: &Path, n: u32| {
            touch_ui(d, n);
            write(d, WF, "on: push\n");
        };
        let (mut r, job) = big(
            &format!("ci-{drawn}"),
            (drawn, true),
            shooting(change, false),
        );
        r.until_gate(job, "ci-ok");
        assert_eq!(r.times("shots"), 1, "還沒拍就問要不要推");
        assert_eq!(r.site.remote_branch(&r.branch(job)), None);
        r.press(job, "B73", Value::Null);
        let want = (!drawn).then(|| ("approve-merge".to_string(), Why::Gate));
        assert_eq!(r.stop(job), want, "畫過示意圖：{drawn}");
        assert_eq!(r.merged(), usize::from(drawn));
        assert_eq!((r.times("implement"), r.times("shots")), (1, 1));
        if !drawn {
            let why = r.on_web(job)["through"]["stopped"]["why"].clone();
            assert_eq!(why, "ui_not_seen");
        }
    }
}

/// 加拍圖那格之前開的工作：照舊走到合併、不拍；換到新版、退到收回改動的就拍，寫程式的沒有多叫。
#[test]
fn big_shots_reach_an_old_job_only_after_it_moves_to_the_new_table() {
    for switch in [false, true] {
        let change = |d: &Path, n: u32| {
            touch_ui(d, n);
            write(d, WF, "on: push\n");
        };
        let mut r = rig(
            &format!("big-old-{switch}"),
            Some(&["web/"]),
            shooting(change, false),
        );
        let old = general_no_shots();
        r.publish_this(old.clone());
        let job = open_general(&mut r, old, false, "high");
        big_go(&mut r, job, false, false);
        r.until_gate(job, "ci-ok");
        assert_eq!(r.times("shots"), 0);
        if switch {
            let to = r.publish_this(general_table(true));
            back_to_collect(&r, job, to);
            r.until_gate(job, "ci-ok");
        }
        r.press(job, "B73", Value::Null);
        r.until_gate(job, "approve-merge");
        let times = (r.times("implement"), r.times("shots"));
        assert_eq!(times, (1, usize::from(switch)));
        assert_eq!(on_card(&r, job).len(), 2 * usize::from(switch));
    }
}

/// 拍不到的畫面：換回號碼較小、沒有拍圖那格的舊版，退到收回改動，走得到合併，寫程式的沒有多叫。README 教的就是這條路；
/// 開著〔做到好〕的照它寫的先按〔停〕，一樣停在合併。
#[test]
fn big_shots_that_cannot_be_taken_go_on_with_the_older_table() {
    for through in [false, true] {
        goes_on_with_the_older_table(through);
    }
}

fn goes_on_with_the_older_table(through: bool) {
    let mut one = ai(touch_ui);
    let mut r = rig(&format!("big-back-{through}"), Some(&["web/"]), move |o| {
        let mut a = one(o);
        if o.step_name == "shots" {
            let reason = "少了改完的畫面：手機 App 拍不到".to_string();
            a.outcome = foreman::worker::message::Outcome::Broken { reason };
        }
        a
    });
    let old = r.publish_this(general_no_shots());
    let new = general_table(true);
    assert!(old < r.publish_this(new.clone()));
    let job = open_general(&mut r, new, false, "high");
    big_go(&mut r, job, false, through);
    let end = r.stop(job);
    assert_eq!(broken_at(end).0, "shots");
    if through {
        r.press(job, "B83", json!({"on": false}));
    }
    back_to_collect(&r, job, old);
    r.until_gate(job, "approve-merge");
    assert_eq!((r.times("implement"), r.times("shots")), (1, 1));
    assert!(r.site.remote_branch(&r.branch(job)).is_some());
    assert!(on_card(&r, job).is_empty());
}

/// 派工單是哪個場地的。
fn site_of(o: &Order) -> Site {
    site_at(o.ai.cwd.as_ref().unwrap().ancestors().nth(2).unwrap())
}

/// 這件工作的分支（每支測試只開一件）。
fn branch_of(s: &Site) -> String {
    let b = sh_git(&s.places.control(1), &["branch", "--show-current"]);
    b.trim().to_string()
}

/// 別人的提交從 PR 拿掉：遠端那條分支退一個。
fn take_out(s: &Site) {
    let b = branch_of(s);
    let to = sh_git(&s.remote, &["rev-parse", &format!("{b}^")]);
    s.reset_remote(&b, to.trim());
}

/// 只有第一輪改東西的 AI：收進來之後看一遍、沒問題就原樣交。
fn once() -> impl FnMut(&Order) -> Answer + 'static {
    ai(|d, n| {
        if n == 1 {
            write(d, "a.txt", "1\n");
        }
    })
}

/// 每一輪都改東西的 AI。
fn each() -> impl FnMut(&Order) -> Answer + 'static {
    ai(|d, n| write(d, "a.txt", &format!("{n}\n")))
}

/// 開一件走到開始寫程式：`big` 是一般工作的表，不然是小修；`through` 先按〔做到好〕。
fn coding(
    big: bool,
    name: &str,
    through: bool,
    ai: impl FnMut(&Order) -> Answer + 'static,
) -> (Rig, JobId) {
    if big {
        return general(&format!("others-{name}"), true, through, ai);
    }
    let mut r = rig(&format!("others-{name}"), Some(&[]), ai);
    let job = r.open();
    r.until_gate(job, "start-ok");
    if through {
        r.press(job, "B83", json!({"on": true}));
    }
    r.press(job, "B57", Value::Null);
    (r, job)
}

/// 停在合併等你按；回分支與 PR 那時的版本。
fn at_the_card(
    big: bool,
    name: &str,
    ai: impl FnMut(&Order) -> Answer + 'static,
) -> (Rig, JobId, String, String) {
    let (mut r, job) = coding(big, name, false, ai);
    r.until_gate(job, "approve-merge");
    let b = r.branch(job);
    let head = r.site.remote_branch(&b).unwrap();
    (r, job, b, head)
}

/// 停成「沒做完」：回停在哪一格與原因。
fn broken_at(end: Option<(String, Why)>) -> (String, String) {
    match end {
        Some((step, Why::Broken { reason, .. })) => (step, reason),
        other => panic!("該停成沒做完：{other:?}"),
    }
}

fn has(s: &Site, branch: &str, file: &str) -> bool {
    let files = sh_git(&s.remote, &["ls-tree", "-r", "--name-only", branch]);
    files.lines().any(|l| l == file)
}

/// 照停下的字貼最後那一行。
fn paste_last_line(reason: &str) {
    let line = reason.lines().last().unwrap();
    let mut sh = Command::new("sh");
    let o = sh.args(["-c", line]).current_dir("/").output().unwrap();
    assert!(o.status.success(), "{line}：{o:?}");
}

/// 你自己到 GitHub 上按合併。
fn merge_by_hand(s: &Site) {
    let args = ["pr", "merge", "1", "--squash"];
    let out = foreman::github::fake::run(&s.hub(), &s.remote, "fake/demo", &args, "");
    assert_eq!(out.code, 0, "{}", out.stderr);
}

/// 合掉的那一版沒有 foreman 最後做的提交，停在清資料夾：照 README 那行推上去，就收得完。
fn finish_cleanup(r: &mut Rig, job: JobId) {
    let to = format!("HEAD:refs/heads/{}", r.branch(job));
    let c = r.site.control(job);
    sh_git(&c, &["push", "-q", "--force", "origin", &to]);
    r.press(job, "B21", Value::Null);
    assert_eq!(r.stop(job), None);
}

/// 在合併卡再按一次〔合併〕：做完，而且只合一次。
fn press_and_finish(r: &mut Rig, job: JobId) {
    r.press(job, "B24", Value::Null);
    assert_eq!((r.stop(job), r.merged()), (None, 1));
}

/// 停在合併時別人推一個：按〔合併〕先收進來、重審，再停一次；再按才合、只合一次。兩種題目都寫得出是誰推的、改到哪些檔。
#[test]
fn others_commit_at_the_merge_card_is_reviewed_first() {
    for big in [false, true] {
        let (mut r, job, b, _) = at_the_card(big, &format!("card-{big}"), once());
        r.site.push_other(&b, "怪\n名.txt");
        r.press(job, "B24", Value::Null);
        r.until_gate(job, "approve-merge");
        let times = (r.times("implement"), r.times("code-review"), r.merged());
        assert_eq!(times, (2, 2, 0), "{big}");
        let coder = r.asked("implement", 2);
        assert!(
            coder.contains("PR 上多了 1 個不是這件工作推的提交，已經收進來。改到：怪 名.txt。"),
            "{coder}"
        );
        let said = "裡面有 1 個提交不是這件工作的 AI 推的，改到：怪 名.txt。";
        assert!(r.asked("code-review", 2).contains(said), "{big}");
        assert!(!r.asked("code-review", 1).contains("不是這件工作的 AI"));
        press_and_finish(&mut r, job);
        assert_eq!(r.times("code-review"), 2);
    }
}

/// 重審說不過：退回去修，修好再審過才走到合併。
#[test]
fn others_commit_refused_goes_back_to_the_coder() {
    let mut one = each();
    let (mut r, job, b, _) = at_the_card(false, "refused", move |o| {
        let mut a = one(o);
        if o.step_name == "code-review" && o.entry == 2 {
            a = Answer::failed("x.txt 會壞", full(o));
            a.verdict = Some(Verdict::NotMet);
        }
        a
    });
    r.site.push_other(&b, "x.txt");
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "approve-merge");
    assert!(r.asked("implement", 3).contains("x.txt 會壞"));
    assert_eq!((r.times("code-review"), r.merged()), (3, 0));
    press_and_finish(&mut r, job);
}

/// 〔做到好〕開著：審過自己合一次；審的 AI 說要先給你看就停在合併。
#[test]
fn others_commit_with_through_merges_after_the_review() {
    for (big, look) in [(false, false), (true, false), (false, true)] {
        let mut one = once();
        let (mut r, job) = coding(big, &format!("through-{big}-{look}"), true, move |o| {
            let mut a = one(o);
            if o.step_name == "code-review" {
                if o.entry == 1 {
                    let s = site_of(o);
                    s.push_other(&branch_of(&s), "x.txt");
                } else if look {
                    a.form["summary"]["look_first"] = "要：多了計畫沒有的功能".into();
                }
            }
            a
        });
        let want = look.then(|| ("approve-merge".to_string(), Why::Gate));
        assert_eq!(r.stop(job), want, "{big}");
        assert_eq!(r.times("code-review"), 2);
        assert_eq!(r.merged(), usize::from(!look));
        if look {
            let why = &r.on_web(job)["through"]["stopped"]["why"];
            assert_eq!(why, "look_first");
        }
        assert_eq!(has(&r.site, "main", "x.txt"), !look);
    }
}

/// 收進別人的提交、那一輪檢查紅過一次（沒推的壓成一顆），再按〔合併〕時主分支剛好往前走：審過的還是審過，不重審，直接合。
#[test]
fn others_commit_reviewed_after_a_red_check_is_not_reviewed_again_when_main_moves() {
    let ai = ai(|d, n| {
        write(d, "a.txt", &format!("{n}\n"));
        match n {
            2 => write(d, "bad.txt", "x\n"),
            3 => std::fs::remove_file(d.join("bad.txt")).unwrap(),
            _ => {}
        }
    });
    let mut r = rig("others-squash", Some(&[]), ai);
    let red = format!(
        "#!/bin/sh\n[ ! -e bad.txt ] || {{ printf '{{\"format\":1,\"total\":1,\"red\":[\"x\"],\"skipped\":[]}}' > \"$FOREMAN_REPORT\"; exit 1; }}\n{}",
        CHECK.strip_prefix("#!/bin/sh\n").unwrap()
    );
    let files: [(&str, Option<&[u8]>); 1] = [("scripts/check.sh", Some(red.as_bytes()))];
    r.site.on_main("red", &files);
    let job = r.open();
    r.until_gate(job, "start-ok");
    r.press(job, "B57", Value::Null);
    r.until_gate(job, "approve-merge");
    r.site.push_other(&r.branch(job), "x.txt");
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "approve-merge");
    let times = |r: &Rig| (r.times("implement"), r.times("code-review"), r.merged());
    assert_eq!(times(&r), (3, 2, 0), "要真的紅過一次");
    r.site.on_main("news", &[("news.txt", Some(b"n\n"))]);
    r.press(job, "B24", Value::Null);
    assert_eq!(r.stop(job), None);
    assert_eq!(times(&r), (3, 2, 1));
}

/// 每次審完又有人推：次數用完就停在等檢查，沒有合。
#[test]
fn others_commit_every_round_stops_at_the_limit() {
    let mut one = once();
    let (mut r, job) = coding(false, "limit", true, move |o| {
        if o.step_name == "code-review" {
            let s = site_of(o);
            s.push_other(&branch_of(&s), &format!("x{}.txt", o.entry));
        }
        one(o)
    });
    let Some((step, Why::Failed { reason })) = r.stop(job) else {
        panic!("該停成不過");
    };
    assert_eq!((step.as_str(), r.merged()), ("wait-ci", 0));
    assert!(reason.contains("改到：x4.txt"), "{reason}");
    assert_eq!(r.times("code-review"), 4, "第一次加上退回三次");
}

/// 重做途中（AI 這輪沒改東西）又有人推：推分支那格不停，走到等檢查再收，審過才合。
#[test]
fn others_commit_while_redoing_is_taken_in_too() {
    for big in [false, true] {
        let mut one = once();
        let (mut r, job) = coding(big, &format!("redo-{big}"), true, move |o| {
            let (step, n) = (o.step_name.as_str(), o.entry);
            if (step, n) == ("code-review", 1) || (step, n) == ("implement", 2) {
                let s = site_of(o);
                s.push_other(&branch_of(&s), &format!("{step}.txt"));
            }
            one(o)
        });
        assert_eq!(r.stop(job), None, "{big}");
        assert_eq!((r.times("code-review"), r.merged()), (3, 1), "{big}");
        assert!(has(&r.site, "main", "implement.txt"));
    }
}

/// 自動解衝突的次數用完時一起帶進來的別人的提交：主分支改回去、衝突自己消失之後按重跑，也是重審過才合。
/// 收進來之前「取回到哪」的記號被動過也一樣。
#[test]
fn others_commit_after_conflicts_ran_out_is_still_reviewed() {
    for touched in [false, true] {
        let mut one = ai(|d, n| write(d, "README.md", &format!("第 {n} 次\n")));
        let name = format!("ran-out-{touched}");
        let (mut r, job) = coding(false, &name, true, move |o| {
            if o.step_name == "code-review" && o.entry <= 3 {
                let s = site_of(o);
                let text = format!("別人改 {}\n", o.entry);
                let files = [("README.md", Some(text.as_bytes()))];
                s.on_main(&format!("other{}", o.entry), &files);
                if o.entry == 3 {
                    let x = s.push_other(&branch_of(&s), "other.txt");
                    if touched {
                        let c = s.places.control(1);
                        sh_git(&c, &["fetch", "-q", "origin", &branch_of(&s)]);
                        sh_git(&c, &["update-ref", "refs/foreman/collected", &x]);
                    }
                }
            }
            one(o)
        });
        let stop = r.stop(job).expect("次數用完該停下");
        assert_eq!((stop.0.as_str(), r.times("code-review")), ("wait-ci", 3));
        let back = [("README.md", Some("別人改 2\n".as_bytes()))];
        r.site.on_main("back", &back);
        r.press(job, "B21", Value::Null);
        assert_eq!(r.stop(job), None, "{touched}");
        let times = (r.times("code-review"), r.merged());
        assert_eq!(times, (4, 1), "{touched}");
    }
}

/// 小修的表；`old` 是換版前那種：審程式改 50 行以內不審，所以不收別人的提交。
fn reviews_small_ones(old: bool, title: &str) -> Snapshot {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let text = std::fs::read_to_string(dir.join("small-fix.toml")).unwrap();
    let mut text = text.replacen("title = \"小修：", &format!("title = \"{title}："), 1);
    if old {
        let (from, when) = (
            "checks_criteria = true\n",
            "when = [{ fact = \"changed_lines\", op = \"gt\", value = 50 }]\n",
        );
        assert_eq!(text.matches(from).count(), 1);
        text = text.replacen(from, &format!("{from}{when}"), 1);
        // 等檢查一直等不到時 1 分鐘就紅，不真的等 90 分鐘。
        let long = "timeout_min = 90";
        assert_eq!(text.matches(long).count(), 1);
        text = text.replacen(long, "timeout_min = 2", 1);
    }
    freeze(&text, &|rel| read_under(&dir, rel)).unwrap().0
}

fn others_seen(r: &Rig, job: JobId) -> Vec<bool> {
    let sql = format!("SELECT others FROM prs WHERE job_id = {job}");
    let c = rusqlite::Connection::open(&r.db).unwrap();
    let text: String = c.query_row(&sql, [], |row| row.get(0)).unwrap();
    let list: Vec<foreman::store::OtherCommit> = serde_json::from_str(&text).unwrap();
    list.iter().map(|c| c.seen).collect()
}

/// 舊的表（審程式有條件）照舊：只列在合併卡上，再按一次就合，不收、不重審。
#[test]
fn others_commit_on_an_old_table_is_only_listed() {
    let mut r = rig("others-old", Some(&[]), once());
    r.publish_this(reviews_small_ones(true, "舊"));
    let job = r.started_as(reviews_small_ones(true, "舊"));
    r.until_gate(job, "approve-merge");
    r.site.push_other(&r.branch(job), "x.txt");
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.on_web(job)["pr"]["others"][0]["title"], "別人推的");
    assert_eq!(others_seen(&r, job), [false]);
    press_and_finish(&mut r, job);
    assert_eq!((r.times("implement"), r.times("code-review")), (1, 0));
}

/// 會收 → 不會收 → 會收：在舊的表那段推的，換回來之後不會變成審過，按〔合併〕照樣先重審。
#[test]
fn others_commit_from_an_old_table_is_reviewed_after_the_switch() {
    let mut one = once();
    // 第二次實作時別人又推、AI 也改了：分岔，停在推分支。這時取回過、還沒審。
    let (mut r, job, b, _) = at_the_card(false, "swap", move |o| {
        if o.step_name == "implement" && o.entry == 2 {
            write(o.ai.cwd.as_ref().unwrap(), "a.txt", "2\n");
            let s = site_of(o);
            s.push_other(&branch_of(&s), "y.txt");
        }
        one(o)
    });
    let x = r.site.push_other(&b, "x.txt");
    r.press(job, "B24", Value::Null);
    let (step, reason) = broken_at(r.stop(job));
    assert_eq!(step, "push");
    assert!(reason.contains("分岔"), "{reason}");
    r.site.reset_remote(&b, &x);
    let switch = |r: &Rig, to: Snapshot| {
        let to = r.publish_this(to);
        let act = SwitchAct {
            job,
            to,
            how: SwitchHow::MoveOn,
            why: Words::new("換").unwrap(),
            seen: r.read(job).row.version,
            by: By::Cli,
        };
        r.h.switch_table(act).unwrap();
    };
    switch(&r, reviews_small_ones(true, "舊"));
    r.press(job, "B21", Value::Null);
    r.until_gate(job, "approve-merge");
    let reviewed = r.times("code-review");
    switch(&r, reviews_small_ones(false, "新"));
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "approve-merge");
    assert_eq!((r.times("code-review"), r.merged()), (reviewed + 1, 0));
    assert_eq!(others_seen(&r, job), [true]);
    press_and_finish(&mut r, job);
}

/// 小修不准改的檔（`.github/`、檢查腳本）：不收、按〔合併〕也不合；從 PR 拿掉再按〔放行重跑〕就合得了。
#[test]
fn others_commit_a_small_fix_may_not_make_stops_at_the_merge() {
    for (name, file) in [("ci", WF), ("script", "scripts/check.sh")] {
        let (mut r, job, b, first) = at_the_card(false, &format!("no-{name}"), once());
        r.site.push_other(&b, file);
        r.press(job, "B24", Value::Null);
        r.until_gate(job, "approve-merge");
        r.press(job, "B24", Value::Null);
        let (step, reason) = broken_at(r.stop(job));
        assert_eq!((step.as_str(), r.merged()), ("merge", 0));
        assert!(reason.contains("小修不能改的檔"), "{reason}");
        assert!(reason.contains("到 GitHub 上合"), "{reason}");
        assert_eq!(r.times("implement"), 1, "收不進來的不退給 AI");
        r.site.reset_remote(&b, &first);
        r.press(job, "B21", Value::Null);
        r.until_gate(job, "approve-merge");
        press_and_finish(&mut r, job);
        assert!(name != "ci" || !has(&r.site, "main", WF));
    }
}

/// 重做途中從 PR 拿掉（路徑有空白也貼得了）：停在推分支、不推回去；只按〔放行重跑〕照樣停。
/// 不要那段：先〔送回去修〕、再貼、再放行；〔做到好〕開著會自己合，合進去的沒有那段。
#[test]
fn others_commit_taken_out_while_redoing_is_not_pushed_back() {
    for big in [false, true] {
        let mut one = ai(|d, n| {
            write(d, "a.txt", &format!("{n}\n"));
            if n == 3 {
                std::fs::remove_file(d.join("x.txt")).unwrap();
            }
        });
        let (mut r, job) = coding(big, &format!("out it's {big}"), true, move |o| {
            let s = site_of(o);
            match (o.step_name.as_str(), o.entry) {
                ("code-review", 1) => drop(s.push_other(&branch_of(&s), "x.txt")),
                ("implement", 2) => take_out(&s),
                _ => {}
            }
            one(o)
        });
        for _ in 0..2 {
            let (step, reason) = broken_at(r.stop(job));
            let b = r.branch(job);
            assert_eq!(step, "push", "{reason}");
            assert!(reason.contains("從 PR 拿掉了"), "{reason}");
            assert!(!has(&r.site, &b, "x.txt"));
            r.press(job, "B21", Value::Null);
        }
        assert_eq!(broken_at(r.stop(job)).0, "push");
        let b = r.branch(job);
        r.press(job, "B77", json!({"text": "拿掉 x.txt"}));
        let (step, reason) = broken_at(r.stop(job));
        assert_eq!((step.as_str(), r.times("implement")), ("push", 3));
        assert!(!has(&r.site, &b, "x.txt"));
        paste_last_line(&reason);
        r.press(job, "B21", Value::Null);
        assert_eq!((r.stop(job), r.merged()), (None, 1), "{big}");
        assert!(!has(&r.site, "main", "x.txt"), "不要的那段進了主分支");
        assert!(has(&r.site, "main", "a.txt"));
    }
}

/// 收進來、從 PR 拿掉、又換回不收別人提交的舊表：一樣停在推分支、不推回去；停下的字在舊表也走得通，
/// 不要那段（送回去修、貼、放行）與要留（貼、放行）各走一次。
#[test]
fn others_commit_taken_out_is_not_pushed_back_on_an_old_table() {
    for keep in [false, true] {
        let mut one = ai(|d, n| {
            write(d, "a.txt", &format!("{n}\n"));
            if n == 3 {
                std::fs::remove_file(d.join("x.txt")).unwrap();
            }
        });
        let (mut r, job) = coding(false, &format!("old-out-{keep}"), false, move |o| {
            let s = site_of(o);
            match (o.step_name.as_str(), o.entry) {
                ("code-review", 1) => drop(s.push_other(&branch_of(&s), "x.txt")),
                ("implement", 2) => take_out(&s),
                _ => {}
            }
            one(o)
        });
        assert_eq!(broken_at(r.stop(job)).0, "push");
        let b = r.branch(job);
        let act = SwitchAct {
            job,
            to: r.publish_this(reviews_small_ones(true, "舊")),
            how: SwitchHow::MoveOn,
            why: Words::new("換回舊的").unwrap(),
            seen: r.read(job).row.version,
            by: By::Cli,
        };
        r.h.switch_table(act).unwrap();
        r.press(job, "B21", Value::Null);
        let end = r.stop(job);
        assert!(!has(&r.site, &b, "x.txt"), "推回去了：{end:?}");
        let (step, mut reason) = broken_at(end);
        assert_eq!(step, "push", "{reason}");
        assert!(reason.contains("從 PR 拿掉了"), "{reason}");
        if !keep {
            r.press(job, "B77", json!({"text": "拿掉 x.txt"}));
            let (step, again) = broken_at(r.stop(job));
            assert_eq!((step.as_str(), r.times("implement")), ("push", 3));
            reason = again;
        }
        paste_last_line(&reason);
        r.press(job, "B21", Value::Null);
        r.until_gate(job, "approve-merge");
        assert_eq!(has(&r.site, &b, "x.txt"), keep);
        press_and_finish(&mut r, job);
        assert_eq!(has(&r.site, "main", "x.txt"), keep);
    }
}

/// 全程舊表，別人的提交跟著解衝突進來（等檢查那格交的、合併那格交的）、之後才從 PR 拿掉：一樣停在推分支、
/// 不推回去；要留、不要兩條路都走到合併。
#[test]
fn others_commit_brought_in_by_a_conflict_on_an_old_table_is_not_pushed_back() {
    for (at_merge, keep) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut one = ai(move |d, n| {
            write(d, "README.md", &format!("第 {n} 次\n"));
            if n == 3 && !keep {
                std::fs::remove_file(d.join("x.txt")).unwrap();
            }
        });
        let mut r = rig(&format!("old-con-{at_merge}-{keep}"), Some(&[]), move |o| {
            if o.step_name == "implement" && o.entry == 2 && !at_merge {
                take_out(&site_of(o));
            }
            one(o)
        });
        r.publish_this(reviews_small_ones(true, "舊"));
        let job = r.started_as(reviews_small_ones(true, "舊"));
        r.until_gate(job, "approve-merge");
        let b = r.branch(job);
        let first = r.site.remote_branch(&b).unwrap();
        r.site.push_other(&b, "x.txt");
        if at_merge {
            // 先同意含那個提交的這一版，主分支再改同一段：衝突由合併那格交給 AI。
            r.press(job, "B24", Value::Null);
            r.until_gate(job, "approve-merge");
        }
        other_first(&r.site.dir);
        r.press(job, "B24", Value::Null);
        if at_merge {
            r.until_gate(job, "approve-merge");
            assert_eq!(r.times("implement"), 2, "衝突交給 AI 解");
            r.site.reset_remote(&b, &first);
            r.press(job, "B26", json!({"reason": "改別的"}));
        }
        let end = r.stop(job);
        assert!(!has(&r.site, &b, "x.txt"), "推回去了：{end:?}");
        let (step, mut reason) = broken_at(end);
        assert_eq!(step, "push", "{reason}");
        assert!(reason.contains("從 PR 拿掉了"), "{reason}");
        if !at_merge && !keep {
            r.press(job, "B77", json!({"text": "拿掉 x.txt"}));
            let (step, again) = broken_at(r.stop(job));
            assert_eq!(step, "push", "{again}");
            reason = again;
        }
        paste_last_line(&reason);
        r.press(job, "B21", Value::Null);
        r.until_gate(job, "approve-merge");
        press_and_finish(&mut r, job);
        assert_eq!(has(&r.site, "main", "x.txt"), keep, "{at_merge}");
    }
}

/// 收進來兩個、只拿掉較新的，合併那格又要併主分支、對不上而停下：記的還是拿掉的那個，再推照樣停。
#[test]
fn others_commit_taken_out_is_still_known_after_a_merge_that_could_not_start() {
    let (mut r, job, b, _) = at_the_card(false, "two", each());
    let x = r.site.push_other(&b, "x.txt");
    r.site.push_other(&b, "y.txt");
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "approve-merge");
    r.site.reset_remote(&b, &x);
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "approve-merge");
    r.site.on_main("m", &[("m.txt", Some(b"m\n"))]);
    r.press(job, "B24", Value::Null);
    let (step, reason) = broken_at(r.stop(job));
    assert_eq!(step, "merge");
    assert!(reason.contains("對不上"), "{reason}");
    r.press(job, "B77", json!({"text": "接著做"}));
    r.until_gate(job, "approve-merge");
    r.press(job, "B26", json!({"reason": "改別的"}));
    let end = r.stop(job);
    assert!(!has(&r.site, &b, "y.txt"), "推回去了：{end:?}");
    assert_eq!(broken_at(end).0, "push");
}

/// 舊表：別人的提交進來之後 foreman 又推了一版，PR 才被退回較早、但它還在的那一版：不算拿掉，不停。
/// 第二次衝突由等檢查那格交、由合併那格交各走一次。
#[test]
fn others_commit_still_in_a_rolled_back_pr_is_not_taken_out() {
    for at_merge in [false, true] {
        let mut one = ai(|d, n| write(d, "README.md", &format!("第 {n} 次\n")));
        let theirs = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
        let x = theirs.clone();
        let mut r = rig(&format!("old-rolled-{at_merge}"), Some(&[]), move |o| {
            let s = site_of(o);
            match (o.step_name.as_str(), o.entry) {
                ("implement", 3) if !at_merge => {
                    s.on_main("again", &[("README.md", Some("別人再改\n".as_bytes()))]);
                }
                ("implement", 4) => s.reset_remote(&branch_of(&s), &x.borrow()),
                _ => {}
            }
            one(o)
        });
        r.publish_this(reviews_small_ones(true, "舊"));
        let job = r.started_as(reviews_small_ones(true, "舊"));
        r.until_gate(job, "approve-merge");
        let b = r.branch(job);
        *theirs.borrow_mut() = r.site.push_other(&b, "x.txt");
        other_first(&r.site.dir);
        r.press(job, "B24", Value::Null);
        r.until_gate(job, "approve-merge");
        r.press(job, "B26", json!({"reason": "改別的"}));
        r.until_gate(job, "approve-merge");
        if at_merge {
            // 停在合併卡時主分支才又改同一段：按〔合併〕後由合併那格交給 AI。
            assert_eq!(r.times("implement"), 3);
            r.site
                .on_main("again", &[("README.md", Some("別人再改\n".as_bytes()))]);
            r.press(job, "B24", Value::Null);
            r.until_gate(job, "approve-merge");
        }
        assert_eq!(r.times("implement"), 4, "第二次衝突也交給 AI");
        press_and_finish(&mut r, job);
        assert!(has(&r.site, "main", "x.txt"), "{at_merge}");
    }
}

/// 舊表收了三個，你把 PR 退回第一個，又換成會收的表：那格重收第一個時不蓋掉「拿掉的是哪一個」，推分支照樣停。
#[test]
fn others_commit_taken_out_is_still_known_after_switching_to_a_table_that_takes_in() {
    let one = ai(|d, n| {
        write(d, "a.txt", &format!("{n}\n"));
        if n > 1 {
            write(d, "README.md", "兩邊都留\n");
        }
    });
    let mut r = rig("old-to-new", Some(&[]), one);
    r.publish_this(reviews_small_ones(true, "舊"));
    let job = r.started_as(reviews_small_ones(true, "舊"));
    r.until_gate(job, "approve-merge");
    let b = r.branch(job);
    let x = r.site.push_other(&b, "x.txt");
    // 只有第二個跟主分支衝突：退回第一個之後不再衝突，等檢查那格走到重收。
    r.site
        .push_other_with(&b, "README.md", "別人推的\n", "改同一段");
    r.site.push_other(&b, "y.txt");
    other_first(&r.site.dir);
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "approve-merge");
    r.site.reset_remote(&b, &x);
    let act = SwitchAct {
        job,
        to: r.publish_this(reviews_small_ones(false, "新")),
        how: SwitchHow::MoveOn,
        why: Words::new("換成新的").unwrap(),
        seen: r.read(job).row.version,
        by: By::Cli,
    };
    r.h.switch_table(act).unwrap();
    r.press(job, "B24", Value::Null);
    let end = r.stop(job);
    assert!(!has(&r.site, &b, "y.txt"), "推回去了：{end:?}");
    let (step, reason) = broken_at(end);
    assert_eq!(step, "push", "{reason}");
    assert!(reason.contains("從 PR 拿掉了"), "{reason}");
}

/// AI 那份放一個讀不到的檔：換檔、退回都做不成，刪掉它才行。
fn lock_one_file(ai: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let locked = ai.join("locked.txt");
    std::fs::write(&locked, "x\n").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
}

/// 從沒收過別人的提交，解衝突做到一半停下，你把 PR 退回 foreman 較早的一版：停下的字說退回，不說拿掉。
#[test]
fn others_commit_never_taken_in_is_not_said_to_be_taken_out() {
    let mut one = ai(|d, n| write(d, "README.md", &format!("第 {n} 次\n")));
    let (mut r, job) = coding(false, "never", false, move |o| {
        let s = site_of(o);
        let mut answer = one(o);
        match (o.step_name.as_str(), o.entry) {
            ("code-review", 1) => {
                answer = Answer::failed("再改", full(o));
                answer.verdict = Some(Verdict::NotMet);
            }
            ("code-review", 2) => {
                s.push_other(&branch_of(&s), "z.txt");
                other_first(&s.dir);
                lock_one_file(&s.ai(1));
            }
            _ => {}
        }
        answer
    });
    assert_eq!(broken_at(r.stop(job)).0, "wait-ci", "換檔要真的做不成");
    let b = r.branch(job);
    std::fs::remove_file(r.site.ai(job).join("locked.txt")).unwrap();
    let first = sh_git(&r.site.remote, &["rev-parse", &format!("{b}~2")]);
    r.site.reset_remote(&b, first.trim());
    r.press(job, "B21", Value::Null);
    let (step, reason) = broken_at(r.stop(job));
    assert_eq!(step, "wait-ci");
    assert!(reason.contains("退回較早的一版"), "{reason}");
}

/// 收過一個，又收第二個（不衝突）收到一半換檔做不成；兩個都拿掉：退回之後還是認得第一個，不推回去。
#[test]
fn others_commit_taken_out_is_still_known_after_a_half_done_take_in() {
    let mut one = ai(|d, n| write(d, "README.md", &format!("第 {n} 次\n")));
    let (mut r, job, b, first) = at_the_card(false, "half-take", move |o| {
        let s = site_of(o);
        let answer = one(o);
        if o.step_name == "code-review" && o.entry == 2 {
            s.push_other(&branch_of(&s), "z.txt");
            lock_one_file(&s.ai(1));
        }
        answer
    });
    r.site.push_other(&b, "y.txt");
    r.press(job, "B24", Value::Null);
    assert_eq!(broken_at(r.stop(job)).0, "wait-ci");
    std::fs::remove_file(r.site.ai(job).join("locked.txt")).unwrap();
    r.site.reset_remote(&b, &first);
    r.press(job, "B21", Value::Null);
    r.until_gate(job, "approve-merge");
    r.press(job, "B26", json!({"reason": "改別的"}));
    let end = r.stop(job);
    assert!(!has(&r.site, &b, "y.txt"), "推回去了：{end:?}");
    assert_eq!(broken_at(end).0, "push");
}

/// 第二個由合併那格退回、資料檔已經記成它那一版，解衝突時換檔做不成：重來時分支不退，記號也不能退，只拿掉它一樣停。
#[test]
fn others_commit_already_recorded_then_taken_out_is_not_pushed_back() {
    let one = ai(|d, n| write(d, "README.md", &format!("第 {n} 次\n")));
    let (mut r, job, b, _) = at_the_card(false, "recorded", one);
    let y = r.site.push_other(&b, "y.txt");
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "approve-merge");
    r.site.push_other(&b, "z.txt");
    other_first(&r.site.dir);
    lock_one_file(&r.site.ai(job));
    r.press(job, "B24", Value::Null);
    assert_eq!(broken_at(r.stop(job)).0, "wait-ci");
    std::fs::remove_file(r.site.ai(job).join("locked.txt")).unwrap();
    r.site.reset_remote(&b, &y);
    r.press(job, "B21", Value::Null);
    assert_eq!(broken_at(r.stop(job)).0, "wait-ci");
    r.press(job, "B77", json!({"text": "接著做"}));
    let end = r.stop(job);
    assert!(!has(&r.site, &b, "z.txt"), "推回去了：{end:?}");
    assert_eq!(broken_at(end).0, "push");
}

/// 收過一個，又推來一個跟主分支衝突的，交給 AI 時換檔做不成而停下；你把兩個都拿掉再接著做：退回之後記的是還在的那個，推分支照樣停。
#[test]
fn others_commit_taken_out_is_still_known_after_a_half_done_conflict() {
    let mut one = ai(|d, n| write(d, "README.md", &format!("第 {n} 次\n")));
    let (mut r, job, b, first) = at_the_card(false, "half", move |o| {
        let s = site_of(o);
        if o.step_name == "code-review" && o.entry == 2 {
            s.push_other(&branch_of(&s), "z.txt");
            other_first(&s.dir);
            // 讀不到的檔：分支換過去了，換檔做不成。
            lock_one_file(&s.ai(1));
        }
        one(o)
    });
    r.site.push_other(&b, "y.txt");
    r.press(job, "B24", Value::Null);
    assert_eq!(broken_at(r.stop(job)).0, "wait-ci", "換檔要真的做不成");
    std::fs::remove_file(r.site.ai(job).join("locked.txt")).unwrap();
    r.site.reset_remote(&b, &first);
    r.press(job, "B21", Value::Null);
    let (step, reason) = broken_at(r.stop(job));
    assert_eq!(step, "wait-ci");
    assert!(reason.contains("又被拿掉"), "{reason}");
    r.press(job, "B77", json!({"text": "不要那段"}));
    let end = r.stop(job);
    assert!(!has(&r.site, &b, "y.txt"), "推回去了：{end:?}");
    let (step, reason) = broken_at(end);
    assert_eq!(step, "push", "{reason}");
    assert!(reason.contains("從 PR 拿掉了"), "{reason}");
}

/// 同上，換檔失敗的原因還在就按〔放行重跑〕，退回也做到一半；你只拿掉較新的那個、按〔送回去修〕：那個不推回去。
#[test]
fn others_commit_taken_out_is_still_known_when_undoing_fails_too() {
    use foreman::worker::collect::{Collector, GitChanged};
    let mut one = ai(|d, n| write(d, "README.md", &format!("第 {n} 次\n")));
    let (mut r, job, b, _) = at_the_card(false, "undo-fails", move |o| {
        let s = site_of(o);
        if o.step_name == "implement" && o.entry == 3 {
            // 真的工人在 AI 開始前會叫這支，把檔換完；這個場地不叫。
            let runs = s.dir.join("runs-before");
            std::fs::create_dir_all(&runs).unwrap();
            GitChanged.before(o, &runs).unwrap();
        }
        let answer = one(o);
        if o.step_name == "code-review" && o.entry == 2 {
            s.push_other(&branch_of(&s), "z.txt");
            other_first(&s.dir);
            // 讀不到的檔：換檔、退回都做不成。
            lock_one_file(&s.ai(1));
        }
        answer
    });
    let y = r.site.push_other(&b, "y.txt");
    r.press(job, "B24", Value::Null);
    assert_eq!(broken_at(r.stop(job)).0, "wait-ci");
    r.press(job, "B21", Value::Null);
    assert_eq!(broken_at(r.stop(job)).0, "wait-ci");
    std::fs::remove_file(r.site.ai(job).join("locked.txt")).unwrap();
    r.site.reset_remote(&b, &y);
    r.press(job, "B77", json!({"text": "接著做"}));
    let end = r.stop(job);
    assert!(!has(&r.site, &b, "z.txt"), "推回去了：{end:?}");
    let (step, reason) = broken_at(end);
    assert_eq!(step, "push", "{reason}");
    assert!(reason.contains("從 PR 拿掉了"), "{reason}");
}

/// 拿掉又照「要留」貼回去的那個已經不在清單上；之後解衝突做到一半，兩個都拿掉：退回之後還是認得它，不推回去。
#[test]
fn others_commit_put_back_then_taken_out_is_still_known_after_a_half_done_conflict() {
    let mut one = ai(|d, n| write(d, "README.md", &format!("第 {n} 次\n")));
    let arm = std::rc::Rc::new(std::cell::Cell::new(false));
    let armed = arm.clone();
    let (mut r, job, b, first) = at_the_card(false, "kept-half", move |o| {
        let s = site_of(o);
        if o.step_name == "code-review" && armed.take() {
            s.push_other(&branch_of(&s), "z.txt");
            other_first(&s.dir);
            lock_one_file(&s.ai(1));
        }
        one(o)
    });
    r.site.push_other(&b, "y.txt");
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "approve-merge");
    r.site.reset_remote(&b, &first);
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "approve-merge");
    r.press(job, "B26", json!({"reason": "改別的"}));
    let (step, reason) = broken_at(r.stop(job));
    assert_eq!(step, "push", "{reason}");
    paste_last_line(&reason);
    r.press(job, "B21", Value::Null);
    r.until_gate(job, "approve-merge");
    assert!(has(&r.site, &b, "y.txt"));
    arm.set(true);
    r.press(job, "B26", json!({"reason": "再改"}));
    assert_eq!(broken_at(r.stop(job)).0, "wait-ci", "換檔要真的做不成");
    std::fs::remove_file(r.site.ai(job).join("locked.txt")).unwrap();
    r.site.reset_remote(&b, &first);
    r.press(job, "B21", Value::Null);
    assert_eq!(broken_at(r.stop(job)).0, "wait-ci");
    r.press(job, "B77", json!({"text": "不要那段"}));
    let end = r.stop(job);
    assert!(!has(&r.site, &b, "y.txt"), "推回去了：{end:?}");
    assert_eq!(broken_at(end).0, "push");
}

/// 收進來、審過，停在合併卡時才拿掉：照拿掉後的那一版走；再〔退回去修〕也不會把那段推回去。
#[test]
fn others_commit_taken_out_at_the_merge_card_is_not_pushed_back() {
    for big in [false, true] {
        let (mut r, job, b, first) = at_the_card(big, &format!("card-out-{big}"), each());
        r.site.push_other(&b, "x.txt");
        r.press(job, "B24", Value::Null);
        r.until_gate(job, "approve-merge");
        assert!(has(&r.site, &b, "x.txt"));
        r.site.reset_remote(&b, &first);
        if big {
            // 照拿掉後的那一版合：沒有那段。foreman 最後做的那個提交沒合進去，清資料夾那格先不刪，推上去就收得完。
            r.press(job, "B24", Value::Null);
            r.until_gate(job, "approve-merge");
            r.press(job, "B24", Value::Null);
            assert_eq!(broken_at(r.stop(job)).0, "cleanup");
            assert!(r.merged() == 1 && !has(&r.site, "main", "x.txt"));
            finish_cleanup(&mut r, job);
            continue;
        }
        r.press(job, "B26", json!({"reason": "改別的"}));
        let (step, reason) = broken_at(r.stop(job));
        assert_eq!(step, "push", "{reason}");
        assert!(!has(&r.site, &b, "x.txt"), "{big}");
    }
}

/// 收不進來的那一版檢查紅：停在等檢查、不退給 AI；照停下的字先不合、按〔放行重跑〕走到合併，再自己合就記得成已合併。
#[test]
fn others_commit_not_taken_in_stops_when_its_check_is_red() {
    let (mut r, job, b, _) = at_the_card(false, "red", once());
    let x = r.site.push_other(&b, WF);
    let ci = |r: &Rig, to| {
        r.site.hub_set(|st| {
            st.faults.ci.insert(x.clone(), to);
        });
    };
    ci(&r, foreman::github::fake::Ci::Red);
    r.press(job, "B24", Value::Null);
    let (step, reason) = broken_at(r.stop(job));
    assert_eq!((step.as_str(), r.times("implement")), ("wait-ci", 1));
    for want in [
        "檢查沒過",
        "小修不能改的檔",
        "先不要合",
        "不要按〔送回去修〕",
    ] {
        assert!(reason.contains(want), "少了「{want}」：{reason}");
    }
    ci(&r, foreman::github::fake::Ci::Green);
    r.press(job, "B21", Value::Null);
    r.until_gate(job, "approve-merge");
    r.press(job, "B24", Value::Null);
    assert_eq!(broken_at(r.stop(job)).0, "merge");
    merge_by_hand(&r.site);
    r.press(job, "B21", Value::Null);
    assert_eq!(r.stop(job), None);
    assert_eq!(r.on_web(job)["pr"]["state"], "merged");
}

/// 跟主分支衝突、別人又改到小修不准改的檔：不跟著解衝突進來，停在等檢查。拿掉就走得完；自己解好衝突也走得完。
#[test]
fn others_commit_a_small_fix_may_not_make_is_not_taken_in_by_a_conflict() {
    for out in [true, false] {
        let change = ai(|d, n| write(d, "README.md", &format!("{n}\n")));
        let (mut r, job, b, first) = at_the_card(false, &format!("con-{out}"), change);
        r.site.push_other(&b, WF);
        other_first(&r.site.dir);
        r.press(job, "B24", Value::Null);
        let (step, reason) = broken_at(r.stop(job));
        assert_eq!((step.as_str(), r.times("implement")), ("wait-ci", 1));
        assert!(reason.contains("跟主分支衝突"), "{reason}");
        assert!(reason.contains("先不要合"), "{reason}");
        if out {
            r.site.reset_remote(&b, &first);
            r.press(job, "B21", Value::Null);
            r.until_gate(job, "approve-merge");
            assert_eq!(r.times("implement"), 2, "衝突照舊交給 AI 解");
            press_and_finish(&mut r, job);
            continue;
        }
        let tmp = r.site.other_clone(&b, "solve");
        sh_git(&tmp, &["merge", "-q", "-X", "ours", "origin/main"]);
        sh_git(&tmp, &["push", "-q", "origin", &b]);
        r.press(job, "B21", Value::Null);
        r.until_gate(job, "approve-merge");
        r.press(job, "B24", Value::Null);
        assert_eq!(broken_at(r.stop(job)).0, "merge");
        assert_eq!(r.merged(), 0);
        merge_by_hand(&r.site);
        r.press(job, "B21", Value::Null);
        assert_eq!(r.stop(job), None);
    }
}

/// 分支被整個改寫過：收不進來，停在合併；自己看過、到 GitHub 上合了，按〔放行重跑〕就記成已合併。
#[test]
fn others_commit_after_a_rewritten_branch_can_be_merged_by_hand() {
    let (mut r, job, b, _) = at_the_card(false, "rewritten", once());
    let tmp = r.site.other_clone(&b, "re");
    sh_git(&tmp, &["commit", "-q", "--amend", "-m", "改寫"]);
    sh_git(&tmp, &["push", "-qf", "origin", &b]);
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "approve-merge");
    r.press(job, "B24", Value::Null);
    let (step, reason) = broken_at(r.stop(job));
    assert_eq!((step.as_str(), r.merged()), ("merge", 0));
    assert!(reason.contains("被改寫過"), "{reason}");
    merge_by_hand(&r.site);
    r.press(job, "B21", Value::Null);
    // 記成已合併了；foreman 自己那版不在合進去的歷史裡，清資料夾那格不敢刪。
    assert_eq!(broken_at(r.stop(job)).0, "cleanup");
    assert_eq!(r.on_web(job)["pr"]["state"], "merged");
    finish_cleanup(&mut r, job);
}

/// 收進來審過、等檢查時才從 PR 拿掉：改等拿掉後的那一版；〔做到好〕開著也停在合併，不自己合。
#[test]
fn others_commit_taken_out_while_waiting_does_not_merge() {
    for big in [false, true] {
        let mut one = once();
        let (mut r, job) = coding(big, &format!("wait-out-{big}"), true, move |o| {
            let s = site_of(o);
            match (o.step_name.as_str(), o.entry) {
                ("code-review", 1) => drop(s.push_other(&branch_of(&s), "x.txt")),
                ("code-review", _) => take_out(&s),
                _ => {}
            }
            one(o)
        });
        r.until_gate(job, "approve-merge");
        assert_eq!(r.merged(), 0, "{big}");
        let why = &r.on_web(job)["through"]["stopped"]["why"];
        assert_eq!(why, "not_latest");
    }
}

/// 等檢查時拿掉、剩下的又跟主分支衝突：停下的字照著做走得完。
#[test]
fn others_commit_taken_out_while_waiting_with_a_conflict_has_a_way_out() {
    let mut one = ai(|d, n| write(d, "README.md", &format!("{n}\n")));
    let (mut r, job) = coding(false, "wait-con", false, move |o| {
        let s = site_of(o);
        match (o.step_name.as_str(), o.entry) {
            ("code-review", 1) => drop(s.push_other(&branch_of(&s), "x.txt")),
            ("code-review", 2) => {
                let first = sh_git(&s.remote, &["rev-parse", &format!("{}~2", branch_of(&s))]);
                s.reset_remote(&branch_of(&s), first.trim());
                other_first(&s.dir);
            }
            _ => {}
        }
        one(o)
    });
    let (step, reason) = broken_at(r.stop(job));
    assert_eq!(step, "wait-ci");
    assert!(reason.contains("按〔送回去修〕"), "{reason}");
    assert!(reason.contains("AI 改完會停在推分支"), "{reason}");
    r.press(job, "B77", json!({"text": "留著"}));
    let (step, reason) = broken_at(r.stop(job));
    assert_eq!(step, "push");
    paste_last_line(&reason);
    r.press(job, "B21", Value::Null);
    r.until_gate(job, "approve-merge");
    press_and_finish(&mut r, job);
}

/// 等檢查時 PR 被退回較早的一版（別人的提交還在、或根本沒有），又跟主分支衝突：停下的字照著做走得完。
#[test]
fn others_commit_rolled_back_while_waiting_with_a_conflict_has_a_way_out() {
    for theirs in [true, false] {
        let mut one = ai(|d, n| write(d, "README.md", &format!("{n}\n")));
        let (mut r, job) = coding(false, &format!("back-{theirs}"), false, move |o| {
            let s = site_of(o);
            let mut a = one(o);
            match (o.step_name.as_str(), o.entry) {
                ("code-review", 1) if theirs => drop(s.push_other(&branch_of(&s), "x.txt")),
                ("code-review", 1) => {
                    a = Answer::failed("再改", full(o));
                    a.verdict = Some(Verdict::NotMet);
                }
                ("code-review", 2) => {
                    take_out(&s);
                    other_first(&s.dir);
                }
                _ => {}
            }
            a
        });
        let (step, reason) = broken_at(r.stop(job));
        assert_eq!(step, "wait-ci");
        assert!(reason.contains("退回較早的一版"), "{theirs}：{reason}");
        assert!(reason.contains("按〔送回去修〕"), "{reason}");
        r.press(job, "B77", json!({"text": "接著做"}));
        r.until_gate(job, "approve-merge");
        press_and_finish(&mut r, job);
        assert_eq!(has(&r.site, "main", "x.txt"), theirs);
    }
}

/// 收進來的被拿掉、又推了新的、再加衝突：分支對不上，照收不進來的講，不叫人〔送回去修〕。
#[test]
fn others_commit_swapped_while_waiting_with_a_conflict_is_not_taken_in() {
    let mut one = ai(|d, n| write(d, "README.md", &format!("{n}\n")));
    let (mut r, job) = coding(false, "swap-con", false, move |o| {
        let s = site_of(o);
        match (o.step_name.as_str(), o.entry) {
            ("code-review", 1) => drop(s.push_other(&branch_of(&s), "x.txt")),
            ("code-review", 2) => {
                let first = sh_git(&s.remote, &["rev-parse", &format!("{}~2", branch_of(&s))]);
                s.reset_remote(&branch_of(&s), first.trim());
                s.push_other(&branch_of(&s), "y.txt");
                other_first(&s.dir);
            }
            _ => {}
        }
        one(o)
    });
    let (step, reason) = broken_at(r.stop(job));
    assert_eq!((step.as_str(), r.merged()), ("wait-ci", 0));
    assert!(reason.contains("不要按〔送回去修〕"), "{reason}");
}

/// 一個提交改到的檔列不完：兩個 AI 的題目都說沒列完，審的 AI 不會把沒列到的算成這件多做的。
#[test]
fn others_commit_with_many_files_says_the_list_is_cut() {
    let (mut r, job, b, _) = at_the_card(false, "many", once());
    let tmp = r.site.other_clone(&b, "many");
    for i in 0..21 {
        write(&tmp, &format!("f{i:02}"), "x\n");
    }
    r.site.push_from(&tmp, &b, "很多");
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "approve-merge");
    // 審程式那份也帶著給寫程式那句，所以查它自己才有的字。
    for (step, want) in [
        ("implement", "、f19，還有沒列出的。看一遍"),
        ("code-review", "檔沒列完，不在上面的檔"),
    ] {
        let text = r.asked(step, 2);
        assert!(text.contains(want), "{step}：{text}");
    }
}

/// 解衝突時一起帶進來的，AI 解的途中從 PR 拿掉：一樣停在推分支、不推回去；要留的貼那一行就走得完。
#[test]
fn others_commit_brought_in_by_a_conflict_then_taken_out_is_not_pushed_back() {
    for big in [false, true] {
        let mut one = ai(|d, n| write(d, "README.md", &format!("第 {n} 次\n")));
        let (mut r, job) = coding(big, &format!("con-out-{big}"), false, move |o| {
            let s = site_of(o);
            match (o.step_name.as_str(), o.entry) {
                ("code-review", 1) => {
                    s.push_other(&branch_of(&s), "x.txt");
                    other_first(&s.dir);
                }
                ("implement", 2) => take_out(&s),
                _ => {}
            }
            one(o)
        });
        let (step, reason) = broken_at(r.stop(job));
        assert_eq!(step, "push", "{reason}");
        assert!(!has(&r.site, &r.branch(job), "x.txt"));
        paste_last_line(&reason);
        r.press(job, "B21", Value::Null);
        r.until_gate(job, "approve-merge");
        press_and_finish(&mut r, job);
        assert!(has(&r.site, "main", "x.txt"));
    }
}

/// 不該停的都不停：連收兩次、別人按〔Update branch〕、主分支同時衝突、別人改寫自己還沒收的提交；AI 每一輪都改（會壓成一顆）。
#[test]
fn others_commit_does_not_stop_when_it_should_not() {
    for (big, case) in [
        (false, "twice"),
        (true, "twice"),
        (false, "update"),
        (false, "conflict"),
        (true, "conflict"),
        (false, "amend"),
    ] {
        let change = ai(|d, n| {
            write(d, "a.txt", &format!("{n}\n"));
            write(d, "README.md", &format!("{n}\n"));
        });
        let (mut r, job, b, _) = at_the_card(big, &format!("fine-{case}-{big}"), change);
        if case == "update" {
            r.site.on_main("m", &[("m.txt", Some(b"m\n"))]);
            let tmp = r.site.other_clone(&b, "update");
            sh_git(&tmp, &["merge", "-q", "--no-edit", "origin/main"]);
            sh_git(&tmp, &["push", "-q", "origin", &b]);
        } else {
            r.site.push_other(&b, "x.txt");
        }
        if case == "conflict" {
            other_first(&r.site.dir);
        }
        if case == "twice" || case == "amend" {
            r.press(job, "B24", Value::Null);
            r.until_gate(job, "approve-merge");
            r.site.push_other(&b, "y.txt");
        }
        if case == "amend" {
            let tmp = r.site.other_clone(&b, "amend");
            sh_git(&tmp, &["commit", "-q", "--amend", "-m", "改過"]);
            sh_git(&tmp, &["push", "-qf", "origin", &b]);
        }
        r.press(job, "B24", Value::Null);
        r.until_gate(job, "approve-merge");
        if case == "update" {
            let only = "推的，列不出改到哪些檔（合併提交或空的提交）。";
            assert!(r.asked("code-review", 2).contains(only));
            assert!(r.asked("implement", 2).contains("其中 1 個是合併提交。"));
        }
        press_and_finish(&mut r, job);
    }
}

/// 用指令開、標懂透的，小修與一般工作各一件：從下指令走到合併，只有審程式那格要講解；合併卡前後都拿得到全文，交接的題目沒有它。
#[test]
fn deep_from_the_command_line_reaches_the_merge_card() {
    use foreman::worker::parts::EXPLAIN_ASK;
    const TEXT: &str = "## 這是什麼\n匯出的欄名";
    let explains = || {
        let mut base = plain();
        move |o: &Order| {
            let mut a = base(o);
            if o.explain {
                let one = json!({"kind": "explain", "body": TEXT});
                a.form["texts"].as_array_mut().unwrap().push(one);
            }
            a
        }
    };
    for table in ["small-fix", "code-change"] {
        let small = table == "small-fix";
        let r = rig(&format!("deep-{table}"), Some(&["web/"]), explains());
        if !small {
            r.publish_this(general_table(true));
        }
        // 場地握著寫入權，指令要等它放開。
        let (site, db) = r.close();
        let mut args = vec!["job", "new", table, "--project", "demo"];
        args.extend(["--title", "匯出的欄名寫錯", "--depth", "deep", "--now"]);
        args.extend(["--db", db.to_str().unwrap()]);
        if !small {
            args.extend(["--given", "touches_ui=false", "--given", "risk=high"]);
        }
        foreman_says(&args);
        let mut r = attach(site, explains());
        let job = 1;
        if small {
            r.until_gate(job, "start-ok");
            r.press(job, "B57", Value::Null);
        } else {
            r.until_gate(job, "confirm-ok");
            big_go(&mut r, job, false, false);
        }
        r.until_gate(job, "approve-merge");
        assert_eq!(r.panel(job)["explain"], json!({"text": TEXT}), "{table}");
        r.press(job, "B24", Value::Null);
        assert_eq!(r.stop(job), None, "{table}");
        assert_eq!(r.panel(job)["explain"], json!({"text": TEXT}), "{table}");
        let steps: Vec<String> = (r.sys.asked.borrow().iter())
            .filter(|(_, _, text)| text.contains(EXPLAIN_ASK))
            .map(|(step, ..)| step.clone())
            .collect();
        assert_eq!(steps, ["code-review"], "{table}");
        let handoff = r.asked("handoff", 1);
        assert!(!handoff.contains(TEXT), "{table}：{handoff}");
        assert!(handoff.contains("code-review第 1 次寫的review"), "{table}");
    }
}

/// 舊表：別人的提交跟著併主分支進來，等檢查時才從 PR 拿掉。改等拿掉後的那一版、回到合併卡；主分支往前走過，
/// 按〔合併〕合不成，照停下的字一步步按，走得到合併，拿掉的不會自己推回去。
/// 主分支改的跟它衝突時，停下的字指的是等檢查那張卡，照著按也走得到。
#[test]
fn others_commit_taken_out_while_waiting_on_an_old_table_has_a_way_out() {
    for clash in [false, true] {
        taken_out_while_waiting_on_an_old_table(clash);
    }
}

fn taken_out_while_waiting_on_an_old_table(clash: bool) {
    // 舊表改超過 50 行才審程式；「拿掉」掛在審的那格，它在推上去之後、等檢查之前。
    let mut one = ai(|d, n| write(d, "a.txt", &format!("{n}\n").repeat(60)));
    let first = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let to = first.clone();
    let mut r = rig(&format!("others-old-wait-{clash}"), Some(&[]), move |o| {
        if (o.step_name.as_str(), o.entry) == ("code-review", 2) {
            let s = site_of(o);
            s.reset_remote(&branch_of(&s), &to.borrow());
        }
        one(o)
    });
    r.publish_this(reviews_small_ones(true, "舊"));
    let job = r.started_as(reviews_small_ones(true, "舊"));
    r.until_gate(job, "approve-merge");
    let b = r.branch(job);
    *first.borrow_mut() = r.site.remote_branch(&b).unwrap();
    let x = r.site.push_other(&b, "x.txt");
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "approve-merge");
    // 併好主分支推上去的那一版檢查紅：退給 AI 改，再等檢查。
    r.site.on_main("m", &[("m.txt", Some(b"m\n"))]);
    r.site.hub_set(|st| {
        st.faults.ci.insert(x, foreman::github::fake::Ci::Green);
        st.faults.red_next_new = 1;
    });
    r.press(job, "B24", Value::Null);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.times("implement"), 2);
    assert_eq!(r.site.remote_branch(&b), Some(first.borrow().clone()));
    if clash {
        r.site.on_main("cc", &[("a.txt", Some(b"main\n"))]);
        r.press(job, "B24", Value::Null);
        let (step, reason) = broken_at(r.stop(job));
        assert_eq!(step, "merge", "{reason}");
        assert!(reason.contains("按〔送回去修〕會停在等檢查"), "{reason}");
        assert!(!reason.contains("回到合併卡"), "{reason}");
        assert!(reason.contains("就直接交給 AI"), "{reason}");
        r.press(job, "B77", json!({"text": "接著做"}));
        let (step, reason) = broken_at(r.stop(job));
        assert_eq!(step, "wait-ci", "{reason}");
        assert!(
            reason.contains("又被拿掉") && reason.contains("按〔送回去修〕"),
            "{reason}"
        );
        assert_eq!(r.site.remote_branch(&b), Some(first.borrow().clone()));
        return;
    }
    r.press(job, "B24", Value::Null);
    let (step, reason) = broken_at(r.stop(job));
    assert_eq!(step, "merge", "{reason}");
    assert!(
        reason.contains("按〔送回去修〕，回到合併卡再按〔退回去修〕"),
        "{reason}"
    );
    r.press(job, "B77", json!({"text": "接著做"}));
    r.until_gate(job, "approve-merge");
    r.press(job, "B26", json!({"reason": "留著那段"}));
    let (step, reason) = broken_at(r.stop(job));
    assert_eq!(step, "push", "{reason}");
    assert!(!has(&r.site, &b, "x.txt"), "推回去了");
    paste_last_line(&reason);
    r.press(job, "B21", Value::Null);
    r.until_gate(job, "approve-merge");
    press_and_finish(&mut r, job);
    assert!(has(&r.site, "main", "x.txt") && has(&r.site, "main", "m.txt"));
}
