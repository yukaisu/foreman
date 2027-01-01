//! `foreman job search`：四個來源（資料檔、每一步的紀錄、產出、舊看板）各放一個只出現一次的詞都搜得到；
//! 已結束的工作與舊看板封存的線也搜；用 foreman 的編號與只在舊看板的編號搜；好幾個詞只中一部分；只有逐輪審查的線；
//! 刻意不搜的寫明沒搜；讀不到的來源照實寫、結束碼 5；執行資料夾裡的捷徑不跟；照原文讀的檔是捷徑不讀、資料夾捷徑照跟；
//! `--project` 照產出資料夾的編號與舊看板的 repo 篩；舊看板名字不是編號、`item.json` 壞了；`--read` 印全文；整個搜一遍不改任何檔。
//!
//! 邊界：真的執行檔、資料檔的副本；寫著字的每張表直接寫一列進去，執行資料夾、產出、舊看板是自己建的假檔。
//! 執行資料夾的位置與檔名是搜尋的來源（README〈搜以前做過什麼〉），改了這裡會紅。
//! 保護不到：`--db` 給相對路徑時印的位置（測試的指令一律帶完整路徑）；`foreman run` 寫 `.board-at` 在 `cli_run` 守，這裡手寫那個檔；
//! 工作裡的 AI 准不准下 `job search` 由 `guard_control` 守。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod said_common;
mod store_common;
mod web_store;

use said_common::Desk;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 每張寫著字的表各一個只出現在那裡的詞：（詞, 印出來要有的種類）。
const DB_WORDS: &[(&str, &str)] = &[
    ("藍鯨目標", "標題、目標與說明"),
    ("紅松計畫", "計畫（第 1 次執行）"),
    ("黃鸝怎麼做", "怎麼做（第 1 次執行）"),
    ("白鷺退回", "經過"),
    ("灰熊對話", "對話（使用者說的）"),
    ("青蛙談到", "談到哪"),
    ("紫藤說過", "說過的話"),
    ("黑貓問題", "問的題"),
    ("橘子剩事", "剩下的事"),
    ("棕櫚小事", "小事清單（foreman）"),
    ("銀杏回報", "回報"),
    ("金魚擋下", "被擋下的（第 1 次執行）"),
];

struct Place {
    d: Desk,
    /// 這件第一次執行的資料夾。
    run: PathBuf,
    board: PathBuf,
}

fn place(test: &str) -> Place {
    let d = Desk::new(test, rows);
    let board = d.w.dir.join("board");
    let line = |dir: &Path, id: &str, state: &str, repo: Option<&str>| {
        std::fs::create_dir_all(dir).unwrap();
        let mut item = json!({"id": id, "title": format!("舊線 {id}"), "state": state});
        if let Some(r) = repo {
            item["repo"] = json!(r);
        }
        std::fs::write(dir.join("item.json"), item.to_string()).unwrap();
    };
    line(&board.join("C9001"), "C9001", "active", Some("foreman"));
    std::fs::write(
        board.join("C9001/notes.md"),
        "# 筆記\n\n## 定案\n- 產出資料夾搬家，舊位置留捷徑\n\n## 注意\n- 捷徑之外的事\n",
    )
    .unwrap();
    line(&board.join("C9002"), "C9002", "active", None);
    std::fs::write(
        board.join("C9002/plan-review-r2.md"),
        "# 審查\n只有審查裡有鸚鵡審查\n",
    )
    .unwrap();
    std::fs::create_dir_all(board.join("C9002/深處")).unwrap();
    std::fs::write(board.join("C9002/深處/x.md"), "子資料夾裡的孔雀深處\n").unwrap();
    line(&board.join("C9003"), "C9003", "active", Some("旁邊"));
    std::fs::write(board.join("C9003/notes.md"), "# 筆記\n雪松旁邊專案\n").unwrap();
    line(
        &board.join("archive/T8001"),
        "T8001",
        "done",
        Some("foreman"),
    );
    std::fs::write(
        board.join("archive/T8001/plan.md"),
        "# 計畫\n封存的松鼠封存\n",
    )
    .unwrap();
    std::fs::write(d.w.dir.join("copy.db.board-at"), board.to_str().unwrap()).unwrap();
    // 每一步的紀錄。
    let run = d.w.dir.join(format!("copy.db-runs/j{}-r1", d.job));
    std::fs::create_dir_all(&run).unwrap();
    let changes = json!({"format": 1, "files": [{"path": "src/海豚改檔.rs", "change": "modified"}], "skipped": []});
    std::fs::write(run.join("changes.json"), changes.to_string()).unwrap();
    let ask = json!({"n": 1, "tool": "Bash", "what": "grep 刺蝟指令 src", "verdict": "pass"});
    std::fs::write(run.join("asks.jsonl"), format!("{ask}\n")).unwrap();
    Place { d, run, board }
}

/// 每張表寫一列有自己那個詞的；另開一件已經做完的 C1025。
fn rows(w: &mut web_store::World, job: foreman::store::JobId) {
    let at: i64 = 1_798_000_000_000;
    let sha = "0".repeat(64);
    w.exec(
        "UPDATE jobs SET version = version + 1, purpose = '藍鯨目標' WHERE id = ?1",
        [job],
    );
    let puts = [
        (
            "texts",
            json!({"job_id": job, "run": 1, "kind": "plan", "step": "plan", "entry": 1, "body": "# 計畫\n\n## 做法\n紅松計畫這樣做\n\n## 風險\n別的", "sha": sha, "at": at}),
        ),
        (
            "lines",
            json!({"job_id": job, "run": 1, "name": "how", "value": "\"黃鸝怎麼做\"", "at": at}),
        ),
        (
            "history",
            json!({"job_id": job, "seq": 900, "at": at, "version": 1, "actor": "web", "note": "{\"kind\":\"rejected\",\"note\":\"第一行\\n白鷺退回\"}"}),
        ),
        (
            "chat",
            json!({"job_id": job, "who": "you", "text": "灰熊對話", "at": at}),
        ),
        (
            "job_talks",
            json!({"job_id": job, "n": 1, "note": "青蛙談到", "at": at}),
        ),
        (
            "said_sorted",
            json!({"job_id": job, "seq": 1, "n": 1, "kind": "settled", "gist": "紫藤說過", "quote": "原話", "src": "chat:1#0", "said_at": at, "at": at}),
        ),
        (
            "questions",
            json!({"job_id": job, "run": 1, "question": "黑貓問題", "default_answer": "好", "undoable": 1, "asked_at": at}),
        ),
        (
            "leftovers",
            json!({"job_id": job, "run": 1, "n": 1, "what": "橘子剩事", "why": "", "kind": "ai", "kind_why": "", "advice": "", "state": "open", "at": at}),
        ),
        (
            "chores",
            json!({"project": "foreman", "what": "棕櫚小事", "why": "", "advice": "", "at": at, "since": at, "state": "open"}),
        ),
        (
            "reports",
            json!({"job_id": null, "title": "銀杏回報", "body": "內文", "at": at}),
        ),
        (
            "denials",
            json!({"job_id": job, "run": 1, "n": 1, "at": at, "tool": "Bash", "what": "金魚擋下", "layer": "guard"}),
        ),
    ];
    for (table, row) in puts {
        w.put(table, row);
    }
    let done = w.open("b", "做完的那件", web_store::FLOW, false);
    w.put(
        "job_codes",
        json!({"job_id": done, "letter": "C", "num": 1025}),
    );
    w.exec(
        "UPDATE jobs SET version = version + 1, purpose = '已結束的河馬做完' WHERE id = ?1",
        [done],
    );
    store_common::drop_job(&w.h, done, "不做了", foreman::store::Actor::Program).unwrap();
    let side = w.open_with("c", "旁邊專案那件", web_store::FLOW, false, |j| {
        j.project = "旁邊".to_string();
    });
    w.put(
        "job_codes",
        json!({"job_id": side, "letter": "C", "num": 1030}),
    );
    // foreman 的產出位置；旁邊專案那件的產出也放在這裡（幾個專案共用一個產出位置）。
    let home = w.dir.join("產出位置");
    w.put(
        "project_outputs",
        json!({"project": "foreman", "dir": home.to_str().unwrap(), "at": at}),
    );
    for (folder, file, word) in [
        ("C1024-搜尋", "筆記.md", "白楊產出"),
        ("T7001-舊線", "記錄.txt", "柳樹舊產出"),
        ("C1030-旁邊", "x.md", "杉木旁邊產出"),
    ] {
        let dir = home.join("lines").join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file), format!("# 產出\n{word}\n")).unwrap();
    }
    let out = w.output_dir(job);
    std::fs::write(out.join("報告.md"), "# 報告\n產出裡的企鵝報告\n").unwrap();
    std::fs::write(out.join("圖.json"), "{\"x\": \"json 裡的駱駝\"}").unwrap();
}

fn search(p: &Place, args: &[&str]) -> (Option<i32>, String) {
    let mut all = vec!["job", "search"];
    all.extend(args);
    p.d.run(p.d.command(&all, "editor"))
}

/// 每種來源各一個詞，都搜得到、印得出是哪一種；已結束的、封存的也搜到。
#[test]
fn every_source_finds_its_own_word() {
    let p = place("search-sources");
    let mut words: Vec<(&str, &str)> = DB_WORDS.to_vec();
    words.extend([
        ("海豚改檔", "改了哪些檔（第 1 次執行）"),
        ("刺蝟指令", "下了什麼指令（第 1 次執行）"),
        ("企鵝報告", "產出 報告.md"),
        ("鸚鵡審查", "舊看板 plan-review-r2.md"),
        ("松鼠封存", "舊看板 plan.md"),
        ("河馬做完", "標題、目標與說明"),
    ]);
    for (word, kind) in words {
        let (code, out) = search(&p, &[word]);
        assert_eq!(code, Some(0), "{word}：\n{out}");
        assert!(
            out.contains(&format!("  {kind} ")),
            "{word} 少了「{kind}」：\n{out}"
        );
        assert!(out.contains(&format!("「{word}」出現在 1 件")), "{out}");
    }
    let (_, out) = search(&p, &["河馬做完"]);
    assert!(out.contains("C1025 做完的那件（foreman，放棄）"), "{out}");
    let (_, out) = search(&p, &["松鼠封存"]);
    assert!(out.contains("T8001 舊線 T8001（舊看板，done）"), "{out}");
    assert!(out.contains("搜了 foreman 3 件、舊看板 4 件"), "{out}");
    assert!(out.contains(search_cmd::NOT_SEARCHED), "{out}");
}

/// 專案產出位置底下 `lines/` 每個資料夾第一層都搜，名字開頭的編號認是哪一件。幾個專案共用一個產出位置時，
/// `--project` 不搜編號是別的專案那件的；認不出編號的算那個產出位置的專案。舊看板照 `repo` 篩。
#[test]
fn outputs_and_old_lines_follow_their_project() {
    let p = place("search-homes");
    let (code, out) = search(&p, &["白楊產出"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("  產出 筆記.md "), "{out}");
    assert!(out.contains("C1024 搜尋結果加上庫存"), "{out}");
    let (code, out) = search(&p, &["柳樹舊產出", "--project", "foreman"]);
    assert_eq!(code, Some(0), "認不出編號的算這個產出位置的專案：\n{out}");
    assert!(out.contains("T7001"), "{out}");
    let (code, out) = search(&p, &["杉木旁邊產出"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("C1030 旁邊專案那件"), "{out}");
    let (code, out) = search(&p, &["杉木旁邊產出", "--project", "foreman"]);
    assert_eq!(code, Some(1), "別的專案那件的產出不算：\n{out}");
    let (code, out) = search(&p, &["雪松旁邊專案", "--project", "foreman"]);
    assert_eq!(code, Some(1), "舊看板 repo 是別的專案：\n{out}");
    let (code, out) = search(&p, &["雪松旁邊專案", "--project", "旁邊"]);
    assert_eq!(code, Some(0), "{out}");
    let (code, out) = search(&p, &["松鼠封存", "--project", "foreman"]);
    assert_eq!(code, Some(0), "repo 相同的舊線照搜：\n{out}");
    let old = p.d.w.dir.join("產出位置/lines/C9003-旁邊舊");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("x.md"), "# 產出\n鷺鷥旁邊舊產出\n").unwrap();
    let (code, out) = search(&p, &["鷺鷥旁邊舊產出", "--project", "foreman"]);
    assert_eq!(code, Some(1), "編號是 repo 寫別的專案的舊線：\n{out}");
    let (code, out) = search(&p, &["鷺鷥旁邊舊產出"]);
    assert_eq!(code, Some(0), "{out}");
    // 編號是 repo 相同的舊線（只在 archive/）照搜；只在 archive/、repo 寫別的專案的不搜。
    let home = p.d.w.dir.join("產出位置/lines");
    let same = home.join("T8001-封存同專案");
    std::fs::create_dir_all(&same).unwrap();
    std::fs::write(same.join("x.md"), "# 產出\n封存同專案的鵜鶘\n").unwrap();
    let (code, out) = search(&p, &["封存同專案的鵜鶘", "--project", "foreman"]);
    assert_eq!(code, Some(0), "repo 相同的舊線，它的產出照搜：\n{out}");
    let side = p.board.join("archive/T8002");
    std::fs::create_dir_all(&side).unwrap();
    let item = json!({"id": "T8002", "title": "封存的旁邊線", "state": "done", "repo": "旁邊"});
    std::fs::write(side.join("item.json"), item.to_string()).unwrap();
    let other = home.join("T8002-封存旁邊");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("x.md"), "# 產出\n封存旁邊的鸕鶿\n").unwrap();
    let (code, out) = search(&p, &["封存旁邊的鸕鶿", "--project", "foreman"]);
    assert_eq!(code, Some(1), "archive/ 裡 repo 寫別的專案的舊線：\n{out}");
}

/// 舊看板的線名字不一定是編號（`X6.1`）照搜。`item.json` 壞了：內容照搜，名字後面寫讀不懂；
/// `--project` 時認不出是哪個專案，算讀不到、結束碼 5。
#[test]
fn old_lines_with_odd_names_or_broken_items() {
    let p = place("search-odd-lines");
    let odd = p.board.join("archive/X6.1");
    std::fs::create_dir_all(&odd).unwrap();
    let item = json!({"id": "X6.1", "title": "小數點的線", "state": "done", "repo": "foreman"});
    std::fs::write(odd.join("item.json"), item.to_string()).unwrap();
    std::fs::write(odd.join("plan.md"), "# 計畫\n小數點的楓樹\n").unwrap();
    let bad = p.board.join("C9004");
    std::fs::create_dir_all(&bad).unwrap();
    std::fs::write(bad.join("item.json"), "不是 JSON").unwrap();
    std::fs::write(bad.join("notes.md"), "# 筆記\n壞掉的樺樹\n").unwrap();
    let (code, out) = search(&p, &["小數點的楓樹"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("X6.1 小數點的線（舊看板，done）"), "{out}");
    let (code, out) = search(&p, &["壞掉的樺樹"]);
    assert_eq!(code, Some(0), "內容照搜到了，不算漏：\n{out}");
    assert!(
        out.contains("C9004") && out.contains("item.json 讀不懂"),
        "{out}"
    );
    let (code, out) = search(&p, &["壞掉的樺樹", "--project", "foreman"]);
    assert_eq!(code, Some(5), "{out}");
    assert!(out.contains("C9004/item.json"), "{out}");
}

/// 照原文讀的檔是捷徑時不跟（擺一個捷徑就能借搜尋讀到看板外的檔），記成讀不到；
/// 指到資料夾的捷徑照跟（搬家後舊位置留的是資料夾捷徑）。
#[test]
fn linked_files_are_not_read_but_linked_folders_are() {
    let p = place("search-plain-links");
    let secret = p.d.w.dir.join("看板外.txt");
    std::fs::write(&secret, "不該被印出來的水獺\n").unwrap();
    let evil = p.board.join("C9001/evil.md");
    std::os::unix::fs::symlink(&secret, &evil).unwrap();
    let (code, out) = search(&p, &["水獺"]);
    assert_eq!(code, Some(5), "{out}");
    assert!(!out.contains("不該被印出來"), "{out}");
    assert!(
        out.contains("C9001/evil.md：不是一般的檔（捷徑不跟）"),
        "{out}"
    );
    let (code, out) = search(&p, &["--read", evil.to_str().unwrap()]);
    assert_eq!(code, Some(5), "{out}");
    assert!(!out.contains("不該被印出來"), "{out}");
    let moved = p.d.w.dir.join("搬到這裡");
    std::fs::create_dir_all(&moved).unwrap();
    std::fs::write(moved.join("報告.md"), "# 報告\n搬家的榆樹\n").unwrap();
    let home = p.d.w.dir.join("產出位置/lines");
    std::os::unix::fs::symlink(&moved, home.join("C1024-舊位置")).unwrap();
    let (code, out) = search(&p, &["搬家的榆樹"]);
    assert_eq!(code, Some(5), "上面的捷徑檔還在：\n{out}");
    assert!(out.contains("  產出 報告.md "), "資料夾捷徑照跟：\n{out}");
}

mod search_cmd {
    pub use foreman::cmd_job::search::NOT_SEARCHED;
}

/// 刻意不搜的（子資料夾、.json）搜不到，輸出最後一行前寫明沒搜哪些。
#[test]
fn skipped_kinds_are_not_searched_and_said() {
    let p = place("search-skipped");
    for word in ["孔雀深處", "json 裡的駱駝"] {
        let (code, out) = search(&p, &[word]);
        assert_eq!(code, Some(1), "{word}：\n{out}");
        assert!(out.contains("沒有找到"), "{out}");
        assert!(out.contains("沒搜的：子資料夾、.json"), "{out}");
    }
}

/// 用編號搜：foreman 的（打 C1024 不會被換成內部數字）、只在舊看板的，都列出那件自己的紀錄。
#[test]
fn codes_find_their_own_records() {
    let p = place("search-codes");
    let (code, out) = search(&p, &["C1024"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("「C1024」出現在 1 件"), "{out}");
    assert!(
        out.contains("C1024 搜尋結果加上庫存（foreman，本週）"),
        "{out}"
    );
    assert!(
        out.contains("這件另有"),
        "一件只列 2 段，其他的要說有幾段：\n{out}"
    );
    assert!(
        out.contains("先列最相關的 2 段"),
        "開頭寫的段數要跟實際印的一樣：\n{out}"
    );
    let (code, out) = search(&p, &["c9002"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("C9002 舊線 C9002（舊看板，active）"), "{out}");
}

/// 兩個詞：同一段都有的才列；只中一個的只寫件數，--all 才列；一段都沒中的詞寫出來。
#[test]
fn several_words_need_the_same_section() {
    let p = place("search-words");
    let (code, out) = search(&p, &["紅松計畫", "做法"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.contains("「紅松計畫」「做法」在同一段都有的 1 件"),
        "{out}"
    );
    assert!(
        out.contains("計畫（第 1 次執行） 第 3–5 行"),
        "照標題切段：\n{out}"
    );
    let (code, out) = search(&p, &["產出資料夾", "捷徑"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.contains("舊看板 notes.md 第 3–5 行"),
        "舊看板的筆記也照標題切段：\n{out}"
    );
    assert!(
        !out.contains("捷徑之外的事"),
        "只中一個詞的那段不列：\n{out}"
    );
    let (code, out) = search(&p, &["紅松計畫", "風險"]);
    assert_eq!(code, Some(1), "同一份、不同段的兩個詞不算：\n{out}");
    let (code, out) = search(&p, &["紅松計畫", "灰熊對話"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains("只中一部分詞的另有 1 件，加 --all 才列"),
        "{out}"
    );
    let (code, out) = search(&p, &["紅松計畫", "灰熊對話", "--all"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.contains("紅松計畫這樣做") && out.contains("灰熊對話"),
        "{out}"
    );
    let (code, out) = search(&p, &["紅松計畫", "沒有這個詞"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("一段都沒中的詞：「沒有這個詞」"), "{out}");
}

/// `--project`：別的專案的不搜，每一步的紀錄也跟著篩；舊看板沒寫專案的寫出幾件沒搜。
#[test]
fn project_narrows_what_it_searches() {
    let p = place("search-project");
    let (code, out) = search(&p, &["鸚鵡審查", "--project", "foreman"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains("舊看板另有 1 件沒寫專案，--project 時沒搜"),
        "{out}"
    );
    let (code, out) = search(&p, &["刺蝟指令", "--project", "別的"]);
    assert_eq!(code, Some(1), "{out}");
    let (code, out) = search(&p, &["紅松計畫", "--project", "別的"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("搜了 foreman 0 件"), "{out}");
    let (code, out) = search(&p, &["銀杏回報", "--project", "別的"]);
    assert_eq!(
        code,
        Some(1),
        "沒掛工作的回報不屬於哪個專案，篩了就不列：\n{out}"
    );
}

/// 讀不到的照實寫、結束碼 5，找到的照樣印：執行資料夾進不去、舊看板的檔讀不到、舊看板不知道在哪、
/// 資料檔壞了（`--read` 也一樣）。
#[test]
fn unreadable_sources_say_so_and_exit_5() {
    use std::os::unix::fs::PermissionsExt;
    let p = place("search-unread");
    let second = p.run.with_file_name(format!("j{}-r2", p.d.job));
    std::fs::create_dir_all(&second).unwrap();
    std::fs::write(second.join("asks.jsonl"), "{\"what\": \"穿山甲\"}\n").unwrap();
    std::fs::set_permissions(&second, PermissionsExt::from_mode(0o600)).unwrap();
    let (code, out) = search(&p, &["紅松計畫"]);
    let (hidden, _) = search(&p, &["穿山甲"]);
    std::fs::set_permissions(&second, PermissionsExt::from_mode(0o700)).unwrap();
    assert_eq!(code, Some(5), "{out}");
    assert!(out.contains("紅松計畫這樣做"), "找到的照樣印：\n{out}");
    assert!(
        out.contains("讀不到的檔或資料夾 2 個："),
        "進不去的資料夾裡兩個紀錄檔都算：\n{out}"
    );
    assert!(out.contains("-r2/asks.jsonl"), "{out}");
    assert_eq!(hidden, Some(5), "進不去的資料夾不能當成沒找到");
    let inside = second.join("asks.jsonl");
    std::fs::set_permissions(&second, PermissionsExt::from_mode(0o600)).unwrap();
    let (code, out) = search(&p, &["--read", inside.to_str().unwrap()]);
    std::fs::set_permissions(&second, PermissionsExt::from_mode(0o700)).unwrap();
    assert_eq!(
        code,
        Some(5),
        "上層資料夾進不去，--read 裡面的檔也照實寫：{out}"
    );
    std::os::unix::fs::symlink(p.d.w.dir.join("不在"), p.board.join("C9001/handoff.md")).unwrap();
    let (code, out) = search(&p, &["紅松計畫"]);
    assert_eq!(code, Some(5), "{out}");
    assert!(
        out.contains("C9001/handoff.md"),
        "斷掉的捷徑照實寫：\n{out}"
    );
    std::fs::remove_file(p.d.w.dir.join("copy.db.board-at")).unwrap();
    let (code, out) = search(&p, &["紅松計畫"]);
    assert_eq!(code, Some(5), "{out}");
    assert!(out.contains("讀不到：舊看板：不知道在哪"), "{out}");
    assert!(!out.contains("舊看板 4 件"), "{out}");
    let (code, out) = search(&p, &["柳樹舊產出", "--project", "foreman"]);
    assert_eq!(code, Some(5), "{out}");
    assert!(
        out.contains("  產出 記錄.txt "),
        "舊看板不知道在哪，認不出編號的產出照算這個專案：\n{out}"
    );
    let (code, out) = search(&p, &["--read", "C1024/text/9-plan"]);
    assert_eq!(
        code,
        Some(1),
        "舊看板不知道在哪，不影響資料檔的位置找不到：\n{out}"
    );
    std::fs::write(p.d.w.dir.join("copy.db"), "不是資料檔").unwrap();
    let (code, out) = search(&p, &["--read", "C1024/text/1-plan"]);
    assert_eq!(code, Some(5), "{out}");
    assert!(out.contains("讀不到：資料檔"), "{out}");
}

/// 執行資料夾裡的紀錄檔是捷徑或硬連結、執行資料夾本身是捷徑時都不讀：搜不到它指的檔，`--read` 也不印，照實寫讀不到。
#[test]
fn links_in_run_folders_are_not_followed() {
    let mut p = place("search-link");
    let secret = p.d.w.dir.join("別的檔.txt");
    std::fs::write(&secret, "不該被印出來的獾\n").unwrap();
    let run = |n: u32| p.run.with_file_name(format!("j{}-r{n}", p.d.job));
    std::fs::create_dir_all(run(2)).unwrap();
    std::fs::create_dir_all(run(3)).unwrap();
    let soft = run(2).join("asks.jsonl");
    let hard = run(3).join("asks.jsonl");
    std::os::unix::fs::symlink(&secret, &soft).unwrap();
    std::fs::hard_link(&secret, &hard).unwrap();
    let elsewhere = p.d.w.dir.join("別的資料夾");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("asks.jsonl"), "犰狳\n").unwrap();
    std::os::unix::fs::symlink(&elsewhere, run(4)).unwrap();
    // 捷徑指到第 1 次的真檔：去重寫錯時要捷徑先列到才會紅，靠列資料夾的順序：暫存資料夾在 /dev/shm 時實測會紅，別的檔案系統不一定。
    std::fs::create_dir_all(run(5)).unwrap();
    std::os::unix::fs::symlink(p.run.join("asks.jsonl"), run(5).join("asks.jsonl")).unwrap();
    for word in ["獾", "犰狳"] {
        let (code, out) = search(&p, &[word]);
        assert_eq!(code, Some(5), "{word}：{out}");
        assert!(
            !out.contains("不該被印出來") && !out.contains("    犰狳"),
            "{out}"
        );
    }
    let (_, out) = search(&p, &["獾"]);
    assert!(
        out.contains("捷徑不跟") && out.contains("硬連結不讀"),
        "{out}"
    );
    assert!(out.contains("不是資料夾（捷徑或一般的檔，不跟）"), "{out}");
    let (code, out) = search(&p, &["刺蝟指令"]);
    assert_eq!(code, Some(5), "{out}");
    assert!(
        out.contains("下了什麼指令（第 1 次執行）"),
        "別的執行資料夾有捷徑指到它，真的那份照樣搜：\n{out}"
    );
    let under = run(4).join("asks.jsonl");
    for link in [&soft, &hard, &under] {
        let (code, out) = search(&p, &["--read", link.to_str().unwrap()]);
        assert_eq!(code, Some(5), "{}：{out}", link.display());
        assert!(
            !out.contains("不該被印出來") && !out.contains("犰狳"),
            "{out}"
        );
    }
    let around = run(4)
        .join("..")
        .join(p.run.file_name().unwrap())
        .join("asks.jsonl");
    let (code, out) = search(&p, &["--read", around.to_str().unwrap()]);
    assert_eq!(
        code,
        Some(1),
        "有 .. 的位置不在範圍裡，不說成捷徑讀不到：{out}"
    );
    // `--db` 帶 `..` 時印出來的位置前段就有 `..`，照那個位置讀照樣比得到讀不到的。
    std::fs::create_dir_all(p.d.w.dir.join("sub")).unwrap();
    let name = p.d.db.file_name().unwrap().to_owned();
    p.d.db = p.d.w.dir.join("sub").join("..").join(name);
    let runs = PathBuf::from(format!("{}-runs", p.d.db.display()));
    let job = format!("j{}", p.d.job);
    for at in [
        runs.join(format!("{job}-r3")).join("asks.jsonl"),
        runs.join(format!("{job}-r4")).join("asks.jsonl"),
    ] {
        let (code, out) = search(&p, &["--read", at.to_str().unwrap()]);
        assert_eq!(code, Some(5), "{}：{out}", at.display());
    }
}

/// 超過大小上限的不搜、不改結束碼，另外列一行；照那行的路徑 `--read` 說超過上限，不說「範圍裡沒有」。
#[test]
fn files_over_the_limit_are_listed_not_searched() {
    let p = place("search-big");
    let big = p.run.join("asks.jsonl");
    let file = std::fs::OpenOptions::new().append(true).open(&big).unwrap();
    file.set_len(foreman::read_file::RUN_FILE_MAX + 10).unwrap();
    let (code, out) = search(&p, &["紅松計畫"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("超過大小上限沒搜的 1 個："), "{out}");
    assert!(out.contains("（上限 16 MB）"), "{out}");
    let (code, out) = search(&p, &["--read", big.to_str().unwrap()]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("超過大小上限 16 MB"), "{out}");
}

/// `--read` 印那一份全文，資料檔的與檔案的都收；範圍外的不收。
#[test]
fn read_prints_the_whole_record() {
    let p = place("search-read");
    let (code, out) = search(&p, &["--read", "C1024/text/1-plan"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.starts_with("C1024 搜尋結果加上庫存：計畫（第 1 次執行）"),
        "{out}"
    );
    assert!(out.contains("    4  紅松計畫這樣做"), "{out}");
    assert!(out.contains("    6  ## 風險"), "{out}");
    let changes = p.run.join("changes.json");
    let (code, out) = search(&p, &["--read", changes.to_str().unwrap()]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("    1  modified src/海豚改檔.rs"), "{out}");
    let notes = p.board.join("C9001/notes.md");
    let (code, out) = search(&p, &["--read", notes.to_str().unwrap()]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("捷徑之外的事"), "{out}");
    for bad in ["C1024/text/9-plan", "/etc/passwd"] {
        let (code, out) = search(&p, &["--read", bad]);
        assert_eq!(code, Some(1), "{bad}：{out}");
        assert!(out.contains("搜尋的範圍裡沒有"), "{out}");
    }
    let (code, out) = search(&p, &["--read", "C1024/text/1-plan", "紅松"]);
    assert_eq!(code, Some(2), "{out}");
}

/// 搜一遍、讀全文都不改任何檔：資料夾裡每個檔的內容與修改時間都跟之前一樣。
#[test]
fn searching_changes_nothing() {
    let p = place("search-readonly");
    let before = snapshot(&p.d.w.dir);
    search(&p, &["紅松計畫", "海豚改檔", "捷徑", "--all"]);
    search(&p, &["--read", "C1024/text/1-plan"]);
    assert_eq!(snapshot(&p.d.w.dir), before);
}

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let path = e.unwrap().path();
            let m = path.symlink_metadata().unwrap();
            if m.is_dir() {
                stack.push(path);
            } else if m.is_file() {
                out.insert(
                    path.clone(),
                    (std::fs::read(&path).unwrap(), m.modified().unwrap()),
                );
            }
        }
    }
    out
}
