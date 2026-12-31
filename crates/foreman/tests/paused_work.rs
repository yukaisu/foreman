//! 暫停後做到一半的程式抓得回去（`paused_work::read`）：照貼卡上那行，拿到的跟 AI 那份一模一樣；工作自己的分支、記號、兩份資料夾都沒被動到。
//!
//! 邊界：真的 git、真的資料夾（`workspace_common::site`），遠端是同一台機器上的空 repo；那一行真的交給 `sh` 跑。
//! 按〔暫停〕、拉回本週接著做、PR 還開著那條在 `tests/github_flow.rs`（`a_paused_job_can_be_fetched_and_still_goes_on`）。
//! 拿掉會紅的：內容沒變不重做、被忽略的不收、不動工作分支（含記號被換成指到分支）、照測試前的紀錄讀、三種「看起來沒改、其實有東西」。
//! 每支測試各排各的隊、時限放很寬（`look`）：正式那條全行程只有一條、只等 10 秒，電腦忙時幾十支一起排會等過頭。
//! 正式那條由 `the_real_queue_*` 守，等過頭時說的話由 `waiting_too_long_*` 守。
//! 保護不到：讀到一半才卡住、到 10 秒被砍（這裡只驗時間已經過了就不叫 git；砍的那段由 `tests/backup_work.rs` 的 `a_deadline_*` 守）、換掉記號那一刻被砍。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{PrSaid, ProgramOutcome};
use foreman::engine::program::workspace::rerun_mark;
use foreman::paused_work::{ONE, PausedWork, Queue, Ready, read, read_in};
use foreman::store::JobId;
use foreman::workspace::MAX_FILE_BYTES;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use workspace_common::{Site, act_with, fingerprint, pr_of, sh_git, site};

const MARK: &str = "refs/foreman/paused-work";

/// 自己一條、等很久的隊。
fn roomy() -> Queue {
    Queue::new(Duration::from_secs(600))
}

fn look(s: &Site, job: JobId) -> Option<PausedWork> {
    read_in(&roomy(), &s.places, job, &s.project(), false)
}

fn ready(s: &Site, job: JobId) -> Ready {
    ready_in(&roomy(), s, job)
}

fn ready_in(queue: &Queue, s: &Site, job: JobId) -> Ready {
    match read_in(queue, &s.places, job, &s.project(), false) {
        Some(PausedWork::Ready(r)) => *r,
        other => panic!("該抓得回去：{other:?}"),
    }
}

fn unknown(s: &Site, job: JobId) -> (String, PathBuf) {
    match look(s, job) {
        Some(PausedWork::Unknown { why, at }) => (why, at),
        other => panic!("該說看不出來：{other:?}"),
    }
}

/// 照貼一行；回過不過。
fn paste(line: &str) -> bool {
    let out = Command::new("sh")
        .args(["-c", line])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    out.status.success()
}

fn write(dir: &Path, name: &str, text: &str) {
    let at = dir.join(name);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

fn at(dir: &Path, rev: &str) -> String {
    sh_git(dir, &["rev-parse", rev]).trim().to_string()
}

fn show(dir: &Path, rev: &str, file: &str) -> String {
    sh_git(dir, &["cat-file", "-p", &format!("{rev}:{file}")])
}

fn files(dir: &Path, rev: &str) -> Vec<String> {
    let list = sh_git(dir, &["ls-tree", "-r", "--name-only", rev]);
    list.lines().map(str::to_string).collect()
}

/// 除了給人抓的那個記號，控制程式那份的全部記號、切在哪、清單與檔。
fn untouched(s: &Site, job: JobId) -> (String, String, BTreeMap<String, String>) {
    let control = s.control(job);
    let refs = sh_git(&control, &["for-each-ref"]);
    let refs: Vec<&str> = refs.lines().filter(|l| !l.ends_with(MARK)).collect();
    let mut all = fingerprint(&control);
    all.retain(|p, _| !p.starts_with(".git/") || p == ".git/index" || p == ".git/HEAD");
    all.extend((fingerprint(&s.ai(job)).into_iter()).map(|(p, v)| (format!("AI {p}"), v)));
    (refs.join("\n"), at(&control, "HEAD"), all)
}

/// 改檔、新檔、刪檔都帶到，被忽略的不帶；什麼都沒被動到，暫存 repo 不留著。
#[test]
fn half_done_work_comes_back_exactly() {
    let s = site("paused-half");
    s.opened(1);
    let ai = s.ai(1);
    write(&ai, "src/lib.rs", "pub fn a() { 一半 }\n");
    write(&ai, "src/新的.rs", "新\n");
    write(&ai, "target/big.o", "編譯結果\n");
    std::fs::remove_file(ai.join("README.md")).unwrap();
    let before = untouched(&s, 1);

    let r = ready(&s, 1);
    assert_eq!(untouched(&s, 1), before);
    assert_eq!((r.unpushed, r.unsaved, r.on_github), (Some(1), true, true));
    assert_eq!(r.branch, "foreman/1217-1");
    assert!(paste(&r.fetch), "{}", r.fetch);

    let b = &r.branch;
    let want = [".gitignore", "run.sh", "src/lib.rs", "src/新的.rs"];
    let got = sh_git(&s.user, &["ls-tree", "-r", "-z", "--name-only", b]);
    let got: Vec<&str> = got.split_terminator('\0').collect();
    assert_eq!(got, want);
    for f in want {
        let there = std::fs::read_to_string(ai.join(f)).unwrap();
        assert_eq!(show(&s.user, b, f), there, "{f}");
    }
    assert_eq!(at(&s.user, &format!("{b}^")), at(&s.control(1), "HEAD"));
    let who = sh_git(&s.user, &["log", "-1", "--format=%an <%ae>", b]);
    assert_eq!(who.trim(), "使用者 <me@example.com>");
    let beside: Vec<_> = std::fs::read_dir(&s.places.repos).unwrap().collect();
    assert_eq!(beside.len(), 1, "暫存 repo 沒刪：{beside:?}");
}

/// 沒開好分支的什麼都不給；開好、還沒動手的給分支本身。
#[test]
fn nothing_is_shown_before_there_is_a_branch() {
    let s = site("paused-early");
    assert_eq!(look(&s, 1), None);
    s.act(1, 1, "open-workspace");
    assert_eq!(look(&s, 1), None);
    assert_eq!(read_in(&roomy(), &s.places, 1, &s.project(), true), None);
    s.act(1, 2, "open-branch");
    let stopping = read_in(&roomy(), &s.places, 1, &s.project(), true);
    assert_eq!(stopping, Some(PausedWork::Stopping));
    let r = ready(&s, 1);
    assert_eq!((r.unpushed, r.unsaved), (Some(0), false));
    assert!(paste(&r.fetch));
    assert_eq!(at(&s.user, &r.branch), at(&s.control(1), "HEAD"));
}

/// 內容沒變：同一行再跑一次會過。又做過再暫停：同名的被拒、你改的還在，換個名字抓得到、推得回原本那條。
#[test]
fn fetching_again_never_loses_what_you_changed() {
    let s = site("paused-again");
    s.coded(1, "pub fn a() { 1 }\n");
    s.push(1);
    write(&s.ai(1), "src/lib.rs", "pub fn a() { 2 }\n");
    let first = ready(&s, 1);
    assert!(paste(&first.fetch));
    // 上次那個換成昨天存的（內容、上一個提交都一樣）：重做的話編號會不同。
    let control = s.control(1);
    let (tree, on) = (format!("{MARK}^{{tree}}"), format!("{MARK}^"));
    let made = ["commit-tree", &tree, "-p", &on, "-m", "昨天存的"];
    let mark = sh_git(&control, &made).trim().to_string();
    sh_git(&control, &["update-ref", MARK, &mark]);
    sh_git(
        &s.user,
        &["update-ref", "-d", &format!("refs/heads/{}", first.branch)],
    );
    assert!(paste(&first.fetch));
    assert_eq!(ready(&s, 1), first);
    assert_eq!(at(&control, MARK), mark, "沒變就不能重做");
    assert!(paste(&first.fetch));

    // 你在自己那邊接著改；這件又被拉回去做了一點、再暫停。
    let b = &first.branch;
    sh_git(&s.user, &["checkout", "-q", b]);
    write(&s.user, "mine.txt", "我改的\n");
    sh_git(&s.user, &["add", "-A"]);
    sh_git(&s.user, &["commit", "-q", "-m", "我的"]);
    let mine = at(&s.user, "HEAD");
    write(&s.ai(1), "src/lib.rs", "pub fn a() { 3 }\n");
    let second = ready(&s, 1);
    assert_eq!(second.unpushed, Some(1));
    assert!(!paste(&second.fetch), "同名的要被拒");
    assert_eq!(at(&s.user, b), mine);
    assert!(paste(&format!("{}-2", second.fetch)));
    let new = format!("{b}-2");
    assert_eq!(show(&s.user, &new, "src/lib.rs"), "pub fn a() { 3 }\n");
    sh_git(&s.user, &["push", "-q", "origin", &format!("{new}:{b}")]);
    assert_eq!(s.remote_branch(b), Some(at(&s.user, &new)));
}

/// 沒推的有幾個：一個都沒推、推了一部分、全推了；沒有遠端的不算。
#[test]
fn unpushed_commits_are_counted() {
    let s = site("paused-count");
    s.coded(1, "pub fn a() { 1 }\n");
    assert_eq!(ready(&s, 1).unpushed, Some(1));
    s.push(1);
    let r = ready(&s, 1);
    assert_eq!((r.unpushed, r.unsaved), (Some(0), false));
    write(&s.ai(1), "src/lib.rs", "pub fn a() { 2 }\n");
    s.act(1, 4, "collect-changes");
    write(&s.ai(1), "src/lib.rs", "pub fn a() { 3 }\n");
    let r = ready(&s, 1);
    assert_eq!((r.unpushed, r.unsaved), (Some(2), true));

    let mut local = s.project();
    local.remote = None;
    let Some(PausedWork::Ready(r)) = read_in(&roomy(), &s.places, 1, &local, false) else {
        panic!("沒有遠端也抓得回去");
    };
    assert_eq!((r.unpushed, r.on_github), (None, false));
}

/// 專案的測試跑到一半被停：給的是測試之前那一版，不說推了沒；之後又換過「上次取回到哪」就不猜。
#[test]
fn what_tests_did_to_the_branch_is_not_handed_over() {
    let s = site("paused-tests");
    let good = s.coded(1, "pub fn a() { 1 }\n");
    let control = s.control(1);
    rerun_mark::write(&control, Some("main")).unwrap();
    write(&control, "junk.txt", "測試存的\n");
    sh_git(&control, &["add", "-A"]);
    sh_git(&control, &["commit", "-q", "-m", "測試多存的"]);
    let r = ready(&s, 1);
    assert_eq!((r.unpushed, r.on_github), (None, true));
    assert!(paste(&r.fetch));
    assert_eq!(at(&s.user, &r.branch), good);

    // 切到別條、把記號指到工作分支：不能順著寫過去。
    sh_git(&control, &["checkout", "-q", "-b", "elsewhere"]);
    let work = format!("refs/heads/{}", r.branch);
    sh_git(&control, &["symbolic-ref", MARK, &work]);
    let before = untouched(&s, 1);
    write(&s.ai(1), "src/lib.rs", "pub fn a() { 2 }\n");
    assert_eq!(ready(&s, 1).branch, "foreman/1217-1");
    assert_eq!(untouched(&s, 1).0, before.0);
    assert_eq!(show(&control, MARK, "src/lib.rs"), "pub fn a() { 2 }\n");
    assert!(!files(&control, MARK).contains(&"junk.txt".to_string()));

    sh_git(&control, &["update-ref", "refs/foreman/ai-head", "HEAD"]);
    let (why, at) = unknown(&s, 1);
    assert!(why.contains("分不出哪一版"), "{why}");
    assert_eq!(at, control);
    std::fs::write(rerun_mark::note_of(&control), "亂字").unwrap();
    assert!(unknown(&s, 1).0.contains("讀不懂"));
}

/// 衝突交給 AI 之後：還沒動手、解到一半、解成全選這件的寫法，都帶著「併過主分支」，並說得出哪幾個檔沒解完。
#[test]
fn an_unfinished_merge_is_said() {
    let s = site("paused-merge");
    let head = s.coded(1, "pub fn a() { 這件 }\n");
    let main = s.on_main(
        "x",
        &[("src/lib.rs", Some("pub fn a() { 主 }\n".as_bytes()))],
    );
    let control = s.control(1);
    sh_git(&control, &["fetch", "-q", "origin", "main"]);
    let merged = foreman::workspace::merge_tree::merge_tree(&control, &head, &main).unwrap();
    // 跟 `github/merge.rs` 的 `conflict` 交給 AI 時一樣。
    for (name, id) in [("merging", &main), ("ai-tree", &merged.tree)] {
        sh_git(
            &control,
            &["update-ref", &format!("refs/foreman/{name}"), id],
        );
    }
    let both = show(&control, &merged.tree, "src/lib.rs");
    assert!(both.contains("<<<<<<< "));
    for (now, left) in [
        (both.as_str(), vec!["src/lib.rs"]),
        ("pub fn a() { 兩邊 }\n>>>>>>> x\n", vec!["src/lib.rs"]),
        ("pub fn a() { 兩邊 }\n", vec![]),
        // 全選這件的寫法。
        ("pub fn a() { 這件 }\n", vec![]),
    ] {
        write(&s.ai(1), "src/lib.rs", now);
        let r = ready(&s, 1);
        assert_eq!(
            (r.unsolved, r.unsaved),
            (left.iter().map(ToString::to_string).collect(), true),
            "{now}"
        );
        assert_eq!(show(&control, MARK, "src/lib.rs"), now);
        let on = sh_git(&control, &["log", "-1", "--format=%P", MARK]);
        assert_eq!(on.trim(), format!("{head} {main}"), "{now}");
        assert_eq!(r.unpushed, Some(2), "主分支的那個不算");
    }
}

/// 開好 PR；這件改了 `src/lib.rs`。
fn opened(name: &str) -> (Site, PrSaid) {
    let s = site(name);
    s.coded(1, "pub fn a() { 這件 }\n");
    s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[]));
    let pr = pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
    (s, pr)
}

/// 等檢查那格碰到衝突、交給 AI；做到名字是 `stop` 的小步驟就被停。
fn wait_ci(s: &Site, pr: &PrSaid, stop: &str) -> Result<ProgramOutcome, String> {
    let order = s.gh_order(1, 6, "wait-ci", Some(pr.clone()), &[]);
    act_with(&order, &mut |m| match m {
        m if m == stop => Err("被停".into()),
        _ => Ok(()),
    })
}

/// 換檔換到一半被停、或換不了：主分支的改動不一定在 AI 那份，給分支本身。說併過的話，你再併時 git 說早就併過，主分支的改動就不見。
/// 別人推過 PR 時也一樣：AI 那份還是更舊的一版，帶出去會把別人的改動倒退。接著做就照平常交過去。
#[test]
fn files_half_swapped_are_not_taken() {
    for others in [false, true] {
        for stop in ["merge:placing", "merge:placed", "換不了"] {
            let (s, pr) = opened(&format!("paused-swap-{others}-{stop}"));
            if others {
                s.push_other_with("foreman/1217-1", "README.md", "別人寫的\n", "別人");
            }
            let main = s.on_main(
                "x",
                &[
                    ("src/lib.rs", Some("pub fn a() { 主 }\n".as_bytes())),
                    ("n.txt", Some("主分支新加的\n".as_bytes())),
                ],
            );
            let away = s.dir.join("away");
            if stop == "換不了" {
                std::fs::rename(s.ai(1), &away).unwrap();
            }
            wait_ci(&s, &pr, stop).unwrap_err();
            if stop == "換不了" {
                let _ = std::fs::remove_dir_all(s.ai(1));
                std::fs::rename(&away, s.ai(1)).unwrap();
            }
            let case = format!("{stop}、別人推過 {others}");
            let control = s.control(1);
            let r = ready(&s, 1);
            assert_eq!((r.unsaved, r.unsolved), (false, vec![]), "{case}");
            assert_eq!(at(&control, MARK), at(&control, "HEAD"), "{case}");

            // 重來時先退回去，退到一半又被停也一樣。
            wait_ci(&s, &pr, "wait-ci:undo-ai").unwrap_err();
            assert!(!ready(&s, 1).unsaved, "{case}");
            wait_ci(&s, &pr, "").unwrap();
            assert_eq!(ready(&s, 1).unsolved, ["src/lib.rs"], "{case}");
            assert_eq!(at(&control, &format!("{MARK}^2")), main, "{case}");
            assert!(files(&control, MARK).contains(&"n.txt".to_string()));
        }
    }
}

/// 整個交完、結果沒送回去就被停，重來退回到一半又被停：AI 那份已經退回沒有主分支改動的樣子，不能說併過。
#[test]
fn a_handover_being_undone_is_not_a_merge() {
    let (s, pr) = opened("paused-undo");
    let theirs = "pub fn a() { 主 }\n".as_bytes();
    s.on_main("x", &[("src/lib.rs", Some(theirs))]);
    wait_ci(&s, &pr, "merge:conflict").unwrap_err();
    assert_eq!(ready(&s, 1).unsolved, ["src/lib.rs"]);
    wait_ci(&s, &pr, "wait-ci:undo-ai").unwrap_err();
    assert!(!ready(&s, 1).unsaved);
    assert_eq!(at(&s.control(1), MARK), pr.head);
}

/// 交過去之後，AI 動過的檔剛好都等於這件或合起來的內容：照樣是併過主分支，說得出哪幾個還沒解完。
#[test]
fn a_handed_merge_stays_one_whatever_the_ai_picks() {
    let ours = "pub fn a() { 這件 }\n";
    let both = ["run.sh", "src/lib.rs"];
    for (i, (put, gone, left)) in [
        (vec![("README.md", "說明\n")], "", &both[..]),
        (vec![], "n.txt", &both[..]),
        (vec![("src/lib.rs", ours)], "", &both[..1]),
        (
            vec![
                ("README.md", "說明\n"),
                ("src/lib.rs", ours),
                ("run.sh", "這件\n"),
            ],
            "",
            &[],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let s = site(&format!("paused-picks-{i}"));
        s.opened(1);
        write(&s.ai(1), "run.sh", "這件\n");
        write(&s.ai(1), "src/lib.rs", ours);
        s.act(1, 3, "collect-changes");
        s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[]));
        let pr = pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
        let main = s.on_main(
            "x",
            &[
                ("src/lib.rs", Some("pub fn a() { 主 }\n".as_bytes())),
                ("run.sh", Some("主\n".as_bytes())),
                ("README.md", None),
                ("n.txt", Some("主分支新加的\n".as_bytes())),
            ],
        );
        wait_ci(&s, &pr, "").unwrap();
        for (file, text) in put {
            write(&s.ai(1), file, text);
        }
        if !gone.is_empty() {
            std::fs::remove_file(s.ai(1).join(gone)).unwrap();
        }
        assert_eq!(ready(&s, 1).unsolved, left, "{i}");
        assert_eq!(at(&s.control(1), &format!("{MARK}^2")), main, "{i}");
    }
}

/// AI 那份之後換新過、又改了：記號還在，也不說併過，照平常帶。
#[test]
fn a_renewed_copy_is_not_a_merge() {
    let (s, pr) = opened("paused-renewed");
    s.on_main(
        "x",
        &[("src/lib.rs", Some("pub fn a() { 主 }\n".as_bytes()))],
    );
    wait_ci(&s, &pr, "").unwrap();
    let control = s.control(1);
    foreman::workspace::renew_ai(&control, &s.ai(1), "9", false, &mut |_| Ok(())).unwrap();
    assert!(!ready(&s, 1).unsaved);
    write(&s.ai(1), "src/lib.rs", "pub fn a() { 又改 }\n");
    let r = ready(&s, 1);
    assert_eq!((r.unsaved, r.unsolved), (true, vec![]));
    assert_eq!(parents(&s), at(&control, "HEAD"));
}

/// 別人推的提交改了合併規則：交給 AI 與打開卡都照 PR 那一版的規則算，認得出是併過；`README.md` 照新規則合好了，不列。
/// `ai-tree` 對不上時不說併過，帶出去的檔還有衝突記號要說。
#[test]
fn leftover_marks_are_said_even_when_the_rules_changed() {
    let s = site("paused-new-rules");
    s.opened(1);
    write(&s.ai(1), "README.md", "這件\n");
    write(&s.ai(1), "src/lib.rs", "pub fn a() { 這件 }\n");
    s.act(1, 3, "collect-changes");
    s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[]));
    let pr = pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
    let rule = "*.md merge=union\n";
    s.push_other_with("foreman/1217-1", ".gitattributes", rule, "規則");
    let main = s.on_main(
        "x",
        &[
            ("src/lib.rs", Some("pub fn a() { 主 }\n".as_bytes())),
            ("README.md", Some("主\n".as_bytes())),
            // 主分支的檔本來就寫著那種記號，不是沒解完。
            ("notes.txt", Some("<<<<<<< 例子\n".as_bytes())),
        ],
    );
    wait_ci(&s, &pr, "").unwrap();
    let control = s.control(1);
    let readme = std::fs::read_to_string(s.ai(1).join("README.md")).unwrap();
    assert_eq!(readme, "這件\n主\n");
    assert_eq!(ready(&s, 1).unsolved, ["src/lib.rs"]);
    assert_eq!(at(&control, &format!("{MARK}^2")), main);

    let head_tree = at(&control, "HEAD^{tree}");
    write(&s.ai(1), "README.md", "<<<<<<< 這件\n這件\n");
    let odd = foreman::workspace::snapshot(&control, &s.ai(1), &head_tree).unwrap();
    sh_git(&control, &["update-ref", "refs/foreman/ai-tree", &odd.tree]);
    write(&s.ai(1), "src/lib.rs", "pub fn a() { 兩邊 }\n");
    assert_eq!(ready(&s, 1).unsolved, ["README.md"]);
    assert_eq!(parents(&s), at(&control, "HEAD"));
}

/// 專案改過衝突記號的長度：照交給 AI 時這件那一版的設定找。主分支這次才帶來的設定不算，檔裡還是平常的長度。
#[test]
fn a_custom_marker_length_is_followed() {
    let rule = "*.rs conflict-marker-size=12\n";
    for ours in [true, false] {
        let s = site(&format!("paused-size-{ours}"));
        s.opened(1);
        if ours {
            write(&s.ai(1), ".gitattributes", rule);
        }
        write(&s.ai(1), "src/lib.rs", "pub fn a() { 這件 }\n");
        s.act(1, 3, "collect-changes");
        s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[]));
        let pr = pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
        let mut files = vec![("src/lib.rs", Some("pub fn a() { 主 }\n".as_bytes()))];
        if !ours {
            files.push((".gitattributes", Some(rule.as_bytes())));
        }
        s.on_main("x", &files);
        wait_ci(&s, &pr, "").unwrap();
        assert_eq!(ready(&s, 1).unsolved, ["src/lib.rs"], "{ours}");
        let example = if ours { 7 } else { 12 };
        let solved = format!("{} 例子\n", "<".repeat(example));
        write(&s.ai(1), "src/lib.rs", &solved);
        assert_eq!(ready(&s, 1).unsolved, Vec::<String>::new(), "{ours}");
    }
}

/// 衝突交給 AI（`github/merge.rs` 的 `conflict` 那樣）；回主分支那個提交與合起來的內容。
fn hand_over(s: &Site, main: &[(&str, Option<&[u8]>)]) -> (String, String) {
    let control = s.control(1);
    let head = at(&control, "HEAD");
    let main = s.on_main("x", main);
    sh_git(&control, &["fetch", "-q", "origin", "main"]);
    let tree = foreman::workspace::merge_tree::merge_tree(&control, &head, &main)
        .unwrap()
        .tree;
    for (name, id) in [("ai-head", &head), ("merging", &main), ("ai-tree", &tree)] {
        sh_git(
            &control,
            &["update-ref", &format!("refs/foreman/{name}"), id],
        );
    }
    (main, tree)
}

fn parents(s: &Site) -> String {
    sh_git(&s.control(1), &["log", "-1", "--format=%P", MARK])
        .trim()
        .to_string()
}

/// AI 解完，並把主分支刪掉的檔放回來：那個檔跟分支上一樣，不能當成檔還沒換完。
#[test]
fn a_file_the_ai_put_back_stays_when_you_merge_again() {
    let s = site("paused-put-back");
    s.coded(1, "pub fn a() { 這件 }\n");
    let head = at(&s.control(1), "HEAD");
    let (main, _) = hand_over(
        &s,
        &[
            ("src/lib.rs", Some("pub fn a() { 主 }\n".as_bytes())),
            ("README.md", None),
        ],
    );
    write(&s.ai(1), "src/lib.rs", "pub fn a() { 兩邊 }\n");
    assert!(s.ai(1).join("README.md").exists());
    assert_eq!(ready(&s, 1).unsolved, Vec::<String>::new());
    assert_eq!(parents(&s), format!("{head} {main}"));
}

/// 解完了、取回存好提交就被停：`ai-tree` 已經是解完的樣子，照樣是併過主分支。
#[test]
fn a_solved_merge_cut_short_is_still_a_merge() {
    let s = site("paused-solved-cut");
    s.coded(1, "pub fn a() { 這件 }\n");
    let head = at(&s.control(1), "HEAD");
    let (main, _) = hand_over(
        &s,
        &[("src/lib.rs", Some("pub fn a() { 主 }\n".as_bytes()))],
    );
    write(&s.ai(1), "src/lib.rs", "pub fn a() { 兩邊 }\n");
    let stop = |at: &str| {
        if at == "collect:ai-head" {
            Err("被停".to_string())
        } else {
            Ok(())
        }
    };
    assert!(act_with(&s.order(1, 9, "collect-changes"), &mut { stop }).is_err());
    assert_eq!(at(&s.control(1), "HEAD"), head);
    assert_eq!(ready(&s, 1).unsolved, Vec::<String>::new());
    assert_eq!(parents(&s), format!("{head} {main}"));
}

/// repo 自己設了合併規則（`.gitattributes`）：交給 AI 的內容照那份規則算，這裡也要，不然認不出衝突交過去了。
#[test]
fn merge_rules_in_the_repo_are_followed() {
    let s = site("paused-rules");
    s.coded(1, "pub fn a() { 這件 }\n");
    let control = s.control(1);
    write(&control, ".gitattributes", "*.md merge=union\n");
    write(&control, "README.md", "這件寫的\n");
    sh_git(&control, &["add", "-A"]);
    sh_git(&control, &["commit", "-q", "-m", "規則"]);
    let head = at(&control, "HEAD");
    let main = s.on_main(
        "x",
        &[
            ("src/lib.rs", Some("pub fn a() { 主 }\n".as_bytes())),
            ("README.md", Some("主分支寫的\n".as_bytes())),
        ],
    );
    sh_git(&control, &["fetch", "-q", "origin", "main"]);
    let merged = foreman::workspace::merge_tree::merge_tree(&control, &head, &main).unwrap();
    assert_eq!(merged.text, ["src/lib.rs"]);
    for (name, id) in [
        ("ai-head", &head),
        ("merging", &main),
        ("ai-tree", &merged.tree),
    ] {
        sh_git(
            &control,
            &["update-ref", &format!("refs/foreman/{name}"), id],
        );
    }
    for file in [".gitattributes", "README.md", "src/lib.rs"] {
        write(&s.ai(1), file, &show(&control, &merged.tree, file));
    }
    assert_eq!(ready(&s, 1).unsolved, ["src/lib.rs"]);
    assert_eq!(at(&control, &format!("{MARK}^2")), main);
}

/// 取回存好提交、分支還沒推進就被停：這一輪改的要帶到。
#[test]
fn a_collect_cut_short_is_not_taken_as_nothing() {
    let s = site("paused-cut");
    s.opened(1);
    for (step, run) in [("collect:ai-head-only", 3), ("collect:ai-head", 4)] {
        write(&s.ai(1), "src/lib.rs", "pub fn a() { 取回到一半 }\n");
        let order = s.order(1, run, "collect-changes");
        let stop = |at: &str| {
            if at == step {
                Err("被停".to_string())
            } else {
                Ok(())
            }
        };
        // 第二次進來時會先接著推完，所以每次都退回原樣再演。
        let control = s.control(1);
        let base = at(&control, "refs/foreman/base");
        assert!(act_with(&order, &mut { stop }).is_err());
        assert_eq!(at(&control, "HEAD"), base, "{step}：分支不該推進");
        let r = ready(&s, 1);
        assert_eq!((r.unsaved, r.unpushed), (true, Some(1)), "{step}");
        assert_eq!(
            show(&control, MARK, "src/lib.rs"),
            "pub fn a() { 取回到一半 }\n"
        );
        sh_git(&control, &["update-ref", "refs/foreman/ai-head", &base]);
        let tree = at(&control, &format!("{base}^{{tree}}"));
        sh_git(&control, &["update-ref", "refs/foreman/ai-tree", &tree]);
    }
}

/// 控制程式那份先往前走了：接上去會把別人的改動倒退，只給分支並說 AI 那份還有。只是換了編號、內容相同的照平常帶。
#[test]
fn work_on_an_older_version_is_not_stacked_on_top() {
    let s = site("paused-behind");
    s.coded(1, "pub fn a() { 1 }\n");
    let control = s.control(1);
    sh_git(&control, &["commit", "-q", "--amend", "-m", "壓成一個"]);
    write(&s.ai(1), "src/lib.rs", "pub fn a() { 2 }\n");
    let r = ready(&s, 1);
    assert_eq!((r.unsaved, r.not_in), (true, None));

    write(&control, "others.txt", "別人的\n");
    sh_git(&control, &["add", "-A"]);
    sh_git(&control, &["commit", "-q", "-m", "收進別人的"]);
    let r = ready(&s, 1);
    assert_eq!((r.unsaved, r.not_in), (false, Some(s.ai(1))));
    assert_eq!(at(&control, MARK), at(&control, "HEAD"));
    write(&s.ai(1), "src/lib.rs", "pub fn a() { 1 }\n");
    assert_eq!(ready(&s, 1).not_in, None, "AI 沒改就不用說");

    // 分支被退回去：AI 沒再改，但退掉的那一輪只剩它那份有。
    let work = s.coded(2, "pub fn a() { 1 }\n");
    assert_eq!(ready(&s, 2).not_in, None);
    let control = s.control(2);
    sh_git(&control, &["commit", "-q", "--allow-empty", "-m", "再一輪"]);
    sh_git(&control, &["update-ref", "refs/foreman/ai-head", "HEAD"]);
    sh_git(&control, &["reset", "-q", "--hard", &format!("{work}^")]);
    let r = ready(&s, 2);
    assert_eq!((r.unsaved, r.not_in), (false, Some(s.ai(2))));
}

/// 分支名會進照貼的指令：專案的測試切到帶指令的名字時不給抓法。
#[test]
fn a_branch_name_that_is_not_ours_is_not_pasted() {
    let s = site("paused-name");
    s.coded(1, "pub fn a() { 1 }\n");
    let bad = "foreman/1217-1;touch${IFS}PWNED";
    sh_git(&s.control(1), &["checkout", "-q", "-b", bad]);
    assert!(unknown(&s, 1).0.contains("認不出工作分支"));
}

/// 帶不走的檔寫得出來；檔名裡的換行不會多出一行。
#[test]
fn what_cannot_be_taken_is_named() {
    let s = site("paused-big");
    s.opened(1);
    let big = std::fs::File::create(s.ai(1).join("大\n檔.bin")).unwrap();
    big.set_len(MAX_FILE_BYTES + 1).unwrap();
    let r = ready(&s, 1);
    assert_eq!(r.left_out, ["大 檔.bin（51 MB，超過 50 MB）"]);
}

/// 讀不了就說在哪個資料夾、為什麼，不猜。
#[test]
fn what_cannot_be_read_says_why() {
    let s = site("paused-bad");
    for job in [1, 2, 3] {
        s.opened(job);
    }
    std::fs::rename(s.ai(1), s.dir.join("moved")).unwrap();
    assert!(unknown(&s, 1).0.contains("不在"));
    std::os::unix::fs::symlink(s.dir.join("moved"), s.ai(1)).unwrap();
    assert!(unknown(&s, 1).0.contains("捷徑"));
    let url = "url./elsewhere.insteadOf";
    sh_git(&s.control(2), &["config", url, s.dir.to_str().unwrap()]);
    let (why, at) = unknown(&s, 2);
    assert!(why.contains("git 設定被改過"), "{why}");
    assert_eq!(at, s.control(2));
    std::fs::rename(s.control(3), s.dir.join("control")).unwrap();
    std::os::unix::fs::symlink(s.dir.join("control"), s.control(3)).unwrap();
    assert!(unknown(&s, 3).0.contains("捷徑"));
}

/// 兩個分頁一起打開：給的一樣，都抓得到。
#[test]
fn two_tabs_at_once_agree() {
    let s = site("paused-two");
    s.opened(1);
    write(&s.ai(1), "src/lib.rs", "pub fn a() { 一半 }\n");
    let queue = roomy();
    let both: Vec<Ready> = std::thread::scope(|t| {
        let two = [(); 2].map(|()| t.spawn(|| ready_in(&queue, &s, 1)));
        two.map(|one| one.join().unwrap()).into()
    });
    assert_eq!(both[0], both[1]);
    assert!(paste(&both[0].fetch));
}

/// 前一張一直沒讀完、自己讀太久，各說各的；沒時間了也不能回半套。
#[test]
fn waiting_too_long_says_which() {
    let s = site("paused-slow");
    s.opened(1);
    let why = |queue: &Queue| match read_in(queue, &s.places, 1, &s.project(), false) {
        Some(PausedWork::Unknown { why, .. }) => why,
        other => panic!("該說等太久：{other:?}"),
    };
    let short = Queue::new(Duration::ZERO);
    assert_eq!(why(&short), "超過 0 秒還沒讀完");
    let marks = sh_git(&s.control(1), &["for-each-ref", MARK]);
    assert_eq!(marks, "", "過了時間還在叫 git");

    let (held, wait) = mpsc::channel();
    let (done, release) = mpsc::channel::<()>();
    std::thread::scope(|t| {
        let short = &short;
        t.spawn(move || {
            let _before = short.turn(Instant::now()).unwrap();
            held.send(()).unwrap();
            // 占到那邊問完；最多 30 秒，忘了看時限的寫法才會紅，不會一直卡著。
            let _ = release.recv_timeout(Duration::from_secs(30));
        });
        wait.recv().unwrap();
        let said = why(short);
        drop(done);
        assert_eq!(said, "前一張卡還沒讀完，等一下再打開");
    });
}

/// 正式的：排隊加讀最多 10 秒，而且真的排在共用的那一條。
#[test]
fn the_real_queue_takes_one_at_a_time_for_ten_seconds() {
    assert_eq!(ONE.limit(), Duration::from_secs(10));
    let s = site("paused-real");
    // 裡面沒有 .git：輪到就馬上回，所以占著的時候回了就是沒排隊。
    std::fs::create_dir_all(s.control(1)).unwrap();
    let project = s.project();
    std::thread::scope(|t| {
        let before = ONE.turn(Instant::now() + Duration::from_secs(60)).unwrap();
        let next = t.spawn(|| read(&s.places, 1, &project, false));
        std::thread::sleep(Duration::from_millis(500));
        assert!(!next.is_finished(), "前一張還沒讀完就讀了");
        drop(before);
        let got = next.join().unwrap();
        assert!(matches!(got, Some(PausedWork::Unknown { .. })), "{got:?}");
    });
}
