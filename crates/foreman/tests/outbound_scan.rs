//! 推分支前查金鑰（`outbound`）：改動裡藏一把誘餌、家目錄路徑、你的 email，推上去那格不過（照步驟表退回實作），
//! 假 GitHub 上沒有這條分支，原因有檔名與行號、沒有那串誘餌；在提交說明（標題）裡的停下。查的工具出問題一律不推、停下。
//! 另守「多出來的行」怎麼取：刪掉的行不查、改名算新加、行號不差一、CRLF、`.gitattributes` 寫 `-diff` 騙不過。
//! 長改動切成幾遍查（`gitleaks::scan_lines`）：好幾行的私鑰落在哪裡都擋、空行兩種送法都查、不多擋也不少擋、短改動只查一遍。
//!
//! 邊界：用假 gitleaks（`tests/fake_gitleaks/mod.rs`，看 `FOREMAN-DECOY-`；切批那幾支用照真的切批的 `BATCHES`）；
//! 推送與假 GitHub 是正式程式，切批那幾支直接叫 `outbound::check`。
//! 真的 gitleaks 那支在 `tests/outbound_real_gitleaks.rs`。拿掉推之前那段查，第一列會紅（誘餌被推上去）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::outbound::{self, OutboundSpec};
use workspace_common::exec_file;
use workspace_common::fake_gitleaks::{self, MARK};
use workspace_common::{Site, act_with, assert_passed, broken, failed, sh_git, site};

const BRANCH: &str = "foreman/1217-1";

fn push(s: &Site, run: u64) -> foreman::engine::program::message::ProgramOutcome {
    s.gh_act(&s.gh_order(1, run, "push-branch", None, &[]))
}

/// 遠端分支上整段歷史（每顆的改動與說明）。
fn remote_log(s: &Site) -> String {
    sh_git(&s.remote, &["log", "-p", BRANCH, "--not", "main"])
}

#[test]
fn a_decoy_in_the_change_is_not_pushed_and_goes_back_to_the_ai() {
    let s = site("ob-decoy");
    let decoy = format!("{MARK}aaaa");
    s.coded(
        1,
        &format!("pub fn a() {{}}\nconst K: &str = \"{decoy}\";\n"),
    );
    let why = failed(push(&s, 4));
    assert!(why.contains("src/lib.rs 第 2 行"), "{why}");
    assert!(why.contains("GitHub 權杖"), "{why}");
    assert!(!why.contains(&decoy), "原因裡有那串值：{why}");
    assert_eq!(s.remote_branch(BRANCH), None, "推上去了");
}

#[test]
fn home_paths_and_your_email_are_caught_like_keys() {
    // 家目錄後面接 `/`、`:`、行尾都算；`/home/x2` 這種接字母數字的不算。
    let home = fake_gitleaks::HOME.as_bytes();
    let has = |t: &str| outbound::has_home(t.as_bytes(), home);
    assert!(has(&format!("{}/a.txt", fake_gitleaks::HOME)));
    assert!(has(&format!("PATH={}:/usr/bin", fake_gitleaks::HOME)));
    assert!(has(&format!("cd {}", fake_gitleaks::HOME)));
    assert!(!has(&format!("{}2/a", fake_gitleaks::HOME)));
    assert!(!has(&format!("{}.bak", fake_gitleaks::HOME)));

    let s = site("ob-home");
    s.coded(1, &format!("// {}/notes.txt\n", fake_gitleaks::HOME));
    let why = failed(push(&s, 4));
    assert!(
        why.contains("src/lib.rs 第 1 行有你電腦的家目錄路徑"),
        "{why}"
    );
    assert_eq!(s.remote_branch(BRANCH), None);

    // 使用者 repo 設的 email（大小寫不同也算）。
    let s = site("ob-email");
    s.coded(1, "// 找 ME@Example.com\n");
    let why = failed(push(&s, 4));
    assert!(why.contains("有你的 email"), "{why}");
    assert_eq!(s.remote_branch(BRANCH), None);
}

/// 工作標題（提交說明第一行）裡有誘餌：AI 改不了，停下、寫怎麼辦。
#[test]
fn a_decoy_in_the_title_stops_for_you() {
    let s = site("ob-title");
    s.opened(1);
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 1; }\n").unwrap();
    let mut o = s.order(1, 3, "collect-changes");
    o.workspace.as_mut().unwrap().title = format!("修 {MARK}bbbb");
    assert_passed(act_with(&o, &mut |_| Ok(())).unwrap());
    let why = broken(push(&s, 4));
    assert!(why.contains("說明第 1 行"), "{why}");
    assert!(why.contains("按〔放棄〕後換個標題重開一件"), "{why}");
    assert_eq!(s.remote_branch(BRANCH), None);
}

/// 查的工具出問題：沒給、找不到、換掉內容、跑超過時限、印讀不懂的、回結束碼 1。都不推、停下寫原因。
#[test]
fn a_broken_scanner_never_pushes() {
    let s = site("ob-broken");
    s.coded(1, "pub fn a() { 1; }\n");
    let dir = s.dir.join("scanners");
    std::fs::create_dir_all(&dir).unwrap();
    let make = |name: &str, text: &str| {
        let p = dir.join(name);
        exec_file::write(&p, text);
        fake_gitleaks::spec(&p)
    };
    let missing = {
        let mut sp = make("gone", fake_gitleaks::DECOY);
        sp.gitleaks = dir.join("not-there");
        sp
    };
    let swapped = {
        let sp = make("swapped", fake_gitleaks::DECOY);
        exec_file::write(&sp.gitleaks, "#!/bin/sh\nexit 0\n");
        sp
    };
    let slow = OutboundSpec {
        timeout_ms: Some(300),
        ..make("slow", fake_gitleaks::SLEEP)
    };
    let cases: Vec<(Option<OutboundSpec>, &str)> = vec![
        (None, "沒給推上 GitHub 前查金鑰的工具"),
        (Some(missing), "讀不了 gitleaks"),
        (Some(swapped), "跟控制程式啟動時記下的不一樣"),
        (Some(slow), "跑超過"),
        (Some(make("garbage", fake_gitleaks::GARBAGE)), "輸出讀不懂"),
        (Some(make("code1", fake_gitleaks::CODE1)), "結束碼 1"),
    ];
    for (i, (spec, want)) in cases.into_iter().enumerate() {
        let mut o = s.gh_order(1, 4 + i as u64, "push-branch", None, &[]);
        o.outbound = spec;
        let why = broken(s.gh_act(&o));
        assert!(why.contains("不推") && why.contains(want), "{want}：{why}");
        assert_eq!(s.remote_branch(BRANCH), None, "{want}：推上去了");
    }
    // 換回好的：照常推。
    assert_passed(push(&s, 20));
    assert!(s.remote_branch(BRANCH).is_some());
}

/// 用一次就丟的暫存資料夾只有本人讀得到（重算怎麼合時裡面是專案的整份歷史），用完就不在。
/// 借查金鑰那條路看：假的工具在那個資料夾裡跑，把它在哪、權限多少寫出來。
#[test]
fn the_scratch_folder_is_only_yours_and_goes_away() {
    use foreman::outbound::gitleaks::{Blanks, Lines, Show, scan_lines};
    let s = site("ob-scratch");
    let (tool, seen) = (s.dir.join("look"), s.dir.join("seen"));
    exec_file::write(
        &tool,
        &format!(
            "#!/bin/sh\ncat > /dev/null\nstat -c '%a %n' \"$PWD\" > '{}'\necho '[]'\n",
            seen.display()
        ),
    );
    let spec = fake_gitleaks::spec(&tool);
    let got = scan_lines(&spec, "x", &[b"y"], Blanks::Both, Show::Redacted, || {
        std::time::Duration::from_secs(60)
    });
    assert!(matches!(got, Lines::Clean), "{got:?}");
    let seen = std::fs::read_to_string(seen).unwrap();
    let (mode, dir) = seen.trim().split_once(' ').unwrap();
    assert_eq!(mode, "700");
    assert!(!std::path::Path::new(dir).exists(), "{dir}");
}

/// 只查多出來的：刪掉的行有誘餌不擋；主分支上本來就有的不重查；改名算新加；行號第一行、最後一行都對；
/// CRLF 照樣抓得到；`.gitattributes` 把檔標成 `-diff` 也照查；檔名本身有誘餌也擋。
#[test]
fn only_added_lines_are_checked_and_line_numbers_are_exact() {
    let decoy = format!("{MARK}cccc");
    // 主分支上本來就有誘餌、AI 把它刪掉：不擋。
    let s = site("ob-deleted");
    s.on_main(
        "old",
        &[("old.txt", Some(format!("x\n{decoy}\n").as_bytes()))],
    );
    s.opened(1);
    std::fs::remove_file(s.ai(1).join("old.txt")).unwrap();
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 1; }\n").unwrap();
    assert_passed(s.act(1, 3, "collect-changes"));
    assert_passed(push(&s, 4));

    for (name, files, want) in [
        (
            "first",
            vec![(
                "src/lib.rs".to_string(),
                format!("{decoy}\npub fn a() {{}}\n"),
            )],
            "src/lib.rs 第 1 行",
        ),
        (
            "last",
            vec![(
                "src/lib.rs".to_string(),
                format!("pub fn a() {{}}\n\n\n{decoy}"),
            )],
            "src/lib.rs 第 4 行",
        ),
        (
            "crlf",
            vec![("win.txt".to_string(), format!("a\r\nb {decoy}\r\n"))],
            "win.txt 第 2 行",
        ),
        (
            "attr",
            vec![
                (".gitattributes".to_string(), "*.cfg -diff\n".to_string()),
                ("app.cfg".to_string(), format!("k = {decoy}\n")),
            ],
            "app.cfg 第 1 行",
        ),
        // 檔案夾了 NUL，git 自己當二進位、不列內容：照樣查得到。
        (
            "nul",
            vec![("app.cfg".to_string(), format!("\0\nk = {decoy}\n"))],
            "app.cfg 第 2 行",
        ),
        (
            "name",
            vec![(format!("{decoy}.txt"), "hi\n".to_string())],
            "新加或改過的第 1 個檔的檔名",
        ),
        // 空檔、二進位檔在 git 的差異裡沒有內容那段，檔名照樣要查。
        (
            "empty-name",
            vec![(format!("{decoy}.txt"), String::new())],
            "新加或改過的第 1 個檔的檔名",
        ),
        (
            "binary-name",
            vec![(format!("{decoy}.bin"), "\0\u{1}bin".to_string())],
            "新加或改過的第 1 個檔的檔名",
        ),
        // 檔名有空白又有引號、反斜線、tab：git 加引號、尾巴再補一個 tab，以前讀不懂就整個檔沒查、照推。
        (
            "quote",
            vec![("my \"q\" file.txt".to_string(), format!("k = {decoy}\n"))],
            "my \"q\" file.txt 第 1 行",
        ),
        (
            "backslash",
            vec![("a\\b c.txt".to_string(), format!("k = {decoy}\n"))],
            "a\\b c.txt 第 1 行",
        ),
        (
            "tab",
            vec![("t\tx y.txt".to_string(), format!("k = {decoy}\n"))],
            "t\tx y.txt 第 1 行",
        ),
    ] {
        let s = site(&format!("ob-{name}"));
        s.opened(1);
        for (path, text) in &files {
            std::fs::write(s.ai(1).join(path), text).unwrap();
        }
        assert_passed(s.act(1, 3, "collect-changes"));
        let why = failed(push(&s, 4));
        assert!(why.contains(want), "{name}：{why}");
        assert!(!why.contains(MARK), "{name}：原因裡有那串值：{why}");
        assert_eq!(s.remote_branch(BRANCH), None, "{name}");
    }

    // 改名：舊名在主分支上（乾淨），新名整份算新加（這裡新內容藏誘餌）。
    let s = site("ob-rename");
    s.opened(1);
    std::fs::remove_file(s.ai(1).join("README.md")).unwrap();
    std::fs::write(s.ai(1).join("README2.md"), format!("示範 repo\n{decoy}\n")).unwrap();
    assert_passed(s.act(1, 3, "collect-changes"));
    let why = failed(push(&s, 4));
    assert!(why.contains("README2.md 第 2 行"), "{why}");
}

/// gitleaks 對同一行回兩筆同一種：原因只列一次。
#[test]
fn two_hits_on_one_line_are_listed_once() {
    let s = site("ob-twice");
    let fake = s.dir.join("twice-gitleaks");
    exec_file::write(
        &fake,
        "#!/bin/sh\ncat >/dev/null\necho '[{\"RuleID\":\"github-pat\",\"StartLine\":2},{\"RuleID\":\"github-pat\",\"StartLine\":2}]'\nexit 42\n",
    );
    let pieces = [outbound::Piece::new(
        b"a = 1",
        "src/lib.rs 第 1 行".to_string(),
        true,
    )];
    let v = outbound::check(&fake_gitleaks::spec(&fake), &s.remote, &pieces);
    let outbound::Verdict::Hit(found) = v else {
        panic!("該查到：{v:?}");
    };
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].where_, "src/lib.rs 第 1 行");
}

/// 乾淨的照常推。
#[test]
fn clean_changes_push_as_before() {
    let s = site("ob-clean");
    let h = s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(push(&s, 4));
    assert_eq!(s.remote_branch(BRANCH).as_deref(), Some(h.as_str()));
    assert!(!remote_log(&s).contains(MARK));
}

/// 主分支的記號整理不了（上層被換成捷徑）：再試一樣，馬上停下，不當成 GitHub 回錯一直重試。
#[test]
fn a_main_mark_that_cannot_be_tidied_stops_at_once() {
    let s = site("ob-link");
    s.coded(1, "pub fn a() { 1; }\n");
    s.link_mains(1);
    let why = broken(push(&s, 4));
    assert!(why.contains("被換成捷徑"), "{why}");
    assert!(!why.contains("GitHub 一直回錯"), "{why}");
    assert_eq!(s.remote_branch(BRANCH), None);
}

/// 比對的起點被動過（兩個記號移到工作分支最新那顆、改掉加速用的提交索引）：還沒推過的提交照樣每個都查，沒推上去。
/// 乾淨的照常推得上去。
#[test]
fn a_moved_mark_does_not_shrink_what_is_scanned() {
    let bend = |c: &std::path::Path, name: &str| match name {
        "commit-graph" => workspace_common::bend_commit_graph(c),
        mark => {
            sh_git(c, &["update-ref", mark, "HEAD"]);
        }
    };
    let ways = [
        ("base", "refs/foreman/base"),
        ("main", "refs/remotes/origin/main"),
        ("graph", "commit-graph"),
    ];
    for (name, what) in ways {
        let s = site(&format!("ob-mark-{name}"));
        s.on_main("more", &[("m.txt", Some(b"m\n"))]);
        s.coded(
            1,
            &format!("pub fn a() {{}}\nconst K: &str = \"{MARK}aaaa\";\n"),
        );
        let c = s.control(1);
        bend(&c, what);
        let why = failed(push(&s, 4));
        assert!(why.contains("src/lib.rs 第 2 行"), "{name}：{why}");
        assert_eq!(s.remote_branch(BRANCH), None, "{name}：推上去了");

        let s = site(&format!("ob-mark-ok-{name}"));
        s.on_main("more", &[("m.txt", Some(b"m\n"))]);
        let head = s.coded(1, "pub fn a() { 1; }\n");
        bend(&s.control(1), what);
        assert_passed(push(&s, 4));
        assert_eq!(s.remote_branch(BRANCH), Some(head), "{name}");
    }
}

/// 每行 100 個位元組（含換行）、沒有空行的改動。
fn long_lines(n: usize) -> Vec<String> {
    (0..n)
        .map(|i| format!("{i:>6} {}", "x".repeat(92)))
        .collect()
}

/// 好幾行的一把，約 4,000 個位元組；`gap` 時中間夾一行空的。
fn block(gap: bool) -> Vec<String> {
    let own = "私鑰第幾行".repeat(5);
    let mut b = vec![fake_gitleaks::BLOCK.to_string()];
    b.extend((0..50).map(|_| own.clone()));
    if gap {
        b.insert(25, String::new());
    }
    b.push(fake_gitleaks::BLOCK_END.to_string());
    b
}

/// 查這幾行，回查到的每一筆在第幾行（從 1 起算，照訊息的順序）；沒查到回空的，出錯就停。
fn found_at(s: &Site, spec: &OutboundSpec, lines: &[String]) -> Vec<usize> {
    let pieces: Vec<outbound::Piece> = (lines.iter().enumerate())
        .map(|(i, l)| {
            outbound::Piece::new(l.as_bytes(), format!("src/big.rs 第 {} 行", i + 1), true)
        })
        .collect();
    match outbound::check(spec, &s.remote, &pieces) {
        outbound::Verdict::Clean => Vec::new(),
        outbound::Verdict::Hit(found) => found
            .iter()
            .map(|f| {
                let n = f.where_.strip_prefix("src/big.rs 第 ").unwrap();
                n.strip_suffix(" 行像金鑰")
                    .or(n.strip_suffix(" 行"))
                    .unwrap()
                    .parse()
                    .unwrap()
            })
            .collect(),
        other => panic!("沒查完：{other:?}"),
    }
}

fn cutting(s: &Site, name: &str, text: &str) -> OutboundSpec {
    let tool = s.dir.join(name);
    exec_file::write(&tool, text);
    fake_gitleaks::spec(&tool)
}

/// 改動很長時 gitleaks 自己會切批（`fake_gitleaks::BATCHES` 照真的切），切到一把好幾行的私鑰就整把漏。
/// 送去的字由我們切成三遍、切點錯開：私鑰從前面挪到後面、每次挪得比它短，每一次都擋下、指到那把的第一行、只列一次。
/// 少查拿掉空行那兩遍的任一遍、兩遍切在同一處，這支紅；中間夾一行空的那把，改成空行照送也紅。
#[test]
fn a_key_anywhere_in_a_long_change_is_caught() {
    let s = site("ob-long");
    let spec = cutting(&s, "batches", fake_gitleaks::BATCHES);
    // 後面緊接一行很長的（它前面那批很短）、改動裡夾空白行。
    let after: [Vec<String>; 3] = [
        Vec::new(),
        vec!["y".repeat(15_000)],
        vec!["z".repeat(24_000)],
    ];
    for total in [300, 600] {
        for gap in [false, true] {
            for tail in &after {
                for before in (0..=total).step_by(10) {
                    let mut lines = long_lines(total);
                    if total == 600 {
                        // 改動自己也有空白行。
                        for i in (37..total).step_by(137).rev() {
                            lines.insert(i, String::new());
                        }
                    }
                    let at = before.min(lines.len());
                    let key = block(gap);
                    lines.splice(at..at, key.iter().cloned().chain(tail.iter().cloned()));
                    let got = found_at(&s, &spec, &lines);
                    assert_eq!(
                        got,
                        [at + 1],
                        "共 {total} 行、私鑰前面 {at} 行、中間夾空行 {gap}、後面緊接 {} 個位元組",
                        tail.first().map_or(0, String::len)
                    );
                }
            }
        }
    }
    // 兩把：訊息照行號排（不是照哪一遍先查到）。
    for first in (0..300).step_by(10) {
        let mut lines = long_lines(600);
        let second = first + 150;
        lines.splice(second..second, block(false));
        lines.splice(first..first, block(false));
        let b = block(false).len();
        assert_eq!(
            found_at(&s, &spec, &lines),
            [first + 1, second + b + 1],
            "第一把前面 {first} 行"
        );
    }
}

/// 短改動只查一遍、原本的空行照送；長改動另有一遍照送：`FOREMAN-GAP` 那行下一行是空的才報得到。
/// `FOREMAN-PAIR` 兩行緊接、剛好被照送那遍切開時，拿掉空行那兩遍要接得住（只收私鑰會紅）；
/// `FOREMAN-JOIN` 兩行原本隔著空行，拿掉空行才相鄰，不算（不多擋）。
#[test]
fn blank_lines_are_checked_both_ways_in_a_long_change() {
    use fake_gitleaks::{GAP, JOIN, JOIN_END, PAIR, PAIR_END, SPAN, SPAN_END};
    let s = site("ob-blanks");
    let spec = cutting(&s, "batches", fake_gitleaks::BATCHES);
    let pad = |t: &str| format!("{t:<99}");

    // 不放在切點正上方：切點前插的空行也會讓它報。
    let mut short = long_lines(10);
    short.splice(3..3, [pad(&format!("token = {GAP}")), String::new()]);
    assert_eq!(found_at(&s, &spec, &short), [4], "短改動");
    let mut long = long_lines(500);
    long.splice(160..160, [pad(&format!("token = {GAP}")), String::new()]);
    assert_eq!(found_at(&s, &spec, &long), [161], "長改動");

    // 跨過空行的一筆：空行照送那遍報的範圍中間有空行，照收（只有拿掉空行那兩遍才看中間有沒有空行）。
    let mut short = long_lines(10);
    short.splice(3..3, [pad(SPAN), String::new(), pad(SPAN_END)]);
    assert_eq!(found_at(&s, &spec, &short), [4], "短改動跨空行");
    let mut long = long_lines(500);
    long.splice(260..260, [pad(SPAN), String::new(), pad(SPAN_END)]);
    assert_eq!(found_at(&s, &spec, &long), [261], "長改動跨空行");

    // 每行 100 個位元組：照送那遍每 200 行切一刀。切點前後幾行都試。
    for at in 190..=210 {
        let mut lines = long_lines(500);
        lines[at - 1] = pad(&format!("api_key = {PAIR}"));
        lines[at] = pad(PAIR_END);
        assert_eq!(found_at(&s, &spec, &lines), [at], "第 {at} 行");
    }

    let mut lines = long_lines(500);
    lines.splice(250..250, [pad(JOIN), String::new(), pad(JOIN_END)]);
    assert_eq!(found_at(&s, &spec, &lines), Vec::<usize>::new());
}

/// 改動不到 2 萬個位元組時 gitleaks 一口氣讀完、不會切，只叫一次；長的才叫三遍。
#[test]
fn a_short_change_is_checked_once() {
    let s = site("ob-once");
    let count = s.dir.join("count");
    let spec = cutting(&s, "counted", &fake_gitleaks::counted(&count));
    let calls = |lines: &[String]| {
        let _ = std::fs::remove_file(&count);
        assert_eq!(found_at(&s, &spec, lines), Vec::<usize>::new());
        std::fs::read_to_string(&count).unwrap().lines().count()
    };
    assert_eq!(calls(&long_lines(190)), 1);
    assert_eq!(calls(&long_lines(500)), 3);
}

/// gitleaks 說固定開頭那行像金鑰：對不回去，照舊出錯、不送。
#[test]
fn a_hit_on_the_fixed_first_line_is_an_error() {
    let s = site("ob-head");
    let hit = r#"[{"RuleID":"x","StartLine":1,"EndLine":1}]"#;
    let spec = cutting(
        &s,
        "first",
        &format!("#!/bin/sh\ncat > /dev/null\necho '{hit}'\nexit 42\n"),
    );
    for n in [5, 500] {
        let pieces: Vec<outbound::Piece> = (long_lines(n).iter())
            .map(|l| outbound::Piece::new(l.as_bytes(), "x".to_string(), true))
            .collect();
        let v = outbound::check(&spec, &s.remote, &pieces);
        assert!(
            matches!(&v, outbound::Verdict::Error { why, .. } if why.contains("對不回去")),
            "{n} 行：{v:?}"
        );
    }
}
