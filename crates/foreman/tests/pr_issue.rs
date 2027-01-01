//! 工作對應的 GitHub 工作單：單號怎麼給、提到卻沒講要不要關時不開、寫進 PR 內文哪裡、合併後關的只有那一張。
//!
//! 邊界：開工作是真的執行檔與資料檔；開 PR、合併是真的程式格子，GitHub 是假的（`github/fake.rs`，合併時自己照
//! 內文與提交標題認要關哪幾張，不借用包關單字的那份規則）。
//! 保護不到：真的 GitHub 認不認那一行（合併後在練習專案走一件）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod pr_common;
mod store_common;
mod workspace_common;

use foreman::engine::program::github::body::SEPARATOR;
use foreman::engine::program::github::issue::{
    Given, mentioned, name_it, parse, title_closes, unclose,
};
use foreman::engine::program::message as program_message;
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{Brief, By, Project};
use pr_common::{TABLE, WANT, each, rig};
use std::path::{Path, PathBuf};
use std::process::Command;
use workspace_common::{assert_passed, site};

const OPEN: &str = "OPEN";
const CLOSED: &str = "CLOSED";
const CLOSING_412: &str = "- 合併後會關掉工作單：Closes #412\n";

/// 有單號的工作合併後那張單關掉；AI 自己寫的別張照舊開著。使用者按開始前看得到單號，AI 漏寫也不停下。
#[test]
fn merging_closes_the_given_issue_and_no_other() {
    let direction =
        "[[step]]\nid = \"confirm\"\nkind = \"ai\"\nprompt = \"a.md\"\ngives = [\"direction\"]\n";
    let table = TABLE.replacen(
        "[[step]]\nid = \"branch\"",
        &format!("{direction}[[step]]\nid = \"branch\""),
        1,
    );
    let mut r = rig(
        "issue",
        None,
        each(&["改好了。\n\n_Closes #413_，fixes GH-414"]),
    );
    r.site.hub_set(|h| {
        h.issues = [412, 413, 414].map(|n| (n, OPEN.to_string())).into();
    });
    let job = r.open_with(
        &table,
        Brief {
            issue: Some(412),
            ..Brief::default()
        },
    );
    r.merge(job);
    assert_eq!(r.entries(), 2, "方向、實作各一輪，沒有重交");
    for n in 0..2 {
        let asked = r.asked(n);
        assert!(
            asked.contains("對應的 GitHub 工作單：#412，合併後由程式關掉"),
            "{asked}"
        );
    }
    let lines = Reader::open(&r.db).unwrap().lines_shown(&[job]).unwrap();
    let want = lines[&job].iter().find(|l| l.name == "want").unwrap();
    assert_eq!(want.value, format!("\"{WANT}（合併後關 #412）\""));

    let body = &r.prs()[0].1;
    let (ours, ai) = body.split_once(SEPARATOR).unwrap();
    assert!(
        ours.ends_with(CLOSING_412.trim_end()) || ours.ends_with(CLOSING_412),
        "{body}"
    );
    assert!(
        ai.contains("`Closes #413`") && ai.contains("`fixes GH-414`"),
        "{body}"
    );
    // 只有開 PR 那格的派工單帶單號：別格用不到。
    let runs = foreman::cmd_run::runs_dir(&r.db);
    let mut seen = Vec::new();
    for run in std::fs::read_dir(&runs).unwrap() {
        let order = program_message::read_order(&run.unwrap().path()).unwrap();
        let Some(o) = order else { continue };
        let github = o.workspace.and_then(|w| w.github);
        seen.extend(github.map(|g| (o.action, g.issue)));
    }
    seen.sort();
    let want = [
        ("merge", None),
        ("open-pr", Some(412)),
        ("push-branch", None),
        ("wait-ci", None),
    ];
    assert_eq!(seen, want.map(|(a, n)| (a.to_string(), n)));
    let issues = r.site.hub_state().issues;
    assert_eq!(
        [412, 413, 414].map(|n| issues[&n].as_str()),
        [CLOSED, OPEN, OPEN]
    );
}

/// 沒給單號：題目、短句、內文都沒有多的字。
#[test]
fn without_an_issue_nothing_is_added() {
    let mut r = rig("no-issue", None, each(&["改好了"]));
    let job = r.open(TABLE);
    r.merge(job);
    assert!(!r.asked(0).contains("工作單："), "{}", r.asked(0));
    assert!(!r.prs()[0].1.contains("工作單"), "{}", r.prs()[0].1);
}

/// 單的狀況不好都照樣開出 PR，內文照實寫；重做時那一行只有一條。
#[test]
fn the_pr_opens_whatever_the_issue_looks_like() {
    let s = site("issue-open");
    s.hub_set(|h| h.issues = [(412, OPEN.to_string()), (411, CLOSED.to_string())].into());
    let order = |job: i64, issue: i64| {
        let mut o = s.gh_order(job, 9, "open-pr", None, &[]);
        let g = o.workspace.as_mut().unwrap().github.as_mut().unwrap();
        g.body = Some(format!(
            "以下由 foreman 量的：\n- 改了 3 行\n{SEPARATOR}說明\n"
        ));
        g.issue = Some(issue);
        o
    };
    for (i, (issue, down, line)) in [
        (412, false, CLOSING_412),
        (411, false, "- 對應的工作單 #411 已經關了\n"),
        (1, false, "- 寫的工作單 #1 是一張 PR，合併後不會動它\n"),
        (999, false, "- 找不到工作單 #999，合併後沒有單可以關\n"),
        (412, true, CLOSING_412),
    ]
    .into_iter()
    .enumerate()
    {
        let job = i64::try_from(i).unwrap() + 1;
        s.opened(job);
        s.coded(job, &format!("第 {job} 件\n"));
        s.push(job);
        s.hub_set(|h| h.faults.issue_down = down);
        let want = format!("以下由 foreman 量的：\n- 改了 3 行\n{line}{SEPARATOR}說明\n");
        assert_passed(s.gh_act(&order(job, issue)));
        assert_eq!(s.hub_state().prs[i].body, want);
        // 再走一次（退回重做、被砍重來）：沿用同一張，那行還是一條。
        assert_passed(s.gh_act(&order(job, issue)));
        let hub = s.hub_state();
        assert_eq!((hub.prs.len(), &hub.prs[i].body), (i + 1, &want));
    }
}

#[test]
fn which_numbers_count() {
    let given = |number, repo: Option<&str>| {
        Ok(Given {
            number,
            repo: repo.map(str::to_string),
        })
    };
    for (text, want) in [
        ("412", given(412, None)),
        ("#412", given(412, None)),
        ("https://github.com/o/r/issues/412", given(412, Some("o/r"))),
        (
            "https://github.com/o/r/issues/412#issuecomment-1",
            given(412, Some("o/r")),
        ),
    ] {
        assert_eq!(parse(text), want, "{text}");
    }
    for text in [
        "",
        "0",
        "#",
        "-3",
        "+3",
        "7a",
        "o/r#7",
        "99999999999999999999",
        "https://github.com/o/r",
        "https://github.com/o/r/issues/",
        "https://github.com/o/r/issues/7a",
        "https://github.com/o/r/pull/7",
        "https://gitlab.com/o/r/issues/7",
    ] {
        assert!(parse(text).unwrap_err().contains("--issue 要接"), "{text}");
    }
    for (text, want) in [
        ("改掉 #412 說的錯字", vec![412]),
        ("修#412、#413，還有 #412", vec![412, 413]),
        ("見https://github.com/O/Shop/issues/12。", vec![12]),
        ("別的專案 https://github.com/o/other/issues/12", vec![]),
        ("https://github.com/o/shop/pull/12", vec![]),
        ("o/r#7 abc#7 a_#7 #0 #1a73e8 #", vec![]),
        ("照 http://github.com/o/shop/issues/12 做", vec![12]),
        ("修GH-12、gh-13", vec![12, 13]),
        ("high-5 GH- GH-0 GH-12a", vec![]),
    ] {
        assert_eq!(mentioned(text, Some("o/shop")), want, "{text}");
    }
    assert_eq!(name_it("改掉 #412 的錯字", 412), "改掉 #412 的錯字");
    assert_eq!(
        name_it("像 #4121 那樣", 412),
        "像 #4121 那樣（合併後關 #412）"
    );
}

/// 工作標題裡會讓 GitHub 關掉別張單的寫法。
#[test]
fn titles_that_close_another_issue() {
    let repo = Some("o/shop");
    for (title, mine, want) in [
        ("Fix #12: login error", None, Some(("Fix #12", Some(12)))),
        ("Fix #12: login error", Some(12), None),
        (
            "fix #12, closes: GH-13",
            Some(12),
            Some(("closes: GH-13", Some(13))),
        ),
        ("fixes O/Shop#12", Some(12), None),
        (
            "fixes o/other#12",
            Some(12),
            Some(("fixes o/other#12", None)),
        ),
        (
            "resolve https://github.com/o/other/issues/12",
            Some(12),
            Some(("resolve https://github.com/o/other/issues/12", None)),
        ),
        // 提交訊息裡的反引號擋不擋得住沒證實：照樣算。
        ("說明 `fix #12`", None, Some(("fix #12", Some(12)))),
        ("_Fix #12_", None, Some(("Fix #12", Some(12)))),
        ("Fix : #12", None, Some(("Fix : #12", Some(12)))),
        ("fix: #1a73e8 換成品牌色", None, None),
        ("fix #3d 模型載不進來", None, None),
        ("fix GH-12a", None, None),
        ("hot_fix #12 的說明", None, None),
        ("a__fix #12", None, None),
        ("修 _Fix #12_", None, Some(("Fix #12", Some(12)))),
        ("fix [o/shop#12](x)", Some(12), None),
        ("fix: [#12] 登入壞掉", None, Some(("fix: [#12]", Some(12)))),
        ("fix [#12](x)abc", None, Some(("fix [#12](x)", Some(12)))),
        // 字與網址寫的不是同一張時，看網址。
        (
            "fix [#12](https://github.com/o/shop/issues/13)",
            Some(12),
            Some(("fix [#12](https://github.com/o/shop/issues/13)", Some(13))),
        ),
        ("fix [#12](x)", None, Some(("fix [#12](x)", Some(12)))),
        ("修 #12", None, None),
        ("prefix #12", None, None),
        ("寄信給 @someone", None, None),
    ] {
        let want = want.map(|(said, n)| (said.to_string(), n));
        assert_eq!(title_closes(title, mine, repo), want, "{title}");
        // 改寫之後不再關別張，只多了插入的字；本來就不會關的一字不變。
        let fixed = unclose(title, mine, repo);
        assert_eq!(title_closes(&fixed, mine, repo), None, "{fixed}");
        assert_eq!(fixed.replace("工作單 ", ""), title);
        assert_eq!(fixed == title, want.is_none(), "{fixed}");
    }
    for (title, mine, want) in [
        (
            "closes GH-12、fixes #13",
            None,
            "closes 工作單 GH-12、fixes 工作單 #13",
        ),
        (
            "fix #12, closes: GH-13",
            Some(12),
            "fix #12, closes: 工作單 GH-13",
        ),
        ("fix [#12](x)", None, "fix 工作單 [#12](x)"),
    ] {
        assert_eq!(unclose(title, mine, repo), want, "{title}");
    }
}

/// 不經過 `job new` 開的工作，標題寫了會關別張單的字：PR 標題與主分支的提交標題都插了字，那張單照舊開著。
#[test]
fn a_job_opened_by_the_program_closes_no_issue_by_its_title() {
    let mut r = rig("unclose", None, each(&["改好了"]));
    r.site
        .hub_set(|h| h.issues = [(413, OPEN.to_string())].into());
    let job = r.open_titled(TABLE, "Fix #413 登入頁的錯字", Brief::default());
    r.merge(job);
    let want = "Fix 工作單 #413 登入頁的錯字";
    assert_eq!(r.prs()[0].0, want);
    let subject = r.main_subject();
    assert!(subject.starts_with(want), "{subject}");
    assert_eq!(r.site.hub_state().issues[&413], OPEN);
}

/// repo 自己就叫 pull 時，它的工作單網址裡也有 `/pull/`：照樣是工作單。
#[test]
fn a_repo_named_pull_still_closes_its_issue() {
    let s = site("issue-pull");
    s.hub_set(|h| h.issues = [(412, OPEN.to_string())].into());
    s.opened(1);
    s.coded(1, "一\n");
    s.push(1);
    let mut o = s.gh_order(1, 9, "open-pr", None, &[]);
    let g = o.workspace.as_mut().unwrap().github.as_mut().unwrap();
    g.repo = "o/pull".to_string();
    g.issue = Some(412);
    assert_passed(s.gh_act(&o));
    let body = s.hub_state().prs[0].body.clone();
    assert!(body.contains(CLOSING_412), "{body}");
}

struct Cli {
    dir: PathBuf,
}

impl Cli {
    /// 登記兩個專案：`shop` 在 GitHub 上、`local` 只用本機。
    fn new(name: &str) -> Cli {
        let dir = store_common::temp_dir(&format!("pr-issue-{name}"));
        let c = Cli { dir };
        let w = Writer::open(&c.db(), store_common::clock()).unwrap();
        for (name, remote) in [
            ("shop", Some("https://github.com/o/shop.git")),
            ("local", None),
        ] {
            let project = Project {
                name: name.to_string(),
                path: c.dir.to_str().unwrap().to_string(),
                remote: remote.map(str::to_string),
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
            w.handle().set_project(project, By::Cli).unwrap();
        }
        drop(w);
        for name in ["shop", "local"] {
            store_common::mark_checked(&c.db(), name);
        }
        c
    }

    fn db(&self) -> PathBuf {
        self.dir.join("foreman.db")
    }

    /// 結束碼與印的字（輸出接錯誤）。
    fn run(&self, args: &[&str]) -> (Option<i32>, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(args)
            .args(["--db", self.db().to_str().unwrap()])
            .env("HOME", &self.dir)
            .output()
            .unwrap();
        let all = [o.stdout, o.stderr].concat();
        (o.status.code(), String::from_utf8(all).unwrap())
    }

    fn open(
        &self,
        table: &str,
        project: &str,
        title: &str,
        more: &[&str],
    ) -> (Option<i32>, String) {
        let table = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(table);
        let base = [
            "job",
            "new",
            table.to_str().unwrap(),
            "--project",
            project,
            "--title",
            title,
        ];
        self.run(&[&base[..], more].concat())
    }

    fn jobs(&self) -> i64 {
        let conn = rusqlite::Connection::open(self.db()).unwrap();
        conn.query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))
            .unwrap()
    }
}

/// 怎麼開：步驟表、專案、標題、其他選項。
type Open = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
);

const FIX: &str = "tables/small-fix.toml";
const NO_PR: &str = "examples/tables/demo-gates.toml";

/// 提到單號沒講要不要關、給了卻關不了的：不開，資料檔沒有多一件。
#[test]
fn a_job_that_would_miss_its_issue_is_not_opened() {
    let c = Cli::new("refused");
    let extra = ["--given", "extra=false"];
    let no_pr = [&extra[..], &["--issue", "7"]].concat();
    let cases: [(&str, &str, &str, &[&str], &str); 16] = [
        (
            FIX,
            "shop",
            "修 #412",
            &[],
            "沒有開：文字裡提到 #412。合併後要自動關掉它，加 --issue 412；只是提到，加 --no-issue",
        ),
        (
            FIX,
            "shop",
            "修",
            &["--purpose", "改掉 #412 說的錯字"],
            "加 --issue 412；",
        ),
        (
            FIX,
            "shop",
            "修",
            &["--about", "https://github.com/o/shop/issues/9"],
            "文字裡提到 #9。",
        ),
        (
            FIX,
            "shop",
            "修 #3",
            &["--about", "也看 #4"],
            "文字裡提到 #3、#4。合併後要自動關掉其中一張",
        ),
        (FIX, "nobody", "修 #412", &[], "加 --issue 412；"),
        (
            FIX,
            "local",
            "修",
            &["--issue", "7"],
            "這件不會有 PR，工作單 #7 不會自動關",
        ),
        (
            NO_PR,
            "shop",
            "談",
            &no_pr,
            "這件不會有 PR，工作單 #7 不會自動關",
        ),
        (
            FIX,
            "shop",
            "修",
            &["--issue", "https://github.com/o/other/issues/7"],
            "o/other 不是專案 shop 登記的 GitHub repo",
        ),
        (
            FIX,
            "nobody",
            "修",
            &["--issue", "https://github.com/o/shop/issues/7"],
            "專案 nobody 還沒登記",
        ),
        (
            FIX,
            "shop",
            "修",
            &["--issue", "7", "--no-issue"],
            "只能給一個",
        ),
        // 標題會關單：選項擋不住，要改標題。
        (
            FIX,
            "shop",
            "Fix #12: login error",
            &["--no-issue"],
            "沒有開：標題寫了「Fix #12」，合併時 GitHub 會照著關那張單，加 --no-issue 也擋不住。\
             要關它，加 --issue 12；不要關，改標題",
        ),
        (FIX, "shop", "Fix #12", &[], "要關它，加 --issue 12；"),
        (
            FIX,
            "shop",
            "Fix #12",
            &["--issue", "412"],
            "跟 --issue 給的 #412 不是同一張。改標題",
        ),
        (
            FIX,
            "shop",
            "closes GH-12",
            &["--no-issue"],
            "標題寫了「closes GH-12」",
        ),
        (
            FIX,
            "shop",
            "fixes o/other#12",
            &["--no-issue"],
            "也擋不住。改標題",
        ),
        (
            FIX,
            "shop",
            "修",
            &["--issue", "abc"],
            "--issue 要接工作單的號碼",
        ),
    ];
    for (table, project, title, more, why) in cases {
        let (code, said) = c.open(table, project, title, more);
        assert_eq!(code, Some(2), "{title} {more:?}：{said}");
        assert!(said.contains(why), "{title} {more:?}：{said}");
    }
    assert_eq!(c.jobs(), 0);
}

/// 不該擋的照開；有單號的 `job show` 看得到，沒有的不印。
#[test]
fn jobs_that_say_so_or_do_not_open_a_pr_go_through() {
    let c = Cli::new("opened");
    let cases: [(Open, Option<i64>); 11] = [
        ((FIX, "shop", "修 #412", &["--issue", "412"]), Some(412)),
        (
            (
                FIX,
                "shop",
                "修",
                &["--issue", "https://github.com/O/Shop/issues/7"],
            ),
            Some(7),
        ),
        ((FIX, "nobody", "修", &["--issue", "#7"]), Some(7)),
        ((FIX, "shop", "修 #412", &["--no-issue"]), None),
        ((FIX, "local", "修 #412", &[]), None),
        ((FIX, "shop", "Fix #412", &["--issue", "412"]), Some(412)),
        ((FIX, "local", "Fix #412", &[]), None),
        // 目標與說明不進提交訊息：寫了關單的字，說不用關就照開。
        (
            (
                FIX,
                "shop",
                "修",
                &["--no-issue", "--about", "上次寫 fix #412"],
            ),
            None,
        ),
        (
            (NO_PR, "shop", "談 #412", &["--given", "extra=false"]),
            None,
        ),
        (
            (
                FIX,
                "shop",
                "照 https://github.com/o/other/issues/7 改",
                &[],
            ),
            None,
        ),
        ((FIX, "shop", "o/r#7 與 abc#7", &[]), None),
    ];
    for (i, ((table, project, title, more), issue)) in cases.into_iter().enumerate() {
        let (code, said) = c.open(table, project, title, more);
        assert_eq!(code, Some(0), "{title} {more:?}：{said}");
        let (_, shown) = c.run(&["job", "show", &(i + 1).to_string()]);
        match issue {
            Some(n) => assert!(
                shown.contains(&format!("工作單：#{n}（合併後自動關）\n")),
                "{shown}"
            ),
            None => assert!(!shown.contains("工作單："), "{shown}"),
        }
    }
}
