//! 守 `scripts/stage.sh`（測試環境的裝、換版、換正式版）。跟 README、`scripts/web-check.mjs` 對的與換到一半被中斷的在 `stage_script_readme.rs`：
//! - promote 只換「測試環境全部過、工作樹乾淨、已經進主分支」的 commit；任一不成立時不叫 cargo、不叫 node、不叫系統重起服務。
//! - promote 只換綠點（大檢查全過的那一筆）：在跑、紅了、沒跑完、還沒測、查不到，都停在動任何東西之前，說得出是哪一種、怎麼重跑同一筆。
//! - deploy 另外收大檢查還在跑的（剛叫的會等它開始），其他一樣停；急修與 setup 照舊只收綠點。
//! - 走完一輪的與大檢查全過的不是同一筆，promote 不換；大檢查紅了不作廢走完的那一輪，同一筆重跑全過就換得了。
//! - `status` 印得出裝著的那一筆大檢查到哪；還在跑時那行不會讓走一輪開不起來。等大檢查要等多久在 `web/tests/batch.test.mjs`。
//! - 急修（不在主分支、但每一筆都是從那裡挑過來的）要從現在的正式版分出來、有 rc 最新指到它，才裝得上測試環境、換得上正式版。
//! - 正式版急修過的，換上去的版本少了就停，deploy 與 promote 都擋。
//! - hotfix 從正式版那一筆另開 rc 與工作樹，只多指定的修正；任何一步不成，工作樹、本機分支、GitHub 上的 rc 都跟之前一樣。
//! - promote 另外要在 GitHub 上也全過：只在自己的電腦過、查不到，都停在動任何東西之前；deploy 不問這個。
//! - deploy 先開 rc 分支才裝（同一筆沿用、同一天換一筆編 -2）；promote 要有 rc 指到這一筆，換好開同名的 releases 分支。
//! - promote 裝好馬上記下裝的是哪一筆；下一次換版的備份帶著上一筆。
//! - promote 裝之前先記下要裝的是哪一份，正在跑的工作拿它比（`guard/prints.rs`）：照 promote 換的不停，之後又被換成別的照停。
//!   裝上去的跟編好的不同就改記裝上去的；沒記成時，裝之前就停，裝之後照樣重起、印一句。
//! - deploy 一樣先記再裝，另記步驟表清單：正在跑的工作不停，換完又被動過的照停；任一份沒記成就不裝。
//! - promote 在編出新版之後、試跑資料檔之前跑兩份真瀏覽器檢查；任一份沒過就停，印得出是哪一份、哪一項，不試跑、不裝、不重起。
//! - promote 在瀏覽器檢查之後、試跑之前，照正式服務的 PATH 用新版先驗 Claude Code；沒過、沒驗成就停，不試跑、不備份、不裝、不重起。
//!   照那個 PATH 找不到 claude 時一開始就停。要不要真的驗由 `claude-check --if-needed` 自己判（`tests/cli_run_claude.rs`）。
//! - promote 試跑過了先備份（連正式的執行檔與服務檔）才裝；備份沒做成就不裝、不重起。放備份的位置沒給、
//!   不是完整路徑、上一層不在時，一開始就停。備份本身做得對不對在 `tests/backup.rs`、`tests/cli_backup.rs`。
//! - 放備份的位置：環境變數給的優先，沒給用正式服務檔記著的；換位置而本機保護清單還寫著舊的，一開始就停。
//!   裝好新版、重起之前寫進服務檔；測試環境裝新版也寫（它自己的資料夾）。
//! - 重起後網頁開了、AI 還在等驗 Claude Code 時接著等（上限另計）；AI 停著的原因不是在驗就馬上說失敗、印原因；服務停了馬上說失敗。
//! - `status` 有一項「AI 在跑」，停著時印原因。
//! - 重起後只看這次啟動的紀錄：只有舊的那次啟動印過「巡查開始」、或這次有「對不上收掉」都算失敗。
//! - deploy 跑完時正式服務檔或它的執行檔變了，結束碼 1。
//! - stage.sh 認「AI 沒在跑」「AI 可以跑了」與在驗的那幾句抄自 `src/claude_keeper.rs`，逐句確認兩邊都有。
//! - 推上 GitHub 前查金鑰的 gitleaks：deploy、promote 一開始就找（正式服務檔 → `FOREMAN_STAGE_GITLEAKS` → PATH），
//!   找不到就停、什麼都沒裝；找到了，裝好新版之後、重起之前叫新版 `service add-gitleaks` 補進服務檔。
//!   「補完指紋對得上」不在這裡驗（假的 foreman 只記一行），在 `tests/service_install.rs`。
//!
//! 邊界：腳本複製到這支測試自己的暫存 git repo（系統暫存區，另建一個光禿 repo 當 origin；做法在 `stage_common`）再跑；PATH 前面放假的
//! `cargo`、`node`、`systemctl`、`journalctl`，被叫到就在記錄檔寫一行，不碰真的服務與 `~/.cargo`（HOME 也換掉）。
//! 大檢查過了沒、急修合不合規矩由假的 `node` 回答，查得對不對在 `web/tests/batch.test.mjs`。
//! 保護不到：setup（要真的 gh、Claude Code、常駐服務，靠真的裝一次）、真的系統紀錄長什麼樣（靠真的 deploy 一次）、
//! 真瀏覽器檢查本身查得對不對（`scripts/web-check.mjs`，換版時真的跑）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "exec_file/mod.rs"]
mod exec_file;
#[path = "scratch/mod.rs"]
mod scratch;
#[path = "stage_common/mod.rs"]
mod stage_common;

use foreman::claude_keeper::{IDLE_HEAD, Idle, READY_HEAD, idle_text};
use foreman::guard::prints::{Installed, Keeper, Spot, Stop, Watch, Who};
use stage_common::*;
use std::path::{Path, PathBuf};
use std::process::Command;

/// 沒叫 cargo 與 node（問 `batch.mjs` 的不算），也沒叫系統重起或換服務（`show` 只是讀），foreman 只叫過查記號（`stage check` 只讀）。
fn touched_nothing(r: &Ran) -> bool {
    !r.log.lines().any(|l| {
        l.starts_with("cargo ")
            || (l.starts_with("node ") && !asks(l))
            || (l.starts_with("systemctl ") && !l.contains(" show "))
            || (l.starts_with("foreman ") && !l.starts_with("foreman stage check "))
    })
}

#[test]
fn promote_refuses_unless_passed_clean_and_on_main() {
    let s = Site::new("promote-refuse");
    // 沒有過關紀錄。
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("不換：這個 commit"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    // 過關的是別的 commit。
    s.passed("0123456789abcdef0123456789abcdef01234567");
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    // 過了，但工作樹有沒提交的改動。
    s.passed(&s.head());
    std::fs::write(s.repo().join("tables/code-change.toml"), "# 改了\n").unwrap();
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("不換：工作樹有還沒提交的改動"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    // 提交了、也過了，但還沒推到 origin 的 main。
    s.git(&["commit", "-qam", "第二顆"]);
    s.passed(&s.head());
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(
        r.all
            .contains("不換：這個 commit 還沒進主分支（origin/main）。當急修也不行，這幾筆不是從主分支挑過來的：\nf1c3af2b  手改\n"),
        "{}",
        r.all
    );
    assert!(touched_nothing(&r), "{}", r.log);
    s.git(&["remote", "set-url", "origin", "/nowhere.git"]);
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("停下：不換：連不上 GitHub"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
}

/// 大檢查不是全過時可能是哪一種：（`STATE_CODE`, `STATE_SAID`, 停下那句要有的字）。查不到的另外列。
const NOT_PASSED: [(&str, &str, &str); 3] = [
    ("1", "", "大檢查還沒全過：紅了：測試（guard）（在 GitHub，"),
    ("4", "沒跑完", "大檢查還沒全過：沒跑完"),
    ("4", "還沒測", "大檢查還沒全過：還沒測"),
];

/// 印出來的「停下：」那一行，`start` 開頭。
fn stopped<'a>(r: &'a Ran, start: &str) -> &'a str {
    let line = r.all.lines().find(|l| l.starts_with(start));
    line.unwrap_or_else(|| panic!("沒有「{start}」那行：{}", r.all))
}

/// 沒有綠點、最新的綠點查不到時說得出來；setup 仍在裝任何東西之前問是不是綠點。
#[test]
fn only_a_green_commit_is_installed() {
    let s = Site::new("green");
    s.drop_rc();
    for (newest, word) in [
        (
            "0",
            "最新的綠點：git switch --detach 1111111111111111111111111111111111111111",
        ),
        ("1", "主分支也還沒有綠點：先叫一輪 gh workflow run full.yml"),
        ("2", "最新的綠點查不到"),
    ] {
        let r = s.run("deploy", &[("STATE_CODE", "1"), ("NEWEST", newest)]);
        assert_eq!(r.code, Some(1), "{newest}：{}", r.all);
        assert!(stopped(&r, "停下：").contains(word), "{}", r.all);
        assert!(touched_nothing(&r), "{}", r.log);
        assert!(s.branches("rc").is_empty(), "還沒過就開了 rc");
    }
    // setup 要真的 GitHub 與 Claude Code，跑不了：看腳本原文，問在裝之前。
    let script = std::fs::read_to_string(s.repo().join("scripts/stage.sh")).unwrap();
    let setup = script.split("cmd_setup() {").nth(1).unwrap();
    let before = setup.split("\tinstall_files\n").next().unwrap();
    assert!(before.contains("\thead=$(head_commit)\n\tneed_from_main \"$head\" \"\" \"，沒裝\"\n\tneed_green \"$head\" \"\"\n\tneed_fixes \"$head\" \"\"\n"));
}

/// 大檢查還在跑：照裝，說清楚換正式版要等它；問的時候有帶「等它開始」。改回只收綠點、或拿掉 `--wait-start` 會紅。
#[test]
fn deploy_installs_while_the_full_check_is_running() {
    let s = Site::new("running");
    let head = s.head();
    let r = s.run("deploy", &[("STATE_CODE", "3"), ("GREEN", "1")]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    let says =
        "大檢查還在跑（在 GitHub，https://x/actions/runs/7）：先裝進測試環境，換正式版要等它全過\n";
    assert!(r.all.contains(says), "{}", r.all);
    let last = r.all.lines().last().unwrap();
    assert!(
        last.starts_with(&format!("測試環境換成 {head}")),
        "{}",
        r.all
    );
    let deployed = std::fs::read_to_string(s.dir.join("stage/deployed")).unwrap();
    assert_eq!(deployed.trim(), head);
    // 不等的話，照 README 叫一輪馬上裝，GitHub 還沒標「在跑」，幾乎每次都會停下。
    let asked = format!("/scripts/batch.mjs state {head} --wait-start");
    assert!(r.log.lines().any(|l| l.ends_with(&asked)), "{}", r.log);
    // 已經全過的照裝，不說還在跑。
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert!(!r.all.contains("大檢查還在跑"), "{}", r.all);
}

/// 紅了、沒跑完、還沒測、查不到、不認得的結束碼：都停在編譯、開 rc、重起之前，說得出是哪一筆、哪一種。
#[test]
fn deploy_stops_unless_the_full_check_passed_or_is_running() {
    let s = Site::new("not-passed");
    s.drop_rc();
    let head = s.head();
    let others = [
        ("2", "", "查不到大檢查的結果"),
        ("9", "", "查不到大檢查的結果"),
    ];
    for (code, said, word) in NOT_PASSED.iter().chain(&others) {
        let r = s.run("deploy", &[("STATE_CODE", code), ("STATE_SAID", said)]);
        assert_eq!(r.code, Some(1), "{word}：{}", r.all);
        let line = stopped(&r, "停下：");
        assert!(line.contains(word) && line.contains(&head), "{line}");
        assert!(touched_nothing(&r), "{word}：{}", r.log);
        assert!(s.branches("rc").is_empty(), "{word}：還沒過就開了 rc");
        assert!(!s.dir.join("stage/deployed").exists(), "{word}");
    }
}

/// 等大檢查開始的那幾分鐘裡版本或檔案變了：不裝。不然編的是新的一筆，記的卻是舊的。
#[test]
fn deploy_stops_when_the_commit_changes_while_waiting() {
    for what in ["MOVE_HEAD", "DIRTY"] {
        let s = Site::new(&format!("moved-{what}"));
        s.drop_rc();
        for code in ["0", "3"] {
            let r = s.run("deploy", &[("STATE_CODE", code), (what, "1")]);
            assert_eq!(r.code, Some(1), "{what} {code}：{}", r.all);
            let line = stopped(&r, "停下：");
            assert!(line.contains("版本或檔案變了，沒裝"), "{line}");
            assert!(touched_nothing(&r), "{what}：{}", r.log);
            assert!(s.branches("rc").is_empty(), "{what}");
            // 演完收回來，下一列從乾淨的、已經在主分支上的開始。
            s.git(&["reset", "-q", "--hard", "origin/main"]);
        }
    }
}

/// 急修不放寬：那一筆的大檢查還在跑時不裝，也不叫人再叫一輪（會多排一輪）。
#[test]
fn a_hotfix_still_waits_for_the_full_check() {
    let h = Hotfix::new("hotfix-running");
    let s = &h.s;
    let good = h.pick(&h.base, &h.fix);
    h.push(&good, "2026-01-28");
    let rcs = s.branches("rc");
    let running = [("PICKED", "0"), ("GREEN", "1"), ("STATE_CODE", "3")];
    let r = s.run("deploy", &running);
    assert_eq!(r.code, Some(1), "{}", r.all);
    let line = stopped(&r, "停下：");
    assert!(line.contains(&good), "{line}");
    assert!(line.contains("大檢查還沒全過：在跑（在 GitHub，"), "{line}");
    assert!(line.ends_with("等它跑完再跑一次 deploy"), "{line}");
    assert!(touched_nothing(&r), "{}", r.log);
    assert_eq!(s.branches("rc"), rcs);
    assert!(!s.dir.join("stage/deployed").exists());
}

/// 走完一輪了，大檢查還沒全過：每一種都不換、說得出是哪一種。要重跑的印得出重跑同一筆的指令，不叫人切到別筆（剛走完的會白費）。
/// 走完的紀錄留著：同一筆重跑全過就換得了。
#[test]
fn promote_says_why_the_full_check_is_not_passed() {
    let s = Site::new("promote-why");
    let head = s.head();
    s.passed(&head);
    let refused = |vars: &[(&str, &str)], word: &str| {
        let r = s.run("promote", vars);
        assert_eq!(r.code, Some(1), "{word}：{}", r.all);
        let line = stopped(&r, "停下：不換：").to_string();
        assert!(line.contains(&head) && line.contains(word), "{line}");
        assert!(!r.all.contains("git switch --detach"), "{}", r.all);
        assert!(touched_nothing(&r), "{word}：{}", r.log);
        assert_eq!(s.installed(), None, "{word}");
        assert!(s.branches("releases").is_empty(), "{word}");
        line
    };
    let rerun =
        format!("重跑同一筆：gh workflow run full.yml --ref rc/{RC}，等它全過再跑一次 promote");
    for (code, said, word) in NOT_PASSED {
        let vars = [("GREEN", "1"), ("STATE_CODE", code), ("STATE_SAID", said)];
        let line = refused(&vars, word);
        assert!(line.ends_with(&rerun), "{line}");
    }
    let line = refused(
        &[("GREEN", "1"), ("STATE_CODE", "3")],
        "大檢查還沒全過：在跑（在 GitHub，",
    );
    assert!(line.ends_with("等它跑完再跑一次 promote"), "{line}");
    refused(&[("GREEN", "2")], "查不到大檢查的結果");
    refused(&[("GREEN", "1"), ("STATE_CODE", "2")], "查不到大檢查的結果");
    // 兩次查詢之間剛好全過：放不放行只看第一次問的，這次照樣停。
    refused(&[("GREEN", "1")], "剛剛才全過：再跑一次 promote");
    // 找不到是哪條 rc：不亂印一條，也不叫人切走。
    s.drop_rc();
    let line = refused(
        &[("GREEN", "1"), ("STATE_CODE", "1")],
        "找不到指到這一筆的 rc 分支",
    );
    assert!(!line.contains("--ref"), "{line}");
    s.git(&["push", "-q", "origin", &format!("main:refs/heads/rc/{RC}")]);

    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert_eq!(s.installed(), Some(head));
}

/// 走完一輪的是一筆、大檢查全過的是另一筆：停在哪一筆上都不換；同一筆兩邊都過才換。
#[test]
fn promote_wants_both_on_the_same_commit() {
    let s = Site::new("same-commit");
    let walked = s.head();
    s.passed(&walked);
    let green = s.release(2);
    std::fs::remove_file(s.dir.join("stage/passed").join(&green)).unwrap();
    let vars = [("GREEN_ONLY", green.as_str()), ("STATE_CODE", "3")];
    for (at, word) in [
        (&walked, "大檢查還沒全過"),
        (&green, "還沒在測試環境全部過"),
    ] {
        s.git(&["checkout", "-q", at]);
        let r = s.run("promote", &vars);
        assert_eq!(r.code, Some(1), "{word}：{}", r.all);
        let line = stopped(&r, "停下：不換：");
        assert!(line.contains(word) && line.contains(at), "{line}");
        assert!(touched_nothing(&r), "{word}：{}", r.log);
        assert_eq!(s.installed(), None, "{word}");
    }
    s.passed(&green);
    let r = s.run("promote", &vars);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert_eq!(s.installed(), Some(green));
}

/// 只在自己的電腦過、查不到在哪過的：promote 停在動任何東西之前，印得出拿哪條 rc 去補跑；deploy 照裝。
#[test]
fn promote_wants_a_pass_on_github_too() {
    let s = Site::new("on-github");
    let head = s.head();
    s.passed(&head);
    for (on_github, word) in [
        (
            "1",
            format!("只在自己的電腦測過。先跑 gh workflow run full.yml --ref rc/{RC}，"),
        ),
        ("2", "查不到大檢查是在哪裡跑的".to_string()),
    ] {
        let r = s.run("promote", &[("ON_GITHUB", on_github)]);
        assert_eq!(r.code, Some(1), "{on_github}：{}", r.all);
        let line = r.all.lines().find(|l| l.starts_with("停下：不換："));
        assert!(line.is_some_and(|l| l.contains(&word)), "{}", r.all);
        assert!(touched_nothing(&r), "{}", r.log);
        assert_eq!(s.installed(), None);
        // 問的就是要換的這一筆。
        let asked = format!("/scripts/batch.mjs green --github {head}");
        assert!(r.log.lines().any(|l| l.ends_with(&asked)), "{}", r.log);
    }
    let r = s.run("deploy", &[("ON_GITHUB", "1")]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
}

/// deploy 只裝主分支上的，而且先開好 rc 才裝：開不成就什麼都不裝。
#[test]
fn deploy_opens_the_rc_branch_first_or_stops() {
    let s = Site::new("rc");
    s.drop_rc();
    // 遠端有一條就叫 rc 的分支時，rc/… 推不上去。
    s.git(&["push", "-q", "origin", "main:refs/heads/rc"]);
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains(" 沒推上去，沒裝"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    s.git(&["push", "-q", "origin", ":refs/heads/rc"]);
    // 正式服務檔不在：停下，也不留一條沒裝過的 rc。
    let r = s.run("deploy", &[("FOREMAN_STAGE_PROD_UNIT", "/nowhere.service")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("找不到正式服務檔"), "{}", r.all);
    assert!(s.branches("rc").is_empty());

    let today = || {
        let out = Command::new("date")
            .arg("+%F")
            .env("TZ", "Asia/Taipei")
            .output();
        String::from_utf8(out.unwrap().stdout).unwrap()
    };
    let mut want = Vec::new();
    for tail in ["", "-2", "-3"] {
        // 日期剛好跨過半夜就重新算起：同一天的才會編號。
        let day = today();
        let r = s.run("deploy", &[]);
        assert_eq!(r.code, Some(0), "{}", r.all);
        if today() != day {
            return;
        }
        let name = format!("{}{tail}", day.trim());
        assert!(r.all.contains(&format!("開了 rc/{name}\n")), "{}", r.all);
        want.push((name.clone(), s.head()));
        assert_eq!(s.branches("rc"), want);
        // 同一筆再裝一次：不多開。
        let r = s.run("deploy", &[]);
        assert_eq!(r.code, Some(0), "{}", r.all);
        assert!(r.all.contains(&format!("沿用 rc/{name}\n")), "{}", r.all);
        assert_eq!(s.branches("rc"), want);
        s.another();
    }

    // 還沒進主分支、連不上 GitHub。
    s.git(&["commit", "-q", "--allow-empty", "-m", "還沒推"]);
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    let says = "停下：這個 commit 還沒進主分支（origin/main），沒裝。當急修也不行，這幾筆不是從主分支挑過來的：\nf1c3af2b  手改\n";
    assert!(r.all.contains(says), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    assert_eq!(s.branches("rc"), want);
    s.git(&["remote", "set-url", "origin", "/nowhere.git"]);
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("停下：連不上 GitHub，沒裝"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
}

/// 台北今天的日期，rc 用它取名。
fn today() -> String {
    let out = Command::new("date")
        .arg("+%F")
        .env("TZ", "Asia/Taipei")
        .output();
    let text = String::from_utf8(out.unwrap().stdout).unwrap();
    text.trim().to_string()
}

/// 不在主分支上的只收合規矩的急修；少一個條件，deploy、promote 都停在動任何東西之前。拿掉 `need_from_main` 任一道會紅。
#[test]
fn off_main_only_a_proper_hotfix_is_installed() {
    let h = Hotfix::new("hotfix-install");
    let s = &h.s;
    let stops = |at: &str, vars: &[(&str, &str)], word: &str| {
        s.git(&["switch", "-q", "--detach", at]);
        s.passed(at);
        let rcs = s.branches("rc");
        for (what, start) in [("deploy", "停下：這"), ("promote", "停下：不換：這")] {
            let r = s.run(what, vars);
            assert_eq!(r.code, Some(1), "{what} {word}：{}", r.all);
            assert!(r.all.contains(start), "{what} {word}：{}", r.all);
            assert!(r.all.contains(word), "{what} {word}：{}", r.all);
            assert!(touched_nothing(&r), "{what} {word}：{}", r.log);
        }
        assert_eq!(s.branches("rc"), rcs, "{word}");
    };
    let ok = [("PICKED", "0")];
    let newer = h.pick(&h.feature, &h.fix);
    let good = h.pick(&h.base, &h.fix);
    stops(&good, &[("PICKED", "1")], "當急修也不行");
    stops(&good, &[("PICKED", "2")], "是不是急修也查不出來");
    stops(&good, &ok, "不是哪條 rc 最新的那一筆");
    h.push(&good, "2026-01-28");
    h.push(&newer, "2026-01-29");
    let forked = "不是從現在的正式版";
    stops(&newer, &ok, forked);
    h.installs(&h.feature);
    stops(&good, &ok, forked);
    h.installs(&"2".repeat(40));
    stops(&good, &ok, forked);
    std::fs::remove_file(s.dir.join("prod/installed-commit")).unwrap();
    stops(&good, &ok, "不知道正式版裝的是哪一筆");
    h.installs(&h.base);
    // 沒全過：叫的是那條 rc 的一輪，不是叫人切到主分支的綠點（那會連沒測完的一起上）。
    for (code, said, word) in NOT_PASSED {
        let vars = [
            ("PICKED", "0"),
            ("GREEN", "1"),
            ("STATE_CODE", code),
            ("STATE_SAID", said),
        ];
        stops(&good, &vars, word);
        stops(
            &good,
            &vars,
            "gh workflow run full.yml --ref rc/2026-01-28，等它全過再跑一次 ",
        );
        let r = s.run("deploy", &vars);
        assert!(!r.all.contains("git switch --detach"), "{}", r.all);
    }

    let r = s.run("deploy", &ok);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert!(r.all.contains("沿用 rc/2026-01-28\n"), "{}", r.all);
    // 只在自己的電腦跑過大檢查的急修也不換，補跑的是它自己那條 rc。
    let r = s.run("promote", &[("PICKED", "0"), ("ON_GITHUB", "1")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    let again = "只在自己的電腦測過。先跑 gh workflow run full.yml --ref rc/2026-01-28，";
    assert!(r.all.contains(again), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    let r = s.run("promote", &ok);
    assert_eq!(r.code, Some(0), "{}", r.all);
    let release = [("2026-01-28".to_string(), good.clone())];
    assert_eq!(s.branches("releases"), release);
    assert_eq!(s.installed(), Some(good.clone()));
    // 急修過的正式版再急修一次。
    let again = h.pick(&good, &h.fix2);
    h.push(&again, "2026-01-30");
    let r = s.run("deploy", &ok);
    assert_eq!(r.code, Some(0), "{}", r.all);
}

/// 正式版急修過的，換上去的版本少了、或查不出來：deploy 與 promote 都停。主分支上的也要查。拿掉任一處 `need_fixes` 會紅。
#[test]
fn what_was_hotfixed_is_never_lost() {
    let h = Hotfix::new("hotfix-keeps");
    let s = &h.s;
    let head = s.head();
    s.passed(&head);
    let asked = format!("/scripts/batch.mjs keeps {} {head}", h.base);
    for (what, start) in [("deploy", "停下："), ("promote", "停下：不換：")] {
        let lost = format!(
            "{start}正式版急修過的，這個 commit（{head}）沒有，換上去會再壞一次。改裝比它新的綠點。少了：\nde37ff41  fix: 修正 (#9)\n"
        );
        let unknown = format!("{start}查不出正式版急修過的在不在這一筆裡");
        for (keeps, word) in [("1", lost), ("2", unknown)] {
            let r = s.run(what, &[("KEEPS", keeps)]);
            assert_eq!(r.code, Some(1), "{what} {keeps}：{}", r.all);
            assert!(r.all.contains(&word), "{what} {keeps}：{}", r.all);
            assert!(r.log.lines().any(|l| l.ends_with(&asked)), "{}", r.log);
            assert!(touched_nothing(&r), "{what} {keeps}：{}", r.log);
        }
    }
    // 要裝的自己也是急修：不能叫人改裝主分支的綠點，那會連還沒測完的一起上。
    let good = h.pick(&h.base, &h.fix);
    h.push(&good, "2026-01-28");
    s.passed(&good);
    for what in ["deploy", "promote"] {
        let r = s.run(what, &[("PICKED", "0"), ("KEEPS", "1")]);
        assert_eq!(r.code, Some(1), "{what}：{}", r.all);
        assert!(
            r.all.contains("正式版又急修過一次")
                && r.all
                    .contains("用 scripts/stage.sh hotfix 重開一條。少了：\nde37ff41"),
            "{what}：{}",
            r.all
        );
        assert!(!r.all.contains("綠點"), "{what}：{}", r.all);
        assert!(touched_nothing(&r), "{what}：{}", r.log);
    }
    s.git(&["switch", "-q", "main"]);
    // 還沒有「裝的是哪一筆」的紀錄：沒有東西可以比，照裝。
    std::fs::remove_file(s.dir.join("prod/installed-commit")).unwrap();
    let r = s.run("deploy", &[("KEEPS", "1")]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert!(!r.log.contains("batch.mjs keeps"), "{}", r.log);
}

/// 開不成的每一種：停下、說得出原因，工作樹、本機分支、GitHub 上的 rc 都跟之前一樣。
#[test]
fn a_hotfix_that_cannot_start_leaves_nothing_behind() {
    let h = Hotfix::new("hotfix-stop");
    let s = &h.s;
    let first = s.git(&["rev-list", "--max-parents=0", "main"]);
    let fixed = h.pick(&h.base, &h.fix);
    let local = h.pick(&h.base, &h.fix2);
    s.git(&["switch", "-q", "main"]);
    let state = || {
        (
            s.git(&["worktree", "list"]),
            s.git(&["branch", "--list"]),
            s.branches("rc"),
            std::fs::read_dir(s.repo().join(".claude/worktrees")).map_or(0, Iterator::count),
        )
    };
    let stops = |args: &[&str], installed: &str, vars: &[(&str, &str)], word: &str| {
        h.installs(installed);
        let before = state();
        let r = s.run_args(&[&["hotfix"], args].concat(), vars);
        assert_eq!(r.code, Some(1), "{word}：{}", r.all);
        let line = r.all.lines().find(|l| l.starts_with("停下："));
        assert!(line.is_some_and(|l| l.contains(word)), "{word}：{}", r.all);
        assert_eq!(state(), before, "{word}");
        assert!(touched_nothing(&r), "{word}：{}", r.log);
    };
    let ok = [("PICKED", "0")];
    let (base, fix) = (h.base.as_str(), h.fix.as_str());
    let has = format!("正式版已經有 {fix}");
    stops(&[], base, &ok, "要給主分支上那筆修正");
    stops(&[fix], &"2".repeat(40), &ok, "在 GitHub 上找不到");
    stops(&[fix], &first, &ok, "還沒有急修要的檢查");
    stops(&["nosuch"], base, &ok, "找不到 nosuch 這筆提交");
    stops(&[&local], base, &ok, "還沒進主分支");
    stops(&[fix], &h.fix2, &ok, &has);
    stops(&[fix], &fixed, &ok, &has);
    stops(&[&h.clash], base, &ok, "挑不過去");
    let merge = {
        s.git(&["switch", "-q", "--detach", fix]);
        s.git(&["merge", "-q", "--no-ff", "-m", "併", &h.fix2]);
        let merge = s.head();
        s.git(&["push", "-q", "-f", "origin", "HEAD:main"]);
        s.git(&["switch", "-q", "main"]);
        merge
    };
    stops(&[&merge], base, &ok, "修正挑不成（原因在上面）");
    s.git(&["push", "-q", "-f", "origin", "main"]);
    // 前面一筆挑得過去、後面一筆撞到：前面那筆也不留。
    stops(&[fix, &h.clash], base, &ok, "挑不過去");
    stops(&[fix], base, &[], "來源編號對不回主分支");
    let noop = format!("正式版本來就是 {} 改完的樣子", h.noop);
    stops(&[&h.noop], base, &ok, &noop);
    // 資料夾、分支本來就在：停下，不收別人的。
    let day = today();
    let place = s.repo().join(format!(".claude/worktrees/hotfix-{day}"));
    let own = format!("hotfix/{day}");
    std::fs::create_dir_all(&place).unwrap();
    let there = s.run_args(&["hotfix", fix], &ok);
    let kept = place.is_dir();
    let _ = std::fs::remove_dir(&place);
    s.git(&["branch", &own, base]);
    let named = s.run_args(&["hotfix", fix], &ok);
    let branch = s.git(&["branch", "--list", &own]);
    if today() != day {
        return; // 剛好跨過半夜，名字會不一樣
    }
    assert!(there.all.contains("已經在了") && kept, "{}", there.all);
    assert!(
        named.all.contains("開不成") && !branch.is_empty(),
        "{}",
        named.all
    );
    assert!(!place.exists(), "分支沒佔到，不該開資料夾");
    s.git(&["branch", "-q", "-D", &own]);
    // 推到一半被中斷、收的時候又來一次：一樣收乾淨。
    let git = s.dir.join("fake/git");
    for signal in ["INT", "TERM", "HUP"] {
        let text = format!(
            "#!/bin/sh\n[ \"$3\" = push ] && {{ kill -{signal} $PPID; exit 1; }}\n[ \"$3 $4\" = \"worktree remove\" ] && kill -{signal} $PPID\nexec /usr/bin/git \"$@\"\n"
        );
        exec_file::write(&git, &text);
        let before = state();
        let r = s.run_args(&["hotfix", fix], &ok);
        assert_eq!(r.code, Some(130), "{signal}：{}", r.all);
        assert!(r.all.contains("被中斷了"), "{signal}：{}", r.all);
        assert_eq!(state(), before, "{signal}");
    }
    std::fs::remove_file(&git).unwrap();
    // 遠端有一條就叫 rc 的分支時，rc/… 推不上去。
    s.drop_rc();
    s.git(&["push", "-q", "origin", "main:refs/heads/rc"]);
    stops(&[fix], base, &ok, "沒推上去");
    s.git(&["remote", "set-url", "origin", "/nowhere.git"]);
    let r = s.run_args(&["hotfix", fix], &ok);
    assert!(r.all.contains("停下：連不上 GitHub"), "{}", r.all);
    std::fs::remove_file(s.dir.join("prod/installed-commit")).unwrap();
    let r = s.run_args(&["hotfix", fix], &ok);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("不知道正式版裝的是哪一筆"), "{}", r.all);
    // 用法印得到最後一個指令：開頭多一行說明時，印到第幾行要跟著改。
    let r = s.run("nosuch", &[]);
    assert_eq!(r.code, Some(2), "{}", r.all);
    assert!(r.all.contains("scripts/stage.sh hotfix <提交>…"));
    assert!(r.all.contains("scripts/stage.sh promote "), "{}", r.all);
}

/// 開成了：新的 rc 跟正式版同一筆，工作樹比它只多指定的那幾筆、都帶著來源編號；原來的 rc 不動、同一天的往下編號。
#[test]
fn a_hotfix_branch_has_only_the_picked_fixes() {
    let h = Hotfix::new("hotfix-open");
    let s = &h.s;
    let today = today();
    h.push(&h.feature, &today);
    let before = s.branches("rc");
    let r = s.run_args(&["hotfix", &h.fix, &h.fix2], &[("PICKED", "0")]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    if self::today() != today {
        return; // 剛好跨過半夜，名字會不一樣
    }
    let name = format!("{today}-2");
    let mut want = before;
    want.push((name.clone(), h.base.clone()));
    want.sort();
    assert_eq!(s.branches("rc"), want);
    let tree = s
        .repo()
        .join(".claude/worktrees")
        .join(format!("hotfix-{name}"));
    let says = format!(
        "開了 rc/{name}（跟正式版同一筆）。修正挑好在 {}，照 README〈急修〉第 3 步開 PR\n",
        tree.display()
    );
    assert!(r.all.contains(&says), "{}", r.all);
    let range = format!("{}..hotfix/{name}", h.base);
    let picked = |sha: &str| format!("(cherry picked from commit {sha})");
    let log = s.git(&["log", "--reverse", "--format=%s%n%b", &range]);
    let lines: Vec<&str> = log.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(
        lines,
        [
            "fix: 修正",
            &picked(&h.fix),
            "fix: 另一筆修正",
            &picked(&h.fix2)
        ]
    );
    assert!(tree.join("fix.txt").exists() && !tree.join("feature.txt").exists());
    assert_eq!(s.git(&["status", "--porcelain"]), "");
}

/// 查完名字、還沒推之前，別人用同一個名字開了 rc：停下，不把那條移到自己這一筆。
#[test]
fn deploy_never_moves_an_rc_opened_at_the_same_time() {
    let s = Site::new("rc-race");
    s.drop_rc();
    let first = s.head();
    s.another();
    exec_file::write(
        &s.dir.join("fake/git"),
        r#"#!/bin/sh
if [ "$3" = push ] && [ ! -e "$STATE/raced" ]; then
  touch "$STATE/raced"
  for last; do :; done
  /usr/bin/git -C "$2" push -q origin "HEAD~1:${last#*:}"
fi
exec /usr/bin/git "$@"
"#,
    );
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains(" 沒推上去，沒裝"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    let rc = s.branches("rc");
    assert_eq!(rc.len(), 1);
    assert_eq!(rc[0].1, first);
}

/// 沒有 rc 指到這一筆就不換；換好後記下裝的是哪一筆、開同名的 releases；下一次換版的備份帶著上一筆。
#[test]
fn promote_records_what_is_installed_and_opens_the_release_branch() {
    let s = Site::new("release");
    let first = s.head();
    s.passed(&first);
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert!(
        r.all
            .contains(&format!("正式那套換成 {first}（releases/{RC}）"))
    );
    assert_eq!(s.branches("releases"), [(RC.to_string(), first.clone())]);
    assert_eq!(s.installed(), Some(first.clone()));
    let kept = s.dir.join("state/kept-commit");
    assert!(!kept.exists(), "第一次換版還沒有紀錄可以帶");
    // 同一筆再換一次：同名同一筆，不算錯。
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);

    s.another();
    let second = s.head();
    s.passed(&second);
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(
        r.all
            .contains("不換：沒有 rc 分支指到這個 commit（先 deploy）"),
        "{}",
        r.all
    );
    assert!(touched_nothing(&r), "{}", r.log);
    assert_eq!(s.installed(), Some(first.clone()));

    // releases 推不上去：已經換了，要說清楚、印補推的指令、結束碼不是 0。
    s.git(&["push", "-q", "origin", "main:refs/heads/rc/2026-01-02"]);
    s.git(&[
        "push",
        "-q",
        "origin",
        &format!(":refs/heads/releases/{RC}"),
    ]);
    s.git(&["push", "-q", "origin", "main:refs/heads/releases"]);
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    let again = format!("補推：git push origin {second}:refs/heads/releases/2026-01-02");
    assert!(
        r.all.contains(&format!("正式版已經換成 {second}")),
        "{}",
        r.all
    );
    assert!(r.all.contains(&again), "{}", r.all);
    assert_eq!(s.installed(), Some(second));
    let kept = std::fs::read_to_string(kept).unwrap();
    assert_eq!(kept.trim(), first, "備份要在記下新的那一筆之前做");
}

const FIXTURES_CHECK: &str = "node scripts/web-check.mjs --out target/web-shots-promote/fixtures";

const REAL_CHECK: &str = "node scripts/web-check.mjs --foreman target/release/foreman --out target/web-shots-promote/real";

#[test]
fn promote_runs_the_steps_in_order() {
    let s = Site::new("promote-ok");
    s.passed(&s.head());
    // 呼叫的人 shell 裡的 Node 外掛不帶進換版檢查。
    let r = s.run("promote", &[("NODE_OPTIONS", "--no-warnings")]);
    assert_eq!(r.code, Some(0), "{}\n{}", r.all, r.log);
    let db = s.dir.join("prod/foreman.db");
    let want = [
        "cargo build --release --locked -p foreman".to_string(),
        FIXTURES_CHECK.to_string(),
        REAL_CHECK.to_string(),
        format!(
            "foreman claude-check --if-needed --db {} --candidate {}/claude --ai-path-prepend {}/guard",
            db.display(),
            s.dir.join("ai").display(),
            s.dir.join("prod").display()
        ),
        format!("foreman selfcheck --db {}", db.display()),
        format!(
            "foreman backup --db {} --to {} --keep {p}/bin/foreman --keep {p}/foreman.service",
            db.display(),
            s.backups().display(),
            p = s.dir.join("prod").display()
        ),
        "cargo install --locked --path crates/foreman".to_string(),
        format!(
            "foreman service add-gitleaks --name foreman --gitleaks {}",
            s.gitleaks().display()
        ),
        format!(
            "foreman service add-cswap --name foreman --cswap {}",
            s.cswap().display()
        ),
        format!(
            "foreman service add-backups --name foreman --backups {}",
            s.backups().display()
        ),
        "foreman service add-down-notice --name foreman".to_string(),
        "systemctl --user restart foreman".to_string(),
    ];
    let mut calls = steps(&r);
    // 兩份檢查同時跑，誰先寫到記錄不一定。
    if calls.len() > 2 {
        calls[1..3].sort_by_key(|l| l.contains("--foreman"));
    }
    assert_eq!(calls, want, "{}", r.log);
    assert!(r.all.contains("foreman 起來了"), "{}", r.all);
    assert!(r.all.contains("接回工人 2 個"), "{}", r.all);
    assert!(
        s.dir.join("home/.cargo/bin/foreman").exists(),
        "沒裝到正式的位置"
    );
}

/// 一件工作做到一半：記起點、做 `change`、再比，跟工人做的一樣（`Keeper`）。正式的執行檔在 `$HOME/.cargo/bin`，
/// 換版紀錄的位置照資料檔算（`Installed::of`，正式派工也用它）；腳本在 `repo/` 編，跟資料檔、步驟表不在同一個資料夾。
fn job_meanwhile(s: &Site, run: u64, change: impl FnOnce()) -> Result<(), Stop> {
    let exe = s.dir.join("home/.cargo/bin/foreman");
    let watch = Watch {
        spots: vec![Spot {
            path: exe.clone(),
            committed_ok: false,
            settings: false,
        }],
        installed: Some(Installed::of(
            &exe,
            &s.dir.join("prod/foreman.db"),
            &s.dir.join("prod/tables"),
        )),
        ..Watch::default()
    };
    meanwhile(s, run, &watch, change)
}

fn meanwhile(s: &Site, run: u64, watch: &Watch, change: impl FnOnce()) -> Result<(), Stop> {
    let runs = s.dir.join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    let k = Keeper::new(&runs, 7, run, Who::Ai, Some(watch));
    k.take().unwrap();
    change();
    k.check()
}

/// 換正式版時正在跑的工作不停；換完執行檔又被換成別的照停。拿掉 promote 裝之前記指紋那行、或兩邊的檔名對不上，會紅。
#[test]
fn promote_does_not_stop_running_jobs() {
    let s = Site::new("promote-jobs");
    s.passed(&s.head());
    let exe = s.dir.join("home/.cargo/bin/foreman");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    exec_file::write(&exe, "舊版");
    let promote = |vars: &[(&str, &str)]| {
        let r = s.run("promote", vars);
        assert_eq!(r.code, Some(0), "{}", r.all);
        assert!(r.log.contains("systemctl --user restart foreman"));
        r.all
    };
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap();
    let note = s.dir.join("prod/foreman.db.installed-sha256");
    let early = s.dir.join("state/note-at-install");

    let got = job_meanwhile(&s, 1, || {
        promote(&[]);
    });
    assert_eq!(got, Ok(()));
    assert_ne!(read(exe.clone()), "舊版", "沒換到，上面等於沒驗");
    assert_eq!(read(early.clone()), read(note.clone()), "裝之前就要寫好");

    let stop = job_meanwhile(&s, 2, || std::fs::write(&exe, "別的").unwrap()).unwrap_err();
    assert!(
        stop.reason.contains("bin/foreman（內容變了）"),
        "{}",
        stop.reason
    );

    // 裝的時候又編出不一樣的一份：改記真的裝上去的。
    let got = job_meanwhile(&s, 3, || {
        promote(&[("REBUILT", "1")]);
    });
    assert_eq!(got, Ok(()));
    assert_ne!(read(early), read(note.clone()));

    // 這次補寫失敗：程式已經換了，照樣重起，印一句；正在跑的工作停下給人看。
    std::fs::write(&exe, "舊版").unwrap();
    let got = job_meanwhile(&s, 4, || {
        let said = promote(&[("REBUILT", "1"), ("NOTE_STUCK", "1")]);
        assert!(said.contains("新的紀錄沒寫成"), "{said}");
    });
    assert!(got.is_err());

    // 裝之前就寫不成（上面留下的資料夾還在）：不裝、不重起。
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("停下：不換：要裝哪一份沒記成"), "{}", r.all);
    let last = steps(&r).pop().unwrap();
    assert!(last.starts_with("foreman backup "), "{}", r.log);
}

/// 測試環境換版時正在跑的工作不停（執行檔、改過的、新增的、拿掉的步驟表都是換版）；換完又被動過的照停。
/// 拿掉 deploy 裝之前記的任一份紀錄、或控制程式不認步驟表清單，會紅。
#[test]
fn deploy_does_not_stop_running_jobs() {
    let s = Site::new("deploy-jobs");
    let stage = s.dir.join("stage");
    let (exe, tables) = (stage.join("bin/foreman"), stage.join("tables"));
    let put = |at: PathBuf, text: &str| {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    };
    // 上一版裝的：執行檔不一樣、一張表是舊內容、一個檔這一版拿掉了。這一版多一個子資料夾裡的檔。
    exec_file::write(&exe, &format!("{FOREMAN}# 舊版\n"));
    put(tables.join("code-change.toml"), "# 舊表\n");
    put(tables.join("gone.md"), "舊的\n");
    put(s.repo().join("tables/prompts/report/do.md"), "新的\n");
    s.git(&["add", "-A"]);
    s.git(&["commit", "-q", "-m", "加一個提示詞"]);
    s.git(&["push", "-q", "origin", "main"]);
    // 跟正式派工一樣：步驟表整個資料夾、提交過的不算（測試環境不在 git 裡，這條放行不了它）。
    let spot = |path: &Path| Spot {
        path: path.to_path_buf(),
        committed_ok: true,
        settings: false,
    };
    let watch = Watch {
        spots: vec![spot(&exe), spot(&tables)],
        installed: Some(Installed::of(&exe, &stage.join("foreman.db"), &tables)),
        ..Watch::default()
    };
    let deploy = |vars: &[(&str, &str)]| {
        std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
        let r = s.run("deploy", vars);
        assert_eq!(r.code, Some(0), "{}", r.all);
    };
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap();

    let got = meanwhile(&s, 1, &watch, || deploy(&[]));
    assert_eq!(got, Ok(()));
    // 三種步驟表的改動都真的發生了，上面才算驗到。
    assert_eq!(read(tables.join("code-change.toml")), "# 表\n");
    assert_eq!(read(tables.join("prompts/report/do.md")), "新的\n");
    assert!(!tables.join("gone.md").exists());
    for name in [
        "foreman.db.installed-sha256",
        "foreman.db.installed-tables-sha256",
    ] {
        let early = s.dir.join(format!("state/{name}-at-install"));
        assert_eq!(read(early), read(stage.join(name)), "{name} 裝之前就要寫好");
    }

    // 裝的時候又編出不一樣的一份：改記真的裝上去的。
    let got = meanwhile(&s, 2, &watch, || deploy(&[("REBUILT", "1")]));
    assert_eq!(got, Ok(()));

    let stops = |run: u64, want: &str, change: &dyn Fn()| {
        let stop = meanwhile(&s, run, &watch, change).unwrap_err();
        assert!(stop.reason.contains(want), "{want}：{}", stop.reason);
    };
    // 只給比對看的檔，不會拿來執行（登記在 tests/exec_file_only.rs）。
    let chmod = |mode: &str, at: PathBuf| {
        let ok = Command::new("chmod").arg(mode).arg(at).status().unwrap();
        assert!(ok.success());
    };
    // 內容沒變、只改能不能執行。
    stops(3, "tables/code-change.toml（權限變了）", &|| {
        chmod("u+x", tables.join("code-change.toml"));
    });
    stops(4, "tables/code-change.toml（內容變了）", &|| {
        put(tables.join("code-change.toml"), "# AI 改的\n");
    });
    stops(5, "tables/extra.md（多出來的）", &|| {
        put(tables.join("extra.md"), "多的\n");
    });
    stops(6, "tables/prompts/report/do.md（權限變了）", &|| {
        chmod("o+w", tables.join("prompts/report/do.md"));
    });
    stops(7, "tables/prompts/report/do.md（不見了）", &|| {
        std::fs::remove_file(tables.join("prompts/report/do.md")).unwrap();
    });
    // 清單是空的（沒寫完）不能當成「每個檔都拿掉了」。
    put(stage.join("foreman.db.installed-tables-sha256"), "");
    stops(8, "tables/extra.md（不見了）", &|| {
        std::fs::remove_file(tables.join("extra.md")).unwrap();
    });
    stops(9, "bin/foreman（內容變了）", &|| {
        std::fs::write(&exe, "別的").unwrap();
    });
}

/// 要裝哪一份記不成就不裝、不重起：裝下去的話正在跑的工作全部停下。
#[test]
fn deploy_installs_nothing_unless_it_can_record_what() {
    for (name, said) in [
        ("foreman.db.installed-sha256", "停下：要裝哪一份沒記成"),
        (
            "foreman.db.installed-tables-sha256",
            "停下：要裝哪幾個步驟表沒記成",
        ),
    ] {
        let s = Site::new(&format!("deploy-{name}"));
        std::fs::create_dir_all(s.dir.join("stage").join(name)).unwrap();
        let r = s.run("deploy", &[]);
        assert_eq!(r.code, Some(1), "{}", r.all);
        assert!(r.all.contains(said), "{}", r.all);
        assert!(!r.log.contains("cargo install"), "{}", r.log);
        assert!(!r.log.contains(" restart "), "{}", r.log);
        assert!(!s.dir.join("stage/tables").exists(), "步驟表換掉了");
    }
}

/// 新版驗 Claude Code 沒過（1）、沒驗成（75）：停在試跑之前，正式那套沒動。拿掉那道後面的 `|| stop` 會紅。
#[test]
fn promote_stops_when_claude_code_does_not_pass() {
    let s = Site::new("promote-claude");
    s.passed(&s.head());
    for bad in ["1", "75"] {
        let r = s.run("promote", &[("CLAUDE_BAD", bad)]);
        assert_eq!(r.code, Some(1), "{bad}：{}", r.all);
        assert!(r.all.contains("沒過第 7 項"), "{}", r.all);
        assert!(
            r.all.contains(
                "停下：不換：新版驗 Claude Code 沒過或沒驗成（原因在上面），正式那套沒動"
            ),
            "{}",
            r.all
        );
        let last = steps(&r).pop().unwrap();
        assert!(last.starts_with("foreman claude-check "), "{}", r.log);
        assert!(!s.dir.join("home/.cargo/bin/foreman").exists(), "裝了");
    }
    // 驗的時候看到的就是正式服務的 PATH：別的 PATH 找到的可能是另一支 claude、另一個 uv。
    let seen = std::fs::read_to_string(s.dir.join("state/claude-path")).unwrap();
    assert_eq!(
        seen.trim(),
        format!("{}:/usr/bin:/bin", s.dir.join("ai").display())
    );
}

/// 照正式服務的 PATH 找不到 claude、服務檔少了 7 天那道擋：編譯之前就停。
#[test]
fn promote_stops_before_building_without_claude() {
    let s = Site::new("promote-noclaude");
    s.passed(&s.head());
    let unit = s.dir.join("prod/foreman.service");
    let text = std::fs::read_to_string(&unit).unwrap();
    let (guard, _) = text.split_once(" --ai-path-prepend").unwrap();
    let no_guard = format!("{guard}\nEnvironment=\"PATH=/usr/bin:/bin\"\n");
    for (unit_text, why) in [
        (no_guard, "讀不到 PATH 或 --ai-path-prepend"),
        (text.clone(), "照正式服務的 PATH 找不到 claude"),
    ] {
        std::fs::write(&unit, unit_text).unwrap();
        let _ = std::fs::remove_file(s.dir.join("ai/claude"));
        let r = s.run("promote", &[]);
        assert_eq!(r.code, Some(1), "{}", r.all);
        assert!(
            r.all.contains("停下：不換：") && r.all.contains(why),
            "{}",
            r.all
        );
        assert!(touched_nothing(&r), "{}", r.log);
    }
}

/// 備份沒做成就不裝、不重起；位置有問題一開始就停，不等編譯。拿掉備份後面的 `|| stop`、或開頭兩道檢查會紅。
#[test]
fn promote_does_not_install_without_a_backup() {
    let s = Site::new("promote-backup");
    s.passed(&s.head());
    let r = s.run("promote", &[("NO_BACKUP", "1")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("備份沒做成：沒空間了"), "{}", r.all);
    assert!(
        r.all
            .contains("停下：不換：換版前的備份沒做成（原因在上面），正式那套沒動"),
        "{}",
        r.all
    );
    let last = steps(&r).pop().unwrap();
    assert!(last.starts_with("foreman backup "), "{}", r.log);
    assert!(!s.dir.join("home/.cargo/bin/foreman").exists(), "裝了");

    let far = s.dir.join("沒接上/backups");
    for (to, why) in [
        ("", "不知道換版前的備份要放哪"),
        ("disk/backups", "不知道換版前的備份要放哪"),
        (far.to_str().unwrap(), "上一層不在"),
        ("/disk/100%/backups", "換一個沒有這些字的資料夾"),
        ("/disk/$HOME/backups", "換一個沒有這些字的資料夾"),
        ("/disk/a\\b", "換一個沒有這些字的資料夾"),
    ] {
        let r = s.run("promote", &[("FOREMAN_STAGE_BACKUPS", to)]);
        assert_eq!(r.code, Some(1), "{to}：{}", r.all);
        assert!(r.all.contains(why), "{to}：{}", r.all);
        assert!(touched_nothing(&r), "{to}：{}", r.log);
    }
}

/// 任一份檢查沒過：停在試跑資料檔之前。拿掉任一份 `web_passed` 的判斷會紅。
#[test]
fn promote_stops_when_a_browser_check_fails() {
    let s = Site::new("promote-web");
    s.passed(&s.head());
    let untouched = |r: &Ran| {
        let calls = steps(r);
        calls.len() == 3 && calls.iter().filter(|l| l.starts_with("node ")).count() == 2
    };
    for (bad, which, other) in [
        ("fixtures", "假資料那份", "real 的總數：0 處"),
        ("real", "真程式那份", "fixtures 的總數：0 處"),
    ] {
        let r = s.run("promote", &[("NODE_BAD", bad)]);
        assert_eq!(r.code, Some(1), "{bad}：{}", r.all);
        assert!(r.all.contains(&format!("{which}沒過：")), "{}", r.all);
        assert!(
            r.all
                .contains(&format!("不換：真瀏覽器檢查沒過（{which}）")),
            "{}",
            r.all
        );
        // 30 張截圖上的同一個問題只印一次，另一種問題沒被擠掉。
        assert!(r.all.contains("按了沒反應：〔核准〕"), "{}", r.all);
        assert_eq!(r.all.matches("字太小 11px").count(), 1, "{}", r.all);
        assert!(r.all.contains(&format!("{bad} 的總數：31 處")), "{}", r.all);
        assert!(r.all.contains(other), "過的那份也要印總數：{}", r.all);
        assert!(untouched(&r), "{}", r.log);
    }
    // 中途死掉：原因在 stderr。
    let r = s.run("promote", &[("NODE_BAD", "crash")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("Error: 控制程式一開就停"), "{}", r.all);
    assert!(
        r.all
            .contains("不換：真瀏覽器檢查沒過（假資料那份 真程式那份）"),
        "{}",
        r.all
    );
    assert!(untouched(&r), "{}", r.log);
    let r = s.run("promote", &[("NODE_BAD", "cannot")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("這份檢查跑不起來（結束碼 2）"), "{}", r.all);
    assert!(untouched(&r), "{}", r.log);
}

/// 找不到 node：還沒編就停。PATH 換成「系統指令扣掉 node」的一份，系統裝了 node 的機器上也驗得到。
#[test]
fn promote_stops_before_building_without_node() {
    let s = Site::new("promote-nonode");
    s.passed(&s.head());
    std::fs::remove_file(s.dir.join("fake/node")).unwrap();
    let system = s.dir.join("system");
    std::fs::create_dir_all(&system).unwrap();
    for from in ["/usr/bin", "/bin"] {
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name() != "node" {
                // 兩個資料夾同名的（/bin 連到 /usr/bin 時全部同名）第二次建不起來，略過。
                let _ = std::os::unix::fs::symlink(entry.path(), system.join(entry.file_name()));
            }
        }
    }
    let path = format!("{}:{}", s.dir.join("fake").display(), system.display());
    let r = s.run("promote", &[("PATH", &path)]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("不換：找不到 node"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
}

/// 改回「看全部紀錄找那句」會被舊的那次啟動騙過；這次有對不上收掉也不算好。
#[test]
fn restarts_only_count_this_start_and_no_mismatch() {
    let s = Site::new("wait");
    s.passed(&s.head());
    for (journal, want) in [
        ("old-only", "秒內沒看到這次啟動印「巡查開始」"),
        ("mismatch", "這次啟動有工人對不上被收掉"),
    ] {
        for what in ["deploy", "promote"] {
            std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
            let r = s.run(what, &[("JOURNAL", journal)]);
            assert_eq!(r.code, Some(1), "{what} {journal}：{}", r.all);
            assert!(r.all.contains(want), "{what} {journal}：{}", r.all);
        }
    }
    std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
}

#[test]
fn deploy_installs_into_the_stage_and_guards_the_real_one() {
    let s = Site::new("deploy");
    // 工作樹不乾淨：不裝。
    std::fs::write(s.repo().join("tables/code-change.toml"), "# 改了\n").unwrap();
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    s.git(&["checkout", "--", "tables"]);
    // 資料檔不是測試環境的（FOREMAN_STAGE_HOME 指錯）：不裝。拿掉 deploy 開頭查記號那道會紅。
    let r = s.run("deploy", &[("NOT_STAGE", "1")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("不是測試環境的資料檔，不裝"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);

    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    let stage = s.dir.join("stage");
    assert!(
        r.log.contains(&format!(
            "cargo install --locked --path {} --root {}",
            s.repo().join("crates/foreman").display(),
            stage.display()
        )),
        "{}",
        r.log
    );
    assert!(
        r.log.contains(&format!(
            "foreman selfcheck --db {}",
            stage.join("foreman.db").display()
        )),
        "{}",
        r.log
    );
    assert!(
        r.log.contains("systemctl --user restart stage-foreman"),
        "{}",
        r.log
    );
    assert!(
        !r.log.contains("restart foreman\n"),
        "重起了正式那套：{}",
        r.log
    );
    assert!(stage.join("tables/code-change.toml").exists());
    assert_eq!(
        std::fs::read_to_string(stage.join("deployed"))
            .unwrap()
            .trim(),
        s.head()
    );
    assert!(
        !s.dir.join("home/.cargo/bin/foreman").exists(),
        "裝到正式的位置了"
    );

    // 重起時正式服務檔被改：結束碼 1。拿掉指紋守門會紅。
    let r = s.run("deploy", &[("TOUCH_PROD", "1")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("正式那套在這次操作中被改了"), "{}", r.all);
    // 成功訊息排在比完指紋之後：被動到時不印「換成」。拿掉 guard_done 會紅。
    assert!(
        !r.all.contains("測試環境換成"),
        "正式那套被改了還印了成功：{}",
        r.all
    );
    // 重起之後才失敗（這次啟動有對不上收掉）：也比了指紋；裝上去的紀錄不留舊的 commit，免得替它記過關。
    std::fs::write(stage.join("deployed"), "舊的\n").unwrap();
    let r = s.run("deploy", &[("TOUCH_PROD", "1"), ("JOURNAL", "mismatch")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(
        r.all.contains("正式那套在這次操作中被改了"),
        "失敗時沒比指紋：{}",
        r.all
    );
    assert!(
        !stage.join("deployed").exists(),
        "失敗後還留著上一次裝上去的紀錄"
    );
}

/// 重起後 AI 還在等驗 Claude Code：超過平常的秒數也接著等；AI 停著而且等不會好的馬上停、印原因；服務停了馬上停。
/// 拿掉放寬上限、停了就停、或 `wait_up` 看最後一句那段會紅。
#[test]
fn restarts_wait_while_rechecking_and_stop_at_once_when_the_service_is_dead() {
    let s = Site::new("recheck");
    s.passed(&s.head());
    for what in ["deploy", "promote"] {
        let run = |vars: &[(&str, &str)]| {
            std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
            let _ = std::fs::remove_file(s.dir.join("state/journal-n"));
            let began = std::time::Instant::now();
            (s.run(what, vars), began.elapsed().as_secs())
        };
        // 平常的上限是 2 秒，第 5 秒 AI 才可以跑。
        let (r, _) = run(&[("JOURNAL", "recheck")]);
        assert_eq!(r.code, Some(0), "{what}：{}", r.all);
        assert_eq!(r.all.matches("接著等").count(), 1, "{what}：{}", r.all);

        let (r, _) = run(&[
            ("JOURNAL", "recheck-stuck"),
            ("FOREMAN_STAGE_CHECK_WAIT_S", "4"),
        ]);
        assert_eq!(r.code, Some(1), "{what}：{}", r.all);
        assert!(
            r.all
                .contains("重起後 4 秒，AI 還沒起來：AI 沒在跑：另一個驗 Claude Code 正在跑"),
            "{what}：{}",
            r.all
        );

        // 網頁開了、AI 卻起不來：馬上算失敗，印原因。
        for (journal, why) in [
            (
                "failed",
                "Claude Code 9.9.9 沒過第 6 項（原因：背景程式還在）",
            ),
            (
                "recheck-failed",
                "Claude Code 9.9.9 沒過第 6 項（原因：背景程式還在）",
            ),
            ("lost", "沒有能用的 Claude Code（找不到 claude）"),
        ] {
            let (r, secs) = run(&[("JOURNAL", journal), ("FOREMAN_STAGE_CHECK_WAIT_S", "60")]);
            assert_eq!(r.code, Some(1), "{what} {journal}：{}", r.all);
            let want = format!("網頁開了，但 AI 沒在跑：{why}");
            assert!(r.all.contains(&want), "{what} {journal}：{}", r.all);
            assert!(
                !r.all.contains("起來了（這次啟動"),
                "{what} {journal}：{}",
                r.all
            );
            assert!(secs < 15, "{what} {journal}：等了 {secs} 秒才停");
        }

        for dead in ["failed", "inactive"] {
            let (r, secs) = run(&[
                ("JOURNAL", "recheck-dead"),
                ("IS_ACTIVE", dead),
                ("FOREMAN_STAGE_CHECK_WAIT_S", "60"),
            ]);
            assert_eq!(r.code, Some(1), "{what} {dead}：{}", r.all);
            assert!(
                r.all.contains("停了，不會自己再起") && r.all.contains("停之前在驗 Claude Code"),
                "{what} {dead}：{}",
                r.all
            );
            assert!(secs < 10, "{what} {dead}：等了 {secs} 秒才停");
        }
        let (r, secs) = run(&[
            ("JOURNAL", "old-only"),
            ("IS_ACTIVE", "failed"),
            ("FOREMAN_STAGE_WAIT_S", "60"),
        ]);
        assert_eq!(r.code, Some(1), "{what}：{}", r.all);
        assert!(r.all.contains("停了，不會自己再起"), "{what}：{}", r.all);
        assert!(!r.all.contains("在驗"), "{what}：{}", r.all);
        assert!(secs < 10, "{what}：等了 {secs} 秒才停");
    }
}

/// 剛說「巡查開始」就當掉、又被系統重起：從頭看新的那次；一直這樣就到上限停下，不會等不完。
/// `settled` 不記啟動編號、或等的那幾秒不算進上限會紅。
#[test]
fn a_service_that_keeps_restarting_is_not_up() {
    let s = Site::new("crash-loop");
    std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
    let began = std::time::Instant::now();
    let r = s.run("deploy", &[("JOURNAL", "crash-loop")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("一直重起，2 秒內沒有站穩"), "{}", r.all);
    assert!(began.elapsed().as_secs() < 30);
    std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
    let r = s.run("deploy", &[("JOURNAL", "crash-once")]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert!(r.all.contains("起來了（這次啟動 next-id"), "{}", r.all);
}

/// 狀態檢查：這次啟動最後一句是「沒在跑」就沒過、印原因；可以跑了、或一開就好的算過。拿掉看最後一句那段會紅。
#[test]
fn status_says_whether_the_ai_is_running() {
    let s = Site::new("status-ai");
    for (journal, looks, want) in [
        ("new", 1, "過　AI 在跑\n"),
        ("recheck", 5, "過　AI 在跑\n"),
        (
            "recheck-dead",
            1,
            "沒過 AI 在跑（AI 沒在跑：正在驗 Claude Code 9.9.9",
        ),
        (
            "failed",
            1,
            "沒過 AI 在跑（AI 沒在跑：Claude Code 9.9.9 沒過第 6 項",
        ),
    ] {
        let _ = std::fs::remove_file(s.dir.join("state/journal-n"));
        std::fs::write(s.dir.join("state/inv"), "this-id\n").unwrap();
        let mut all = String::new();
        for _ in 0..looks {
            let r = s.run("status", &[("JOURNAL", journal)]);
            all = r.all;
        }
        assert!(all.contains(want), "{journal}：{all}");
    }
    // 服務沒在跑時沒有這次的紀錄，不能因此算 AI 在跑。
    let r = s.run("status", &[("JOURNAL", "none"), ("IS_ACTIVE", "inactive")]);
    assert!(r.all.contains("沒過 AI 在跑\n"), "{}", r.all);
}

/// 裝著的那一筆大檢查到哪：每一種都印得出來，問的是裝著的那一筆、不等。六項都過、大檢查也全過，結束碼才是 0。
/// 還在跑時那行不是「過」「沒過」開頭：走一輪開始前數的就是這兩種（`stage-walk.mjs` 的 `ready`），不能因此開不起來。
#[test]
fn status_shows_the_full_check_of_what_is_installed() {
    let s = Site::new("status-full");
    exec_file::write(&s.dir.join("fake/curl"), "#!/bin/sh\nexit 0\n");
    std::fs::write(s.dir.join("state/inv"), "this-id\n").unwrap();
    let head = s.head();
    let deployed = s.dir.join("stage/deployed");
    std::fs::write(&deployed, format!("{head}\n")).unwrap();
    let line = |r: &Ran| {
        let mut all = r.all.lines().filter(|l| l.starts_with("大檢查"));
        let one = all.next().unwrap_or_else(|| panic!("{}", r.all));
        assert!(all.next().is_none(), "{}", r.all);
        one.to_string()
    };
    let count = |r: &Ran, head: &str| r.all.lines().filter(|l| l.starts_with(head)).count();
    for walked in [false, true] {
        if walked {
            s.passed(&head);
        }
        for (code, said, word) in [
            ("0", "", "全過（在 GitHub，"),
            ("1", "", "紅了：測試（guard）"),
            ("2", "", "查不到"),
            ("3", "", "在跑（在 GitHub，"),
            ("4", "沒跑完", "沒跑完"),
            ("4", "還沒測", "還沒測"),
        ] {
            let r = s.run("status", &[("STATE_CODE", code), ("STATE_SAID", said)]);
            let want = format!("大檢查　{} {word}", &head[..8]);
            assert!(line(&r).starts_with(&want), "{word}：{}", r.all);
            let ok = walked && code == "0";
            assert_eq!(r.code, Some(i32::from(!ok)), "{word}：{}", r.all);
            // 走一輪開始前看的：沒過的只有「全部過」那項，其他五項都是過。
            let bad: Vec<&str> = r.all.lines().filter(|l| l.starts_with("沒過")).collect();
            assert_eq!(bad.len(), usize::from(!walked), "{}", r.all);
            assert!(bad.iter().all(|l| l.contains("全部過")), "{}", r.all);
            assert_eq!(count(&r, "過"), 5 + usize::from(walked), "{}", r.all);
            let asked = format!("/scripts/batch.mjs state {head}");
            assert!(r.log.lines().any(|l| l.ends_with(&asked)), "{}", r.log);
            assert!(!r.log.contains("--wait-start"), "{}", r.log);
        }
    }
    // 切到別筆：問的還是裝著的那一筆。別項沒過，大檢查全過也不能把結束碼蓋成 0。
    s.another();
    let r = s.run("status", &[]);
    assert!(line(&r).contains(&head[..8]), "{}", r.all);
    assert_eq!(r.code, Some(1), "{}", r.all);
    std::fs::remove_file(&deployed).unwrap();
    let r = s.run("status", &[]);
    assert_eq!(line(&r), "大檢查　沒有裝上去的紀錄，沒有查");
    assert_eq!(r.code, Some(1), "{}", r.all);
}

#[test]
fn checking_lines_come_from_the_controller() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let script = std::fs::read_to_string(root.join("../../scripts/stage.sh")).unwrap();
    let lines: Vec<&str> = script
        .split("\nCHECKING=(\n")
        .nth(1)
        .expect("stage.sh 沒有 CHECKING")
        .split("\n)\n")
        .next()
        .unwrap()
        .lines()
        .map(|l| l.trim().trim_matches('\''))
        .collect();
    let version = "9.9.9".to_string();
    let from_program = [
        idle_text(&Idle::Checking { version }, "x"),
        idle_text(&Idle::Elsewhere, "x"),
    ];
    assert_eq!(lines.len(), from_program.len(), "{lines:?}");
    for (line, said) in lines.iter().zip(&from_program) {
        assert!(
            said.starts_with(&format!("{IDLE_HEAD}{line}")),
            "控制程式印「{said}」，stage.sh 認的是「{line}」"
        );
    }
    for (name, head) in [("AI_IDLE", IDLE_HEAD), ("AI_READY", READY_HEAD)] {
        assert!(script.contains(&format!("\n{name}='{head}'\n")), "{name}");
    }
    // 其他原因不能被認成「在驗」：等到上限才說失敗，看的人白等半小時。
    let others = [
        Idle::NoProgram("x".to_string()),
        Idle::Lock("x".to_string()),
        Idle::Crashed {
            version: "9.9.9".to_string(),
        },
    ];
    for other in &others {
        let said = idle_text(other, "x");
        assert!(
            !lines
                .iter()
                .any(|l| said.starts_with(&format!("{IDLE_HEAD}{l}"))),
            "{said}"
        );
    }
}

/// 找不到 gitleaks：deploy、promote 一開始就停、什麼都沒裝。找得到：裝好新版之後、重起之前叫新版補進服務檔，
/// 位置照「正式服務檔 → 環境變數」的順序。拿掉補那一步、或挪到重起之後，這支會紅。
#[test]
fn gitleaks_is_found_first_and_added_after_install_before_restart() {
    let s = Site::new("gitleaks");
    s.passed(&s.head());
    for what in ["deploy", "promote"] {
        let r = s.run(what, &[("FOREMAN_STAGE_GITLEAKS", "")]);
        assert_eq!(r.code, Some(1), "{what}：{}", r.all);
        assert!(r.all.contains("找不到 gitleaks"), "{what}：{}", r.all);
        assert!(touched_nothing(&r), "{what}：{}", r.log);
    }
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    let lines: Vec<&str> = r.log.lines().collect();
    let at = |p: &str| {
        lines
            .iter()
            .position(|l| l.starts_with(p))
            .unwrap_or_else(|| panic!("沒叫 {p}：{}", r.log))
    };
    let add = at(&format!(
        "foreman service add-gitleaks --name stage-foreman --gitleaks {}",
        s.gitleaks().display()
    ));
    assert!(at("cargo install") < add, "{}", r.log);
    assert!(
        add < at("systemctl --user restart stage-foreman"),
        "{}",
        r.log
    );
    // 正式服務檔已經寫了 --gitleaks：用它，不看環境變數。
    let unit = s.dir.join("prod/foreman.service");
    let text = std::fs::read_to_string(&unit).unwrap();
    let other = s.dir.join("tools/gitleaks-prod");
    exec_file::write(&other, "#!/bin/sh\nexit 0\n");
    std::fs::write(
        &unit,
        text.replacen(
            " run ",
            &format!(" run --gitleaks \"{}\" ", other.display()),
            1,
        ),
    )
    .unwrap();
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert!(
        r.log.contains(&format!("--gitleaks {}", other.display())),
        "{}",
        r.log
    );
}

/// 找不到 cswap：deploy、promote 一開始就停、什麼都沒裝。找得到：裝好新版之後、重起之前叫新版補進服務檔；
/// 正式服務檔寫的那支還能執行就用它，不能了改用環境變數的。拿掉補那一步、或不看能不能執行，這支會紅。
#[test]
fn cswap_is_found_first_and_a_dead_one_in_the_unit_is_replaced() {
    let s = Site::new("cswap");
    s.passed(&s.head());
    for what in ["deploy", "promote"] {
        let r = s.run(what, &[("FOREMAN_STAGE_CSWAP", "")]);
        assert_eq!(r.code, Some(1), "{what}：{}", r.all);
        assert!(r.all.contains("找不到 cswap"), "{what}：{}", r.all);
        assert!(touched_nothing(&r), "{what}：{}", r.log);
    }
    let added = |r: &Ran| {
        assert_eq!(r.code, Some(0), "{}", r.all);
        let at = |p: &str| {
            (r.log.lines().position(|l| l.starts_with(p)))
                .unwrap_or_else(|| panic!("沒叫 {p}：{}", r.log))
        };
        let head = "foreman service add-cswap --name stage-foreman --cswap ";
        let add = at(head);
        assert!(at("cargo install") < add, "{}", r.log);
        let restart = at("systemctl --user restart stage-foreman");
        assert!(add < restart, "{}", r.log);
        PathBuf::from(&r.log.lines().nth(add).unwrap()[head.len()..])
    };
    assert_eq!(added(&s.run("deploy", &[])), s.cswap());
    let unit = s.dir.join("prod/foreman.service");
    let text = std::fs::read_to_string(&unit).unwrap();
    let mine = s.dir.join("tools/cswap-prod");
    let with = format!(" run --cswap \"{}\" ", mine.display());
    std::fs::write(&unit, text.replacen(" run ", &with, 1)).unwrap();
    assert_eq!(added(&s.run("deploy", &[])), s.cswap(), "那支已經不在");
    exec_file::write(&mine, "#!/bin/sh\nexit 0\n");
    assert_eq!(added(&s.run("deploy", &[])), mine);
}

/// 放備份的位置：沒給就用正式服務檔記著的；給了新的就用新的，但本機保護清單還寫著舊的就先停、什麼都沒動。
/// 測試環境裝新版：重起之前寫進它自己的資料夾。拿掉任一步這支紅。
#[test]
fn the_backup_place_is_remembered_and_moved_with_the_list() {
    let s = Site::new("backup-place");
    s.passed(&s.head());
    let (old, new) = (s.dir.join("disk/old"), s.backups());
    let (old, new) = (old.to_str().unwrap(), new.to_str().unwrap());
    let unit = s.dir.join("prod/foreman.service");
    let text = std::fs::read_to_string(&unit).unwrap();
    let text = text.replacen(" run ", &format!(" run --backups \"{old}\" "), 1);
    std::fs::write(&unit, text).unwrap();
    let used = |r: &Ran, to: &str| {
        assert_eq!(r.code, Some(0), "{}", r.all);
        assert!(r.log.contains(&format!(" --to {to} ")), "{}", r.log);
        let add = format!("foreman service add-backups --name foreman --backups {to}");
        assert!(r.log.lines().any(|l| l == add), "{}", r.log);
    };
    used(&s.run("promote", &[("FOREMAN_STAGE_BACKUPS", "")]), old);

    let list = s.dir.join("home/.config/foreman/guard.toml");
    std::fs::create_dir_all(list.parent().unwrap()).unwrap();
    let write = |to: &str| {
        let text = format!("format = 1\n# 以前是 \"{old}\"\n[[place]]\npath = \"{to}\"\n");
        std::fs::write(&list, text).unwrap();
    };
    write(old);
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    let says = format!("guard.toml 這一行改成新的再重跑：4:path = \"{old}\"");
    assert!(r.all.contains(&says), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    // 位置沒換時，清單寫著它是對的。
    used(&s.run("promote", &[("FOREMAN_STAGE_BACKUPS", old)]), old);
    write(new);
    used(&s.run("promote", &[]), new);

    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    let at = |p: &str| {
        r.log
            .find(p)
            .unwrap_or_else(|| panic!("沒叫 {p}：{}", r.log))
    };
    let own = s.dir.join("stage/backups");
    let add = at(&format!(
        "foreman service add-backups --name stage-foreman --backups {}\n",
        own.display()
    ));
    assert!(at("cargo install") < add);
    let restart = at("systemctl --user restart stage-foreman");
    assert!(add < restart);
    assert!(at("foreman service add-down-notice --name stage-foreman\n") < restart);
    // setup 要真的 GitHub 與 Claude Code，跑不了：看腳本原文。
    let script = std::fs::read_to_string(s.repo().join("scripts/stage.sh")).unwrap();
    let setup = script.split("cmd_setup() {").nth(1).unwrap();
    let setup = setup.split("\n}\n").next().unwrap();
    assert!(setup.contains("--backups \"$STAGE_HOME/backups\""));
    // 少了它，剛裝好的測試環境讀不到用量，條件到了的工作都不會自己開始。
    assert!(setup.contains("--cswap \"$CSWAP\""));
}

/// 測試環境練習用的 repo 要在程式的名單上，不在的話 setup 登記不了它。
#[test]
fn the_playground_is_on_the_practice_list() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/stage.sh");
    let text = std::fs::read_to_string(script).unwrap();
    let repo = text.lines().find_map(|l| l.strip_prefix("PLAYGROUND="));
    assert!(foreman::cmd_stage::PRACTICE_REPOS.contains(&repo.unwrap()));
}
