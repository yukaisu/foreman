//! `foreman stats` 印什麼：分週、分類、夠不夠多才印的那幾個字、參數錯的結束碼。
//!
//! 邊界：步驟表用 repo 裡正式的那幾份，工作經寫入那一支開，歷史直接寫進資料檔（一件工作真的走完要起一整套，
//! 太慢；怎麼算在 `stats.rs`）。要固定「現在」的直接叫 `cmd_stats::lines`，參數與結束碼起真的執行檔。
//! 保護不到：真的執行檔用現在的時鐘，所以那幾支不看是哪一週。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::cmd_stats::lines;
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{JobId, Millis, NewJob, Project};
use foreman_core::decide::{EditorPick, Note, Why};
use foreman_core::snapshot::freeze;
use foreman_core::table::{FileError, Table, Value, parse};
use rusqlite::{Connection, params};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use store_common::{NOW, clock, new_job, temp_dir};

const HOUR: Millis = 3_600_000;
/// `NOW` 是 2026-12-09（三）08:00 台北，那一週從 12/7 零點起。
const MONDAY: Millis = NOW - 56 * HOUR;

const SMALL: &str = "small-fix";
const PLAY: &str = "練習";
const REAL: &str = "真的";

fn tables() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables")
}

fn text_of(table: &str) -> String {
    std::fs::read_to_string(tables().join(format!("{table}.toml"))).unwrap()
}

fn step(table: &Table, id: &str) -> usize {
    table.steps.iter().position(|s| s.id == id).expect(id)
}

struct Site {
    dir: PathBuf,
    db: PathBuf,
}

/// 登記好兩個專案的資料檔：一個是練習的、一個是真的。
fn site(test: &str) -> Site {
    let dir = temp_dir(&format!("cli-stats-{test}"));
    let db = dir.join("foreman.db");
    let w = Writer::open(&db, clock()).unwrap();
    for (name, repo) in [(PLAY, "yukaisu/foreman-playground"), (REAL, "someone/shop")] {
        let project = Project {
            name: name.to_string(),
            path: dir.display().to_string(),
            remote: Some(format!("https://github.com/{repo}.git")),
            branch: "main".to_string(),
            checks: None,
            pick: None,
            ui_paths: None,
            lessons: None,
            pr_title: None,
            keep_running: None,
            only_you: None,
            merge_behind: false,
        };
        w.handle()
            .set_project(project, foreman::store::By::Cli)
            .unwrap();
        store_common::mark_checked(&db, name);
    }
    Site { dir, db }
}

type Write = (Millis, &'static str, Vec<Note>);

impl Site {
    fn sql(&self, sql: &str, with: impl rusqlite::Params) {
        Connection::open(&self.db)
            .unwrap()
            .execute(sql, with)
            .unwrap();
    }

    /// 開一件，歷史換成 `writes`。
    fn job(&self, table: &str, project: &str, title: &str, writes: &[Write]) -> JobId {
        let read = |path: &str| {
            std::fs::read_to_string(tables().join(path)).map_err(|_| FileError::Missing)
        };
        let given = match table {
            "upgrade" => BTreeMap::from([
                ("table".to_string(), Value::Str(SMALL.to_string())),
                ("to".to_string(), Value::Int(2)),
            ]),
            _ => BTreeMap::new(),
        };
        let new = NewJob {
            project: project.to_string(),
            snapshot: freeze(&text_of(table), &read).unwrap().0,
            given,
            ..new_job(title)
        };
        let id = {
            let w = Writer::open(&self.db, clock()).unwrap();
            w.handle().open_job(new).unwrap()
        };
        self.sql("DELETE FROM history WHERE job_id = ?1", [id]);
        let mut seq = 0;
        for (version, (at, actor, notes)) in (1i64..).zip(writes) {
            for note in notes {
                seq += 1;
                self.sql(
                    "INSERT INTO history (job_id, seq, at, version, actor, note) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![id, seq, at, version, actor, serde_json::to_string(note).unwrap()],
                );
            }
        }
        id
    }

    /// 一件合併了的小修：你按〔開始〕，實作做 `times` 次，`took` 之後合併。
    fn merged(&self, project: &str, title: &str, at: Millis, took: Millis, times: u32) -> JobId {
        let t = parse(&text_of(SMALL)).unwrap();
        let (code, merge) = (step(&t, "implement"), step(&t, "merge"));
        let mut writes = vec![(at - took, "web", vec![Note::StartPressed])];
        for n in 1..=times {
            let (step, run) = (code, u64::from(n));
            writes.push((
                at,
                "program",
                vec![Note::Entered {
                    step,
                    run,
                    entry: n,
                }],
            ));
        }
        writes.push((
            at,
            "program",
            vec![Note::Passed {
                step: merge,
                run: 99,
            }],
        ));
        self.job(SMALL, project, title, &writes)
    }

    fn print(&self, weeks: u32, each: bool, stage: bool) -> String {
        let reader = Reader::open(&self.db).unwrap();
        lines(&reader, NOW, weeks, each, stage).unwrap().join("\n")
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(args)
            .env("HOME", &self.dir)
            .env_remove("XDG_DATA_HOME")
            .output()
            .unwrap()
    }
}

fn has(text: &str, line: &str) {
    assert!(text.contains(line), "少了「{line}」：\n{text}");
}

fn lacks(text: &str, line: &str) {
    assert!(!text.contains(line), "多了「{line}」：\n{text}");
}

#[test]
fn a_week_runs_monday_to_sunday_in_taipei() {
    let p = site("weeks");
    p.merged(REAL, "週日晚上", MONDAY - 60_000, HOUR, 1);
    p.merged(REAL, "週一零點", MONDAY, HOUR, 1);
    p.merged(REAL, "更早的", MONDAY - 8 * 24 * HOUR, HOUR, 1);
    let text = p.print(2, true, false);
    let at = |s: &str| text.find(s).unwrap_or_else(|| panic!("少了 {s}：\n{text}"));
    assert!(at("12/7～12/13（還沒過完）  1 件") < at("週一零點"));
    assert!(at("週一零點") < at("11/30～12/6  1 件"));
    assert!(at("11/30～12/6  1 件") < at("週日晚上"));
    lacks(&text, "更早的");
    has(&text, "以下是上面這 2 週合計：");
    has(&p.print(4, false, false), "11/16～11/22  沒有合併的工作");
}

#[test]
fn few_jobs_print_each_number_and_enough_print_the_average() {
    let p = site("average");
    for n in [1, 2, 3, 5] {
        p.merged(REAL, "一件", NOW, n * HOUR, 1);
    }
    let four = p.print(1, false, false);
    has(&four, "共 4 次：核准這類 0、其他 4（每件：1、1、1、1）");
    has(&four, "開始到合併  每件：1 小時、2 小時、3 小時、5 小時");
    lacks(&four, "平均");
    p.merged(REAL, "第五件", NOW, 72 * HOUR, 1);
    let five = p.print(1, true, false);
    has(&five, "共 5 次：核准這類 0、其他 5（平均每件 1）");
    has(&five, "開始到合併  中位數 3 小時");
    has(
        &five,
        "「第五件」  按 1 次（核准這類 0）、救 0 次、AI 重做 0／1、3 天",
    );
    lacks(&five, "每件：");
    p.merged(REAL, "第六件", NOW, 80 * HOUR, 1);
    has(&p.print(1, false, false), "開始到合併  中位數 4 小時");
}

#[test]
fn a_share_is_printed_only_after_twenty_times() {
    let p = site("share");
    p.merged(REAL, "一件", NOW, HOUR, 19);
    let text = p.print(1, false, false);
    has(&text, "AI 重做     18／19 次");
    lacks(&text, "成；");
    lacks(&text, "約");
    p.merged(REAL, "又一件", NOW, HOUR, 1);
    has(&p.print(1, false, false), "AI 重做     18／20 次，約 9 成");
    let p = site("share-low");
    for n in 0..30 {
        p.merged(REAL, "一件", NOW, HOUR, if n == 0 { 2 } else { 1 });
    }
    has(&p.print(1, false, false), "1／31 次，不到 1 成");
}

#[test]
fn practice_and_its_own_jobs_and_talks_stay_out_of_the_weeks() {
    let p = site("kinds");
    p.merged(REAL, "真的那件", NOW, HOUR, 1);
    p.merged(PLAY, "練習那件", NOW, HOUR, 5);
    let done = |at| (at, "program", vec![Note::Finished]);
    let retry = |at| (at, "web", vec![Note::Retried { step: 0, to: 0 }]);
    p.job("upgrade", REAL, "換步驟表", &[retry(NOW), done(NOW)]);
    p.job("project-check", REAL, "查專案", &[done(NOW)]);
    // 還沒結束的、很久以前結束的都不算。
    p.job("project-check", REAL, "還在查", &[retry(NOW)]);
    p.job(
        "project-check",
        REAL,
        "以前查的",
        &[done(NOW - 90 * 24 * HOUR)],
    );
    let gate = Note::Stopped {
        step: 1,
        run: 1,
        why: Why::Gate,
    };
    let reply = Note::Rejected {
        step: 1,
        to: Some(0),
        note: foreman::store::said::REPLIED.to_string(),
    };
    let talk = |n: u32| Note::Entered {
        step: 0,
        run: u64::from(n),
        entry: n,
    };
    let mut writes = vec![(NOW, "web", vec![Note::Started, talk(1)])];
    for n in 2..=4 {
        writes.push((NOW, "program", vec![gate.clone()]));
        writes.push((NOW, "web", vec![reply.clone(), talk(n)]));
    }
    writes.push(done(NOW));
    p.job("topic", REAL, "討論", &writes);
    p.job(
        SMALL,
        REAL,
        "不做了",
        &[(NOW, "web", vec![Note::Cancelled])],
    );
    let text = p.print(4, true, false);
    has(&text, "12/7～12/13（還沒過完）  1 件");
    has(&text, "AI 重做     0／1 次");
    has(&text, "重做在哪幾格：實作 0／1\n");
    has(
        &text,
        "沒算進去：練習專案 1 件、foreman 自己開的 2 件（查專案、換步驟表，你在這 2 件上按了 1 次）",
    );
    has(
        &text,
        "不改程式的工作（討論、量測、寫文件）1 件：你按與回話共 4 次",
    );
    has(&text, "放棄 1 件");
    for title in ["練習那件", "換步驟表」", "討論」", "不做了"] {
        lacks(&text, title);
    }
}

/// 改版那關由編輯器裡的 AI 代按的不算你按；你自己核准的照算，就算裡面有它代選的。
#[test]
fn what_the_editor_ai_pressed_for_you_is_not_counted_as_yours() {
    let p = site("editor");
    let step = 4;
    let stop = || {
        let why = Why::Gate;
        (NOW, "program", vec![Note::Stopped { step, run: 1, why }])
    };
    let picked = || Note::EditorPicked {
        step,
        picks: vec![EditorPick {
            job: 9,
            choice: "a".to_string(),
            text: "接著走".to_string(),
        }],
    };
    let approved = || Note::Approved { step };
    let done = || (NOW, "program", vec![Note::Finished]);
    let by_editor = vec![Note::ByEditor { step }, picked(), approved()];
    p.job(
        "upgrade",
        REAL,
        "代核的",
        &[stop(), (NOW, "cli", by_editor), done()],
    );
    has(
        &p.print(1, false, false),
        "foreman 自己開的 1 件（查專案、換步驟表，你在這 1 件上按了 0 次）",
    );
    let yours = vec![picked(), approved()];
    p.job(
        "upgrade",
        REAL,
        "你核的",
        &[stop(), (NOW, "cli", yours), done()],
    );
    has(
        &p.print(1, false, false),
        "foreman 自己開的 2 件（查專案、換步驟表，你在這 2 件上按了 1 次）",
    );
}

#[test]
fn presses_nobody_can_place_and_words_are_listed_apart() {
    let p = site("apart");
    let id = p.merged(REAL, "一件", NOW, HOUR, 1);
    let code = step(&parse(&text_of(SMALL)).unwrap(), "implement");
    let broken = Note::Stopped {
        step: code,
        run: 1,
        why: Why::Broken {
            reason: "逾時".to_string(),
            doubt: None,
        },
    };
    let retried = Note::Retried {
        step: code,
        to: code,
    };
    for (seq, actor, note) in [
        (50, "program", &broken),
        (51, "cli", &retried),
        (52, "program", &broken),
        (53, "web", &retried),
    ] {
        p.sql(
            "INSERT INTO history (job_id, seq, at, version, actor, note) VALUES (?1, ?2, ?3, ?2, ?4, ?5)",
            params![id, seq, NOW + seq, actor, serde_json::to_string(note).unwrap()],
        );
    }
    // 停下時在〔對話〕送一句等於按重試：同一刻寫的那句不另外數。
    for at in [NOW + 53, NOW + 7] {
        p.sql(
            "INSERT INTO chat (job_id, who, text, at) VALUES (?1, 'you', '先這樣', ?2)",
            [id, at],
        );
    }
    for (n, actor) in [(1, "cli"), (2, "web"), (3, "program")] {
        p.sql(
            "INSERT INTO leftovers (job_id, run, n, what, why, kind, kind_why, advice, state, actor, at, settled_at) \
             VALUES (?1, 1, ?2, '一件', '', 'you', '', '', 'done', ?3, 1, 1)",
            params![id, n, actor],
        );
    }
    let text = p.print(1, false, false);
    has(&text, "共 2 次：核准這類 0、其他 2（每件：2）");
    has(&text, "停下要人救  1 件，共 2 次（你按的 1、從指令按的 1）");
    has(&text, "分不出是你還是編輯器裡的 AI：1 次");
    has(
        &text,
        "另外打字說了 1 句（跟按鈕一起送的不算）、收尾處理了 2 件剩下的事（其中從指令登記的 1 件）",
    );
}

#[test]
fn a_child_job_is_part_of_the_job_that_opened_it() {
    let p = site("child");
    let top = p.merged(REAL, "大的", NOW, HOUR, 1);
    let child = p.merged(REAL, "拆出來的", NOW, HOUR, 3);
    p.sql(
        "UPDATE jobs SET parent_job = ?1, parent_step = 0, version = version + 1 WHERE id = ?2",
        [top, child],
    );
    let grandchild = p.merged(REAL, "再拆出來的", NOW, HOUR, 2);
    p.sql(
        "UPDATE jobs SET parent_job = ?1, parent_step = 0, version = version + 1 WHERE id = ?2",
        [child, grandchild],
    );
    let text = p.print(1, true, false);
    has(&text, "（還沒過完）  1 件");
    has(
        &text,
        "「大的」  按 3 次（核准這類 0）、救 0 次、AI 重做 3／6",
    );
    lacks(&text, "拆出來的");
}

/// 後來才收到統籌工作底下的照樣自己算，編號比統籌小也一樣；它自己照清單拆的照舊併進它。
#[test]
fn a_job_put_under_a_later_lead_counts_on_its_own() {
    let p = site("lead-later");
    let one = p.merged(REAL, "先開的", NOW, HOUR, 1);
    let split = p.merged(REAL, "拆出來的", NOW, HOUR, 2);
    let press = [(NOW, "web", vec![Note::StartPressed])];
    let lead = p.job("lead", REAL, "統籌", &press);
    for (parent, job) in [(lead, one), (one, split)] {
        p.sql(
            "UPDATE jobs SET parent_job = ?1, parent_step = 0, parent_run = 1, parent_index = 0, version = version + 1 WHERE id = ?2",
            [parent, job],
        );
    }
    let note = Note::ChildAttached {
        job: one,
        title: "先開的".to_string(),
        why: "同一件事".to_string(),
        by_editor: false,
    };
    p.sql(
        "INSERT INTO history (job_id, seq, at, version, actor, note) VALUES (?1, 2, ?2, 2, 'cli', ?3)",
        params![lead, NOW, serde_json::to_string(&note).unwrap()],
    );
    let text = p.print(1, true, false);
    has(&text, "（還沒過完）  1 件");
    has(&text, "「先開的」  按 2 次");
    lacks(&text, "拆出來的");
}

/// 用 `--under` 加在統籌工作底下的各自算，它們自己照清單拆的照舊併進去；統籌工作讀不出來時也不會跟著消失。
#[test]
fn jobs_added_under_a_lead_count_on_their_own() {
    let p = site("lead");
    let lead = p.job(
        "lead",
        REAL,
        "統籌",
        &[(NOW, "web", vec![Note::StartPressed])],
    );
    let hang = |job: JobId, parent: JobId, index: i64| {
        p.sql(
            "UPDATE jobs SET parent_job = ?1, parent_step = 0, parent_run = 1, parent_index = ?2, version = version + 1 WHERE id = ?3",
            [parent, index, job],
        );
    };
    let one = p.merged(REAL, "加的一", NOW, HOUR, 1);
    let two = p.merged(REAL, "加的二", NOW, HOUR, 1);
    let split = p.merged(REAL, "拆出來的", NOW, HOUR, 2);
    hang(one, lead, 0);
    hang(two, lead, 1);
    hang(split, one, 0);
    for (seq, job) in [(2, one), (3, two)] {
        let title = "加的".to_string();
        let note = serde_json::to_string(&Note::ChildAdded {
            job,
            title,
            why: None,
        })
        .unwrap();
        p.sql(
            "INSERT INTO history (job_id, seq, at, version, actor, note) VALUES (?1, ?2, ?3, ?2, 'cli', ?4)",
            params![lead, seq, NOW, note],
        );
    }
    let finished = serde_json::to_string(&Note::Finished).unwrap();
    p.sql(
        "INSERT INTO history (job_id, seq, at, version, actor, note) VALUES (?1, 4, ?2, 4, 'cli', ?3)",
        params![lead, NOW, finished],
    );
    let check = |text: &str| {
        has(text, "（還沒過完）  2 件");
        has(text, "「加的一」  按 2 次");
        has(text, "「加的二」  按 1 次");
        lacks(text, "拆出來的");
    };
    let text = p.print(1, true, false);
    check(&text);
    has(
        &text,
        "不改程式的工作（討論、量測、寫文件）1 件：你按與回話共 1 次",
    );
    p.sql(
        r#"UPDATE history SET note = '{"kind":"沒這種"}' WHERE job_id = ?1"#,
        [lead],
    );
    let text = p.print(1, true, false);
    check(&text);
    has(&text, "讀不出來 1 件");
}

#[test]
fn one_unreadable_job_leaves_the_rest() {
    let p = site("broken");
    p.merged(REAL, "好的", NOW, HOUR, 1);
    let bad = p.merged(REAL, "壞的", NOW, HOUR, 1);
    p.sql(
        r#"UPDATE history SET note = '{"kind":"沒這種"}' WHERE job_id = ?1"#,
        [bad],
    );
    let old = p.job(SMALL, REAL, "沒有歷史的", &[]);
    assert!(old > bad);
    let long_ago = p.merged(REAL, "很久以前壞的", NOW, HOUR, 1);
    p.sql("DELETE FROM history WHERE job_id = ?1", [long_ago]);
    p.sql(
        "UPDATE jobs SET updated_at = 1, version = version + 1 WHERE id = ?1",
        [long_ago],
    );
    let text = p.print(1, true, false);
    has(&text, "「好的」");
    has(&text, "沒算進去：讀不出來 2 件");
}

#[test]
fn the_stage_file_says_so_first_and_keeps_practice_in() {
    let p = site("stage");
    p.merged(PLAY, "練習那件", NOW, HOUR, 1);
    let text = p.print(1, true, true);
    let first = text.lines().next().unwrap();
    has(first, "這是測試環境的資料檔：按鈕多半是 AI 按的");
    has(&text, "「練習那件」");
    let db = p.dir.join("stage.db");
    let db = db.to_str().unwrap();
    assert!(p.run(&["stage", "init", "--db", db]).status.success());
    let o = p.run(&["stats", "--db", db]);
    has(&String::from_utf8(o.stdout).unwrap(), first);
}

#[test]
fn bad_arguments_and_no_file_yet() {
    let p = site("args");
    for args in [
        &["stats", "--weeks", "0"][..],
        &["stats", "--weeks", "53"],
        &["stats", "--weeks", "很多"],
        &["stats", "--weeks"],
        &["stats", "--weeks", "--jobs"],
        &["stats", "--weeks", "2", "--weeks", "3"],
        &["stats", "--db"],
        &["stats", "--month"],
        &["stats", "show"],
    ] {
        let o = p.run(args);
        assert_eq!((o.status.code(), o.stdout.len()), (Some(2), 0), "{args:?}");
    }
    let o = p.run(&["stats", "--jobs", "--weeks", "52"]);
    let said = String::from_utf8(o.stdout).unwrap();
    assert_eq!(o.status.code(), Some(0));
    assert!(said.starts_with("還沒有工作"), "{said}");
    assert!(!p.dir.join(".local").exists(), "只看的指令不建檔");
    let o = p.run(&["stats", "--db", p.db.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0));
    has(&String::from_utf8(o.stdout).unwrap(), "沒有合併的工作");
}
