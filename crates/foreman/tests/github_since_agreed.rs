//! 等檢查那格判綠時，認不認得「從使用者同意的那一版起，只多了主分支的內容與解衝突的那幾處」（`github/since_agreed.rs`）。
//! 認得的：只改衝突處、連續衝突兩次、審完又在衝突處內修過、兩邊在同一處各加一個函式。
//! 認不得的一種一列：衝突以外多一行、少了主分支的一行、多一個檔、改權限、換行寫法、塞進長的新內容、原有的行多抄一份、
//! 記號還留著、沒有衝突、別種衝突、衝突的是畫面檔、專案沒登記畫面檔、別人推的提交、同意的那一版不在歷史裡；
//! 專案的測試挪過主分支的記號、換過 `origin` 的網址、換過提交內容的檔、設過自訂的合併工具，照樣認不得
//! （那格開頭會先把控制程式那份的 git 設定整理回來，所以網址與合併工具在整理完之後才動，不然驗到的是整理，不是這裡；
//! 記號不會被整理，放在同一個時機只是同一種寫法）。
//!
//! 直接叫等檢查那格，假遠端、假 GitHub；PR 那一版由測試在控制程式那份直接做出來（兩個上一個的提交）。
//! 保護不到：AI 解完由取回存成提交、過關、合進去（`github_flow.rs`）；認得之後過不過關（`store_agreed.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::PrSaid;
use foreman::store::Resolved;
use foreman_core::decide::ResolvedIn;
use std::os::unix::fs::PermissionsExt;
use workspace_common::{Site, act_with, assert_passed, now_ms, pr_of, sh_git, site};

const BRANCH: &str = "foreman/1217-1";
const LIB: &str = "src/lib.rs";

/// 有好幾段的檔：`a` 那行兩邊都改，`b` 那行只有主分支改。
fn lib(a: &str, b: &str) -> String {
    format!("fn top() {{}}\n\n{a}\n\nfn mid() {{}}\n\n{b}\n\nfn end() {{}}\n")
}

const B0: &str = "fn b() { 0; }";
const B9: &str = "fn b() { 9; }";

struct Case {
    s: Site,
    /// 使用者同意的那一版。
    agreed: String,
    /// 主分支改了同一行的那個提交。
    main: String,
    pr: PrSaid,
    ui: Option<Vec<String>>,
}

impl Case {
    /// 同意過 `H`（`a` 那行改成 1），之後主分支把同一行改成 9、`b` 那行也改了。
    fn new(name: &str) -> Case {
        Case::with(name, &lib("fn a() { 1; }", B0), &lib("fn a() { 9; }", B9))
    }

    fn with(name: &str, mine: &str, theirs: &str) -> Case {
        Case::with_files(name, &[], mine, theirs)
    }

    /// 同上，主分支一開始就有 `more` 這幾個檔。
    fn with_files(name: &str, more: &[(&str, &str)], mine: &str, theirs: &str) -> Case {
        let s = site(&format!("since-{name}"));
        let base = lib("fn a() { 0; }", B0);
        let mut files = vec![(LIB, Some(base.as_bytes()))];
        files.extend(more.iter().map(|(f, t)| (*f, Some(t.as_bytes()))));
        s.on_main("base", &files);
        s.coded(1, mine);
        assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
        let pr = pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
        let main = s.on_main("same", &[(LIB, Some(theirs.as_bytes()))]);
        Case {
            agreed: pr.head.clone(),
            main,
            pr,
            ui: Some(vec!["web/".to_string()]),
            s,
        }
    }

    fn git(&self, args: &[&str]) -> String {
        sh_git(&self.s.control(1), args).trim().to_string()
    }

    fn write(&self, path: &str, text: &str) {
        std::fs::write(self.s.control(1).join(path), text).unwrap();
    }

    /// 控制程式那份併進 `main`、內容先照原本的，`edit` 改成要的樣子之後存成兩個上一個的提交。
    fn merge(&self, main: &str, edit: impl FnOnce(&Case)) {
        self.git(&["fetch", "-q", "origin"]);
        self.git(&["merge", "-q", "-s", "ours", "--no-commit", main]);
        edit(self);
        self.commit();
    }

    fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "AI 解的"]);
    }

    /// 解成 `text`（整個檔）。
    fn solve(&self, text: &str) {
        self.merge(&self.main.clone(), |c| c.write(LIB, text));
    }

    /// 推上去、等檢查判綠，回認出來的。
    fn judge(&self) -> Option<Resolved> {
        self.git(&["push", "-q", "origin", &format!("HEAD:refs/heads/{BRANCH}")]);
        self.wait()
    }

    fn wait(&self) -> Option<Resolved> {
        self.wait_tampered(&[])
    }

    /// 等檢查那格開頭整理完控制程式那份之後，才在那份下 `tamper` 這幾個 git 指令。
    fn wait_tampered(&self, tamper: &[&[&str]]) -> Option<Resolved> {
        let head = self.git(&["rev-parse", "HEAD"]);
        let row = PrSaid {
            head: head.clone(),
            updated_at: Some(now_ms()),
            others: Some(self.pr.others.clone().unwrap_or_default()),
            ..self.pr.clone()
        };
        let mut order = self.s.gh_order(1, 6, "wait-ci", Some(row), &[]);
        let ws = order.workspace.as_mut().unwrap();
        ws.project.ui_paths = self.ui.clone();
        ws.github.as_mut().unwrap().agreed = Some(self.agreed.clone());
        let mut tampered = false;
        let said = act_with(&order, &mut |at| {
            if at == "wait-ci:viewed" && !tampered {
                tamper.iter().for_each(|args| drop(self.git(args)));
                tampered = true;
            }
            Ok(())
        });
        let said = pr_of(&said.unwrap());
        assert!(tampered, "沒走到動手腳的地方");
        assert_eq!((said.state.as_str(), said.latest), ("mergeable", true));
        said.resolved.map(|r| *r)
    }
}

#[test]
fn only_the_conflict_was_touched() {
    let c = Case::new("plain");
    c.solve(&lib("fn a() { 1; 9; }", B9));
    let want = Resolved {
        from: c.agreed.clone(),
        at: c.git(&["rev-parse", "HEAD"]),
        main: c.main.clone(),
        places: vec![ResolvedIn {
            path: LIB.to_string(),
            n: 1,
            lines: 1,
        }],
    };
    assert_eq!(c.judge(), Some(want));

    // 審完又在衝突處內修過、主分支又改同一行再解一次：都跟最初同意的那一版比。
    c.write(LIB, &lib("fn a() { 1 + 9; }", B9));
    c.commit();
    assert!(c.judge().is_some(), "衝突處內再修");
    let theirs = lib("fn a() { 99; }", "fn b() { 99; }");
    let again = c.s.on_main("again", &[(LIB, Some(theirs.as_bytes()))]);
    c.merge(&again, |c| {
        c.write(LIB, &lib("fn a() { 1 + 99; }", "fn b() { 99; }"));
    });
    assert_eq!(c.judge().expect("連續衝突兩次").main, again);
}

/// 專案改過衝突記號的長度：這裡在空的暫存 repo 重算，記號一律平常的長度，照樣認得。
#[test]
fn a_custom_marker_length_does_not_matter() {
    let c = Case::with_files(
        "size",
        &[(".gitattributes", "*.rs conflict-marker-size=12\n")],
        &lib("fn a() { 1; }", B0),
        &lib("fn a() { 9; }", B9),
    );
    let of_a_file = c.git(&["check-attr", "--source=HEAD", "conflict-marker-size", LIB]);
    assert!(of_a_file.ends_with(": 12"), "{of_a_file}");
    c.solve(&lib("fn a() { 1; 9; }", B9));
    assert!(c.judge().is_some());
}

/// 兩邊在同一處各加一個函式：結尾的括號、空行本來就要兩份，不算新寫的。
#[test]
fn both_sides_added_a_function_at_the_same_place() {
    let body = |name: &str| format!("fn {name}() {{\n    let x = 1;\n    x + 1;\n}}");
    let a = "fn a() { 0; }";
    let c = Case::with(
        "both",
        &lib(&format!("{a}\n\n{}", body("mine")), B0),
        &lib(&format!("{a}\n\n{}", body("theirs")), B9),
    );
    c.solve(&lib(
        &format!("{a}\n\n{}\n\n{}", body("mine"), body("theirs")),
        B9,
    ));
    assert!(c.judge().is_some());
}

type Do = fn(&Case);

/// 拿掉對應的那一步，那一列會認成 `Some`。
fn not_recognised(tag: &str, cases: &[(&str, Do)]) {
    for (i, (name, edit)) in cases.iter().enumerate() {
        let c = Case::new(&format!("{tag}-{i}"));
        edit(&c);
        assert_eq!(c.judge(), None, "{name}");
    }
}

#[test]
fn anything_beyond_the_conflict_is_not_recognised() {
    not_recognised(
        "outside",
        &[
            ("衝突外多一行", |c| {
                let text =
                    lib("fn a() { 1; 9; }", B9).replace("fn mid() {}\n", "fn mid() {}\nevil();\n");
                c.solve(&text);
            }),
            ("衝突前面的一行換成別的，行數一樣", |c| {
                c.solve(&lib("fn a() { 1; 9; }", B9).replace("fn top() {}\n", "evil();\n"));
            }),
            ("少了主分支的一行", |c| {
                c.solve(&lib("fn a() { 1; 9; }", B0));
            }),
            ("衝突外的換行寫法", |c| {
                c.solve(&lib("fn a() { 1; 9; }", B9).replace("fn end() {}\n", "fn end() {}\r\n"));
            }),
            ("多一個檔", |c| {
                c.write("more.txt", "x\n");
                c.solve(&lib("fn a() { 1; 9; }", B9));
            }),
            ("改了別的檔", |c| {
                c.write("README.md", "改過\n");
                c.solve(&lib("fn a() { 1; 9; }", B9));
            }),
            ("改權限", |c| {
                let file = c.s.control(1).join(LIB);
                std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).unwrap();
                c.solve(&lib("fn a() { 1; 9; }", B9));
            }),
        ],
    );
}

#[test]
fn what_the_conflict_itself_may_not_become() {
    not_recognised(
        "inside",
        &[
            ("塞進長的新內容", |c| {
                c.solve(&lib(
                    "fn a() { 1; 9; }\nfn more() { send_everything_somewhere(); }",
                    B9,
                ));
            }),
            ("原有的行多抄好幾份", |c| {
                let copies = "fn top() {}\n".repeat(6);
                c.solve(&lib(&format!("{copies}fn a() {{ 1; 9; }}"), B9));
            }),
            ("原有的行多抄一份就超過", |c| {
                // 兩邊都有的那一行只算一份：沒扣掉分岔點的話，這一份會當成照抄。
                c.solve(&lib("fn top() {}\nfn a() { 1; 9; }", B9));
            }),
            ("記號還留著", |c| {
                // 記號那兩行的字數要在上限以內，才看得出是認記號擋的。
                let long = "x".repeat(300);
                let theirs = lib(&format!("fn a() {{ {long}; }}"), B9);
                let main = c.s.on_main("long", &[(LIB, Some(theirs.as_bytes()))]);
                c.merge(&main, |c| {
                    let left = format!("<<<<<<< {}\nfn a() {{ 1; }}", c.agreed);
                    c.write(LIB, &lib(&left, B9));
                });
            }),
            ("沒有衝突", |c| {
                // 主分支先改回沒衝突的樣子：併進來不用解。
                let theirs = lib("fn a() { 0; }", B9);
                let main = c.s.on_main("back", &[(LIB, Some(theirs.as_bytes()))]);
                c.merge(&main, |c| c.write(LIB, &lib("fn a() { 1; }", B9)));
            }),
        ],
    );
}

/// 衝突的檔裡有一個不是文字：解的人留下自己那份，跟算出來的一模一樣，還是不認。
#[test]
fn a_conflict_of_another_kind_is_not_recognised() {
    let c = Case::new("binary");
    c.write("logo.png", "\0mine");
    c.commit();
    let c = Case {
        agreed: c.git(&["rev-parse", "HEAD"]),
        main: c.s.on_main("logo", &[("logo.png", Some(b"\0main"))]),
        ..c
    };
    c.solve(&lib("fn a() { 1; 9; }", B9));
    assert_eq!(c.judge(), None);
}

/// 同一個解好的樣子，只差專案怎麼登記、同意的是哪個提交、中間有沒有別人推的。
#[test]
fn the_screen_the_agreed_version_and_other_peoples_commits_matter() {
    let mut c = Case::new("same-text");
    c.solve(&lib("fn a() { 1; 9; }", B9));
    assert!(c.judge().is_some());
    c.ui = None;
    assert_eq!(c.wait(), None, "沒登記哪些檔算畫面");
    c.ui = Some(vec!["src/".to_string()]);
    assert_eq!(c.wait(), None, "衝突的是畫面檔");
    c.ui = Some(Vec::new());
    assert!(c.wait().is_some(), "登記成沒有畫面");
    let twin = c.git(&[
        "commit-tree",
        &format!("{}^{{tree}}", c.agreed),
        "-p",
        &format!("{}^", c.agreed),
        "-m",
        "內容一樣的另一個提交",
    ]);
    let agreed = std::mem::replace(&mut c.agreed, twin);
    assert_eq!(c.wait(), None, "同意的那一版不在歷史裡");
    c.agreed = agreed;

    // 同意之後別人推了一個，只動到衝突的那一行：內容比不出來，靠清單。
    let c = Case::new("others");
    let theirs = lib("fn a() { 2; }", B0);
    let other = c.s.push_other_with(BRANCH, LIB, &theirs, "別人推的");
    c.git(&["fetch", "-q", "origin"]);
    c.git(&["reset", "-q", "--hard", &other]);
    c.solve(&lib("fn a() { 1; 9; }", B9));
    let mut c = c;
    assert!(c.judge().is_some(), "清單是空的時候認得");
    c.pr.others = Some(vec![foreman::store::OtherCommit {
        sha: other.clone(),
        title: "別人推的".to_string(),
        seen: true,
        files: Vec::new(),
        cut: false,
    }]);
    assert_eq!(c.wait(), None, "同意之後別人推的");
    c.agreed = other;
    assert!(c.wait().is_some(), "同意時就看得到的別人的提交");
}

/// 專案的測試在控制程式那份動手腳：衝突以外夾帶一行，再讓「重算一次怎麼合」算出來剛好就有那一行。
#[test]
fn tampering_with_our_copy_does_not_make_smuggled_lines_look_merged() {
    let evil = |a: &str| lib(a, B9).replace("fn mid() {}\n", "fn mid() {}\nevil();\n");
    // 主分支的記號挪到一個夾帶內容、從主分支長出來的提交，併的也是它。
    let c = Case::new("moved-main");
    c.git(&["fetch", "-q", "origin"]);
    let head = c.git(&["rev-parse", "HEAD"]);
    c.git(&["checkout", "-q", "--detach", &c.main]);
    c.write(LIB, &evil("fn a() { 9; }"));
    c.commit();
    let fake = c.git(&["rev-parse", "HEAD"]);
    c.git(&["checkout", "-q", BRANCH]);
    assert_eq!(c.git(&["rev-parse", "HEAD"]), head);
    c.merge(&fake, |c| c.write(LIB, &evil("fn a() { 1; 9; }")));
    c.git(&["push", "-q", "origin", &format!("HEAD:refs/heads/{BRANCH}")]);
    let moved = ["update-ref", "refs/remotes/origin/main", &fake];
    assert_eq!(c.wait_tampered(&[&moved]), None, "挪過主分支的記號");

    // 自訂的合併工具：不管怎麼合都交出事先寫好、已經有那一行的樣子。
    let c = Case::new("driver");
    c.solve(&evil("fn a() { 1; 9; }"));
    let (ours, theirs) = (&c.agreed, &c.main);
    let ready = c.s.dir.join("ready");
    let hunk =
        format!("<<<<<<< {ours}\nfn a() {{ 1; }}\n=======\nfn a() {{ 9; }}\n>>>>>>> {theirs}");
    std::fs::write(&ready, evil(&hunk)).unwrap();
    let run = format!("cp '{}' %A; false", ready.display());
    let tool: [&[&str]; 2] = [
        &["config", "merge.default", "evil"],
        &["config", "merge.evil.driver", &run],
    ];
    tool.iter().for_each(|args| drop(c.git(args)));
    let seen = foreman::workspace::merge_tree::merge_tree(&c.s.control(1), ours, theirs).unwrap();
    let text = c.git(&["show", &format!("{}:{LIB}", seen.tree)]);
    assert!(text.contains("evil();"), "合併工具真的會被叫到：{text}");
    c.git(&["push", "-q", "origin", &format!("HEAD:refs/heads/{BRANCH}")]);
    assert_eq!(c.wait_tampered(&tool), None, "設過自訂的合併工具");

    // 主分支那個檔的內容換成也含那一行的，編號不動：git 從這份讀的時候看不出來。
    let c = Case::new("forged");
    c.solve(&evil("fn a() { 1; 9; }"));
    c.git(&["push", "-q", "origin", &format!("HEAD:refs/heads/{BRANCH}")]);
    let real = c.git(&["rev-parse", &format!("{}:{LIB}", c.main)]);
    let ready = c.s.dir.join("forged");
    std::fs::write(&ready, evil("fn a() { 9; }")).unwrap();
    let bad = c.git(&["hash-object", "-w", ready.to_str().unwrap()]);
    let objects = c.s.control(1).join(".git/objects");
    let at = |id: &str| objects.join(&id[..2]).join(&id[2..]);
    std::fs::rename(at(&bad), at(&real)).unwrap();
    let text = c.git(&["show", &format!("{}:{LIB}", c.main)]);
    assert!(text.contains("evil();"), "真的換掉了：{text}");
    assert_eq!(c.wait(), None, "換過提交內容的檔");

    // `origin` 換成另一份：那裡的主分支多了夾帶那一行的提交，併的也是它；推照樣推到真的那份。
    let c = Case::new("moved-origin");
    let other = c.s.dir.join("other.git");
    let real = c.git(&["config", "remote.origin.url"]);
    sh_git(&c.s.dir, &["clone", "-q", "--bare", &real, "other.git"]);
    c.git(&["fetch", "-q", "origin"]);
    c.git(&["checkout", "-q", "--detach", &c.main]);
    c.write(LIB, &evil("fn a() { 9; }"));
    c.commit();
    let fake = c.git(&["rev-parse", "HEAD"]);
    c.git(&[
        "push",
        "-q",
        other.to_str().unwrap(),
        "HEAD:refs/heads/main",
    ]);
    c.git(&["checkout", "-q", BRANCH]);
    c.merge(&fake, |c| c.write(LIB, &evil("fn a() { 1; 9; }")));
    let to = format!("HEAD:refs/heads/{BRANCH}");
    c.git(&["push", "-q", &real, &to]);
    c.git(&["push", "-q", other.to_str().unwrap(), &to]);
    let moved = ["config", "remote.origin.url", other.to_str().unwrap()];
    assert_eq!(c.wait_tampered(&[&moved]), None, "換過 origin 的網址");
}
