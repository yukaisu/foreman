//! 程式格子放到背景做時的兩種訊息（派工單、結果）：寫進檔的長相固定、讀回來一樣；
//! 多一個不認得的欄位照樣讀，格式號不認得、內容壞掉說得出原因；檔不在不算錯。
//!
//! 邊界：真的在暫存資料夾寫檔、讀檔。
//! 保護不到：起背景程式、看期限、重開後接回（`program_background.rs`、`watch_tick.rs` 守）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::engine::program::message::{
    CheckFacts, CheckPlace, FlakyBefore, LocalPass, ORDER_FILE, OrderDropped, OrderGithub,
    OrderPick, OrderPr, OrderScript, OrderWorkspace, PrSaid, ProgramFinish, ProgramOrder,
    ProgramOutcome, RESULT_FILE, read_finish, read_order, write_finish, write_order,
};
use foreman::store::{OnlyYou, Project, ProjectPick};
use foreman::worker::message::{
    ORDER_FILE as WORKER_ORDER, RESULT_FILE as WORKER_RESULT, ReadError,
};
use foreman_core::check_report::CheckReport;
use foreman_core::table::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use store_common::temp_dir;

/// 每個欄位都有值的派工單，與它寫進檔的樣子。
const ORDER: &str = r##"{"format":1,"job":7,"run":3,"step_name":"checks","entry":2,"key":"7:checks:2","action":"run-checks","script":{"path":"checks/run.sh","text":"#!/bin/sh"},"checks":["web"],"only":["a b"],"pick":[{"paths":["web/"],"run":["web"]}],"flaky_before":[{"name":"去背","first_red":"紅了"}],"started_at":1000,"deadline":2000,"sets":["changed_lines"],"beat_every_ms":10000,"workspace":{"project":{"name":"demo","path":"/work/demo","remote":"https://github.com/o/demo","branch":"main","checks":"scripts/check.sh","pick":[{"paths":["web/"],"run":["web"]}],"ui_paths":["web/"],"lessons":"/work/lessons.md","pr_title":null,"keep_running":["bin/"],"only_you":["hooks/"],"merge_behind":true},"ai":"/d/foreman.db-work/j7","control":"/d/foreman.db-repos/j7","title":"改一段","pr":{"state":"merged","head":"abc123"},"staging":"/out/.foreman-staging","github":{"repo":"o/demo","fake":"/d/foreman.db-github.json","pr":{"number":7,"url":"https://github.com/o/demo/pull/7","head":"abc123","state":"checking","updated_at":1500},"body":"以下由 foreman 量的：","title":"fix: 甲","issue":412,"approved":["abc123"],"carried_allowed":true,"only_you":["bin/wf*"],"pressed":"abc123","through":"abc123","own":"abc123","looked":"ab","asks_ci":true,"local":{"head":"def456","total":9,"skipped":2,"flaky":1,"script_changed":false,"re_registered":true,"at":1400},"local_only":true,"poll_ms":10,"no_checks_ms":50},"dropped":{"keep":"/d/foreman.db-dropped/j7-1","since":5,"delete":true}},"outbound":{"gitleaks":"/opt/gitleaks","sha256":"ab12","home":"/home/u"},"decoy":"/d/foreman.db-claude/decoy-gh"}"##;
/// 只有必填的。
const ORDER_SHORT: &str = r#"{"format":1,"job":7,"run":3,"step_name":"pr","entry":1,"key":"7:pr:1","action":"open-pr","started_at":1000}"#;

fn order() -> ProgramOrder {
    ProgramOrder {
        format: 1,
        job: 7,
        run: 3,
        step_name: "checks".to_string(),
        entry: 2,
        key: "7:checks:2".to_string(),
        action: "run-checks".to_string(),
        script: Some(OrderScript {
            path: "checks/run.sh".to_string(),
            text: "#!/bin/sh".to_string(),
        }),
        checks: vec!["web".to_string()],
        only: vec!["a b".to_string()],
        pick: vec![OrderPick {
            paths: vec!["web/".to_string()],
            run: vec!["web".to_string()],
        }],
        flaky_before: vec![FlakyBefore {
            name: "去背".to_string(),
            first_red: "紅了".to_string(),
        }],
        started_at: 1000,
        deadline: Some(2000),
        sets: vec!["changed_lines".to_string()],
        beat_every_ms: Some(10_000),
        workspace: Some(OrderWorkspace {
            project: Project {
                name: "demo".to_string(),
                path: "/work/demo".to_string(),
                remote: Some("https://github.com/o/demo".to_string()),
                branch: "main".to_string(),
                checks: Some("scripts/check.sh".to_string()),
                pick: Some(vec![ProjectPick {
                    paths: vec!["web/".to_string()],
                    run: vec!["web".to_string()],
                }]),
                ui_paths: Some(vec!["web/".to_string()]),
                lessons: Some("/work/lessons.md".to_string()),
                pr_title: None,
                keep_running: Some(vec!["bin/".to_string()]),
                only_you: Some(vec!["hooks/".to_string()]),
                merge_behind: true,
            },
            ai: PathBuf::from("/d/foreman.db-work/j7"),
            control: PathBuf::from("/d/foreman.db-repos/j7"),
            title: "改一段".to_string(),
            pr: Some(OrderPr {
                state: "merged".to_string(),
                head: "abc123".to_string(),
            }),
            dropped: Some(OrderDropped {
                keep: PathBuf::from("/d/foreman.db-dropped/j7-1"),
                since: 5,
                delete: true,
            }),
            staging: Some(PathBuf::from("/out/.foreman-staging")),
            take_in: false,
            no_judging: false,
            github: Some(OrderGithub {
                repo: "o/demo".to_string(),
                fake: Some(PathBuf::from("/d/foreman.db-github.json")),
                pr: Some(PrSaid {
                    number: 7,
                    url: "https://github.com/o/demo/pull/7".to_string(),
                    head: "abc123".to_string(),
                    state: "checking".to_string(),
                    updated_at: Some(1500),
                    carried: false,
                    others: None,
                    latest: false,
                    local_only: false,
                    resolved: None,
                    only_you: None,
                }),
                body: Some("以下由 foreman 量的：".to_string()),
                title: Some("fix: 甲".to_string()),
                issue: Some(412),
                approved: vec!["abc123".to_string()],
                agreed: None,
                carried_allowed: true,
                only_you: vec!["bin/wf*".to_string()],
                pressed: Some("abc123".to_string()),
                through: Some("abc123".to_string()),
                own: Some("abc123".to_string()),
                looked: "ab".to_string(),
                asks_ci: true,
                local: Some(LocalPass {
                    head: "def456".to_string(),
                    total: 9,
                    skipped: 2,
                    flaky: 1,
                    script_changed: false,
                    re_registered: true,
                    at: 1400,
                    left: Vec::new(),
                    picked: false,
                }),
                // 舊的派工單沒有這一欄（`ORDER` 也沒寫），照讀。
                local_red: None,
                local_only: true,
                poll_ms: Some(10),
                no_checks_ms: Some(50),
                errors_ms: None,
                waiting: None,
                left: Vec::new(),
            }),
        }),
        outbound: Some(foreman::outbound::OutboundSpec {
            gitleaks: PathBuf::from("/opt/gitleaks"),
            sha256: "ab12".to_string(),
            home: PathBuf::from("/home/u"),
            timeout_ms: None,
        }),
        decoy: Some(PathBuf::from("/d/foreman.db-claude/decoy-gh")),
        path_prepend: None,
        said_title: None,
        checks_lock: None,
        dir: None,
        watch: None,
    }
}

fn short() -> ProgramOrder {
    ProgramOrder {
        step_name: "pr".to_string(),
        entry: 1,
        key: "7:pr:1".to_string(),
        action: "open-pr".to_string(),
        script: None,
        checks: Vec::new(),
        only: Vec::new(),
        pick: Vec::new(),
        flaky_before: Vec::new(),
        deadline: None,
        sets: Vec::new(),
        beat_every_ms: None,
        workspace: None,
        outbound: None,
        decoy: None,
        ..order()
    }
}

#[test]
fn orders_have_fixed_text_and_read_back() {
    let dir = temp_dir("program-order");
    assert!(matches!(read_order(&dir), Ok(None)), "檔不在不算錯");
    for (want, text) in [(order(), ORDER), (short(), ORDER_SHORT)] {
        write_order(&dir, &want).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(ORDER_FILE)).unwrap(), text);
        assert_eq!(read_order(&dir).unwrap(), Some(want));
    }
}

/// 查專案那格帶的防護資料夾：寫出去讀得回來。
#[test]
fn an_order_with_the_guard_folder_reads_back() {
    let dir = temp_dir("program-order-guard");
    let want = ProgramOrder {
        action: "probe-project".to_string(),
        path_prepend: Some(PathBuf::from("/work/demo/guard/bin")),
        ..order()
    };
    write_order(&dir, &want).unwrap();
    assert_eq!(read_order(&dir).unwrap(), Some(want));
}

/// 紅隊那支腳本另抄了專案與派工單 `github` 那段的欄位名，不認得的就不放行。這裡加了欄位、那邊漏抄，接回對話的題目會全部跑不了，
/// 它自己的測試又看不出來（樣本是手寫的）。兩份各在自己那份裡找：`only_you` 兩邊都有，整個檔搜會把漏加一邊當成有。
#[test]
fn the_redteam_script_knows_every_field_of_a_merge_order() {
    // 合併那格不帶的。
    const NOT_MERGE: [&str; 8] = [
        "fake",
        "body",
        "title",
        "issue",
        "looked",
        "asks_ci",
        "poll_ms",
        "no_checks_ms",
    ];
    let script = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/redteam-gate.mjs"),
    )
    .unwrap();
    let between = |from: &str, to: &str| {
        let rest = script
            .split_once(from)
            .unwrap_or_else(|| panic!("找不到 {from}"))
            .1;
        rest.split_once(to).unwrap().0.to_string()
    };
    let order = serde_json::to_value(order()).unwrap();
    let ws = &order["workspace"];
    let keys = |v: &serde_json::Value| Vec::from_iter(v.as_object().unwrap().keys().cloned());
    let select = between("'SELECT p.name,", "FROM projects");
    let missing = |k: &String| !select.contains(&format!("p.{k}")) && k != "name";
    let off: Vec<String> = keys(&ws["project"]).into_iter().filter(missing).collect();
    assert_eq!(off, Vec::<String>::new(), "讀專案那句漏了");
    let github = between("more(w.github, [", "]");
    let missing =
        |k: &String| !github.contains(&format!("'{k}'")) && !NOT_MERGE.contains(&k.as_str());
    let off: Vec<String> = keys(&ws["github"]).into_iter().filter(missing).collect();
    assert_eq!(off, Vec::<String>::new(), "github 那份清單漏了");
}

#[test]
fn finishes_have_fixed_text_and_read_back() {
    let dir = temp_dir("program-finish");
    assert!(matches!(read_finish(&dir), Ok(None)), "檔不在不算錯");
    let reason = || "少了權限".to_string();
    let facts = CheckFacts {
        place: CheckPlace::Local,
        outcome: "stopped".to_string(),
        flaky: vec!["a".to_string(), "a".to_string()],
        first_red: Some("a 紅了".to_string()),
        head: "abc".to_string(),
        full: true,
        script_changed: true,
        left: None,
    };
    let rows = [
        (
            ProgramOutcome::Passed {
                facts: BTreeMap::from([("lines".to_string(), Value::Int(12))]),
                pr: None,
            },
            None,
            None,
            r#"{"format":1,"run":3,"outcome":{"kind":"passed","facts":{"lines":12}}}"#,
        ),
        (
            ProgramOutcome::Broken {
                reason: reason(),
                doubt: None,
            },
            Some(CheckReport {
                format: 1,
                total: 2,
                red: Vec::new(),
                skipped: Vec::new(),
                left: Vec::new(),
            }),
            Some(facts),
            r#"{"format":1,"run":3,"outcome":{"kind":"broken","reason":"少了權限"},"report":{"format":1,"total":2,"red":[],"skipped":[]},"checks":{"place":"local","outcome":"stopped","flaky":["a","a"],"first_red":"a 紅了","head":"abc","full":true,"script_changed":true}}"#,
        ),
        (
            ProgramOutcome::Failed {
                reason: reason(),
                pr: None,
            },
            Some(CheckReport {
                format: 1,
                total: 2,
                red: vec!["a".to_string()],
                skipped: Vec::new(),
                left: Vec::new(),
            }),
            None,
            r#"{"format":1,"run":3,"outcome":{"kind":"failed","reason":"少了權限"},"report":{"format":1,"total":2,"red":["a"],"skipped":[]}}"#,
        ),
        (
            ProgramOutcome::Broken {
                reason: reason(),
                doubt: None,
            },
            None,
            None,
            r#"{"format":1,"run":3,"outcome":{"kind":"broken","reason":"少了權限"}}"#,
        ),
        // GitHub 那幾格交回的 PR（交回時沒有時間：寫進資料檔時用寫入那一刻）。
        (
            ProgramOutcome::Passed {
                facts: BTreeMap::new(),
                pr: Some(PrSaid {
                    number: 7,
                    url: "https://github.com/o/demo/pull/7".to_string(),
                    head: "abc123".to_string(),
                    state: "mergeable".to_string(),
                    updated_at: None,
                    carried: true,
                    others: None,
                    latest: false,
                    local_only: false,
                    resolved: None,
                    only_you: None,
                }),
            },
            None,
            None,
            r#"{"format":1,"run":3,"outcome":{"kind":"passed","pr":{"number":7,"url":"https://github.com/o/demo/pull/7","head":"abc123","state":"mergeable","carried":true}}}"#,
        ),
        // 等檢查那格靠這台電腦的結果判過的。
        (
            ProgramOutcome::Passed {
                facts: BTreeMap::new(),
                pr: Some(PrSaid {
                    number: 7,
                    url: "https://github.com/o/demo/pull/7".to_string(),
                    head: "abc123".to_string(),
                    state: "mergeable".to_string(),
                    updated_at: None,
                    carried: false,
                    others: None,
                    latest: true,
                    local_only: true,
                    resolved: None,
                    only_you: None,
                }),
            },
            None,
            None,
            r#"{"format":1,"run":3,"outcome":{"kind":"passed","pr":{"number":7,"url":"https://github.com/o/demo/pull/7","head":"abc123","state":"mergeable","latest":true,"local_only":true}}}"#,
        ),
        // 等檢查那格算出改到專案指定要本人按的檔。
        (
            ProgramOutcome::Passed {
                facts: BTreeMap::new(),
                pr: Some(PrSaid {
                    number: 7,
                    url: "https://github.com/o/demo/pull/7".to_string(),
                    head: "abc123".to_string(),
                    state: "mergeable".to_string(),
                    updated_at: None,
                    carried: false,
                    others: None,
                    latest: true,
                    local_only: false,
                    resolved: None,
                    only_you: Some(Box::new(OnlyYou {
                        files: vec!["bin/wf".to_string()],
                        total: 7,
                        pressed: Some("abc123".to_string()),
                        watched: Vec::new(),
                        watched_total: 0,
                    })),
                }),
            },
            None,
            None,
            r#"{"format":1,"run":3,"outcome":{"kind":"passed","pr":{"number":7,"url":"https://github.com/o/demo/pull/7","head":"abc123","state":"mergeable","latest":true,"only_you":{"files":["bin/wf"],"total":7,"pressed":"abc123"}}}}"#,
        ),
        // 合併那格跟主分支文字衝突。
        (
            ProgramOutcome::Conflict {
                reason: "跟主分支衝突的檔：a.rs".to_string(),
                pr: None,
            },
            None,
            None,
            r#"{"format":1,"run":3,"outcome":{"kind":"conflict","reason":"跟主分支衝突的檔：a.rs"}}"#,
        ),
    ];
    for (outcome, report, checks, text) in rows {
        let want = ProgramFinish {
            format: 1,
            run: 3,
            outcome,
            report,
            checks,
            probe: None,
            ci: None,
            changed: None,
            compared: false,
            judged: None,
        };
        write_finish(&dir, &want).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join(RESULT_FILE)).unwrap(),
            text
        );
        assert_eq!(read_finish(&dir).unwrap(), Some(want));
    }
}

/// 盯著的檔那幾欄：寫了讀得回來；沒有的舊檔照讀（上面每一列都沒有）。
#[test]
fn watched_files_fields_read_back() {
    let dir = temp_dir("program-watch");
    let order = ProgramOrder {
        watch: Some(foreman::guard::prints::Watch::default()),
        ..short()
    };
    write_order(&dir, &order).unwrap();
    assert_eq!(read_order(&dir).unwrap(), Some(order));
    let text =
        r#"{"format":1,"run":3,"outcome":{"kind":"passed"},"changed":"變了","compared":true}"#;
    std::fs::write(dir.join(RESULT_FILE), text).unwrap();
    let got = read_finish(&dir).unwrap().unwrap();
    assert_eq!((got.changed.as_deref(), got.compared), (Some("變了"), true));
}

#[test]
fn newer_fields_are_ignored_and_unknown_formats_are_refused() {
    let dir = temp_dir("program-odd");
    let with = |text: &str| {
        std::fs::write(dir.join(ORDER_FILE), text).unwrap();
        read_order(&dir)
    };
    let more = ORDER.replacen("{\"format\":1,", "{\"format\":1,\"later\":true,", 1);
    assert_eq!(with(&more).unwrap(), Some(order()));
    for (text, words) in [
        (
            ORDER.replacen("\"format\":1", "\"format\":2", 1),
            "格式號 2 不認得",
        ),
        (ORDER.replacen("\"key\":\"7:checks:2\",", "", 1), "key"),
        ("寫到一半".to_string(), "不是合法 JSON"),
    ] {
        let Err(ReadError::Bad { why, .. }) = with(&text) else {
            panic!("應該讀不懂：{text}");
        };
        assert!(why.contains(words), "{why}");
    }
}

/// 結果檔裡帶的檢查回報照同一套規則查：說不通的整份讀不懂，不會被當成零個紅的。
#[test]
fn a_broken_check_report_inside_the_result_is_refused() {
    let dir = temp_dir("program-bad-report");
    for (report, words) in [
        (
            r#"{"format":9,"total":0,"red":[],"skipped":[]}"#,
            "格式號 9",
        ),
        (
            r#"{"format":1,"total":0,"red":["a"],"skipped":[]}"#,
            "共 0 個",
        ),
    ] {
        let text =
            format!(r#"{{"format":1,"run":3,"outcome":{{"kind":"passed"}},"report":{report}}}"#);
        std::fs::write(dir.join(RESULT_FILE), text).unwrap();
        let Err(ReadError::Bad { why, head }) = read_finish(&dir) else {
            panic!("應該讀不懂：{report}");
        };
        assert!(
            head.starts_with("{\"format\":1,\"run\":3"),
            "要帶檔的原文：{head}"
        );
        assert!(why.contains(words), "{why}");
    }
}

/// 跟工人的檔放在同一個資料夾：名字不能一樣，不然會互相蓋掉。
#[test]
fn files_do_not_collide_with_the_workers() {
    let names = [ORDER_FILE, RESULT_FILE, WORKER_ORDER, WORKER_RESULT];
    let unique: std::collections::BTreeSet<_> = names.iter().collect();
    assert_eq!(unique.len(), names.len(), "{names:?}");
}

/// 等檢查那格要回答的完成條件（派工單）與回答（結果）：寫了讀得回來；沒有的舊檔照讀（上面每一列都沒有）。
#[test]
fn the_answered_criteria_read_back() {
    let dir = temp_dir("program-judged");
    let text = r#"{"format":1,"run":3,"outcome":{"kind":"passed"},"judged":{"version":2,"checks":[{"verdict":"met","evidence":"看了"},{"verdict":"met","evidence":"檢查全過。","by_checks":{"rest":"沒有其餘部分","runs":[{"command":"cargo test","place":"github","at":"ci.yml:12"}]}}]}}"#;
    std::fs::write(dir.join(RESULT_FILE), text).unwrap();
    let got = read_finish(&dir).unwrap().unwrap();
    let judged = got.judged.clone().unwrap();
    assert_eq!((judged.version, judged.checks.len()), (2, 2));
    assert!(judged.checks[0].by_checks.is_none());
    std::fs::remove_file(dir.join(RESULT_FILE)).unwrap();
    write_finish(&dir, &got).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join(RESULT_FILE)).unwrap(),
        text
    );

    let mut o = order();
    let Some(github) = o.workspace.as_mut().and_then(|w| w.github.as_mut()) else {
        panic!("樣本要有 GitHub 那段");
    };
    github.waiting = Some(judged);
    write_order(&dir, &o).unwrap();
    assert_eq!(read_order(&dir).unwrap(), Some(o));
}
