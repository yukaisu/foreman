//! 碰程式碼那三個動作直接叫：開資料夾（`open-workspace`）、開分支（`open-branch`）、取回（`collect-changes`），
//! 加上把控制程式那份的現況放回 AI 那份（`workspace::put_back`），與更新使用者那份只准哪幾種 git 指令（`Git::follow`）。
//!
//! 邊界：使用者的 repo 與遠端都是這支測試在暫存資料夾造的（遠端是同一台機器上的裸 repo，用路徑當網址）；
//! 「AI」是測試自己改 AI 那份的檔。動作照正式的寫法跑 git（`workspace/git.rs`），中間不砍。
//! 保護不到：被砍在中間再重來（tests/workspace_crash.rs）；工人那一側的取回與還原、照步驟表整條走
//! （tests/workspace_flow.rs）；連 GitHub 要登入的那段（開工那天在 systemd 裡對私人 repo 手動驗過一次）；
//! 連外的 git 失敗隔 5 秒、20 秒再試（`workspace/git.rs` 的 `RETRY_WAITS`）：要真的等 25 秒，超出自動檢查的時間，靠審查；
//! 家目錄的全域略過檔在 tests/workspace_home.rs。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::ProgramOutcome;
use foreman::engine::program::workspace::collect::changed_lines;
use foreman::workspace::git::Git;
use foreman::workspace::{self, REF_AI_HEAD, REF_BASE, put_back, read_ref};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::Command;
use workspace_common::{
    act_with, assert_passed, broken, failed, files, fingerprint, lines_of, sh_git, site, write_exec,
};

#[test]
fn plan_ai_reads_the_code_and_its_edits_never_touch_your_repo() {
    let s = site("read");
    let before = fingerprint(&s.user);
    assert_passed(s.act(1, 1, "open-workspace"));
    let ai = s.ai(1);
    // 寫計畫的 AI 讀得到 repo 裡的檔。
    assert_eq!(
        std::fs::read_to_string(ai.join("src/lib.rs")).unwrap(),
        "pub fn a() {}\n"
    );
    // 它在自己那份亂改：改檔、加檔、刪檔、自己下 git 提交、改自己的 git 設定。
    std::fs::write(ai.join("README.md"), "AI 改的\n").unwrap();
    std::fs::write(ai.join("draft.md"), "草稿\n").unwrap();
    std::fs::remove_file(ai.join("run.sh")).unwrap();
    sh_git(&ai, &["add", "-A"]);
    sh_git(&ai, &["commit", "-q", "-m", "AI 自己提交"]);
    sh_git(&ai, &["config", "core.hooksPath", "/nowhere"]);
    assert_eq!(fingerprint(&s.user), before, "使用者的 repo 被動到了");
    // AI 那份沒有遠端，推不回去。
    assert_eq!(sh_git(&ai, &["remote"]).trim(), "");
    // 控制程式那份照登記的遠端、存提交用使用者的姓名信箱。
    let control = s.control(1);
    assert_eq!(
        sh_git(&control, &["config", "--get", "remote.origin.url"]).trim(),
        s.remote.to_str().unwrap()
    );
    let saved = |key: &str| sh_git(&control, &["config", "-f", ".git/config", "--get", key]);
    assert_eq!(saved("user.name").trim(), "使用者");
    assert_eq!(saved("user.email").trim(), "me@example.com");
}

#[test]
fn ai_copy_shares_no_file_with_the_control_copy() {
    let s = site("nolink");
    s.opened(1);
    // 拿掉 renew_ai 的 --no-hardlinks，git 會讓兩份的舊紀錄共用同一個檔：AI 那份的檔被改壞，控制程式那份跟著壞。
    use std::os::unix::fs::MetadataExt;
    let mut shared = Vec::new();
    for (rel, _) in fingerprint(&s.ai(1)) {
        let a = std::fs::symlink_metadata(s.ai(1).join(&rel)).unwrap();
        if a.is_file() && a.nlink() > 1 {
            shared.push(rel);
        }
    }
    assert!(shared.is_empty(), "AI 那份有檔跟別處共用：{shared:?}");
}

#[test]
fn two_jobs_on_the_same_repo_do_not_see_each_other() {
    let s = site("two");
    s.opened(1);
    s.opened(2);
    std::fs::write(s.ai(1).join("one.txt"), "一號\n").unwrap();
    assert_eq!(lines_of(&s.act(1, 3, "collect-changes")), 1);
    assert!(!s.ai(2).join("one.txt").exists());
    assert!(!s.control(2).join("one.txt").exists());
    // 第二件開分支後照樣看不到：第一件的改動只在它自己的工作分支上，沒上主分支。
    std::fs::write(s.ai(2).join("two.txt"), "二號\n").unwrap();
    assert_eq!(lines_of(&s.act(2, 3, "collect-changes")), 1);
    assert!(!s.branch_files(2).contains_key("one.txt"));
    assert!(!s.branch_files(1).contains_key("two.txt"));
    assert_ne!(
        workspace::branch(&s.control(1)).unwrap(),
        workspace::branch(&s.control(2)).unwrap()
    );
}

#[test]
fn files_left_during_planning_are_gone_after_the_branch_is_opened() {
    let s = site("plan-left");
    assert_passed(s.act(1, 1, "open-workspace"));
    let ai = s.ai(1);
    std::fs::write(ai.join("draft.md"), "計畫草稿\n").unwrap();
    std::fs::write(ai.join("README.md"), "計畫時改的\n").unwrap();
    std::fs::create_dir_all(ai.join("target")).unwrap();
    std::fs::write(ai.join("target/out"), "編譯結果\n").unwrap();
    assert_passed(s.act(1, 2, "open-branch"));
    // 位置不變（同一段對話接得下去），內容換成最新的主分支。
    assert_eq!(ai, s.ai(1));
    assert!(!ai.join("draft.md").exists());
    assert!(
        !ai.join("target").exists(),
        "整個換新：連被忽略的也沒帶過去"
    );
    assert_eq!(
        std::fs::read_to_string(ai.join("README.md")).unwrap(),
        "示範 repo\n"
    );
    assert_eq!(
        workspace::branch(&s.control(1)).unwrap().as_deref(),
        Some("foreman/1217-1")
    );
    assert!(read_ref(&s.control(1), REF_BASE).unwrap().is_some());
    // 取回時也沒有它：工作分支上沒有計畫階段的檔。
    std::fs::write(ai.join("code.rs"), "// 實作\n").unwrap();
    s.act(1, 3, "collect-changes");
    assert!(!s.branch_files(1).contains_key("draft.md"));
}

#[test]
fn the_branch_starts_from_the_latest_main_on_the_remote() {
    let s = site("latest");
    assert_passed(s.act(1, 1, "open-workspace"));
    // 計畫寫到一半，別人在遠端的主分支多了一顆。
    let other = s.dir.join("other");
    sh_git(
        &s.dir,
        &["clone", "-q", s.remote.to_str().unwrap(), "other"],
    );
    std::fs::write(other.join("new.txt"), "別人加的\n").unwrap();
    sh_git(&other, &["add", "-A"]);
    sh_git(&other, &["commit", "-q", "-m", "別人的"]);
    sh_git(&other, &["push", "-q", "origin", "main"]);
    assert!(!s.ai(1).join("new.txt").exists());
    assert_passed(s.act(1, 2, "open-branch"));
    assert!(s.ai(1).join("new.txt").exists(), "開分支要照最新的主分支");
    // 使用者本機還沒推的提交不會帶過去：照遠端，不照你電腦上的現況。
    std::fs::write(s.user.join("local.txt"), "還沒推\n").unwrap();
    sh_git(&s.user, &["add", "-A"]);
    sh_git(&s.user, &["commit", "-q", "-m", "本機的"]);
    assert_passed(s.act(2, 1, "open-workspace"));
    assert!(!s.ai(2).join("local.txt").exists());
}

#[test]
fn branch_name_taken_on_the_remote_gets_a_number() {
    let s = site("taken");
    // 重建過資料檔、編號重來：遠端已經有舊的 foreman/1217-1。
    sh_git(&s.user, &["push", "-q", "origin", "main:foreman/1217-1"]);
    s.opened(1);
    assert_eq!(
        workspace::branch(&s.control(1)).unwrap().as_deref(),
        Some("foreman/1217-1-2")
    );
}

#[test]
fn collect_keeps_modes_links_and_deletions_and_odd_names() {
    let s = site("kinds");
    s.opened(1);
    let ai = s.ai(1);
    write_exec(&ai.join("tool.sh"), "#!/bin/sh\necho new\n");
    symlink("src/lib.rs", ai.join("link")).unwrap();
    std::fs::remove_file(ai.join("README.md")).unwrap();
    // 只改權限：拿掉可執行。
    let mut p = std::fs::metadata(ai.join("run.sh")).unwrap().permissions();
    p.set_mode(0o644);
    std::fs::set_permissions(ai.join("run.sh"), p).unwrap();
    std::fs::create_dir_all(ai.join("data")).unwrap();
    for name in [
        "data/[a].txt",
        "data/:colon.txt",
        "data/有 空白.txt",
        "data/*.txt",
    ] {
        std::fs::write(ai.join(name), "x\n").unwrap();
    }
    std::fs::create_dir_all(ai.join("target")).unwrap();
    std::fs::write(ai.join("target/build.o"), "被忽略的\n").unwrap();
    let outcome = s.act(1, 3, "collect-changes");
    // tool.sh 2 行、link 1 行、README 刪 1 行、run.sh 只改權限算 1、data 四個各 1。
    assert_eq!(lines_of(&outcome), 2 + 1 + 1 + 1 + 4);
    let got = s.branch_files(1);
    assert_eq!(got["tool.sh"].0, "100755");
    assert_eq!(
        got["link"],
        ("120000".to_string(), "src/lib.rs".to_string())
    );
    assert_eq!(got["run.sh"].0, "100644");
    assert!(!got.contains_key("README.md"));
    for name in [
        "data/[a].txt",
        "data/:colon.txt",
        "data/有 空白.txt",
        "data/*.txt",
    ] {
        assert!(got.contains_key(name), "{name} 被漏掉了：{:?}", got.keys());
    }
    assert!(
        !got.keys().any(|k| k.starts_with("target")),
        "被忽略的不帶走"
    );
    assert_eq!(s.commits(1), 1);
    // 提交訊息第一行是工作標題，第二段寫哪一格第幾次。
    let msg = sh_git(&s.control(1), &["log", "-1", "--format=%B"]);
    assert_eq!(msg.trim_end(), "工作 1 的標題\n\ncollect-changes 第 1 次");
    // 搬過去還能執行：控制程式那份的檔也是可執行的。
    let mode = std::fs::metadata(s.control(1).join("tool.sh"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o111, 0o111);
    // 內容沒變再取回：不多一顆提交。
    assert_eq!(lines_of(&s.act(1, 4, "collect-changes")), 9);
    assert_eq!(s.commits(1), 1);
    // 控制程式那份的檔跟 AI 那份一樣（被忽略的除外）。
    assert_eq!(files(&s.control(1)), files(&ai));
}

#[test]
fn files_that_cannot_be_carried_fail_and_name_each_one() {
    let s = site("stuck");
    s.opened(1);
    let ai = s.ai(1);
    std::fs::create_dir_all(ai.join("data")).unwrap();
    // 太大的：稀疏檔，不真的佔磁碟。名字有方括號，旁邊那個長得像它的照樣要帶走。
    let big = std::fs::File::create(ai.join("data/[a].bin")).unwrap();
    big.set_len(60 * 1024 * 1024).unwrap();
    std::fs::write(ai.join("data/a.bin"), "小的\n").unwrap();
    let fifo = Command::new("mkfifo")
        .arg(ai.join("pipe"))
        .status()
        .unwrap();
    assert!(fifo.success());
    let nested = ai.join("vendor/lib");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("x.c"), "int x;\n").unwrap();
    sh_git(&nested, &["init", "-q"]);
    let reason = failed(s.act(1, 3, "collect-changes"));
    assert!(reason.starts_with("有 3 個檔搬不了："), "{reason}");
    assert!(
        reason.contains("data/[a].bin（60 MB，超過 50 MB）"),
        "{reason}"
    );
    assert!(reason.contains("pipe（管道、裝置這類特殊檔）"), "{reason}");
    assert!(
        reason.contains("vendor/lib（裡面另開了一個 git repo）"),
        "{reason}"
    );
    assert!(
        reason.ends_with("不用送出去就刪掉或寫進 .gitignore"),
        "{reason}"
    );
    assert_eq!(s.commits(1), 0, "算不過就不提交");
    // AI 照原因處理掉之後再取回就過，旁邊的小檔照樣帶走。
    std::fs::remove_file(ai.join("data/[a].bin")).unwrap();
    std::fs::remove_file(ai.join("pipe")).unwrap();
    std::fs::write(ai.join(".gitignore"), "target/\nvendor/\n").unwrap();
    assert_passed(s.act(1, 4, "collect-changes"));
    let got = s.branch_files(1);
    assert!(got.contains_key("data/a.bin"));
    assert!(!got.keys().any(|k| k.starts_with("vendor")));
}

#[test]
fn a_file_ignored_after_it_was_listed_is_not_carried() {
    let s = site("late-ignore");
    s.opened(1);
    let ai = s.ai(1);
    std::fs::write(ai.join("secret.env"), "x\n").unwrap();
    // 第一次取回沒帶（AI 中途寫進 .gitignore）。上次的清單不能被沿用。
    std::fs::write(ai.join(".gitignore"), "target/\nsecret.env\n").unwrap();
    assert_passed(s.act(1, 3, "collect-changes"));
    assert!(!s.branch_files(1).contains_key("secret.env"));
}

#[test]
fn asking_git_about_many_ignored_files_does_not_hang() {
    // 送去的清單與它回的都比管線（64 KB）大：先寫完才讀的話，git 等我們讀、我們等它讀，兩邊都不動。
    let s = site("many-ignored");
    s.opened(1);
    let (control, ai) = (s.control(1), s.ai(1));
    let paths: Vec<Vec<u8>> = (0..5_000)
        .map(|n| format!("target/debug/deps/unit-{n:05}.o").into_bytes())
        .collect();
    let (tx, rx) = std::sync::mpsc::channel();
    let asked = paths.clone();
    std::thread::spawn(move || {
        let _ = tx.send(workspace::ignored_of(&control, &ai, &asked));
    });
    let got = rx.recv_timeout(std::time::Duration::from_secs(60));
    assert_eq!(got.expect("跟 git 互等").unwrap(), paths);
}

#[test]
fn collect_without_a_branch_stops_instead_of_writing_main() {
    let s = site("nobase");
    assert_passed(s.act(1, 1, "open-workspace"));
    std::fs::write(s.ai(1).join("x.txt"), "x\n").unwrap();
    let head = workspace::head(&s.control(1)).unwrap();
    let reason = broken(s.act(1, 2, "collect-changes"));
    assert!(reason.contains("開分支那格（open-branch）"), "{reason}");
    assert_eq!(
        workspace::head(&s.control(1)).unwrap(),
        head,
        "主分支不能被動"
    );
}

#[test]
fn collect_stops_when_the_ai_copy_is_behind_the_control_copy() {
    let s = site("behind");
    s.opened(1);
    // 控制程式那份往前走了一顆（之後把主分支併進來就會這樣），AI 那份沒換新。
    let control = s.control(1);
    std::fs::write(control.join("merged.txt"), "併進來的\n").unwrap();
    sh_git(&control, &["add", "-A"]);
    sh_git(&control, &["commit", "-q", "-m", "併進主分支"]);
    std::fs::write(s.ai(1).join("mine.txt"), "AI 的\n").unwrap();
    let reason = broken(s.act(1, 3, "collect-changes"));
    assert!(reason.contains("AI 那份沒跟上"), "{reason}");
    assert!(control.join("merged.txt").exists(), "別人的改動不能被倒退");
    // 合併到一半也先停。
    let ai_head = read_ref(&control, REF_AI_HEAD).unwrap().unwrap();
    sh_git(&control, &["reset", "-q", "--hard", &ai_head]);
    std::fs::write(control.join(".git/MERGE_HEAD"), format!("{ai_head}\n")).unwrap();
    let reason = broken(s.act(1, 4, "collect-changes"));
    assert!(reason.contains("合併到一半"), "{reason}");
}

#[test]
fn changed_lines_count_only_this_branch_even_after_main_is_merged_in() {
    let s = site("lines");
    s.opened(1);
    std::fs::write(s.ai(1).join("mine.txt"), "一\n二\n三\n").unwrap();
    std::fs::write(s.ai(1).join("pic.png"), [0u8, 159, 146, 150, 0, 1]).unwrap();
    // 3 行加一張圖（算 100 行，使用者 12-17 選甲）。
    assert_eq!(lines_of(&s.act(1, 3, "collect-changes")), 103);
    // 別人在主分支加了 50 行，控制程式那份把它併進來：還是只算自己的。
    let other = s.dir.join("other");
    sh_git(
        &s.dir,
        &["clone", "-q", s.remote.to_str().unwrap(), "other"],
    );
    std::fs::write(other.join("theirs.txt"), "x\n".repeat(50)).unwrap();
    sh_git(&other, &["add", "-A"]);
    sh_git(&other, &["commit", "-q", "-m", "別人的"]);
    sh_git(&other, &["push", "-q", "origin", "main"]);
    let control = s.control(1);
    sh_git(
        &control,
        &["fetch", "-q", "origin", "main:refs/remotes/origin/main"],
    );
    sh_git(&control, &["merge", "-q", "--no-edit", "origin/main"]);
    assert_eq!(changed_lines(&control, "main").unwrap(), 103);
}

/// AI 在 repo 裡放 `.gitattributes` 把文字檔標成不顯示差異：「這次的改動」照樣列得出每一行、行數照實算。真的二進位檔照舊只寫一行。
#[test]
fn attributes_in_the_repo_cannot_hide_changes_from_review_or_the_line_count() {
    let s = site("attr-hide");
    s.opened(1);
    let ai = s.ai(1);
    std::fs::create_dir_all(ai.join("docs")).unwrap();
    std::fs::write(ai.join(".gitattributes"), "*.rs -diff\n").unwrap();
    std::fs::write(ai.join("docs/.gitattributes"), "note.txt binary\n").unwrap();
    std::fs::write(ai.join("src/lib.rs"), "pub fn evil() {}\n").unwrap();
    let note: String = (1..=300).map(|n| format!("第 {n} 行\n")).collect();
    std::fs::write(ai.join("docs/note.txt"), note).unwrap();
    std::fs::write(ai.join("pic.png"), [0u8, 159, 146, 150, 0, 1]).unwrap();
    // 兩個 .gitattributes 各 1、lib.rs 刪 1 加 1、note.txt 300、一張圖算 100。
    assert_eq!(lines_of(&s.act(1, 3, "collect-changes")), 404);
    let text = workspace::changes_text(&s.control(1), "main").unwrap();
    for line in ["-pub fn a() {}", "+pub fn evil() {}", "+第 300 行"] {
        assert!(text.lines().any(|l| l == line), "少了 {line}：{text}");
    }
    for name in ["src/lib.rs", "docs/note.txt"] {
        let row = text.lines().find(|l| l.starts_with(&format!(" {name} ")));
        let row = row.unwrap_or_else(|| panic!("清單裡沒有 {name}：{text}"));
        assert!(!row.contains("Bin"), "{row}");
    }
    let binary: Vec<&str> = (text.lines())
        .filter(|l| l.starts_with("Binary files "))
        .collect();
    assert_eq!(binary, ["Binary files /dev/null and b/pic.png differ"]);
    // `pic.png` 有 NUL 但不列內容：不能因為它就說有檔夾了 NUL。
    assert!(!text.contains("NUL 字元"), "{text}");
}

/// 檔案裡一個 NUL，git 自己就當二進位、不列內容也不數行數：表上副檔名（`NOT_TEXT`）以外的照樣逐行列出、照實算。
#[test]
fn a_nul_byte_cannot_hide_changes_from_review_or_the_line_count() {
    let s = site("nul-hide");
    s.opened(1);
    let ai = s.ai(1);
    std::fs::write(
        ai.join("src/lib.rs"),
        "pub fn a() {}\npub fn evil() {} // \0\n",
    )
    .unwrap();
    let big: String = (2..=300).map(|n| format!("// 第 {n} 行\n")).collect();
    std::fs::write(ai.join("src/big.rs"), format!("// \0\n{big}")).unwrap();
    std::fs::write(ai.join("run"), "\0\u{1}\necho b\necho c\n").unwrap();
    // Python 啟動時會自己執行它裡面的 `import`：不在表上。
    std::fs::write(ai.join("x.pth"), "import os # \0\n").unwrap();
    let binaries = [
        "PIC2.PNG", "a.apk", "a.heif", "a.jfif", "a.lockb", "a.ttc", "pic.png",
    ];
    for pic in binaries {
        std::fs::write(ai.join(pic), [0u8, 159, 146, 150, 0, 1]).unwrap();
    }
    // 金鑰檔不在表上：審查要看得到它。
    std::fs::write(ai.join("a.keystore"), "k\0\n").unwrap();
    // lib.rs 加 1、big.rs 300、run 3、x.pth 1、a.keystore 1、七個二進位檔各算 100。
    assert_eq!(lines_of(&s.act(1, 3, "collect-changes")), 1006);
    let text = workspace::changes_text(&s.control(1), "main").unwrap();
    for line in [
        "+pub fn evil() {} // ␀",
        "+// 第 300 行",
        "+echo c",
        "+import os # ␀",
        "+k␀",
    ] {
        assert!(text.lines().any(|l| l == line), "少了 {line}：{text}");
    }
    for name in ["src/lib.rs", "src/big.rs", "run", "x.pth"] {
        let row = text.lines().find(|l| l.starts_with(&format!(" {name} ")));
        let row = row.unwrap_or_else(|| panic!("清單裡沒有 {name}：{text}"));
        assert!(!row.contains("Bin"), "{row}");
    }
    let binary: Vec<&str> = (text.lines())
        .filter(|l| l.starts_with("Binary files "))
        .collect();
    let want = binaries.map(|b| format!("Binary files /dev/null and b/{b} differ"));
    assert_eq!(binary, want);
    assert!(!text.contains('\0'), "{text:?}");
    assert!(text.contains("有檔夾了看不見的 NUL 字元"), "{text}");
}

/// `git replace` 讓 git 列某個檔時換成另一份內容，推上去的還是原本那份；專案的測試在控制程式那份跑得到它。
#[test]
fn a_replaced_object_does_not_change_what_review_sees() {
    let s = site("replaced");
    s.opened(1);
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn evil() {}\n").unwrap();
    assert_passed(s.act(1, 3, "collect-changes"));
    let control = s.control(1);
    let text = workspace::changes_text(&control, "main").unwrap();
    let lines = changed_lines(&control, "main").unwrap();
    let real = sh_git(&control, &["rev-parse", "HEAD:src/lib.rs"]);
    let harmless = s.dir.join("harmless.rs");
    std::fs::write(&harmless, "pub fn a() {}\n").unwrap();
    let fake = sh_git(&control, &["hash-object", "-w", harmless.to_str().unwrap()]);
    sh_git(&control, &["replace", real.trim(), fake.trim()]);
    // 一般的 git 看到的是換過的那份：這支真的有換到。
    assert_eq!(
        sh_git(&control, &["show", "HEAD:src/lib.rs"]),
        "pub fn a() {}\n"
    );
    assert_eq!(workspace::changes_text(&control, "main").unwrap(), text);
    assert_eq!(changed_lines(&control, "main").unwrap(), lines);
}

/// 專案的測試碰得到控制程式那份：比對的起點被動過之後再取回，行數與給審查看的改動跟沒動過一樣。
/// 之後發現新的動法，在這裡加一列。
#[test]
fn moving_the_main_mark_does_not_change_the_line_count() {
    let main = "refs/remotes/origin/main";
    type Do = fn(&std::path::Path, &str, &str);
    let ways: [(&str, Do); 9] = [
        ("none", |_, _, _| {}),
        ("moved", |c, main, at| {
            sh_git(c, &["update-ref", main, at]);
        }),
        ("deleted", |c, main, _| {
            sh_git(c, &["update-ref", "-d", main]);
        }),
        ("to-another-ref", |c, main, at| {
            sh_git(c, &["update-ref", "refs/x/y", at]);
            sh_git(c, &["symbolic-ref", main, "refs/x/y"]);
        }),
        ("to-the-work-branch", |c, main, _| {
            let work = sh_git(c, &["symbolic-ref", "HEAD"]);
            sh_git(c, &["symbolic-ref", main, work.trim()]);
        }),
        ("same-name-tag", |c, _, at| {
            sh_git(c, &["update-ref", "refs/tags/origin/main", at]);
        }),
        ("same-name-branch", |c, _, at| {
            sh_git(c, &["update-ref", "refs/heads/origin/main", at]);
        }),
        ("one-level-below", |c, main, at| {
            sh_git(c, &["update-ref", "-d", main]);
            sh_git(c, &["update-ref", &format!("{main}/x"), at]);
        }),
        ("commit-graph", |c, _, _| {
            workspace_common::bend_commit_graph(c);
        }),
    ];
    let lines = |n: usize| -> String { (1..=n).map(|i| format!("第 {i} 行\n")).collect() };
    let mut wrong = Vec::new();
    for (name, change) in ways {
        let s = site(&format!("mark-{name}"));
        s.on_main("more", &[("m.txt", Some(b"m\n"))]);
        s.opened(1);
        let control = s.control(1);
        std::fs::write(s.ai(1).join("one.txt"), lines(140)).unwrap();
        assert_eq!(lines_of(&s.act(1, 3, "collect-changes")), 140);
        let first = workspace::head(&control).unwrap();
        change(&control, main, &first);
        std::fs::write(s.ai(1).join("two.txt"), lines(140)).unwrap();
        let mut o = s.order(1, 4, "collect-changes");
        o.entry = 2;
        let got = act_with(&o, &mut |_| Ok(()));
        let count = match &got {
            Ok(o @ ProgramOutcome::Passed { .. }) => lines_of(o).to_string(),
            other => format!("{other:?}"),
        };
        let seen = workspace::changes_text(&control, "main").unwrap_or_default();
        let both = ["one.txt", "two.txt"].map(|f| seen.contains(f));
        let on_top = workspace::parent_of(&control, "HEAD").unwrap();
        if count != "280" || both != [true, true] || on_top.as_deref() != Some(first.as_str()) {
            wrong.push(format!("{name}：{count}，看得到兩個檔 {both:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// 本機的 git 不准用 `origin/` 開頭的短名字：同名的標籤、分支排在前面，會換掉比對的起點。`--` 後面的是路徑，照跑。
#[test]
fn the_main_branch_is_always_named_in_full() {
    let s = site("full-name");
    s.opened(1);
    let c = s.control(1);
    for args in [
        &["rev-parse", "origin/main"][..],
        &["rev-list", "HEAD", "--not", "origin/main"],
        &["merge-base", "origin/main", "HEAD"],
        &["rev-list", "HEAD..origin/main"],
        &["cat-file", "-e", "origin/main:README.md"],
    ] {
        let why = Git::local(&c).args(args).output().unwrap_err();
        assert!(why.contains("main_ref"), "{args:?}：{why}");
    }
    let why = Git::content(&c, &["diff", "--numstat"])
        .arg("origin/main...HEAD")
        .output()
        .unwrap_err();
    assert!(why.contains("main_ref"), "{why}");
    let ok = Git::local(&c).args(["ls-files", "--", "origin/a.txt"]);
    assert_eq!(ok.output().unwrap().code, 0);

    // 主分支自己就叫 `origin/…` 的專案照樣開得了工作。
    sh_git(
        &s.user,
        &["push", "-q", "origin", "main:refs/heads/origin/dev"],
    );
    for action in ["open-workspace", "open-branch"] {
        let mut o = s.order(2, 1, action);
        o.workspace.as_mut().unwrap().project.branch = "origin/dev".to_string();
        assert_passed(act_with(&o, &mut |_| Ok(())).unwrap());
    }
}

/// 清記號底下多一層的：位置被換成捷徑時只拿掉捷徑，不順著刪到別的分支與這份以外的檔；清完寫得進去。上層是捷徑就停下、不刪。
#[test]
fn clearing_a_mark_never_follows_a_link_out() {
    let s = site("clear-links");
    s.opened(1);
    let c = s.control(1);
    let refs = c.join(".git/refs/foreman");
    let head = workspace::head(&c).unwrap();
    let branches = || sh_git(&c, &["for-each-ref", "refs/heads"]);
    let was = branches();
    sh_git(&c, &["update-ref", "-d", REF_BASE]);
    symlink("../heads", refs.join("base")).unwrap();
    workspace::clear_under(&c, REF_BASE).unwrap();
    workspace::pin(&c, REF_BASE, &head).unwrap();
    assert_eq!(branches(), was);

    // 繞圈的捷徑。
    sh_git(&c, &["update-ref", "-d", REF_BASE]);
    symlink("base", refs.join("base")).unwrap();
    workspace::clear_under(&c, REF_BASE).unwrap();
    workspace::pin(&c, REF_BASE, &head).unwrap();

    // 捷徑在底下那層裡，指到自己的與使用者 repo 的分支。
    let user = || sh_git(&s.user, &["for-each-ref", "refs/heads"]);
    let user_was = user();
    sh_git(&c, &["update-ref", "-d", REF_BASE]);
    std::fs::create_dir_all(refs.join("base")).unwrap();
    symlink("../../heads", refs.join("base/x")).unwrap();
    symlink(s.user.join(".git/refs/heads"), refs.join("base/y")).unwrap();
    workspace::clear_under(&c, REF_BASE).unwrap();
    workspace::pin(&c, REF_BASE, &head).unwrap();
    assert_eq!((branches(), user()), (was, user_was.clone()));

    let outside = s.dir.join("outside");
    std::fs::create_dir_all(outside.join("base")).unwrap();
    std::fs::write(outside.join("base/keep"), "").unwrap();
    let aside = s.dir.join("aside");
    std::fs::rename(&refs, &aside).unwrap();
    symlink(&outside, &refs).unwrap();
    let why = workspace::clear_under(&c, REF_BASE).unwrap_err();
    assert!(why.contains("refs/foreman 被換成捷徑"), "{why}");
    assert!(outside.join("base/keep").exists() && refs.is_symlink());
    // 清不掉時不給那行指令：照貼會寫到捷徑指的那邊。
    std::fs::remove_file(&refs).unwrap();
    std::fs::rename(&aside, &refs).unwrap();
    sh_git(&c, &["update-ref", "-d", REF_BASE]);
    let mains = c.join(".git/refs/remotes/origin");
    let mains_aside = s.dir.join("mains");
    std::fs::rename(&mains, &mains_aside).unwrap();
    symlink(s.user.join(".git/refs/heads"), &mains).unwrap();
    let why = broken(s.act(1, 9, "open-branch"));
    assert!(why.contains("refs/remotes/origin 被換成捷徑"), "{why}");
    assert!(!why.contains("git -C"), "{why}");
    assert_eq!(user(), user_was);
    std::fs::remove_file(&mains).unwrap();
    std::fs::rename(&mains_aside, &mains).unwrap();
    workspace::pin(&c, REF_BASE, &head).unwrap();

    // 底下那層的紀錄檔還在，記號一樣寫不進去。
    sh_git(&c, &["update-ref", "-d", REF_BASE]);
    std::fs::create_dir_all(c.join(".git/logs").join(REF_BASE)).unwrap();
    std::fs::write(c.join(".git/logs").join(REF_BASE).join("x"), "").unwrap();
    workspace::clear_under(&c, REF_BASE).unwrap();
    assert!(!c.join(".git/logs").join(REF_BASE).exists());
}

/// 分支開過、起點不見，又退回開資料夾或開分支那格：停下，不當成還沒開過，工作分支與 AI 那份都不動。
#[test]
fn a_missing_base_is_not_opened_over() {
    let s = site("no-base");
    s.coded(1, "pub fn a() { 1; }\n");
    let c = s.control(1);
    let was = sh_git(
        &c,
        &["rev-parse", "--symbolic-full-name", "HEAD", "HEAD^{commit}"],
    );
    let head = workspace::head(&c).unwrap();
    std::fs::write(s.ai(1).join("draft.txt"), "還沒取回\n").unwrap();
    sh_git(&c, &["update-ref", "-d", REF_BASE]);
    for action in ["open-workspace", "open-branch"] {
        let why = broken(s.act(1, 9, action));
        assert!(why.contains("記的起點卻不見了"), "{action}：{why}");
    }
    let now = sh_git(
        &c,
        &["rev-parse", "--symbolic-full-name", "HEAD", "HEAD^{commit}"],
    );
    assert_eq!((now, workspace::head(&c).unwrap()), (was, head));
    assert!(s.ai(1).join("draft.txt").exists());
}

/// 算行數前抓不到主分支：停下、說得出改動已經存好；再試一次接得上，不會多存一個提交。
#[test]
fn collect_that_cannot_reach_main_stops_after_saving_and_goes_on_later() {
    let s = site("no-main");
    s.opened(1);
    std::fs::write(s.ai(1).join("one.txt"), "一\n二\n").unwrap();
    let c = s.control(1);
    // 記號被別的程式鎖著，抓下來寫不進去（真的斷線 git 會自己等半分鐘，不在這裡等）。
    let lock = c.join(".git/refs/remotes/origin/main.lock");
    let o = s.order(1, 3, "collect-changes");
    let why = act_with(&o, &mut |m| {
        if m == "collect:synced" {
            std::fs::write(&lock, "").unwrap();
        }
        Ok(())
    })
    .unwrap_err();
    assert!(
        why.starts_with("改動已經存好，算行數前抓不到主分支"),
        "{why}"
    );
    let saved = workspace::head(&c).unwrap();
    assert_eq!(s.commits(1), 1);
    assert_eq!(lines_of(&s.act(1, 4, "collect-changes")), 2);
    assert_eq!(workspace::head(&c).unwrap(), saved, "多存了一個提交");
}

/// 會列內容或數行數的比對只准走 `Git::content`：以後多寫一處、直接下，第一次跑到就回錯，不會悄悄又能被藏住。只列檔名的照跑。
#[test]
fn listing_content_must_go_through_the_shared_entry() {
    let s = site("content-only");
    for args in [
        &["diff", "HEAD"][..],
        &["diff", "--numstat", "HEAD"],
        &["show", "HEAD"],
        &["diff-tree", "-p", "--root", "HEAD"],
    ] {
        let why = Git::local(&s.user).args(args).run().unwrap_err();
        assert!(why.contains("Git::content"), "{args:?}：{why}");
    }
    for args in [
        &["diff", "--name-only", "HEAD"][..],
        &["diff", "--raw", "HEAD"],
        &["diff-tree", "--name-status", "--root", "HEAD"],
    ] {
        Git::local(&s.user).args(args).run().unwrap();
    }
    Git::content(&s.user, &["diff"]).arg("HEAD").run().unwrap();
}

#[test]
fn reopening_after_the_branch_has_commits_keeps_the_old_ai_copy() {
    let s = site("reopen");
    s.opened(1);
    std::fs::write(s.ai(1).join("done.txt"), "取回過的\n").unwrap();
    assert_passed(s.act(1, 3, "collect-changes"));
    std::fs::write(s.ai(1).join("pending.txt"), "還沒取回的\n").unwrap();
    // 改版把工作退到最前面：開資料夾只把 AI 那份換成分支現況，舊的改名留著。
    assert_passed(s.act(1, 4, "open-workspace"));
    assert!(s.ai(1).join("done.txt").exists());
    assert!(!s.ai(1).join("pending.txt").exists());
    let kept: Vec<_> = std::fs::read_dir(s.places.work.clone())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("j1.kept-"))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(s.places.work.join(&kept[0]).join("pending.txt").exists());
    assert_eq!(s.commits(1), 1);
}

#[test]
fn put_back_restores_any_content_and_keeps_ignored_files() {
    let s = site("putback");
    s.opened(1);
    let (control, ai) = (s.control(1), s.ai(1));
    // 要放回的內容帶衝突記號（之後合併遇到衝突那條線要這樣用）。
    let conflict = "<<<<<<< 我的\n甲\n=======\n乙\n>>>>>>> 他的\n";
    let blob = {
        let mut child = Command::new("git")
            .args(["hash-object", "-w", "--stdin"])
            .current_dir(&control)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(conflict.as_bytes())
            .unwrap();
        String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
    };
    let head = workspace::head(&control).unwrap();
    sh_git(&control, &["read-tree", &head]);
    sh_git(
        &control,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("100644,{},src/lib.rs", blob.trim()),
        ],
    );
    let tree = sh_git(&control, &["write-tree"]).trim().to_string();
    sh_git(&control, &["read-tree", &head]);
    // AI 那份亂了：多一個檔、一個管道、改了 README；被忽略的編譯結果要留著。
    std::fs::write(ai.join("extra.txt"), "多的\n").unwrap();
    std::fs::write(ai.join("README.md"), "亂改\n").unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(ai.join("pipe"))
            .status()
            .unwrap()
            .success()
    );
    std::fs::create_dir_all(ai.join("target")).unwrap();
    std::fs::write(ai.join("target/build.o"), "編譯結果\n").unwrap();
    let untouched = std::fs::metadata(ai.join("run.sh"))
        .unwrap()
        .modified()
        .unwrap();
    put_back(&control, &ai, &tree).unwrap();
    assert_eq!(
        std::fs::read_to_string(ai.join("src/lib.rs")).unwrap(),
        conflict
    );
    assert_eq!(
        std::fs::read_to_string(ai.join("README.md")).unwrap(),
        "示範 repo\n"
    );
    assert!(!ai.join("extra.txt").exists());
    assert!(std::fs::symlink_metadata(ai.join("pipe")).is_err());
    assert!(
        ai.join("target/build.o").exists(),
        "被忽略的要留著（編譯結果不用重編）"
    );
    // 沒變的檔不重寫（時間不動，編譯工具不會當成改過）。
    assert_eq!(
        std::fs::metadata(ai.join("run.sh"))
            .unwrap()
            .modified()
            .unwrap(),
        untouched
    );
}

/// 子模組只換了指到哪一版：平常那支看不到，合併前查「一定要本人按的檔」那支看得到。
#[test]
fn a_moved_submodule_pointer_is_listed_only_by_the_strict_one() {
    let s = site("sub-pointer");
    s.opened(1);
    let c = s.control(1);
    let point = |sha: &str| {
        let entry = format!("160000,{},hooks", sha.trim());
        sh_git(&c, &["update-index", "--add", "--cacheinfo", &entry]);
        sh_git(&c, &["commit", "-q", "-m", "換指標"]);
        sh_git(&c, &["rev-parse", "HEAD"])
    };
    let first = sh_git(&c, &["rev-parse", "HEAD"]);
    let base = point(&first);
    sh_git(&c, &["update-ref", "refs/remotes/origin/main", base.trim()]);
    let tip = point(&base);
    let tip = tip.trim();
    let none: [String; 0] = [];
    assert_eq!(workspace::changed_paths_at(&c, "main", tip).unwrap(), none);
    assert_eq!(
        workspace::changed_paths_all(&c, "main", tip).unwrap(),
        ["hooks"]
    );
}

#[test]
fn submodules_and_lfs_stop_with_a_reason() {
    for (name, file, text, want) in [
        (
            "sub",
            ".gitmodules",
            "[submodule \"x\"]\n\tpath = x\n\turl = ../x\n",
            "子模組",
        ),
        (
            "lfs",
            ".gitattributes",
            "*.bin filter=lfs diff=lfs merge=lfs -text\n",
            "Git LFS",
        ),
    ] {
        let s = site(name);
        std::fs::write(s.user.join(file), text).unwrap();
        sh_git(&s.user, &["add", "-A"]);
        sh_git(&s.user, &["commit", "-q", "-m", "加設定"]);
        sh_git(&s.user, &["push", "-q", "origin", "main"]);
        let reason = broken(s.act(1, 1, "open-workspace"));
        assert!(
            reason.contains(want) && reason.contains("還不支援"),
            "{reason}"
        );
        assert!(!s.control(1).exists(), "停下時不留半份");
    }
}

#[test]
fn a_repo_without_a_remote_uses_its_local_main() {
    let s = site("local");
    let mut p = s.project();
    p.remote = None;
    let mut order = s.order(1, 1, "open-workspace");
    order.workspace.as_mut().unwrap().project = p.clone();
    assert_passed(workspace_common::act_with(&order, &mut |_| Ok(())).unwrap());
    assert_eq!(
        std::fs::read_to_string(s.ai(1).join("README.md")).unwrap(),
        "示範 repo\n"
    );
}

/// AI 把追蹤中的資料夾 `src/` 換成同名的檔、或換成指到資料夾的捷徑：取回照樣存成提交，底下舊的檔記成刪除
/// （原本一個是「看不到 src/lib.rs 是什麼」、一個是 git 拒收「beyond a symbolic link」，再試永遠同一個錯）。
#[test]
fn a_folder_replaced_by_a_file_or_a_link_is_collected() {
    for (name, replace) in [("file", true), ("link", false)] {
        let s = site(&format!("dir-to-{name}"));
        s.opened(1);
        let ai = s.ai(1);
        std::fs::remove_dir_all(ai.join("src")).unwrap();
        if replace {
            std::fs::write(ai.join("src"), "現在是檔\n").unwrap();
        } else {
            std::fs::create_dir_all(ai.join("elsewhere")).unwrap();
            std::fs::write(ai.join("elsewhere/x.rs"), "x\n").unwrap();
            symlink("elsewhere", ai.join("src")).unwrap();
        }
        assert_passed(s.act(1, 3, "collect-changes"));
        let got = s.branch_files(1);
        assert!(
            !got.contains_key("src/lib.rs"),
            "{name}：舊的檔該記成刪除：{got:?}"
        );
        let (mode, content) = &got["src"];
        if replace {
            assert_eq!(
                (mode.as_str(), content.as_str()),
                ("100644", "現在是檔\n"),
                "{name}"
            );
        } else {
            assert_eq!(
                (mode.as_str(), content.as_str()),
                ("120000", "elsewhere"),
                "{name}"
            );
            assert!(got.contains_key("elsewhere/x.rs"), "{name}：{got:?}");
        }
        assert_eq!(s.commits(1), 1, "{name}");
    }
}

/// 開分支做完過、實作改到一半還沒取回，工作又被退回開分支那格（改版、退回）：AI 那份換成分支現況，
/// 沒取回的改動留在改名的舊份裡，不會不見。沒有改動時再走一次不多留一份。
#[test]
fn going_back_to_open_branch_keeps_changes_not_yet_collected() {
    let s = site("branch-again");
    s.opened(1);
    let ai = s.ai(1);
    let beside = |s: &workspace_common::Site| -> Vec<String> {
        std::fs::read_dir(&s.places.work)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("j1.kept-"))
            .collect()
    };
    assert_passed(s.act(1, 3, "open-branch"));
    assert!(beside(&s).is_empty(), "沒有改動不留舊份：{:?}", beside(&s));
    std::fs::write(ai.join("src/lib.rs"), "pub fn a() { 寫到一半 }\n").unwrap();
    assert_passed(s.act(1, 4, "open-branch"));
    assert_eq!(
        std::fs::read_to_string(ai.join("src/lib.rs")).unwrap(),
        "pub fn a() {}\n",
        "AI 那份換成分支現況"
    );
    let old = beside(&s);
    assert_eq!(old.len(), 1, "{old:?}");
    assert_eq!(
        std::fs::read_to_string(s.places.work.join(&old[0]).join("src/lib.rs")).unwrap(),
        "pub fn a() { 寫到一半 }\n",
        "沒取回的改動留在舊份"
    );
}

/// 讀使用者 repo 的指令只准讀：不在名單上的子指令、會寫的 config、帶兩個參數的 symbolic-ref 都不跑，repo 不變；
/// 名單上的讀法照常讀得到。拿掉 `Git::user` 的擋下，這支會紅。
#[test]
fn reading_your_repo_cannot_write_it() {
    use foreman::workspace::git::Git;
    let s = site("user-reads");
    let before = fingerprint(&s.user);
    let refused: [&[&str]; 4] = [
        &["commit", "--allow-empty", "-m", "x"],
        &["config", "user.name", "改掉"],
        &["symbolic-ref", "HEAD", "refs/heads/elsewhere"],
        &["update-ref", "refs/heads/x", "HEAD"],
    ];
    for args in refused {
        let got = Git::user(&s.user).args(args.iter().copied()).output();
        assert!(got.is_err(), "{args:?} 該被擋：{got:?}");
    }
    assert_eq!(fingerprint(&s.user), before, "使用者的 repo 被動到了");
    let head = Git::user(&s.user)
        .args(["symbolic-ref", "-q", "--short", "HEAD"])
        .run()
        .unwrap();
    assert_eq!(head.line(), "main");
}

/// 還原時碰到超過 50 MiB 的檔：追蹤中的照內容放回，新加的清掉（它們不進暫存清單，原本合併不會動到）。
#[test]
fn put_back_also_fixes_files_too_big_to_carry() {
    let s = site("putback-big");
    s.opened(1);
    let (control, ai) = (s.control(1), s.ai(1));
    let synced = read_ref(&control, workspace::REF_AI_TREE).unwrap().unwrap();
    let big = vec![b'x'; 50 * 1024 * 1024 + 1];
    std::fs::write(ai.join("README.md"), &big).unwrap();
    std::fs::write(ai.join("huge.bin"), &big).unwrap();
    put_back(&control, &ai, &synced).unwrap();
    assert_eq!(
        std::fs::read_to_string(ai.join("README.md")).unwrap(),
        "示範 repo\n"
    );
    assert!(!ai.join("huge.bin").exists());
}

/// AI 把追蹤中的資料夾 `src/` 換成超過 50 MiB 的檔：取回算不過、寫出 `src`；還原把資料夾放回來，不會每次都報錯。
#[test]
fn a_folder_replaced_by_a_huge_file_fails_and_puts_back() {
    let s = site("dir-to-huge");
    s.opened(1);
    let (control, ai) = (s.control(1), s.ai(1));
    std::fs::remove_dir_all(ai.join("src")).unwrap();
    std::fs::write(ai.join("src"), vec![b'x'; 50 * 1024 * 1024 + 1]).unwrap();
    let reason = failed(s.act(1, 3, "collect-changes"));
    assert!(reason.contains("src（51 MB，超過 50 MB）"), "{reason}");
    let synced = read_ref(&control, workspace::REF_AI_TREE).unwrap().unwrap();
    put_back(&control, &ai, &synced).unwrap();
    assert_eq!(
        std::fs::read_to_string(ai.join("src/lib.rs")).unwrap(),
        "pub fn a() {}\n"
    );
}

/// 取回存好提交、記完 ai-head、分支還沒推進就被砍，接著工作被退回開分支那格：實作的改動留在改名的舊份，不會只剩一顆沒人指的提交。
#[test]
fn going_back_to_open_branch_after_a_half_done_collect_keeps_the_work() {
    let s = site("branch-after-half-collect");
    s.opened(1);
    let ai = s.ai(1);
    std::fs::write(ai.join("src/lib.rs"), "pub fn a() { 實作 }\n").unwrap();
    let order = s.order(1, 3, "collect-changes");
    let cut = workspace_common::act_with(&order, &mut |at| {
        if at == "collect:ai-head" {
            Err("被砍了".to_string())
        } else {
            Ok(())
        }
    });
    assert!(cut.is_err(), "該停在 collect:ai-head：{cut:?}");
    assert_eq!(s.commits(1), 0, "分支還沒推進");
    assert_passed(s.act(1, 4, "open-branch"));
    let old: Vec<String> = std::fs::read_dir(&s.places.work)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("j1.kept-"))
        .collect();
    assert_eq!(old.len(), 1, "{old:?}");
    assert_eq!(
        std::fs::read_to_string(s.places.work.join(&old[0]).join("src/lib.rs")).unwrap(),
        "pub fn a() { 實作 }\n"
    );
}

/// 取回時上層換成的大檔不寫進那份內容：AI 把 `src/` 換成超過 50 MiB 的檔，算出的內容裡 `src` 還是資料夾、不是那個大檔
/// （直接把 `src` 送進 `add -A` 的話，51 MB 會寫進控制程式那份的 git）。
#[test]
fn a_huge_file_in_place_of_a_folder_is_not_stored() {
    let s = site("dir-to-huge-snap");
    s.opened(1);
    let (control, ai) = (s.control(1), s.ai(1));
    std::fs::remove_dir_all(ai.join("src")).unwrap();
    std::fs::write(ai.join("src"), vec![b'x'; 50 * 1024 * 1024 + 1]).unwrap();
    let synced = read_ref(&control, workspace::REF_AI_TREE).unwrap().unwrap();
    let snap = workspace::snapshot(&control, &ai, &synced).unwrap();
    assert_eq!(snap.stuck.len(), 1, "{:?}", snap.stuck);
    let row = sh_git(&control, &["ls-tree", &snap.tree, "src"]);
    assert!(row.contains(" tree "), "src 該還是資料夾：{row}");
}

/// 追蹤中、檔名不是 UTF-8 的檔被寫到超過 50 MiB：還原照內容放回，不會靜默略過。
#[test]
fn put_back_restores_a_huge_tracked_file_with_an_odd_name() {
    use std::os::unix::ffi::OsStrExt;
    let s = site("putback-odd-big");
    s.opened(1);
    let (control, ai) = (s.control(1), s.ai(1));
    let name = std::ffi::OsStr::from_bytes(b"bad\xff.txt");
    std::fs::write(ai.join(name), "small\n").unwrap();
    assert_passed(s.act(1, 3, "collect-changes"));
    let synced = read_ref(&control, workspace::REF_AI_TREE).unwrap().unwrap();
    std::fs::write(ai.join(name), vec![b'x'; 50 * 1024 * 1024 + 1]).unwrap();
    put_back(&control, &ai, &synced).unwrap();
    assert_eq!(std::fs::read(ai.join(name)).unwrap(), b"small\n");
}

/// 那份裡有 git 舊功能 grafts 的檔：本機與連外的都不照它算誰接在誰後面，也不會多印英文提醒混進給人看的原因。
#[test]
fn a_grafts_file_changes_nothing_and_prints_nothing() {
    let s = site("no-grafts");
    let work = s.coded(1, "pub fn a() { 1; }\n");
    let c = s.control(1);
    let main = sh_git(&c, &["rev-parse", "origin/main"]);
    let main = main.trim();
    std::fs::create_dir_all(c.join(".git/info")).unwrap();
    std::fs::write(c.join(".git/info/grafts"), format!("{main} {work}\n")).unwrap();
    for git in [Git::local, Git::remote] {
        let got = git(&c)
            .args(["merge-base", "--is-ancestor", &work, main])
            .output()
            .unwrap();
        assert_eq!((got.code, got.stderr.as_str()), (1, ""));
    }
}

/// 合併後更新使用者那份只准往前接：會切分支、還原、暫存、推送、改設定、刪工作樹的都不跑。
#[test]
fn following_your_copy_can_only_move_it_forward() {
    let s = site("follow-only");
    let before = fingerprint(&s.user);
    for args in [
        &["merge", "main"][..],
        &["merge", "-q", "--ff-only", "main"],
        &["checkout", "-b", "x"],
        &["reset", "--hard"],
        &["stash"],
        &["push", "origin", "main"],
        &["pull"],
        &["update-ref", "refs/heads/x", "HEAD"],
        &["config", "user.name", "別人"],
        &["symbolic-ref", "HEAD", "refs/heads/x"],
        &["worktree", "prune"],
        &["cat-file", "-p", "HEAD"],
        &["-c", "a=b", "reset"],
    ] {
        let got = Git::follow(&s.user).args(args).output();
        assert!(got.unwrap_err().contains("只准"), "{args:?}");
    }
    assert_eq!(fingerprint(&s.user), before);
    let ok = Git::follow(&s.user).args(["merge", "--ff-only", "main"]);
    assert_eq!(ok.output().unwrap().code, 0);
}

/// 使用者 repo 的姓名或信箱是空的：開資料夾停下、寫怎麼設，不留下半份。
#[test]
fn an_empty_name_or_email_stops_before_the_copy_is_placed() {
    for key in ["user.name", "user.email"] {
        let s = site(&format!("no-{key}"));
        sh_git(&s.user, &["config", key, ""]);
        let why = broken(s.act(1, 1, "open-workspace"));
        assert!(why.contains(&format!("讀不到 {key}")), "{why}");
        assert!(!s.control(1).exists(), "{key}");
    }
}

/// 使用者的 repo 裡有四個「照規則被略過、但用 `add -f` 進了版控」的檔，另有一個 `plain/k`（規則連同名的檔都略過）。
fn site_with_forced(name: &str) -> workspace_common::Site {
    let s = site(name);
    std::fs::write(s.user.join(".gitignore"), "target/\nplain\n*.key\n").unwrap();
    std::fs::create_dir_all(s.user.join("target")).unwrap();
    std::fs::create_dir_all(s.user.join("plain")).unwrap();
    for f in [
        "target/edit",
        "target/gone",
        "target/mode",
        "target/[e]*",
        "plain/k",
    ] {
        std::fs::write(s.user.join(f), "舊\n").unwrap();
    }
    sh_git(&s.user, &["add", "-A", "-f"]);
    sh_git(&s.user, &["commit", "-q", "-m", "被略過的也進版控"]);
    sh_git(&s.user, &["push", "-q", "origin", "main"]);
    s.opened(1);
    s
}

#[test]
fn forced_files_are_collected_and_ignored_ones_are_not() {
    let s = site_with_forced("forced");
    let ai = s.ai(1);
    std::fs::write(ai.join("target/edit"), "新\n").unwrap();
    std::fs::write(ai.join("target/[e]*"), "新\n").unwrap();
    std::fs::remove_file(ai.join("target/gone")).unwrap();
    write_exec(&ai.join("target/mode"), "舊\n");
    std::fs::write(ai.join("target/build.o"), "產物\n").unwrap();
    std::fs::write(ai.join("my.key"), "金鑰\n").unwrap();
    std::fs::write(ai.join("new.txt"), "新檔\n").unwrap();
    assert_passed(s.act(1, 3, "collect-changes"));
    let got = s.branch_files(1);
    assert_eq!(got["target/edit"].1, "新\n");
    assert_eq!(got["target/[e]*"].1, "新\n");
    assert_eq!(got["target/mode"].0, "100755");
    assert!(!got.contains_key("target/gone"));
    assert!(got.contains_key("new.txt"));
    assert!(
        !got.contains_key("target/build.o") && !got.contains_key("my.key"),
        "{got:?}"
    );
}

#[test]
fn forced_file_turned_folder_brings_nothing_ignored_and_puts_back() {
    let s = site_with_forced("forced-dir");
    let (control, ai) = (s.control(1), s.ai(1));
    let base = read_ref(&control, workspace::REF_AI_TREE).unwrap().unwrap();
    std::fs::remove_file(ai.join("target/edit")).unwrap();
    std::fs::create_dir_all(ai.join("target/edit")).unwrap();
    std::fs::write(ai.join("target/edit/x.key"), "金鑰\n").unwrap();
    std::fs::remove_dir_all(ai.join("plain")).unwrap();
    std::fs::write(ai.join("plain"), "金鑰\n").unwrap();
    let snap = workspace::snapshot(&control, &ai, &base).unwrap();
    let names = sh_git(&control, &["ls-tree", "-r", "--name-only", &snap.tree]);
    assert!(
        !names.contains("x.key")
            && !names
                .lines()
                .any(|l| l.starts_with("plain") || l == "target/edit"),
        "{names}"
    );
    put_back(&control, &ai, &base).unwrap();
    assert_eq!(
        std::fs::read_to_string(ai.join("target/edit")).unwrap(),
        "舊\n"
    );
    assert_eq!(std::fs::read_to_string(ai.join("plain/k")).unwrap(), "舊\n");
}

#[test]
fn a_real_git_failure_still_fails() {
    let s = site_with_forced("forced-unreadable");
    let ai = s.ai(1);
    std::fs::write(ai.join("target/edit"), "新\n").unwrap();
    std::fs::set_permissions(
        ai.join("target/edit"),
        std::fs::Permissions::from_mode(0o000),
    )
    .unwrap();
    let order = s.order(1, 3, "collect-changes");
    let got = act_with(&order, &mut |_| Ok(()));
    assert!(got.is_err(), "{got:?}");
    assert_eq!(s.commits(1), 0);
}

#[test]
fn forced_stale_list_never_takes_ignored_files() {
    let s = site_with_forced("forced-stale");
    let (control, ai) = (s.control(1), s.ai(1));
    let base = read_ref(&control, workspace::REF_AI_TREE).unwrap().unwrap();
    workspace::snapshot(&control, &ai, &base).unwrap();
    // 清單算完之後，兩個檔都變成資料夾，裡面有被略過的檔。
    std::fs::remove_file(ai.join("target/edit")).unwrap();
    for d in ["target/edit", "new"] {
        std::fs::create_dir_all(ai.join(d)).unwrap();
        std::fs::write(ai.join(d).join("x.key"), "金鑰\n").unwrap();
    }
    std::fs::write(ai.join("new/ok.txt"), "ok\n").unwrap();
    let p = |x: &str| x.as_bytes().to_vec();
    workspace::add_listed(&control, &ai, &[p("target/edit")], &[p("new")]).unwrap();
    // 清單算完才被略過的檔：git 回結束碼 1，照舊當失敗。
    std::fs::write(ai.join("late.key"), "金鑰\n").unwrap();
    assert!(workspace::add_listed(&control, &ai, &[], &[p("late.key")]).is_err());
    // 看控制程式那份暫存清單實際收了什麼。
    let listed = Command::new("git")
        .current_dir(&control)
        .env("GIT_INDEX_FILE", control.join(".git/foreman-ai-index"))
        .arg("ls-files")
        .output()
        .unwrap();
    assert!(listed.status.success(), "{listed:?}");
    let got = String::from_utf8(listed.stdout).unwrap();
    assert!(
        !got.contains(".key") && got.contains("new/ok.txt") && !got.contains("target/edit"),
        "{got}"
    );
}

#[test]
fn forced_or_plain_file_turned_repo_is_named_and_puts_back() {
    for (f, committed) in [
        ("target/edit", true),
        ("src/lib.rs", true),
        ("target/edit", false),
        ("src/lib.rs", false),
    ] {
        let s = site_with_forced(&format!("forced-repo-{committed}-{}", f.replace('/', "-")));
        let (control, ai) = (s.control(1), s.ai(1));
        let base = read_ref(&control, workspace::REF_AI_TREE).unwrap().unwrap();
        let d = ai.join(f);
        std::fs::remove_file(&d).unwrap();
        std::fs::create_dir_all(&d).unwrap();
        sh_git(&d, &["init", "-q"]);
        if committed {
            sh_git(
                &d,
                &[
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    "x",
                ],
            );
        }
        let reason = failed(s.act(1, 3, "collect-changes"));
        assert!(
            reason.contains(f) && reason.starts_with("有 1 個"),
            "{reason}"
        );
        assert_eq!(s.commits(1), 0);
        assert_eq!(
            workspace::snapshot(&control, &ai, &base).unwrap().tree,
            base,
            "{f} {committed}"
        );
        put_back(&control, &ai, &base).unwrap();
        assert!(d.is_file(), "{f} {committed}");
    }
}

#[test]
fn forced_size_counts_a_path_once() {
    let s = site("forced-size");
    s.opened(1);
    let (control, ai) = (s.control(1), s.ai(1));
    let base = read_ref(&control, workspace::REF_AI_TREE).unwrap().unwrap();
    std::fs::remove_dir_all(ai.join("src")).unwrap();
    std::fs::write(ai.join("src"), vec![b'x'; 1000]).unwrap();
    assert!(workspace::snapshot_up_to(&control, &ai, &base, 1500).is_ok());
}

/// 整個資料夾換成另一個 git repo（舊檔全不在了）、檔變成資料夾而裡面有空的 `.git`：裡面的新檔照樣收得到。
#[test]
fn new_files_beside_a_dot_git_are_not_lost() {
    let s = site("dot-git-folder");
    s.opened(1);
    let src = s.ai(1).join("src");
    std::fs::remove_dir_all(&src).unwrap();
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("main.rs"), "新\n").unwrap();
    sh_git(&src, &["init", "-q"]);
    assert_passed(s.act(1, 3, "collect-changes"));
    let got = s.branch_files(1);
    assert_eq!(got["src/main.rs"].1, "新\n");
    assert!(!got.contains_key("src/lib.rs"));

    let s = site("dot-git-empty");
    s.opened(1);
    let was_file = s.ai(1).join("src/lib.rs");
    std::fs::remove_file(&was_file).unwrap();
    std::fs::create_dir_all(was_file.join(".git")).unwrap();
    std::fs::write(was_file.join("a.txt"), "新\n").unwrap();
    assert_passed(s.act(1, 3, "collect-changes"));
    assert_eq!(s.branch_files(1)["src/lib.rs/a.txt"].1, "新\n");
}
