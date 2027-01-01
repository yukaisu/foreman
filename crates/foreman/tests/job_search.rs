//! `foreman job search`：兩個來源（資料檔、每一步的紀錄）各放一個只出現一次的詞都搜得到；
//! 已結束的工作也搜；用 foreman 的編號搜；好幾個詞只中一部分；還沒搜的產出資料夾寫明沒搜；
//! 讀不到的來源照實寫、結束碼 5；`--read` 印全文；整個搜一遍不改任何檔。
//!
//! 邊界：真的執行檔、資料檔的副本；寫著字的每張表直接寫一列進去，執行資料夾、產出是自己建的假檔。
//! 執行資料夾的位置與檔名是搜尋的來源（README〈產出資料夾〉），改了這裡會紅。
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
}

fn place(test: &str) -> Place {
    let d = Desk::new(test, rows);
    // 每一步的紀錄。
    let run = d.w.dir.join(format!("copy.db-runs/j{}-r1", d.job));
    std::fs::create_dir_all(&run).unwrap();
    let changes = json!({"format": 1, "files": [{"path": "src/海豚改檔.rs", "change": "modified"}], "skipped": []});
    std::fs::write(run.join("changes.json"), changes.to_string()).unwrap();
    let ask = json!({"n": 1, "tool": "Bash", "what": "grep 刺蝟指令 src", "verdict": "pass"});
    std::fs::write(run.join("asks.jsonl"), format!("{ask}\n")).unwrap();
    Place { d, run }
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
    let out = w.output_dir(job);
    std::fs::write(out.join("報告.md"), "# 報告\n產出裡的企鵝報告\n").unwrap();
}

fn search(p: &Place, args: &[&str]) -> (Option<i32>, String) {
    let mut all = vec!["job", "search"];
    all.extend(args);
    p.d.run(p.d.command(&all, "editor"))
}

/// 每種來源各一個詞，都搜得到、印得出是哪一種；已結束的也搜到。
#[test]
fn every_source_finds_its_own_word() {
    let p = place("search-sources");
    let mut words: Vec<(&str, &str)> = DB_WORDS.to_vec();
    words.extend([
        ("海豚改檔", "改了哪些檔（第 1 次執行）"),
        ("刺蝟指令", "下了什麼指令（第 1 次執行）"),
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
    assert!(out.contains("搜了 foreman 2 件，"), "{out}");
    assert!(out.contains(search_cmd::NOT_SEARCHED), "{out}");
}

mod search_cmd {
    pub use foreman::cmd_job::search::NOT_SEARCHED;
}

/// 還沒搜的（產出資料夾）搜不到，輸出最後一行前寫明沒搜哪些。
#[test]
fn skipped_kinds_are_not_searched_and_said() {
    let p = place("search-skipped");
    let (code, out) = search(&p, &["企鵝報告"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("沒有找到"), "{out}");
    assert!(out.contains("沒搜的：產出資料夾、舊看板"), "{out}");
}

/// 用編號搜：打 C1024 不會被換成內部數字，列出那件自己的紀錄。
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

/// `--project`：別的專案的不搜，每一步的紀錄也跟著篩。
#[test]
fn project_narrows_what_it_searches() {
    let p = place("search-project");
    let (code, out) = search(&p, &["刺蝟指令", "--project", "別的"]);
    assert_eq!(code, Some(1), "{out}");
    let (code, out) = search(&p, &["紅松計畫", "--project", "別的"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("搜了 foreman 0 件"), "{out}");
}

/// 讀不到的照實寫、結束碼 5，找到的照樣印。
#[test]
fn unreadable_sources_say_so_and_exit_5() {
    let p = place("search-unread");
    let second = p.run.with_file_name(format!("j{}-r2", p.d.job));
    std::fs::create_dir_all(&second).unwrap();
    let locked = second.join("asks.jsonl");
    std::fs::write(&locked, "{}\n").unwrap();
    std::fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    let (code, out) = search(&p, &["紅松計畫"]);
    assert_eq!(code, Some(5), "{out}");
    assert!(out.contains("紅松計畫這樣做"), "找到的照樣印：\n{out}");
    assert!(out.contains("讀不到的檔或資料夾 1 個："), "{out}");
    assert!(out.contains("-r2/asks.jsonl"), "{out}");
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
    search(&p, &["紅松計畫", "海豚改檔", "--all"]);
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
