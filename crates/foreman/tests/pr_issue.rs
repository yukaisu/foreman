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
use foreman::engine::program::github::issue::{Given, mentioned, name_it, parse};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{Brief, By, Project};
use pr_common::{TABLE, WANT, each, rig};
use std::path::{Path, PathBuf};
use std::process::Command;
use workspace_common::{assert_passed, site};

const OPEN: &str = "OPEN";
const CLOSED: &str = "CLOSED";
const CLOSING_704: &str = "- 合併後會關掉工作單：Closes #704\n";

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
    let mut r = rig("issue", None, each(&["改好了。\n\nCloses #705"]));
    r.site.hub_set(|h| {
        h.issues = [(704, OPEN.to_string()), (705, OPEN.to_string())].into();
    });
    let job = r.open_with(
        &table,
        Brief {
            issue: Some(704),
            ..Brief::default()
        },
    );
    r.merge(job);
    assert_eq!(r.entries(), 2, "方向、實作各一輪，沒有重交");
    for n in 0..2 {
        let asked = r.asked(n);
        assert!(
            asked.contains("對應的 GitHub 工作單：#704，合併後由程式關掉"),
            "{asked}"
        );
    }
    let lines = Reader::open(&r.db).unwrap().lines_shown(&[job]).unwrap();
    let want = lines[&job].iter().find(|l| l.name == "want").unwrap();
    assert_eq!(want.value, format!("\"{WANT}（合併後關 #704）\""));

    let body = &r.prs()[0].1;
    let (ours, ai) = body.split_once(SEPARATOR).unwrap();
    assert!(
        ours.ends_with(CLOSING_704.trim_end()) || ours.ends_with(CLOSING_704),
        "{body}"
    );
    assert!(ai.contains("`Closes #705`"), "{body}");
    let issues = r.site.hub_state().issues;
    assert_eq!(
        (issues[&704].as_str(), issues[&705].as_str()),
        (CLOSED, OPEN)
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
    s.hub_set(|h| h.issues = [(704, OPEN.to_string()), (703, CLOSED.to_string())].into());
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
        (704, false, CLOSING_704),
        (703, false, "- 對應的工作單 #703 已經關了\n"),
        (1, false, "- 寫的工作單 #1 是一張 PR，合併後不會動它\n"),
        (999, false, "- 找不到工作單 #999，合併後沒有單可以關\n"),
        (704, true, CLOSING_704),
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
        ("704", given(704, None)),
        ("#704", given(704, None)),
        ("https://github.com/o/r/issues/704", given(704, Some("o/r"))),
        (
            "https://github.com/o/r/issues/704#issuecomment-1",
            given(704, Some("o/r")),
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
        ("補掉 #704 說的漏洞", vec![704]),
        ("修#704、#705，還有 #704", vec![704, 705]),
        ("見https://github.com/O/Shop/issues/12。", vec![12]),
        ("別的專案 https://github.com/o/other/issues/12", vec![]),
        ("https://github.com/o/shop/pull/12", vec![]),
        ("o/r#7 abc#7 a_#7 #0 #1a73e8 #", vec![]),
    ] {
        assert_eq!(mentioned(text, Some("o/shop")), want, "{text}");
    }
    assert_eq!(name_it("補掉 #704 的漏洞", 704), "補掉 #704 的漏洞");
    assert_eq!(
        name_it("像 #7041 那樣", 704),
        "像 #7041 那樣（合併後關 #704）"
    );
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
    let cases: [(&str, &str, &str, &[&str], &str); 11] = [
        (
            FIX,
            "shop",
            "修 #704",
            &[],
            "沒有開：文字裡提到 #704。合併後要自動關掉它，加 --issue 704；只是提到，加 --no-issue",
        ),
        (
            FIX,
            "shop",
            "修",
            &["--purpose", "補掉 #704 說的漏洞"],
            "加 --issue 704；",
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
        (FIX, "nobody", "修 #704", &[], "加 --issue 704；"),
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
    let cases: [(Open, Option<i64>); 8] = [
        ((FIX, "shop", "修 #704", &["--issue", "704"]), Some(704)),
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
        ((FIX, "shop", "修 #704", &["--no-issue"]), None),
        ((FIX, "local", "修 #704", &[]), None),
        (
            (NO_PR, "shop", "談 #704", &["--given", "extra=false"]),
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
