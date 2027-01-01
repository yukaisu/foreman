//! 剩下的事那三支（`leftovers_auto`、`leftovers_later`、`leftovers_blocks`）共用的起手：真的資料檔加巡查、沒有工人，工作往下走由測試直接送結果。
//! 寫入與巡查讀同一個假時鐘：固定的時鐘會讓「時間到了」一直被寫入那邊拒絕。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use super::engine_common::{Crash, DyingStore, FakeClock, Point, log_path, tables_dir};
use super::store_common::{self, NOW, drop_job, passed, readable, send, snapshot_of, temp_dir};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Engine, NoHand, Report};
use foreman::store::read::Reader;
use foreman::store::said::{Gave, Said, SaidLeftover, StartCheck};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Act, Actor, By, Check, ChoreRow, JobId, NewJob, Opening, Project, Publish, Words,
};
use foreman::store::{SwitchAct, SwitchHow};
use foreman_core::criteria;
use foreman_core::decide::{Event, NOT_MERGED, Status, Why};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

/// 交接交剩下的事 → 收尾。
pub const WRAP: &str = r#"format = 7
name = "wrap"
title = "收尾"
[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"
gives = ["leftovers"]
[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 小修的縮小版：寫要改什麼 → 等你按〔開始〕→ 做完交剩下的事 → 收尾。
pub const SMALL: &str = r#"format = 8
name = "small-fix"
title = "小修"
[[step]]
id = "brief"
kind = "ai"
prompt = "p/a.md"
gives = ["direction"]
[[step]]
id = "start-ok"
kind = "gate"
title = "開始"
ask = "confirm_start"
reject_to = "brief"
[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"
gives = ["leftovers"]
[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 小修的縮小版，另外交完成條件、按〔開始〕時鎖住（停著等你時改得了條件）。
pub fn small_with_criteria() -> String {
    SMALL
        .replacen(
            "[\"direction\"]\n",
            "[\"direction\"]\ngives_criteria = true\n",
            1,
        )
        .replacen(
            "reject_to = \"brief\"\n",
            "reject_to = \"brief\"\nlocks_criteria = true\n",
            1,
        )
}

pub const MINUTE: i64 = 60_000;

pub fn project() -> Project {
    Project {
        name: "foreman".to_string(),
        path: "/work/foreman".to_string(),
        remote: None,
        branch: "main".to_string(),
        checks: None,
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
        pick: None,
    }
}

/// 設成自動開的小修不用等人按〔開始〕。沒有指令或要求打得開，測試直接寫資料檔。
pub fn auto_on(db: &std::path::Path) {
    let conn = rusqlite::Connection::open(db).unwrap();
    let sql = "UPDATE projects SET auto_start = 1 WHERE name = 'foreman'";
    assert_eq!(conn.execute(sql, []).unwrap(), 1);
}

pub fn words(s: &str) -> Words {
    Words::new(s).unwrap()
}

pub struct T {
    pub dir: PathBuf,
    pub db: PathBuf,
    pub h: Handle,
    _w: Writer,
    pub now: i64,
    pub clock: FakeClock,
    pub engine: Engine<DyingStore, NoHand, AppendLog>,
}

pub fn engine(
    dir: &std::path::Path,
    h: &Handle,
    at: Option<(Point, usize)>,
) -> Engine<DyingStore, NoHand, AppendLog> {
    let db = dir.join("foreman.db");
    let store = DyingStore {
        inner: h.clone(),
        crash: Crash::armed(at),
    };
    let log = AppendLog::new(log_path(&db));
    Engine::new(
        store,
        Reader::open(&db).unwrap(),
        NoHand,
        log,
        tables_dir(&db),
    )
}

/// 小修的表還沒發布。
pub fn bare(name: &str) -> T {
    let dir = temp_dir(&format!("auto-{name}"));
    let clock = FakeClock::new(NOW);
    let w = Writer::open(&dir.join("foreman.db"), clock.clock()).unwrap();
    let h = w.handle();
    T {
        clock,
        db: dir.join("foreman.db"),
        engine: engine(&dir, &h, None),
        dir,
        h,
        _w: w,
        now: NOW,
    }
}

pub fn t(name: &str) -> T {
    let t = bare(name);
    t.publish(SMALL);
    t
}

/// AI 交的一件，每欄都填好。
pub fn item(what: &str, kind: &str) -> SaidLeftover {
    SaidLeftover {
        what: what.to_string(),
        why: "會看錯".to_string(),
        kind: kind.to_string(),
        kind_why: "早就改過了".to_string(),
        advice: "照畫面改".to_string(),
        drop_as: (kind == "drop").then(|| "stale".to_string()),
        by_job: None,
        wait_job: None,
        look_on: None,
        block: None,
        block_why: None,
        join_block: None,
        same_as: None,
        other_project: None,
    }
}

pub fn same(what: &str, kind: &str, chore: i64) -> SaidLeftover {
    SaidLeftover {
        same_as: Some(chore),
        ..item(what, kind)
    }
}

/// 小修的縮小版，按〔開始〕鎖住完成條件、交接之前有合併那格。
pub fn merging() -> String {
    let handoff = "[[step]]\nid = \"handoff\"";
    let merge = "[[step]]\nid = \"merge\"\nkind = \"program\"\naction = \"merge\"\n";
    small_with_criteria().replacen(handoff, &format!("{merge}{handoff}"), 1)
}

pub const THREE: [(&str, &str); 3] = [("甲", "ai"), ("乙", "ai"), ("丙", "ai")];

/// 工作 1 交了三件，湊成一批是工作 2，停在第一格。
pub fn batch(name: &str) -> T {
    let mut t = bare(name);
    t.publish(&merging());
    t.wrapped(&THREE);
    assert_eq!(t.ticks(4), [2]);
    t
}

/// 「時候沒到」、在等工作 `after` 的一件。
pub fn due(what: &str, after: JobId) -> SaidLeftover {
    SaidLeftover {
        wait_job: Some(after),
        ..item(what, "later")
    }
}

impl T {
    pub fn list(&self) -> Vec<ChoreRow> {
        self.reader().chores(self.now).unwrap()
    }

    pub fn column(&self, sql: &str) -> Vec<String> {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let mut stmt = conn.prepare(sql).unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    /// 每一批每一件怎麼交代的：「2/1 failed」。
    pub fn results(&self) -> Vec<String> {
        self.column(
            "SELECT job_id || '/' || chore_id || ' ' || coalesce(result, '-') FROM chore_batches ORDER BY 1",
        )
    }

    /// 按過〔開始〕、合併了，正在交接。
    pub fn begin(&self, job: JobId) {
        self.checked(job, 1, None);
        self.start(job);
        let Status::Running { run, .. } = self.status(job) else {
            panic!("{:?}", self.status(job));
        };
        send(&self.h, job, passed(run, None), Actor::Program).unwrap();
        assert!(matches!(self.status(job), Status::Running { step: 3, .. }));
    }

    pub fn run(&self, job: JobId) -> u64 {
        self.status(job).run().unwrap()
    }

    pub fn drop_it(&self, job: JobId) {
        let seen = self.row(job).version;
        drop_job(&self.h, job, "不做", Actor::Cli { seen }).unwrap();
    }

    pub fn states(&self) -> String {
        self.column("SELECT state FROM chores ORDER BY id")
            .join(" ")
    }

    /// 停在收尾的那件退回交接重做、再交一次。`to` 是剛發布的第幾版。
    pub fn again(
        &self,
        job: JobId,
        to: i64,
        list: Vec<SaidLeftover>,
        done: &[i64],
        skipped: &[i64],
    ) {
        self.publish(&merging().replace(
            "title = \"收尾\"\nask",
            &format!("title = \"收尾{to}\"\nask"),
        ));
        let act = SwitchAct {
            job,
            to,
            how: SwitchHow::MoveBack {
                to: "handoff".to_string(),
            },
            why: words("重寫交接"),
            seen: self.row(job).version,
            by: By::Cli,
        };
        self.h.switch_table(act).unwrap();
        self.accounts(job, self.run(job), list, done, skipped);
    }

    /// 停在收尾的那件其實沒合併：收尾問過 GitHub 才知道，直接把狀態寫成停在那裡。
    pub fn unmerged(&self, job: JobId) {
        self.unmerged_at(job, 2);
    }

    /// 同上；`to` 是這次發布會變成第幾版。
    pub fn unmerged_at(&self, job: JobId, to: i64) {
        let tidy = "[[step]]\nid = \"cleanup\"\nkind = \"program\"\naction = \"cleanup\"\n";
        let wrap = "[[step]]\nid = \"wrap-up\"";
        self.publish(&merging().replacen(wrap, &format!("{tidy}{wrap}"), 1));
        let how = SwitchHow::MoveBack {
            to: "cleanup".to_string(),
        };
        let act = SwitchAct {
            job,
            to,
            how,
            why: words("再收一次"),
            seen: self.row(job).version,
            by: By::Cli,
        };
        self.h.switch_table(act).unwrap();
        let (run, reason) = (self.run(job), format!("{NOT_MERGED}：PR #1 還開著"));
        send(&self.h, job, Event::Broken { run, reason }, Actor::Program).unwrap();
    }

    pub fn publish(&self, table: &str) {
        let publish = Publish {
            snapshot: snapshot_of(table, "做一件事"),
            trial: false,
            why: words("改版"),
        };
        self.h.publish_table(publish, By::Cli).unwrap();
    }

    /// 開一件照 `WRAP` 走的、交 `list`（內容, 種類），停在收尾。
    pub fn wrapped(&self, list: &[(&str, &str)]) -> JobId {
        self.wrapped_in("foreman", list)
    }

    pub fn wrapped_in(&self, project: &str, list: &[(&str, &str)]) -> JobId {
        self.left_in(project, list.iter().map(|(what, kind)| item(what, kind)))
    }

    /// 同 `wrapped`，每件怎麼填由測試自己寫。
    pub fn left(&self, list: Vec<SaidLeftover>) -> JobId {
        self.left_in("foreman", list)
    }

    /// 交「時候沒到」的，要等的那件已經做完：巡查一件開成一件小修、馬上開始（「AI 做得了」的是收進小事清單）。
    /// 先開一件做完的給它們等，所以來源的號是下一號，開出來的從再下一號起。
    pub fn soon(&self, list: &[&str]) -> JobId {
        let over = self.wrapped(&[]);
        assert_eq!(self.status(over), Status::Done);
        self.left((list.iter()).map(|what| due(what, over)).collect())
    }

    /// 小事湊成的一批按〔開始〕、走到交接，交 `list` 與做完、這次沒動手的號。
    pub fn hand_over(
        &self,
        job: JobId,
        list: Vec<SaidLeftover>,
        chores_done: &[i64],
        chores_skipped: &[i64],
    ) {
        self.written(job);
        self.start(job);
        let Status::Running { run, .. } = self.status(job) else {
            panic!("{:?}", self.status(job));
        };
        self.accounts(job, run, list, chores_done, chores_skipped);
    }

    /// 交接的第 `run` 次執行說過了，交 `list` 與逐件的交代。
    pub fn accounts(
        &self,
        job: JobId,
        run: u64,
        list: Vec<SaidLeftover>,
        chores_done: &[i64],
        chores_skipped: &[i64],
    ) {
        let gave = Gave {
            leftovers: Some(list),
            chores_done: chores_done.to_vec(),
            chores_skipped: chores_skipped.to_vec(),
            prevent: Some(Box::new(super::store_common::no_lesson())),
            ..Gave::default()
        };
        let act = Act::new(job, passed(run, None), Actor::Program);
        let said = Some(Said::Gave(gave));
        self.h.apply(Act { said, ..act }).unwrap();
    }

    fn left_in(&self, project: &str, list: impl IntoIterator<Item = SaidLeftover>) -> JobId {
        let job = self.busy_in(project);
        self.gave(job, 1, list);
        job
    }

    /// 一件照 `WRAP` 走、還在做第一格的。
    pub fn busy_in(&self, project: &str) -> JobId {
        if self.reader().project(project).unwrap().is_none() {
            let name = project.to_string();
            self.h
                .set_project(
                    Project {
                        name,
                        ..self::project()
                    },
                    By::Cli,
                )
                .unwrap();
        }
        let new = NewJob {
            project: project.to_string(),
            snapshot: snapshot_of(WRAP, "做一件事"),
            given: BTreeMap::new(),
            opening: Opening::StartNow,
            stream: Words::new("首頁"),
            ..store_common::new_job("改存檔失敗的提示")
        };
        self.h.open_job(new).unwrap()
    }

    /// 第 `run` 次執行說過了、交 `list`。
    pub fn give(&self, job: JobId, run: u64, list: &[(&str, &str)]) {
        self.gave(job, run, list.iter().map(|(what, kind)| item(what, kind)));
    }

    pub fn gave(&self, job: JobId, run: u64, list: impl IntoIterator<Item = SaidLeftover>) {
        let gave = Gave {
            leftovers: Some(list.into_iter().collect()),
            prevent: Some(Box::new(super::store_common::no_lesson())),
            ..Gave::default()
        };
        let act = Act::new(job, passed(run, None), Actor::Program);
        let said = Some(Said::Gave(gave));
        self.h.apply(Act { said, ..act }).unwrap();
    }

    /// 巡 `n` 輪，一輪一秒；回自動開出來的。
    pub fn ticks(&mut self, n: usize) -> Vec<JobId> {
        let mut opened = Vec::new();
        for _ in 0..n {
            opened.extend(self.tick_after(1_000).opened);
        }
        opened
    }

    pub fn tick_after(&mut self, ms: i64) -> Report {
        self.now += ms;
        self.clock.set(self.now);
        let report = self.engine.tick(self.now).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        report
    }

    pub fn reader(&self) -> Reader {
        Reader::open(&self.db).unwrap()
    }

    pub fn row(&self, job: JobId) -> foreman::store::JobRow {
        readable(self.reader().job(job).unwrap().unwrap()).row
    }

    pub fn status(&self, job: JobId) -> Status {
        self.row(job).job.status
    }

    pub fn at_start(&self, job: JobId) -> bool {
        let gate = Why::Gate;
        matches!(self.status(job), Status::WaitingYou { step: 1, why, .. } if why == gate)
    }

    /// 第一格寫好要改什麼，停在〔開始〕。
    pub fn written(&self, job: JobId) {
        let gave = Gave {
            texts: vec![("direction".to_string(), "把提示改對".to_string())],
            ..Gave::default()
        };
        let act = Act::new(job, passed(1, None), Actor::Program);
        let said = Some(Said::Gave(gave));
        self.h.apply(Act { said, ..act }).unwrap();
        assert!(self.at_start(job), "{:?}", self.status(job));
    }

    /// 寫要改什麼那格的第 `run` 次執行說過了；`go` 是能不能自己做（`None` 是沒交）。
    pub fn checked(&self, job: JobId, run: u64, go: Option<bool>) {
        let gave = Gave {
            texts: vec![("direction".to_string(), "把提示改對".to_string())],
            start_check: go.map(|go| StartCheck {
                go,
                why: "要使用者選".to_string(),
                look_on: None,
            }),
            ..Gave::default()
        };
        let report = criteria::Report {
            criteria: Some(vec!["提示是對的".to_string()]),
            judged: None,
        };
        let event = Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report,
        };
        let said = Some(Said::Gave(gave));
        let act = Act::new(job, event, Actor::Program);
        self.h.apply(Act { said, ..act }).unwrap();
    }

    /// 替使用者在網頁按〔開始〕：帶著看到的是哪一份。
    pub fn start(&self, job: JobId) {
        let row = self.row(job);
        let Status::WaitingYou { run, .. } = row.job.status else {
            panic!("沒停在〔開始〕：{:?}", row.job.status);
        };
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let sql = "SELECT sha FROM texts WHERE job_id = ?1 AND kind = 'direction'";
        let sha: String = conn.query_row(sql, [job], |r| r.get(0)).unwrap();
        let seen = row.version;
        let act = Act::new(job, Event::Approve { run }, Actor::Web { seen });
        let check = Some(Check::Texts(vec![("direction".to_string(), Some(sha))]));
        self.h.apply(Act { check, ..act }).unwrap();
    }

    /// 開出來的小修走到收尾：寫好要改什麼、按〔開始〕、做完交 `list`。
    pub fn finish(&self, job: JobId, list: &[(&str, &str)]) {
        self.written(job);
        self.start(job);
        let Status::Running { run, .. } = self.status(job) else {
            panic!("按完開始該在跑：{:?}", self.status(job));
        };
        self.give(job, run, list);
    }

    pub fn shows(&self, job: JobId, want: &[&str]) -> String {
        let said = show(&self.db, job);
        for w in want {
            assert!(said.contains(w), "少了「{w}」：\n{said}");
        }
        said
    }
}

pub fn show(db: &std::path::Path, job: JobId) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["job", "show", &job.to_string(), "--db"])
        .arg(db)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}
