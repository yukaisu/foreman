//! 討論（`tables/topic.toml`）與量測、寫文件（`tables/report.toml`）兩支測試共用的場地：真的那兩份步驟表與提示詞、
//! 真的巡查、真的使用者層 systemd、真的工人，AI 是假的（每一格做什麼由劇本決定，接在題目後面）。
//!
//! 不用 `flow_common` 的假系統：它起工人時當場寫好結果檔，工人那支沒跑，「比對改檔清單」「清空 `foreman-to-user/`」
//! 「把上一版放回來」「資料夾真的刪掉」都在工人裡，改壞了也全綠。
//! 劇本一律帶 `fake: hear`（不回報讀到的話，同一句下一次會再帶一次）與空的 `fake: files`（沒交清單時不會去比）。
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use foreman::cmd_job;
use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Brief, By, JobId, NewJob, Opening, ProcId, Publish, Read, SeenWrite, Words};
use foreman::web::data;
use foreman::web::source::Ask;
use foreman::worker::message::{read_order, write_order};
use foreman::worker::name::Names;
use foreman::worker::service::{ServiceError, Services, Started, Systemd, WorkerCommand};
use foreman::worker::watch::{Config, Watcher};
use foreman_core::decide::{Status, Why};
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::FileError;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub use super::workspace_common::Site;
use super::workspace_common::{site, write_exec};

type Scripts = Rc<RefCell<BTreeMap<(String, u32), String>>>;

#[derive(Clone)]
pub struct Scripted {
    inner: Systemd,
    scripts: Scripts,
    /// 工人直接起、等它做完，不經系統服務：起背景服務不是那支測試要驗的，省掉就到處跑得動。
    direct: Rc<Cell<bool>>,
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
        }
        if self.direct.get() {
            // 環境的工作記號照 `worker_common::start_worker` 拿掉：測試由工作裡的 AI 跑時會有，留著工人會拒絕。
            let mut worker = std::process::Command::new(&cmd.argv[0]);
            worker.args(&cmd.argv[1..]).envs(cmd.env.iter().cloned());
            worker.env_remove("FOREMAN_JOB").env_remove("FOREMAN_RUN");
            let done = worker.output().map_err(|e| ServiceError(e.to_string()))?;
            assert!(done.status.success(), "工人：{done:?}");
            return Ok(Started::Started);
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
        if self.direct.get() {
            return Ok(Vec::new());
        }
        self.inner.alive(prefix)
    }
    fn procs(&self, prefix: &str) -> Result<BTreeMap<String, ProcId>, ServiceError> {
        if self.direct.get() {
            return Ok(BTreeMap::new());
        }
        self.inner.procs(prefix)
    }
}

pub struct Rig {
    pub site: Site,
    pub db: PathBuf,
    pub runs: PathBuf,
    pub h: Handle,
    names: Names,
    sys: Scripted,
    engine: Engine<Handle, Watcher<Scripted>, AppendLog>,
    _writer: Writer,
}

fn tables() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables")
}

/// 真的那份步驟表（`tables/<table>.toml`）連提示詞凍起來。
fn frozen(table: &str) -> Snapshot {
    let read =
        |path: &str| std::fs::read_to_string(tables().join(path)).map_err(|_| FileError::Missing);
    freeze(&read(&format!("{table}.toml")).unwrap(), &read)
        .unwrap()
        .0
}

impl Rig {
    /// 專案 `demo` 登記過、沒查過跑不跑得起來。
    pub fn new(name: &str) -> Rig {
        Rig::with(name, |_, _| {})
    }

    /// 同上，工人不經系統服務（`Scripted::direct`）。
    pub fn direct(name: &str) -> Rig {
        let rig = Rig::new(name);
        rig.sys.direct.set(true);
        rig
    }

    /// 同上，巡查的設定另外改。
    pub fn with(name: &str, more: impl FnOnce(&Site, &mut Config)) -> Rig {
        let site = site(name);
        let db = site.dir.join("db");
        let runs = foreman::cmd_run::runs_dir(&db);
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::create_dir_all(site.dir.join("tables")).unwrap();
        let names = Names::new(&runs).unwrap();
        let exe = env!("CARGO_BIN_EXE_foreman");
        // 包一層把工人送來的題目記進 `asked.txt`，其餘原樣交給假 AI。
        let wrapper = site.dir.join("ai.sh");
        let asked = site.dir.join("asked.txt");
        write_exec(
            &wrapper,
            &format!(
                "#!/bin/sh\ntee -a '{}' | '{exe}' fake-ai \"$@\"\n",
                asked.display()
            ),
        );
        let ai = vec!["/bin/sh".to_string(), wrapper.to_str().unwrap().to_string()];
        let worker = vec![exe.into(), "worker".into()];
        let mut config = Config::new(runs.clone(), site.places.work.clone(), worker, ai);
        config.beat_every = Duration::from_millis(200);
        config.outputs_root = Some(site.dir.join("out"));
        // 放棄的資料夾不留一天：存好之後下一輪就比過、刪掉，等「收完」的測試才等得到。留一天那段在 `drop_tidy_flow.rs` 測。
        config.tidy_keep = Duration::ZERO;
        more(&site, &mut config);
        let writer = Writer::open(&db, cmd_job::clock()).unwrap();
        let h = writer.handle();
        h.set_project(site.project(), By::Program).unwrap();
        let sys = Scripted {
            inner: Systemd::default(),
            scripts: Rc::default(),
            direct: Rc::default(),
        };
        let reader = || Reader::open(&db).unwrap();
        let watcher = Watcher::new(h.clone(), reader(), sys.clone(), config).unwrap();
        let log = AppendLog::new(site.dir.join("outside.log"));
        let engine = Engine::new(h.clone(), reader(), watcher, log, site.dir.join("tables"));
        Rig {
            site,
            db,
            runs,
            h,
            names,
            sys,
            engine,
            _writer: writer,
        }
    }

    pub fn script(&self, step: &str, entry: u32, lines: &[&str]) {
        let lines: Vec<&str> = ["fake: hear"].iter().chain(lines).copied().collect();
        self.script_deaf(step, entry, &lines);
    }

    /// 同上，不帶 `fake: hear`（跟 `fake: tool` 不能一起用）。
    pub fn script_deaf(&self, step: &str, entry: u32, lines: &[&str]) {
        // 第一行是記號，從記下的題目裡認得出是哪一格哪一次（`asked`）。
        let mut all = vec![format!("fake: sh : 劇本-{step}-{entry}")];
        all.extend(lines.iter().map(|l| (*l).to_string()));
        all.push(r#"fake: files {"did":"照題目做了","files":[]}"#.to_string());
        let key = (step.to_string(), entry);
        self.sys.scripts.borrow_mut().insert(key, all.join("\n"));
    }

    /// 拿真的那份步驟表（`tables/<table>.toml`）開一件，馬上開始。
    pub fn open(&self, table: &str, project: &str) -> JobId {
        self.open_with(table, project, |_| {})
    }

    pub fn open_with(&self, table: &str, project: &str, more: impl FnOnce(&mut NewJob)) -> JobId {
        let mut new = NewJob {
            stream: None,
            project: project.to_string(),
            title: "搜尋要不要換一套".to_string(),
            snapshot: frozen(table),
            given: BTreeMap::new(),
            after: Vec::new(),
            not_before: None,
            moved_from: None,
            by: By::Program,
            opening: Opening::StartNow,
            brief: Brief::default(),
        };
        more(&mut new);
        self.h.open_job(new).unwrap()
    }

    /// 發布真的那份步驟表：剩下的事自動開小修要有現行版。
    pub fn publish(&self, table: &str) {
        let publish = Publish {
            snapshot: frozen(table),
            trial: false,
            why: Words::new("改版").unwrap(),
        };
        self.h.publish_table(publish, By::Cli).unwrap();
    }

    pub fn reader(&self) -> Reader {
        Reader::open(&self.db).unwrap()
    }

    pub fn status(&self, job: JobId) -> Status {
        match self.reader().job(job).unwrap() {
            Some(Read::Ok(r)) => r.row.job.status,
            other => panic!("工作 {job} 讀不出來：{other:?}"),
        }
    }

    /// 巡查一輪，途中不准記錯。
    pub fn tick(&mut self, now: i64) {
        let report = self.engine.tick(now).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        std::thread::sleep(Duration::from_millis(50));
    }

    pub fn until(&mut self, what: &str, done: impl Fn(&Rig) -> bool) {
        let began = Instant::now();
        while !done(self) {
            assert!(began.elapsed() < Duration::from_secs(60), "60 秒還沒{what}");
            self.tick(cmd_job::now());
        }
    }

    /// 巡到 AI 停手，回停下的狀態。
    pub fn until_it_stops(&mut self, job: JobId) -> Status {
        self.until("停", |r| {
            !matches!(r.status(job), Status::Running { .. } | Status::Ready { .. })
        });
        self.status(job)
    }

    /// 巡到停在看 AI 回覆那關。
    pub fn until_look(&mut self, job: JobId) {
        let s = self.until_it_stops(job);
        assert!(
            matches!(
                s,
                Status::WaitingYou {
                    step: 1,
                    why: Why::Gate,
                    ..
                }
            ),
            "該停在看 AI 回覆那關：{s:?}"
        );
        assert_eq!(self.row(job)["you"]["kind"], "first_take");
    }

    /// 巡到結論寫好、停在看結論那關；還沒在編輯器看過，沒有〔接受結論〕、硬送也不收。
    pub fn until_conclusion(&mut self, job: JobId) {
        let s = self.until_it_stops(job);
        let gate = matches!(
            &s,
            Status::WaitingYou {
                step: 3,
                why: Why::Gate,
                ..
            }
        );
        assert!(gate, "該停在看結論那關：{s:?}");
        let row = self.row(job);
        assert_eq!(row["you"]["kind"], "conclusion");
        assert_eq!(row["you"]["detail"]["seen"], Value::Null);
        assert_eq!(
            row["buttons"]["B95"],
            Value::Null,
            "還沒看過就有〔接受結論〕"
        );
        let check = row["buttons"]["B96"]["check"].clone();
        let sent = self.press_seen(job, ("B95", "conclusion_accept"), check, Value::Null);
        assert_eq!(sent["ok"], false, "沒看過卻收了：{sent}");
        assert_eq!(self.status(job), s);
    }

    /// 編輯器裡的 AI 記下第 `n` 版給你看過了，你再按〔接受結論〕。
    pub fn close(&self, job: JobId, n: i64) {
        let said = "可以".to_string();
        self.h.conclusion_seen(SeenWrite { job, n, said }).unwrap();
        let done = self.press(job, "B95", "conclusion_accept", Value::Null);
        assert_eq!(done["ok"], true, "{done}");
    }

    /// 巡到收尾工人把這件的資料夾刪掉、記成收好了。
    pub fn until_tidied(&mut self, job: JobId) {
        self.until("收完", |r| {
            (r.reader().tidy(job).unwrap())
                .is_some_and(|t| t.state == foreman::store::TidyState::Done)
        });
    }

    /// 網頁整包裡的這一件；已經不在整包裡（放棄了）是 null。
    pub fn row(&self, job: JobId) -> Value {
        let home = data::home(&self.reader(), cmd_job::now()).unwrap();
        let jobs = home["jobs"].as_array().unwrap();
        (jobs.iter().find(|j| j["id"] == job).cloned()).unwrap_or_default()
    }

    pub fn panel(&self, job: JobId) -> Value {
        let got = data::panel(&self.reader(), Ask::Job(job), cmd_job::now());
        got.unwrap_or_else(|_| panic!("工作 {job} 的面板拿不到"))["panel"].clone()
    }

    /// 照網頁那樣按一顆，比對值用畫面現在那份。
    pub fn press(&self, job: JobId, button: &str, action: &str, input: Value) -> Value {
        let check = self.row(job)["buttons"][button]["check"].clone();
        self.press_seen(job, (button, action), check, input)
    }

    /// 同上，比對值自己給（演舊畫面）。
    pub fn press_seen(
        &self,
        job: JobId,
        (button, action): (&str, &str),
        check: Value,
        input: Value,
    ) -> Value {
        let sent = json!({"format": 4, "button": button, "action": action, "job": job,
            "version": self.row(job)["version"], "check": check, "input": input});
        foreman::web::press::once(&self.db, &self.h, &sent, cmd_job::now()).0
    }

    /// 某一格某一次 AI 收到的題目，換行還原。
    pub fn asked(&self, step: &str, entry: u32) -> String {
        let all = std::fs::read_to_string(self.site.dir.join("asked.txt")).unwrap();
        let mark = format!("劇本-{step}-{entry}");
        all.lines()
            .find(|l| l.contains(&mark))
            .unwrap_or_else(|| panic!("{step} 第 {entry} 次沒問過 AI：{all}"))
            .replace("\\n", "\n")
    }

    /// 產出資料夾裡的檔名。
    pub fn outputs(&self, job: JobId) -> Vec<String> {
        let dir = self.reader().output_dir(job).unwrap();
        names(Path::new(&dir.expect("沒記產出資料夾")))
    }

    /// 〔對話〕的每一列：（誰, 說了什麼, 讀到了沒）。
    pub fn chat(&self, job: JobId) -> Vec<(String, String, bool)> {
        let rows = self.panel(job)["chat"].as_array().unwrap().clone();
        let text = |v: &Value| v.as_str().unwrap().to_string();
        rows.iter()
            .map(|c| (text(&c["who"]), text(&c["text"]), c["read"] == true))
            .collect()
    }

    /// 沒開分支、沒開 PR、專案那份一個字都沒動。
    pub fn nothing_touched_the_project(&self, job: JobId) {
        assert!(!self.site.places.control(job).exists(), "開了控制程式那份");
        assert!(self.reader().pr_row(job).unwrap().is_none(), "開了 PR");
        let git = std::process::Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(&self.site.user)
            .output()
            .unwrap();
        assert!(git.status.success() && git.stdout.is_empty(), "{git:?}");
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        for unit in (self.sys.inner.alive(&self.names.all_prefix())).unwrap_or_default() {
            let _ = self.sys.inner.kill(&unit);
        }
    }
}

pub fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|d| d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()))
        .map(Iterator::collect)
        .unwrap_or_default();
    v.sort();
    v
}

/// 劇本：交這一份看法（討論要的一句結論照交，沒有要他決定的題；量測、寫文件沒要，多交的不存）。
pub fn take(body: &str) -> String {
    take_asking(body, &json!([]))
}

/// 劇本：只交看法全文、不附結論與題。量測、寫文件那一格用這支：那種格子被誤要求交題時，請補一輪還是沒交，流程測試會紅。
pub fn take_plain(body: &str) -> String {
    let form = json!({"texts": [{"kind": "take", "body": body}]});
    format!("fake: form {form}")
}

/// 劇本：交這一份看法，附這幾題要他決定的（`questions` 的 JSON 陣列）。
pub fn take_asking(body: &str, questions: &serde_json::Value) -> String {
    let form = json!({"texts": [{"kind": "take", "body": body}], "opinion": {"conclusion": "看法交了", "questions": questions}});
    format!("fake: form {form}")
}

/// 劇本：把結論存成檔。
pub const SAVES: &str =
    "fake: sh rm -rf copy; mkdir -p foreman-to-user; echo 結論全文 > foreman-to-user/結論.md";
/// 劇本：退回之後整份重寫的那一版。
pub const SAVES_AGAIN: &str =
    "fake: sh mkdir -p foreman-to-user; echo 重寫的結論 > foreman-to-user/結論.md";

/// 題目拿掉「使用者說過、還沒分類的話」那段：寫結論那格也請它分類，那段會把他說的再列一次，數「交給 AI 幾次」時不算。
pub fn without_sorting(text: &str) -> String {
    let title = foreman::worker::parts::TO_SORT_TITLE;
    let Some((before, rest)) = text.split_once(title) else {
        return text.to_string();
    };
    let (_, after) = rest.split_once("過不過照原本的規矩判。\n").unwrap();
    format!("{before}{after}")
}

/// 劇本：交結論（沒有剩下的事），另外把題目列的第一句要分的話分成「還在談」。
pub fn wraps_talking(gist: &str) -> String {
    let form = json!({"texts": [{"kind": "handoff", "body": "結論全文"}],
        "summary": {"delivered": "決定不換"}, "leftovers": [],
        "said_sorted": [{"words": [1], "kind": "talking", "gist": gist}]});
    format!("fake: form {form}")
}

/// 授權與 PR 那幾張表這件工作的每一列，照欄位排成字：比前後有沒有人動過。
pub fn grants_and_prs(rig: &Rig, job: JobId) -> Vec<String> {
    let conn = rusqlite::Connection::open(&rig.db).unwrap();
    let mut out = Vec::new();
    for sql in [
        "SELECT what || '|' || given || '|' || coalesce(head, '') || '|' || at FROM grants WHERE job_id = ?1 ORDER BY what",
        "SELECT coalesce(approved_head, '') || '|' || coalesce(carried_head, '') || '|' || coalesce(agreed_head, '') FROM prs WHERE job_id = ?1",
    ] {
        let mut stmt = conn.prepare(sql).unwrap();
        let rows = stmt.query_map([job], |r| r.get::<_, String>(0)).unwrap();
        out.extend(rows.map(Result::unwrap));
    }
    out
}

/// 討論、量測走到寫結論那格時，中途在〔對話〕說的一句由那格分類（前面沒有審查那一格）；分成「還在談」時，
/// 收回合併同意那段（`grant::withdraw`）對沒有合併的表什麼都不寫：授權、PR 那幾張表沒變，照常停在看結論那一關。
pub fn a_chat_line_is_sorted_at_the_end(table: &str, first: &str) {
    let mut rig = Rig::new(&format!("{table}-sort-end"));
    rig.script(first, 1, &[&take("先不要換")]);
    let gist = "排序下週再談";
    rig.script("conclude", 1, &[SAVES, &wraps_talking(gist)]);
    let job = rig.open(table, "demo");
    rig.until_look(job);
    let said = "排序那件我下週想清楚再跟你談";
    let (text, now) = (said.to_string(), cmd_job::now());
    rig.h
        .mark(foreman::store::MarkAct::Say { job, text, now })
        .unwrap();
    let before = grants_and_prs(&rig, job);
    let done = rig.press(job, "B19", "take_accept", Value::Null);
    assert_eq!(done["ok"], true, "{done}");
    rig.until_conclusion(job);
    let asked = rig.asked("conclude", 1);
    let title = foreman::worker::parts::TO_SORT_TITLE;
    assert!(
        asked.contains(title) && asked.contains(said),
        "寫結論那格沒請它分：{asked}"
    );
    let kept = rig.reader().sorted(job).unwrap();
    let kept: Vec<(&str, &str)> = kept
        .iter()
        .map(|e| (e.kind.as_str(), e.gist.as_str()))
        .collect();
    assert_eq!(kept, [("talking", gist)]);
    assert_eq!(grants_and_prs(&rig, job), before, "分成還在談動到了授權");
}

/// 討論、量測中途在〔對話〕說的一句，寫結論那格分成「定了」、假 AI 代填只管這件：結論全文最後列出去處、
/// 標「按〔收掉〕才算數」；收掉之前照舊算還沒交代，網頁收掉那一下交代好，沒有剩下的事就同一下結束。
pub fn a_settled_line_is_told_at_close(table: &str, first: &str) {
    let mut rig = Rig::new(&format!("{table}-settle-close"));
    rig.script(first, 1, &[&take("先不要換")]);
    let form = json!({"texts": [{"kind": "handoff", "body": "結論全文"}],
        "summary": {"delivered": "決定不換"}, "leftovers": [],
        "said_sorted": [{"words": [1], "kind": "settled", "gist": "排序先不換"}]});
    rig.script("conclude", 1, &[SAVES, &format!("fake: form {form}")]);
    let job = rig.open(table, "demo");
    rig.until_look(job);
    let (text, now) = ("排序就先不換了".to_string(), cmd_job::now());
    rig.h
        .mark(foreman::store::MarkAct::Say { job, text, now })
        .unwrap();
    let done = rig.press(job, "B19", "take_accept", Value::Null);
    assert_eq!(done["ok"], true, "{done}");
    rig.until_conclusion(job);
    let asked = rig.asked("conclude", 1);
    let title = foreman::worker::parts::SETTLE_TITLE;
    assert!(asked.contains(title), "寫結論那格沒請它交代：{asked}");
    let reader = rig.reader();
    assert_eq!(
        reader.settled_left(job).unwrap().len(),
        1,
        "還沒收掉就算交代了"
    );
    let shown = reader.texts_shown(&[job]).unwrap();
    let body = &shown[&job]
        .iter()
        .find(|t| t.kind == "handoff")
        .unwrap()
        .body;
    assert!(
        body.ends_with(
            "## 已定案事項的去處（按〔接受結論〕後才生效）\n僅限此工作：\n  - 假 AI 代填（S1）\n"
        ),
        "{body}"
    );
    rig.close(job, 1);
    let reader = rig.reader();
    assert_eq!(
        reader.settled_left(job).unwrap().len(),
        0,
        "收掉了還沒寫進去"
    );
    assert_eq!(reader.settled_of(job).unwrap().here.len(), 1);
    passed(&rig.status(job));
}

/// 劇本：交結論與這幾件剩下的事（`kind` 都是 AI 做得了）。
pub fn wraps(left: &[&str]) -> String {
    let left: Vec<Value> = (left.iter())
        .map(|what| {
            json!({"what": what, "why": "不改會看錯", "kind": "ai", "kind_why": "改一行就好",
                "advice": "照結論改", "block": "畫面的字"})
        })
        .collect();
    let form = json!({"texts": [{"kind": "handoff", "body": "結論全文"}],
        "summary": {"delivered": "決定不換"}, "leftovers": left});
    format!("fake: form {form}")
}

pub fn passed(s: &Status) {
    assert_eq!(*s, Status::Done);
}
