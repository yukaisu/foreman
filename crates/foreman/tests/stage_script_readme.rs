//! 守 `scripts/stage.sh` 換正式版時，跟 README 或 `scripts/web-check.mjs` 對得起來的那幾件（其他在 `stage_script.rs`）：
//! - promote 換到一半被強制砍掉（每一步前後各一次），照原指令再跑一次就換得完；帶程式的備份裡最新那份一定是換之前的程式，
//!   README〈退回舊版〉那行查到的就是它。改換另一筆、換回上一筆、手動換過也都查得到，不會印現在裝著的這一版。
//! - 測試環境比正式版新、急修裝不上去時，說的是 README 裡真的有的那一步；平常上版讀不了資料檔時也一樣。
//! - 兩份真瀏覽器檢查印的同一個問題只印一次；認問題用的詞抄自 `scripts/web-check.mjs`。
//! - README「換新版之前先試跑」的指令行，每一行都出現在 promote 裡（換版步驟的正本是 stage.sh，兩邊釘在一起）。
//!
//! 另外放一個檔，是因為只改網頁或 README 的 PR 只跑讀得到它們的測試：這幾支要跑，`stage_script.rs` 那些不用。
//!
//! 邊界：跟 `stage_script.rs` 一樣，腳本複製到暫存 git repo、配假指令跑（`stage_common`）。
//! 換到一半被中斷還有這幾種測不到：`cargo install` 自己搬檔的那一刻、真的停電（只用強制砍掉代表）、系統重起服務到一半、
//! deploy；算指紋、寫小檔、推 `releases/` 這幾步不是假指令，沒有各砍一次。
//! 備份只留最新 20 份：中斷後又做了快 20 份才再跑，會把有舊程式的那份擠掉，那次停在「沒記成」，再下一次就照常留新程式。
//! 連斷兩次、又換三個不同的版本（換乙裝好就斷、換回甲在裝之前又斷、改換丙）時，備份會留乙、配的卻是甲的紀錄：沒處理。
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "exec_file/mod.rs"]
mod exec_file;
#[path = "scratch/mod.rs"]
mod scratch;
#[path = "stage_common/mod.rs"]
mod stage_common;

use foreman::guard::prints::Installed;
use stage_common::{Hotfix, OLD, RC, Site, steps, which};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

impl Site {
    /// 照 README〈退回舊版〉那行查要用哪一份備份，回它印的位置。
    fn asked(&self) -> PathBuf {
        let readme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
        let readme = std::fs::read_to_string(readme).unwrap();
        let section = readme.split("\n### 退回舊版\n").nth(1).unwrap();
        let section = section.split("\n### ").next().unwrap();
        let mut lines = section.lines().filter(|l| l.starts_with("for b in "));
        let line = lines.next().expect("README〈退回舊版〉沒有查詢那一行");
        assert!(lines.next().is_none(), "查詢的那一行有兩行");
        let place = "/mnt/omo12t/ivan/foreman-backups";
        assert!(line.contains(place), "{line}");
        let out = Command::new("bash")
            .args(["-c", &line.replace(place, self.backups().to_str().unwrap())])
            .env("HOME", self.dir.join("home"))
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(!text.trim().is_empty(), "一份都沒印：{out:?}");
        PathBuf::from(text.trim())
    }
}

/// 測試環境的資料檔被之前裝的版本升上去、這一版讀不了：平常上版的 deploy 停在試跑時，說得出照 README 哪一段。
#[test]
fn a_deploy_that_cannot_read_the_stage_says_how_to_rebuild() {
    let s = Site::new("rebuild");
    let hint = "照 README〈測試環境〉的「測試環境裝回可用」";
    for (vars, want) in [
        ([("SELF_BAD", "1")], true),
        ([("JOURNAL", "mismatch")], false),
    ] {
        std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
        let r = s.run("deploy", &vars);
        assert_eq!(r.code, Some(1), "{}", r.all);
        assert_eq!(r.all.contains(hint), want, "{}", r.all);
    }
    // 說的那一節、那幾個字、要貼的那幾行要在 README 裡。
    let readme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    let readme = std::fs::read_to_string(readme).unwrap();
    let part = readme.split("\n### 測試環境\n").nth(1).unwrap();
    let part = part.split("\n### ").next().unwrap();
    let part = part
        .split("\n**測試環境裝回可用**")
        .nth(1)
        .expect("README〈測試環境〉沒有「測試環境裝回可用」");
    for step in ["node scripts/batch.mjs green", "setup", "deploy"] {
        assert!(part.contains(step), "README 那一段沒有 {step}");
    }
}

/// 測試環境裝過更新的版本時，急修這一版讀不了它的資料檔：急修才多印怎麼重建，而且只在試跑沒過時印。
#[test]
fn a_hotfix_says_how_to_rebuild_a_stage_that_is_too_new() {
    let h = Hotfix::new("hotfix-old-db");
    let s = &h.s;
    let hint = "照 README〈急修〉第 5 步的「測試環境太新」重建";
    let says = |vars: &[(&str, &str)]| {
        std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
        let r = s.run("deploy", vars);
        assert_eq!(r.code, Some(1), "{}", r.all);
        r.all.contains(hint)
    };
    assert!(!says(&[("SELF_BAD", "1")]));
    let good = h.pick(&h.base, &h.fix);
    h.push(&good, "2026-01-28");
    assert!(says(&[("PICKED", "0"), ("SELF_BAD", "1")]));
    assert!(!says(&[("PICKED", "0"), ("JOURNAL", "mismatch")]));
    // 說的那一節、那一步、那幾個字要在 README 裡。
    let readme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    let readme = std::fs::read_to_string(readme).unwrap();
    let part = readme
        .split("\n### 急修")
        .nth(1)
        .expect("README 沒有〈急修〉");
    let step = part.split("\n5. ").nth(1).unwrap();
    assert!(step.split("\n6. ").next().unwrap().contains("測試環境太新"));
}

/// 換到一半在每一步前後各被砍一次，照原指令再跑一次：都換得完，而且帶程式的備份裡最新那份是舊程式配舊的那一筆，
/// 照 README 那行查到的就是它。要砍哪幾步從一次正常換版的記錄取，以後多一步會自己多砍一格。
/// 拿掉 promote「只備份資料檔」的判斷、或判斷裡認「這一筆已經記了」的那半，會紅。
#[test]
fn a_promote_cut_short_anywhere_is_finished_by_running_it_again() {
    let s = Site::like_real("cut-none");
    let all = steps(&s.promote());
    // 路徑每個暫存資料夾不同，只取到第一個完整路徑之前。
    let places: BTreeSet<String> = all
        .iter()
        .map(|l| {
            l.split_once(" /")
                .map_or(l.clone(), |(a, _)| format!("{a} "))
        })
        .collect();
    assert_eq!(places.len(), all.len(), "有兩步分不開：{all:?}");
    assert!(places.len() >= 11, "{places:?}");
    // 暫存資料夾要在這條執行緒建（`scratch`），砍與再跑分幾條執行緒。
    let mut cells = Vec::new();
    for (i, at) in places.iter().enumerate() {
        for when in ["before", "after"] {
            cells.push((at, when, Site::like_real(&format!("cut-{i}-{when}"))));
        }
    }
    std::thread::scope(|scope| {
        for some in cells.chunks(cells.len().div_ceil(4)) {
            scope.spawn(move || {
                for (at, when, s) in some {
                    finished_after_a_cut(s, at, when);
                }
            });
        }
    });
}

fn finished_after_a_cut(s: &Site, at: &str, when: &str) {
    let cell = format!("{when}「{at}」");
    s.cut(at, when);
    let already = which(&s.prod_bin()) != OLD;
    let r = s.promote();
    assert_eq!(which(&s.prod_bin()), "# 第 1 版", "{cell}：裝的不是新的");
    let head = s.head();
    assert_eq!(s.installed(), Some(head.clone()), "{cell}");
    assert!(
        steps(&r).contains(&"systemctl --user restart foreman".to_string()),
        "{cell}：沒重起\n{}",
        r.log
    );
    assert_eq!(
        s.branches("releases"),
        [(RC.to_string(), head)],
        "{cell}：GitHub 上沒記正式版是哪一筆"
    );
    let kept = s.kept();
    let (place, program, commit) = kept.last().expect("沒有帶程式的備份");
    assert_eq!(
        (program.as_str(), commit.as_str()),
        (OLD, "舊的那一筆"),
        "{cell}：最新那份帶的不是舊程式：{kept:?}"
    );
    assert_eq!(&s.asked(), place, "{cell}：照 README 查到的不是那一份");
    let says = format!("這次只備份資料檔，換之前的舊程式在 {}\n", place.display());
    assert_eq!(r.all.contains(&says), already, "{cell}：{}", r.all);
}

/// 沒被中斷的照舊：每次換版都留換之前那一版，照 README 手動換過的也是。同一筆重換只備份資料檔。
/// 判斷寫成「紀錄對不上就算換到一半」的話，手動換過那段會紅。
#[test]
fn each_promote_keeps_the_version_before_it() {
    let s = Site::like_real("keep-each");
    let first = s.head();
    s.promote();
    let second = s.release(2);
    for again in [false, true] {
        let r = s.promote();
        assert_eq!(r.all.contains("這次只備份資料檔"), again, "{}", r.all);
        assert!(!r.all.contains("沒換完"), "{}", r.all);
        let (place, program, commit) = s.kept().pop().unwrap();
        assert_eq!((program.as_str(), &commit), ("# 第 1 版", &first));
        assert_eq!(s.asked(), place);
    }
    assert_eq!(s.installed(), Some(second));

    // 照 README 的步驟手動換上第 3 版：沒有人改 `installed-from`。
    let third = s.release(3);
    exec_file::copy(&s.dir.join("fake/foreman"), &s.prod_bin());
    std::fs::write(s.dir.join("prod/installed-commit"), format!("{third}\n")).unwrap();
    s.release(4);
    s.promote();
    let (place, program, commit) = s.kept().pop().unwrap();
    assert_eq!((program.as_str(), &commit), ("# 第 3 版", &third));
    assert_eq!(s.asked(), place);
}

/// 換到一半被砍，改換另一筆：說得出再往前那一版在哪，README 那行印的都不是現在裝的這一版。
#[test]
fn after_a_cut_another_version_still_leaves_a_way_back() {
    // 裝好、還沒記是哪一筆就斷：第 1 版不留，認換之前那份。
    let s = Site::like_real("cut-other-early");
    s.cut("cargo install", "after");
    s.release(2);
    let r = s.promote();
    let (old, program, _) = s.kept().pop().unwrap();
    assert_eq!(program, OLD);
    let says = format!("換之前的舊程式在 {}\n", old.display());
    assert!(r.all.contains(&says), "{}", r.all);
    assert_eq!(s.asked(), old);

    // 記了才斷：第 1 版照常留，另外說再往前那份在哪。
    let s = Site::like_real("cut-other-late");
    let first = s.head();
    s.cut("foreman service add-down-notice", "after");
    let (old, _, _) = s.kept().pop().unwrap();
    s.release(2);
    let r = s.promote();
    let says = format!(
        "上次換的 {first} 沒換完：這次照常留它的程式，再往前那一版在 {}\n",
        old.display()
    );
    assert!(r.all.contains(&says), "{}", r.all);
    let (place, program, commit) = s.kept().pop().unwrap();
    assert_eq!((program.as_str(), &commit), ("# 第 1 版", &first));
    assert_eq!(s.asked(), place);

    // 第 1 版換完，第 2 版在裝之前、或裝好就斷，換回第 1 版：要退的都是第 1 版之前那支。
    for when in ["before", "after"] {
        let s = Site::like_real(&format!("cut-back-{when}"));
        let first = s.head();
        s.promote();
        s.release(2);
        s.cut("cargo install", when);
        let now = which(&s.prod_bin());
        assert_ne!(which(&s.asked().join("program/foreman")), now, "{when}");
        s.back_to(1, &first);
        s.promote();
        assert_eq!(which(&s.prod_bin()), "# 第 1 版", "{when}");
        assert_eq!(which(&s.asked().join("program/foreman")), OLD, "{when}");
    }
}

/// 換第 2 版裝好就斷、換回第 1 版（重編過，內容不同），之後照常換第 3 版：留的是換之前那支，不會一直當成換到一半。
/// 拿掉判斷裡「上次要換的不是現在紀錄的那一筆」會紅。
#[test]
fn a_rebuilt_way_back_is_kept_by_the_next_promote() {
    let s = Site::like_real("cut-rebuilt");
    let first = s.head();
    s.promote();
    s.release(2);
    s.cut("cargo install", "after");
    s.git(&["checkout", "-q", &first]);
    s.program(11);
    s.promote();
    s.git(&["checkout", "-q", "main"]);
    s.release(3);
    let r = s.promote();
    assert!(!r.all.contains("這次只備份資料檔"), "{}", r.all);
    let (place, program, commit) = s.kept().pop().unwrap();
    assert_eq!((program.as_str(), &commit), ("# 第 11 版", &first));
    assert_eq!(s.asked(), place);
}

/// 記著的那份備份讀不到：說一句，照常留程式。旁邊留著寫到一半的 `installed-from.new`：不管它，照樣接得完，跑完也不留。
#[test]
fn a_cut_promote_copes_with_a_lost_backup_or_a_half_written_note() {
    let s = Site::like_real("cut-lost");
    s.cut("cargo install", "after");
    let (old, _, _) = s.kept().pop().unwrap();
    std::fs::rename(s.backups(), s.dir.join("disk/搬走了")).unwrap();
    let r = s.promote();
    let says = format!("上次換之前的舊程式記在 {}，現在讀不到\n", old.display());
    assert!(r.all.contains(&says), "{}", r.all);
    assert_eq!(s.kept().len(), 1, "沒有舊的可認時要照常留程式");

    let s = Site::like_real("cut-note");
    s.cut("cargo install", "after");
    let half = s.dir.join("prod/foreman.db.installed-from.new");
    std::fs::write(&half, "寫到一").unwrap();
    s.promote();
    let (place, program, _) = s.kept().pop().unwrap();
    assert_eq!(program, OLD);
    assert_eq!(s.asked(), place);
    assert!(!half.exists(), "沒有先寫旁邊再改名");
}

/// 同一個問題出現在幾段只印一次；只寫得出畫面名的問題每個畫面各留一條。認問題用的詞抄自 `scripts/web-check.mjs`。
#[test]
fn promote_prints_each_problem_once_but_keeps_each_screen() {
    let s = Site::new("promote-dedup");
    s.passed(&s.head());
    let r = s.run("promote", &[("NODE_BAD", "mixed")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    for once in [
        "主控台錯誤：TypeError",
        "安全設定攔截：script-src",
        "對比不夠 4.4",
    ] {
        assert_eq!(r.all.matches(once).count(), 1, "{once}：{}", r.all);
    }
    for screen in ["flow-1：有橫向捲動", "flow-2：有橫向捲動"] {
        assert!(r.all.contains(screen), "{screen}：{}", r.all);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts");
    let script = std::fs::read_to_string(root.join("stage.sh")).unwrap();
    let check = std::fs::read_to_string(root.join("web-check.mjs")).unwrap();
    let words: Vec<&str> = script
        .split("match($0, /(")
        .nth(1)
        .expect("stage.sh 沒有去重複那行")
        .split(")/)")
        .next()
        .unwrap()
        .split('|')
        .collect();
    assert_eq!(words.len(), 4, "{words:?}");
    for word in words {
        assert!(
            check.contains(word),
            "web-check.mjs 不再印「{word}」，stage.sh 的去重複會失效"
        );
    }
}

/// README「換新版之前先試跑」code 區塊裡的指令行（cargo、node、target/、systemctl、sha256sum 開頭），每一行都出現在 promote 裡；
/// `--db` 與 ` >` 後面的值兩邊寫法不同（README 寫路徑、腳本寫變數），比到那裡為止。換版紀錄的檔名另外對程式讀的那個。
#[test]
fn readme_steps_match_promote() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let readme = std::fs::read_to_string(root.join("README.md")).unwrap();
    let script = std::fs::read_to_string(root.join("scripts/stage.sh")).unwrap();
    let section = readme
        .split("\n### 換新版之前先試跑\n")
        .nth(1)
        .expect("README 沒有「換新版之前先試跑」")
        .split("\n### ")
        .next()
        .unwrap();
    let promote = script
        .split("cmd_promote() {")
        .nth(1)
        .expect("stage.sh 沒有 cmd_promote")
        .split("\n}\n")
        .next()
        .unwrap();
    let mut inside = false;
    let mut lines = Vec::new();
    for line in section.lines().map(str::trim) {
        if line.starts_with("```") {
            inside = !inside;
            continue;
        }
        if inside
            && ["cargo ", "node ", "target/", "systemctl ", "sha256sum "]
                .iter()
                .any(|p| line.starts_with(p))
        {
            if line.starts_with("sha256sum ") {
                let [x, db, t] = ["x", "/d/foreman.db", "t"].map(Path::new);
                let note = Installed::of(x, db, t).note;
                let name = note.file_name().unwrap().to_str().unwrap();
                assert!(line.ends_with(&format!("/{name}")), "{line} 該是 {name}");
            }
            let line = line.split(" --db ").next().unwrap();
            lines.push(line.split(" >").next().unwrap().to_string());
        }
    }
    assert!(lines.len() >= 9, "README 那節的指令行少於九行：{lines:?}");
    for line in &lines {
        assert!(
            promote.lines().any(|l| l.trim().starts_with(line.as_str())),
            "README 的「{line}」不在 stage.sh 的 promote 裡"
        );
    }
}

/// 換版的兩份真瀏覽器檢查由 promote 先一起拿一次號碼牌、再拿一次瀏覽器的鎖：兩份都拿到 `FOREMAN_BROWSER_HELD_BY` 與
/// `FOREMAN_TICKET_HELD_BY`、也真的握著那把鎖（`web-check.mjs` 核對那支真的握著就不再排）；下一步驗 Claude Code 時鎖已經放開、
/// 變數也拿掉了，牌的主人（盯著腳本的那支小程式）也收掉了：牌不會一路握到裝新版、驗 Claude Code。
#[test]
fn promote_takes_the_browser_turn_once_for_both_checks() {
    let s = Site::new("promote-browser-turn");
    s.passed(&s.head());
    s.promote();
    let state = s.dir.join("state");
    for which in ["fixtures", "real"] {
        let got = std::fs::read_to_string(state.join(format!("browser-{which}"))).unwrap();
        assert!(got.contains("lock=yes"), "{which} 那份沒握著鎖：{got}");
        assert!(
            !got.contains("held_by=無"),
            "{which} 那份沒拿到 FOREMAN_BROWSER_HELD_BY：{got}"
        );
        assert!(
            got.contains("ticket=有"),
            "{which} 那份沒拿到號碼牌的記號：{got}"
        );
    }
    // 號碼牌替兩份拿一次，而且在拿瀏覽器的鎖之前（先後見 scripts/ticket.mjs 檔頭）。
    let ticket = std::fs::read_to_string(state.join("ticket")).unwrap();
    assert_eq!(ticket.lines().count(), 1, "{ticket}");
    assert!(
        ticket.starts_with("--for ") && ticket.trim_end().ends_with("browser=free"),
        "號碼牌要在拿瀏覽器的鎖之前拿：{ticket}"
    );
    let after = std::fs::read_to_string(state.join("browser-after")).unwrap();
    assert_eq!(
        after.trim(),
        "放開了 held_by=無",
        "驗 Claude Code 時還握著瀏覽器的鎖"
    );
    let after = std::fs::read_to_string(state.join("ticket-after")).unwrap();
    assert_eq!(
        after.trim(),
        "held=無 skip=無 owner=Z",
        "驗 Claude Code 時號碼牌還握著（owner 不是 Z 是牌的主人還在）"
    );
}

/// 換版收尾只拿掉自己設的號碼牌變數：外層已經有牌（`take` 結束碼 3）時，外層傳進來的 `FOREMAN_TICKET_HELD_BY`、
/// `FOREMAN_TICKET_SKIP` 要留到驗 Claude Code 與裝新版，不然 `cargo install` 會再排一次牌；這次排滿或出錯（結束碼 1）
/// 時自己設的 `FOREMAN_TICKET_SKIP` 照樣拿掉。
#[test]
fn promote_keeps_the_outer_ticket_vars_after_the_checks() {
    type Vars<'a> = &'a [(&'a str, &'a str)];
    let cases: [(&str, Vars, &str); 3] = [
        (
            "held",
            &[("FOREMAN_TICKET_HELD_BY", "4242"), ("TICKET_RC", "3")],
            "held=4242 skip=無",
        ),
        (
            "skip",
            &[("FOREMAN_TICKET_SKIP", "1"), ("TICKET_RC", "3")],
            "held=無 skip=1",
        ),
        ("full", &[("TICKET_RC", "1")], "held=無 skip=無"),
    ];
    for (name, vars, want) in cases {
        let s = Site::new(&format!("promote-ticket-outer-{name}"));
        s.passed(&s.head());
        let r = s.run("promote", vars);
        assert_eq!(r.code, Some(0), "{name}：{}\n{}", r.all, r.log);
        let after = std::fs::read_to_string(s.dir.join("state/ticket-after")).unwrap();
        assert!(
            after.starts_with(want),
            "{name}：驗 Claude Code 時號碼牌的變數不對，要 {want}：{after}"
        );
    }
}

/// 瀏覽器那把鎖的預設路徑在 `web-check.mjs` 與 `stage.sh` 各寫一份，兩邊要一樣，不然換版拿的鎖擋不住別人。
#[test]
fn browser_lock_is_the_same_file_in_web_check_and_stage() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts");
    let check = std::fs::read_to_string(root.join("web-check.mjs")).unwrap();
    let script = std::fs::read_to_string(root.join("stage.sh")).unwrap();
    let lock = "/tmp/foreman-browser.lock";
    assert!(
        check.contains(&format!("const BROWSER_LOCK = '{lock}';")),
        "web-check.mjs 的預設鎖檔不是 {lock}"
    );
    assert!(
        script.contains(&format!("BROWSER_LOCK=${{FOREMAN_BROWSER_LOCK:-{lock}}}")),
        "stage.sh 的預設鎖檔不是 {lock}"
    );
}
