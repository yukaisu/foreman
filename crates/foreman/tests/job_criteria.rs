//! 完成條件整支跑起來：核准時鎖住、`foreman job criteria` 看與改、誰能改。
//!
//! 邊界：真的起編好的執行檔，表寫在這支測試自己的暫存資料夾。AI 交的結果（交條件、逐條判）由測試行程
//! 自己開寫入的那一支、以程式的身分送（真的工人怎麼從 AI 的結果檔讀出來在 `worker_criteria.rs`）。
//! 起執行檔的小幫手照 `cli_job_fix.rs` 抄一份（這個資料夾每支測試檔各自一份）。
//! 保護不到：控制程式開著時走指令通道（通道上的長相在 `inbox_wire.rs`，轉送的程式跟核准同一段）；
//! AI 故意拿掉環境變數再下指令（擋不到，見 `cmd_job/criteria.rs` 檔頭）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, JobId, Readable, StoreError};
use foreman_core::criteria::{Check, Judged, Report, Verdict};
use foreman_core::decide::{Event, Note, Refusal, Status};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use store_common::{clock, readable, send, temp_dir};

struct Out {
    code: Option<i32>,
    out: String,
    err: String,
}

fn with_writer<T>(db: &Path, f: impl FnOnce(&Handle) -> T) -> T {
    let w = Writer::open(db, clock()).unwrap();
    f(&w.handle())
}

/// 起執行檔；`HOME` 與 `XDG_DATA_HOME` 都指到 `home`，碰不到使用者真的資料檔。`env` 是另外加的環境變數。
fn run_env(home: &Path, args: &[&str], env: &[(&str, &str)]) -> Out {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
    cmd.args(args)
        .env("HOME", home)
        .env("XDG_DATA_HOME", home)
        .env_remove("FOREMAN_JOB")
        .env_remove("FOREMAN_RUN")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // 值給空字串的是要拿掉（例如測試用的「當成誰」開關，要測真的認法時）。
    for (k, v) in env {
        if v.is_empty() {
            cmd.env_remove(k);
        } else {
            cmd.env(k, v);
        }
    }
    let o = cmd.spawn().unwrap().wait_with_output().unwrap();
    Out {
        code: o.status.code(),
        out: String::from_utf8(o.stdout).unwrap(),
        err: String::from_utf8(o.stderr).unwrap(),
    }
}

/// 計畫交條件 → 核准時鎖住 → 寫程式 → 審查逐條判 → 合併。
const TABLE: &str = r#"format = 3
name = "crit"
title = "完成條件示範"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives_criteria = true

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
reject_to = "plan"
locks_criteria = true

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
checks_criteria = true
on_fail = { back_to = "code", max = 1 }

[[step]]
id = "merge"
kind = "gate"
title = "合併"
"#;

struct Site {
    dir: PathBuf,
    db: PathBuf,
}

fn site(test: &str) -> Site {
    let dir = temp_dir(&format!("job-criteria-{test}"));
    std::fs::create_dir_all(dir.join("t/p")).unwrap();
    std::fs::write(dir.join("t/p/a.md"), "做一件事\n").unwrap();
    std::fs::write(dir.join("t/crit.toml"), TABLE).unwrap();
    let db = dir.join("data/foreman.db");
    Site { dir, db }
}

fn two() -> Vec<String> {
    vec![
        "核准時完成條件被鎖成第 1 版".to_string(),
        "AI 引用的條件跟原文差一個字，這一格不算過".to_string(),
    ]
}

impl Site {
    fn run(&self, args: &[&str]) -> Out {
        self.run_with(args, &[])
    }
    fn run_with(&self, args: &[&str], env: &[(&str, &str)]) -> Out {
        let mut all: Vec<&str> = args.to_vec();
        all.extend(["--db", self.db.to_str().unwrap()]);
        run_env(&self.dir, &all, env)
    }
    fn ok(&self, args: &[&str]) -> Out {
        let o = self.run(args);
        assert_eq!(o.code, Some(0), "{args:?}\n{}{}", o.out, o.err);
        o
    }
    fn read(&self, job: JobId) -> Readable {
        readable(Reader::open(&self.db).unwrap().job(job).unwrap().unwrap())
    }
    fn version(&self, job: JobId) -> String {
        self.read(job).row.version.to_string()
    }
    fn run_no(&self, job: JobId) -> u64 {
        self.read(job).row.job.status.run().expect("沒有執行編號")
    }
    fn program(&self, job: JobId, event: Event) -> Result<(), StoreError> {
        with_writer(&self.db, |h| {
            send(h, job, event, Actor::Program).map(|_| ())
        })
    }
    /// AI 那一格過了，交 `report`。
    fn pass(&self, job: JobId, report: Report) {
        let run = self.run_no(job);
        let event = Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report,
        };
        self.program(job, event).unwrap();
    }
    fn history(&self, job: JobId) -> Vec<(String, Note)> {
        let h = Reader::open(&self.db).unwrap().history(job).unwrap();
        h.into_iter().map(|r| (r.actor, r.note)).collect()
    }
    fn file(&self, name: &str, text: &str) -> String {
        let path = self.dir.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_string()
    }
    /// 開一件、直接開始、計畫格交兩條、停在核准計畫那關。
    fn at_gate(&self) -> JobId {
        let path = self.dir.join("t/crit.toml");
        self.ok(&[
            "job",
            "new",
            path.to_str().unwrap(),
            "--project",
            "foreman",
            "--title",
            "試",
            "--now",
        ]);
        self.pass(
            1,
            Report {
                criteria: Some(two()),
                judged: None,
            },
        );
        1
    }
    /// 走到核准後、條件鎖成第 1 版。
    fn locked(&self) -> JobId {
        let job = self.at_gate();
        let v = self.version(job);
        self.ok(&["job", "approve", "1", "--seen", &v]);
        job
    }
}

#[test]
fn approving_locks_and_people_change_with_a_reason() {
    let p = site("flow");
    let job = p.at_gate();
    let o = p.ok(&["job", "show", "1"]);
    assert!(o.out.contains("完成條件：還沒鎖（草稿 2 條）"), "{}", o.out);
    let v = p.version(job);
    let o = p.ok(&["job", "approve", "1", "--seen", &v]);
    let line = o.out.lines().nth(1).unwrap_or("");
    assert!(
        line.starts_with(
            "鎖住完成條件第 1 版（2 條）；之後要改用 foreman job criteria 1 --set <檔> --why"
        ),
        "{}",
        o.out
    );
    let o = p.ok(&["job", "show", "1"]);
    assert!(o.out.contains("完成條件：第 1 版（2 條）"), "{}", o.out);
    let o = p.ok(&["job", "criteria", "1"]);
    let want = "完成條件第 1 版（2 條），剛剛核准第 2 格 ok 時鎖住\n  1. 核准時完成條件被鎖成第 1 版\n  2. AI 引用的條件跟原文差一個字，這一格不算過\n";
    assert_eq!(o.out, want);

    // 人改：檔一行一條、空行不算、頭尾空白拿掉。
    let file = p.file(
        "new.txt",
        "核准時完成條件被鎖成第 1 版\n\n  AI 引用的條件跟原文差一個字（頭尾空白不算），這一格不算過  \n",
    );
    let v = p.version(job);
    let o = p.ok(&[
        "job",
        "criteria",
        "1",
        "--set",
        &file,
        "--why",
        "第 2 條原本漏寫空白怎麼算",
        "--seen",
        &v,
    ]);
    let next = v.parse::<i64>().unwrap() + 1;
    assert_eq!(
        o.out,
        format!(
            "改了：工作 1 的完成條件換成第 2 版（2 條）；第 1 版留在歷史裡（工作現在是第 {next} 版）\n"
        )
    );
    let o = p.ok(&["job", "criteria", "1"]);
    let lines: Vec<&str> = o.out.lines().collect();
    assert_eq!(
        lines[0],
        "完成條件第 2 版（2 條），剛剛由指令改，理由：第 2 條原本漏寫空白怎麼算"
    );
    assert_eq!(
        lines[2],
        "  2. AI 引用的條件跟原文差一個字（頭尾空白不算），這一格不算過"
    );
    assert_eq!(lines[3], "第 1 版（2 條），剛剛核准第 2 格 ok 時鎖住");
    // 歷史記「指令」改的，新舊兩版全文都在。
    let h = p.history(job);
    assert!(
        h.iter()
            .any(|(_, n)| matches!(n, Note::CriteriaLocked { items, .. } if *items == two()))
    );
    let changed = h
        .iter()
        .find(|(_, n)| matches!(n, Note::CriteriaChanged { .. }))
        .expect("沒記改條件");
    assert_eq!(changed.0, "cli");
    let Note::CriteriaChanged { version, items, .. } = &changed.1 else {
        unreachable!()
    };
    assert_eq!((*version, items.len()), (2, 2));
}

/// 盯著的檔變了、停下等你時改完成條件：頁頂那行不收（還沒看過）；再試才收。
#[test]
fn changing_criteria_keeps_the_watched_file_alert() {
    let p = site("guard-alert");
    let job = p.locked();
    let open = || -> i64 {
        rusqlite::Connection::open(&p.db)
            .unwrap()
            .query_row(
                "SELECT count(*) FROM alerts WHERE kind = 'guard_changed' AND cleared_at IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    let run = p.run_no(job);
    let reason = "不該動的檔變了".to_string();
    with_writer(&p.db, |h| {
        let act = foreman::store::Act::new(job, Event::Broken { run, reason }, Actor::Program);
        h.apply(foreman::store::Act {
            changed: Some("被改了：/h/x".to_string()),
            ..act
        })
        .unwrap();
    });
    assert_eq!(open(), 1);
    let file = p.file("new.txt", "只剩一條\n");
    let v = p.version(job);
    p.ok(&[
        "job", "criteria", "1", "--set", &file, "--why", "試", "--seen", &v,
    ]);
    assert_eq!(open(), 1, "改完成條件不收");
    let v = p.version(job);
    p.ok(&["job", "retry", "1", "--seen", &v]);
    assert_eq!(open(), 0, "再試要收");
}

#[test]
fn the_program_cannot_change_criteria() {
    let p = site("program");
    let job = p.locked();
    let before = p.read(job).row;
    let got = p.program(
        job,
        Event::SetCriteria {
            items: vec!["放寬".to_string()],
            why: "做不完".to_string(),
        },
    );
    assert!(
        matches!(got, Err(StoreError::Refused(Refusal::BadCriteria { .. }))),
        "{got:?}"
    );
    let after = p.read(job).row;
    assert_eq!(after.version, before.version, "被拒還寫了");
    assert_eq!(after.job.criteria, before.job.criteria);
}

#[test]
fn the_ai_environment_cannot_change_criteria() {
    let p = site("ai-env");
    let job = p.locked();
    let file = p.file("x.txt", "放寬\n");
    let v = p.version(job);
    for name in ["FOREMAN_JOB", "FOREMAN_RUN"] {
        let o = p.run_with(
            &[
                "job",
                "criteria",
                "1",
                "--set",
                &file,
                "--why",
                "做不完",
                "--seen",
                &v,
            ],
            // 拿掉測試用的「當成誰」開關，照真的認法：環境裡有工人記號就是工作裡的 AI。
            &[("FOREMAN_TEST_AS", ""), (name, "1")],
        );
        assert_eq!(o.code, Some(2), "{name}：{}{}", o.out, o.err);
        assert!(
            o.err.contains(&format!(
                "不收：這是工作裡的 AI 下的指令（環境裡有 {name}）"
            )),
            "{}",
            o.err
        );
    }
    assert_eq!(p.version(job), v, "被拒還寫了");
    // 只看不改照樣可以。
    let o = p.run_with(&["job", "criteria", "1"], &[("FOREMAN_JOB", "1")]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
}

#[test]
fn bad_changes_are_refused_with_the_reason() {
    let p = site("bad");
    let job = p.locked();
    let same = p.file("same.txt", &two().join("\n"));
    let v = p.version(job);
    let cases = [
        (same.clone(), " ", "完成條件不收：要附理由"),
        (same, "沒改", "完成條件不收：跟現在的第 1 版一字不差"),
        (
            p.file("empty.txt", "\n \n"),
            "清空",
            "完成條件不收：完成條件是空的",
        ),
    ];
    for (file, why, words) in cases {
        let o = p.run(&[
            "job", "criteria", "1", "--set", &file, "--why", why, "--seen", &v,
        ]);
        assert_eq!(o.code, Some(1), "{why}：{}{}", o.out, o.err);
        assert!(o.out.contains(words), "{why}：{}", o.out);
    }
    assert_eq!(p.version(job), v);
    // 版本號舊了不收。
    let file = p.file("ok.txt", "新的一條\n");
    let o = p.run(&[
        "job", "criteria", "1", "--set", &file, "--why", "換", "--seen", "1",
    ]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(o.out.contains("你看到的已經是舊的"), "{}", o.out);
    // 還沒鎖、也不是停在會鎖條件的關卡（計畫那格還在跑）：不收，說走到那一關再改。
    let q = site("bad-early");
    let path = q.dir.join("t/crit.toml");
    q.ok(&[
        "job",
        "new",
        path.to_str().unwrap(),
        "--project",
        "foreman",
        "--title",
        "試",
        "--now",
    ]);
    let v = q.version(1);
    let o = q.run(&[
        "job", "criteria", "1", "--set", &file, "--why", "換", "--seen", &v,
    ]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(o.out.contains("完成條件還沒鎖"), "{}", o.out);
    // 參數：只看時給 --why、改時少 --seen，都算打錯。
    let o = q.run(&["job", "criteria", "1", "--why", "x"]);
    assert_eq!(o.code, Some(2), "{}{}", o.out, o.err);
    let o = q.run(&["job", "criteria", "1", "--set", &file, "--why", "x"]);
    assert_eq!(o.code, Some(2), "{}{}", o.out, o.err);
}

/// 停在會鎖條件的關卡改草稿：核准時鎖住的是改過那份；理由、條目限制、跟草稿一字不差照樣擋。
#[test]
fn the_draft_can_be_edited_at_the_locking_gate() {
    let p = site("draft");
    let job = p.at_gate();
    let set = |items: Vec<&str>, why: &str| {
        let seen = p.read(job).row.version;
        with_writer(&p.db, |h| {
            let event = Event::SetCriteria {
                items: items.into_iter().map(str::to_string).collect(),
                why: why.to_string(),
            };
            send(h, job, event, Actor::Cli { seen }).map(|_| ())
        })
    };
    let bad = |r: Result<(), StoreError>, what: &str| {
        assert!(
            matches!(r, Err(StoreError::Refused(Refusal::BadCriteria { .. }))),
            "{what}：{r:?}"
        );
    };
    bad(set(vec!["新的一條"], " "), "沒理由");
    bad(set(vec!["一條"; 21], "太多"), "超過條數");
    let same = two();
    bad(
        set(same.iter().map(String::as_str).collect(), "沒改"),
        "跟草稿一字不差",
    );
    let v = p.read(job).row.version;
    set(vec!["匯出的檔打得開", "  中文不變亂碼 "], "原本兩條太抽象").unwrap();
    let r = p.read(job);
    assert_eq!(r.row.version, v + 1);
    assert_eq!(
        r.row.job.criteria.draft,
        Some(vec![
            "匯出的檔打得開".to_string(),
            "中文不變亂碼".to_string()
        ])
    );
    assert!(r.row.job.criteria.locked.is_none());
    assert!(
        matches!(r.row.job.status, Status::WaitingYou { .. }),
        "狀態不動"
    );
    assert!(p.history(job).iter().any(|(by, n)| by == "cli"
        && matches!(n, Note::CriteriaDraftEdited { why, .. } if why == "原本兩條太抽象")));
    // 核准：鎖住的第 1 版是改過那份。
    let v = p.version(job);
    p.ok(&["job", "approve", "1", "--seen", &v]);
    let locked = p.read(job).row.job.criteria.locked.unwrap();
    assert_eq!(locked.version, 1);
    assert_eq!(locked.items, vec!["匯出的檔打得開", "中文不變亂碼"]);
    // 指令也走同一個判斷：鎖之後改是第 2 版。
    let file = p.file("third.txt", "匯出的檔打得開\n");
    let v = p.version(job);
    let o = p.ok(&[
        "job",
        "criteria",
        "1",
        "--set",
        &file,
        "--why",
        "第二條不用了",
        "--seen",
        &v,
    ]);
    assert!(o.out.contains("換成第 2 版"), "{}", o.out);
}

/// 指令在核准前改的是草稿，回的字說核准時鎖成這一份。
#[test]
fn the_command_edits_the_draft_before_approval() {
    let p = site("draft-cli");
    let job = p.at_gate();
    let file = p.file("d.txt", "只要一條\n");
    let v = p.version(job);
    let o = p.ok(&[
        "job",
        "criteria",
        "1",
        "--set",
        &file,
        "--why",
        "併成一條",
        "--seen",
        &v,
    ]);
    let next = v.parse::<i64>().unwrap() + 1;
    assert_eq!(
        o.out,
        format!(
            "改了：工作 1 的完成條件草稿換成 1 條，核准時鎖成這一份（工作現在是第 {next} 版）\n"
        )
    );
    assert_eq!(
        p.read(job).row.job.criteria.draft,
        Some(vec!["只要一條".to_string()])
    );
}

#[test]
fn not_met_and_cant_tell_through_the_store() {
    let p = site("judge");
    let job = p.locked();
    p.pass(job, Report::default()); // 寫程式
    let judged = |v: [Verdict; 2]| Report {
        criteria: None,
        judged: Some(Judged {
            version: 1,
            checks: v
                .iter()
                .map(|v| Check {
                    verdict: *v,
                    evidence: "看了測試輸出".to_string(),
                    by_checks: None,
                })
                .collect(),
        }),
    };
    // 一條沒達到：照表退回寫程式。
    p.pass(job, judged([Verdict::Met, Verdict::NotMet]));
    assert!(matches!(
        p.read(job).row.job.status,
        Status::Running { step: 2, .. }
    ));
    p.pass(job, Report::default());
    // 只有看不出來：停下等你，job show 寫哪一條看不出來、為什麼。
    p.pass(job, judged([Verdict::CantTell, Verdict::Met]));
    let o = p.ok(&["job", "show", "1"]);
    assert!(
        o.out.contains("看不出來 1 條（完成條件第 1 版）"),
        "{}",
        o.out
    );
    assert!(
        o.out
            .contains("第 1 條「核准時完成條件被鎖成第 1 版」：看了測試輸出"),
        "{}",
        o.out
    );
}

/// 完成條件算「空白」的字跟資料檔那層（`Words`、資料檔 CHECK）是同一組：兩份逐字一樣，哪邊多一個字都紅。
#[test]
fn criteria_blank_is_the_same_as_the_store_blank() {
    assert_eq!(foreman_core::criteria::BLANK, foreman::store::BLANK);
}

/// 有些編輯器存檔時開頭多一個看不見的 BOM：改條件時要拿掉，不然第一條會多一個字。
#[test]
fn a_bom_at_the_start_of_the_file_is_dropped() {
    let p = site("bom");
    let job = p.locked();
    let file = p.file("bom.txt", "\u{feff}換成這一條\n");
    let v = p.version(job);
    p.ok(&[
        "job", "criteria", "1", "--set", &file, "--why", "換", "--seen", &v,
    ]);
    let locked = p.read(job).row.job.criteria.locked.unwrap();
    assert_eq!(locked.items, ["換成這一條"]);
}

/// 改完成條件分兩種：還沒鎖（停在核准計畫那關、改的是草稿）編輯器裡的 AI 收；鎖住之後改的是「怎樣算做完」，
/// 只收你本人。工作裡的 AI 兩種都不收。拿掉 `criteria::set` 帶的「鎖了沒」（一律當鎖了）草稿那段紅；
/// 一律當沒鎖，鎖住那段紅。
#[test]
fn the_editor_ai_may_change_a_draft_but_not_locked_criteria() {
    let p = site("who");
    let job = p.at_gate();
    let file = p.file("x.txt", "放寬\n");
    let other = p.file("y.txt", "再放寬\n");
    let set_from = |who: &str, v: &str, file: &str| {
        p.run_with(
            &[
                "job",
                "criteria",
                "1",
                "--set",
                file,
                "--why",
                "做不完",
                "--seen",
                v,
            ],
            &[("FOREMAN_TEST_AS", who)],
        )
    };
    let set = |who: &str, v: &str| set_from(who, v, &file);
    let v = p.version(job);
    let o = set("job", &v);
    assert_eq!(o.code, Some(2), "{}{}", o.out, o.err);
    assert!(
        o.err.starts_with("不收：這是工作裡的 AI 下的指令"),
        "{}",
        o.err
    );
    assert_eq!(p.version(job), v, "被拒還寫了");
    let o = set("editor", &v);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(o.out.contains("完成條件草稿換成 1 條"), "{}", o.out);

    let v = p.version(job);
    p.ok(&["job", "approve", "1", "--seen", &v]);
    let v = p.version(job);
    for who in ["editor", "job"] {
        let o = set(who, &v);
        assert_eq!(o.code, Some(2), "{who}：{}{}", o.out, o.err);
        assert!(o.err.starts_with("不收："), "{who}：{}", o.err);
        assert_eq!(p.version(job), v, "{who} 被拒還寫了");
    }
    let o = set("editor", &v);
    assert!(o.err.contains("核准這類只收你本人"), "{}", o.err);
    let o = set_from("person", &v, &other);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
}

/// 控制程式那頭判改完成條件「鎖了沒」（`serve::kind_of`）：沒鎖、版本號跟現在一樣才算草稿；鎖了、版本號對不上
/// （送的一方先填好核准之後那一號、趕在核准前送）、那件工作讀不到，都當鎖了（只收你本人）。
/// 拿掉任一種「當鎖了」這裡紅。通道那頭整條（問系統是誰連進來）在 `tests/inbox_who.rs`。
#[test]
fn the_control_program_treats_unknown_or_mismatched_criteria_as_locked() {
    use foreman::inbox::serve::kind_of;
    use foreman::inbox::wire::Ask;
    use foreman::who::Kind;
    let p = site("kind-of");
    let job = p.at_gate();
    let v: i64 = p.version(job).parse().unwrap();
    let ask = |job, seen| Ask::SetCriteria {
        job,
        items: vec!["甲".to_string()],
        why: "寫清楚".to_string(),
        seen,
    };
    let kind = |a: &Ask| kind_of(a, &p.db);
    assert_eq!(kind(&ask(job, v)), Kind::Criteria { locked: false });
    assert_eq!(kind(&ask(job, v + 1)), Kind::Criteria { locked: true });
    assert_eq!(kind(&ask(99, v)), Kind::Criteria { locked: true });
    p.ok(&["job", "approve", "1", "--seen", &v.to_string()]);
    let v: i64 = p.version(job).parse().unwrap();
    assert_eq!(kind(&ask(job, v)), Kind::Criteria { locked: true });
    // 其他要求照 `Ask::kind` 直接回。
    assert_eq!(kind(&Ask::WebPair), Kind::Authority);
}

/// 控制程式那頭判核准、退回是不是改版那關：是改版工作、停在「先看 AI 怎麼判」、版本號也一樣，編輯器裡的 AI 才收；
/// 少一樣都只收你本人。拿掉任一樣這裡紅。
#[test]
fn only_an_upgrade_stopped_at_look_with_the_same_version_is_open_to_the_editor_ai() {
    use foreman::inbox::serve::kind_of;
    use foreman::inbox::wire::Ask;
    use foreman::who::Kind;
    let p = site("kind-look");
    // 一進來就停在叫 `look` 的關卡，後面還有一關。
    let gate = |id: &str| format!("[[step]]\nid = \"{id}\"\nkind = \"gate\"\ntitle = \"看\"\n");
    let head = "title = \"兩關\"\nname = \"two\"\nformat = 1\n";
    let text = format!("{head}{}{}", gate("look"), gate("next"));
    std::fs::write(p.dir.join("t/two.toml"), text).unwrap();
    let table = p.dir.join("t/two.toml");
    let new = ["--project", "foreman", "--title", "試", "--now"];
    let args = [&["job", "new", table.to_str().unwrap()][..], &new[..]].concat();
    p.ok(&args);
    p.ok(&args);
    let (plain, up) = (1, 2);
    let conn = rusqlite::Connection::open(&p.db).unwrap();
    conn.execute(
        "INSERT INTO upgrades (job_id, table_name, to_version, at) VALUES (?1, 'two', 2, 1)",
        [up],
    )
    .unwrap();
    let both = |job, seen| {
        let note = "重判".to_string();
        let yes = Ask::Approve { job, run: 1, seen };
        let no = Ask::Reject {
            job,
            run: 1,
            note,
            seen,
        };
        let got = kind_of(&yes, &p.db);
        assert_eq!(got, kind_of(&no, &p.db), "核准跟退回同一欄");
        got
    };
    let now = |job| -> i64 { p.version(job).parse().unwrap() };
    let v = now(up);
    assert_eq!(both(up, v), Kind::Gate { look: true });
    assert_eq!(both(up, v + 1), Kind::Gate { look: false }, "版本號不同");
    let v = now(plain);
    assert_eq!(both(plain, v), Kind::Gate { look: false }, "不是改版工作");
    assert_eq!(both(99, 1), Kind::Gate { look: false }, "沒有這件");
    p.ok(&["job", "approve", "2", "--seen", &now(up).to_string()]);
    let v = now(up);
    assert_eq!(both(up, v), Kind::Gate { look: false }, "停在別的關卡");
}

/// 計畫重寫後停在核准那關：看得到新交的還沒換上、改的是新的那份、核准印換成第幾版。
#[test]
fn a_rewritten_plan_says_what_waits_and_what_got_replaced() {
    let p = site("again");
    let code = "id = \"code\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n";
    let back = format!("{code}on_fail = {{ back_to = \"plan\", max = 1 }}\n");
    assert_eq!(TABLE.matches(code).count(), 1);
    std::fs::write(p.dir.join("t/crit.toml"), TABLE.replace(code, &back)).unwrap();
    let job = p.locked();
    let (run, reason) = (p.run_no(job), "計畫做不出來".to_string());
    p.program(job, Event::Failed { run, reason }).unwrap();
    let report = Report {
        criteria: Some(vec!["新的一條".to_string()]),
        judged: None,
    };
    p.pass(job, report);

    let show = p.ok(&["job", "show", "1"]).out;
    let line = "完成條件：第 1 版（2 條），另有新交的 1 條，還沒換上";
    assert!(show.contains(line), "{show}");
    let all = p.ok(&["job", "criteria", "1"]).out;
    let waits = "另有新交的 1 條，還沒換上（走到鎖條件的關卡、你核准了才換）：\n  1. 新的一條\n";
    assert!(all.ends_with(waits), "{all}");

    let file = p.file("mine.txt", "新的一條\n我加的\n");
    let seen = p.version(job);
    let set = p.ok(&[
        "job",
        "criteria",
        "1",
        "--set",
        &file,
        "--why",
        "少一條",
        "--seen",
        &seen,
    ]);
    let edited = "改了：工作 1 新交的完成條件換成 2 條，核准時換掉第 1 版";
    assert!(set.out.starts_with(edited), "{}", set.out);
    assert_eq!(p.read(job).row.job.criteria.locked.unwrap().version, 1);

    let seen = p.version(job);
    let ok = p.ok(&["job", "approve", "1", "--seen", &seen]).out;
    let done = "完成條件換成第 2 版（2 條）；第 1 版留在歷史裡，之後要改用 foreman job criteria 1";
    assert!(ok.contains(done), "{ok}");
    let all = p.ok(&["job", "criteria", "1"]).out;
    assert!(
        all.starts_with("完成條件第 2 版（2 條），剛剛核准第 2 格 ok 時鎖住\n"),
        "{all}"
    );
}
