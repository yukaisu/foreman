//! 查停下原因的 AI（`worker/checkup.rs`）：準備的那一包有哪些檔、裡面有什麼、遮了什麼、讀不到時怎麼寫；派工單只准讀檔；答案怎麼讀。
//! 執行紀錄直接寫進暫存的資料檔，執行資料夾的檔自己擺，服務紀錄用假的。
//! 保護不到：AI 查得準不準（`claude_real.rs` 的 `checkup_exam`，要有人在本機考）、真的 `journalctl` 印什麼。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::guard::places;
use foreman::store::Millis;
use foreman::worker::checkup::{Found, NOTE, Verdict, answer, gather, order};
use foreman::worker::message::{Finish, Launch};
use foreman::worker::run::prompt_text;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use store_common::{new_job, open_writer, temp_dir};

/// 2026-12-28 17:37:27（台北）。
const AT: Millis = 1_798_450_647_000;
const MIN: Millis = 60_000;

/// 遮字會當成金鑰的 32 個字，臨時拼的。
fn long_word() -> String {
    "Abcdef0123456789".repeat(2)
}

struct Scene {
    root: PathBuf,
    db: PathBuf,
    runs: PathBuf,
    job: i64,
}

/// 兩件工作的資料檔，都還沒有執行過；第一件是要查的。
fn scene(name: &str) -> Scene {
    let root = temp_dir(name);
    let writer = open_writer(&root);
    let job = writer.handle().open_job(new_job("查這件")).unwrap();
    writer.handle().open_job(new_job("別件")).unwrap();
    drop(writer);
    let (db, runs) = (root.join("foreman.db"), root.join("runs"));
    std::fs::create_dir_all(&runs).unwrap();
    Scene {
        root,
        db,
        runs,
        job,
    }
}

impl Scene {
    fn sql(&self, sql: &str, p: impl rusqlite::Params) {
        Connection::open(&self.db).unwrap().execute(sql, p).unwrap();
    }

    /// 一次結束了的執行。
    fn run(&self, job: i64, run: i64, ended: Millis, result: &str, reason: &str) {
        self.sql(
            "INSERT INTO runs (job_id, run, step, entry, started_at, ended_at, result, reason) \
             VALUES (?1, ?2, 0, 1, ?3, ?4, ?5, ?6)",
            params![job, run, ended - MIN, ended, result, reason],
        );
    }

    fn file(&self, run: i64, name: &str, text: &str) {
        let dir = self.runs.join(format!("j{}-r{run}", self.job));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), text).unwrap();
    }

    /// 準備第 `run` 次的那一包，回每一份的內容。
    fn pack(&self, run: u64, log: &str) -> BTreeMap<String, String> {
        let into = self.root.join(format!("pack-{run}"));
        let journal = |_: &str, _: Millis, _: Millis| Ok(log.to_string());
        let names = gather(&self.db, &self.runs, (self.job, run), &journal, &into).unwrap();
        let read = |n: String| (n.clone(), std::fs::read_to_string(into.join(n)).unwrap());
        names.into_iter().map(read).collect()
    }
}

/// AI 做的那種：每份都在、內容對得上，email 與像金鑰的字遮掉、帳號那欄拿掉，之後說的話與太早停下的別件不放。
#[test]
fn an_ai_run_becomes_a_masked_pack() {
    let s = scene("checkup-ai");
    let long = &long_word();
    s.run(s.job, 1, AT - 60 * MIN, "failed", "上次的原因");
    s.run(s.job, 2, AT, "broken", &format!("壞在這裡 {long}"));
    s.run(2, 5, AT - 10 * MIN, "failed", "別件也停了");
    s.run(2, 6, AT - 40 * MIN, "failed", "太早的");
    s.run(2, 7, AT - 5 * MIN, "passed", "過的不算");
    for (who, text, at) in [
        ("you", "先做匯出", AT - MIN),
        ("ai", "好的", AT - MIN),
        ("you", "後來才說的", AT + MIN),
    ] {
        s.sql(
            "INSERT INTO chat (job_id, who, text, at, run, seq) \
             VALUES (?1, ?2, ?3, ?4, 2, CASE WHEN ?2 = 'ai' THEN 1 END)",
            params![s.job, who, text, at],
        );
    }
    s.file(
        2,
        "order.json",
        r#"{"prompt":"去做","feedback":["漏了一格"]}"#,
    );
    s.file(
        2,
        "ai-said.jsonl",
        "{\"n\":1,\"at\":1798450600000,\"text\":\"我改好了\"}\n讀不懂的一行\n",
    );
    let ask = |id: &str, what: &str, verdict: &str| {
        json!({"n": 1, "at": AT, "tool_use_id": id, "tool": "Bash", "what": what, "agent": null,
            "verdict": verdict, "layer": null, "rule": null, "why": null})
    };
    // 第二個動作我們放行、Claude Code 再擋下：同一個編號兩行，只算最後那行。
    let asks = [
        ask("a", "ls", "pass"),
        ask("b", "rm x", "pass"),
        ask("b", "rm x", "deny"),
        ask("c", &"x".repeat(300), "pass"),
    ];
    s.file(2, "asks.jsonl", &asks.map(|a| format!("{a}\n")).concat());
    s.file(
        2,
        "result.json",
        r#"{"account":"某個帳號","outcome":"passed"}"#,
    );
    s.file(
        2,
        "ai-stderr.log",
        &format!("{}寄給 a.b@example.com 尾巴", "前".repeat(60_000)),
    );
    let p = s.pack(2, "");
    let names: Vec<&str> = p.keys().map(String::as_str).collect();
    let mut want = vec![
        "停下原因.md",
        "前幾次.md",
        "使用者說過的話.md",
        "同時停下的.md",
        "題目.md",
        "說過的.md",
        "做過的動作.md",
        "交的結果.json",
        "錯誤輸出.txt",
    ];
    want.sort_unstable();
    assert_eq!(names, want);
    // 逐字比對：整理那包的程式跟看有沒有卡住的那份共用，共用之後停下這份寫出來的要一字不差。
    assert_eq!(
        p["停下原因.md"],
        "工作：查這件\n目標：沒寫\n完成條件：還沒定\n\n\
         停在「a」這一格，2026-12-28 17:36:27 開始、2026-12-28 17:37:27 結束，結果 broken\n\n\
         原因全文：\n壞在這裡 〔長字串 32 字〕\n"
    );
    assert!(p["前幾次.md"].contains("上次的原因"));
    assert_eq!(p["使用者說過的話.md"], "2026-12-28 17:36:27：先做匯出");
    let beside = &p["同時停下的.md"];
    assert!(
        beside.contains("別件也停了") && beside.lines().count() == 1,
        "{beside}"
    );
    assert_eq!(p["題目.md"], "去做\n\n之前被退回的原因：\n漏了一格\n");
    // 讀不懂的行照原樣留：紀錄壞了要讓查的 AI 看得到，不能當成沒發生。
    assert_eq!(
        p["說過的.md"],
        "2026-12-28 17:36:40：我改好了\n讀不懂的一行"
    );
    assert_eq!(
        p["做過的動作.md"],
        format!(
            "2026-12-28 17:37:27 Bash pass ls\n2026-12-28 17:37:27 Bash deny rm x\n\
             2026-12-28 17:37:27 Bash pass {}（只留了開頭）",
            "x".repeat(300)
        )
    );
    assert_eq!(p["交的結果.json"], "{\n  \"outcome\": \"passed\"\n}");
    let err = &p["錯誤輸出.txt"];
    assert!(
        *err == format!(
            "（前面砍掉 13 字）\n{}寄給 〔email〕 尾巴",
            "前".repeat(59_987)
        ),
        "{}",
        &err[err.len() - 60..]
    );
    for text in p.values() {
        assert!(
            !text.contains(long.as_str()) && !text.contains("a.b@example.com"),
            "沒遮：{text}"
        );
    }
}

/// 「前幾次」「同時停下的」只留原因的開頭：金鑰、email 剛好在截斷的地方也要整個遮掉，不能留半截。先截再遮，這支紅。
#[test]
fn a_secret_on_the_cut_is_masked_whole() {
    let s = scene("checkup-cut");
    let long = long_word();
    // 截在 600 字與 200 字：讓金鑰、email 都有一半在外面。
    let on = |cut: usize, secret: &str| format!("{} {secret}", "前".repeat(cut - 17));
    let mail = "someone@example.com";
    s.run(s.job, 1, AT - 60 * MIN, "failed", &on(600, &long));
    s.run(s.job, 2, AT - 50 * MIN, "failed", &on(600, mail));
    s.run(2, 1, AT - 10 * MIN, "failed", &on(200, &long));
    s.run(2, 2, AT - 9 * MIN, "failed", &on(200, mail));
    s.run(s.job, 3, AT, "broken", "停了");
    let p = s.pack(3, "");
    for name in ["前幾次.md", "同時停下的.md"] {
        let text = &p[name];
        assert_eq!(text.lines().count(), 2, "{text}");
        assert!(
            text.contains("〔長字串") && text.contains("〔email〕"),
            "{name}：{text}"
        );
        assert!(
            !text.contains("Abcdef") && !text.contains("someone"),
            "{name} 留了半截：{text}"
        );
    }
}

/// 某一份不在、或被換成捷徑：那一份寫讀不到，其他照給；捷徑指到的內容不會被帶進來。
#[test]
fn a_missing_part_says_so_and_the_rest_stays() {
    let s = scene("checkup-missing");
    s.run(s.job, 2, AT, "broken", "停了");
    s.file(2, "order.json", r#"{"prompt":"去做","feedback":[]}"#);
    let secret = s.root.join("secret");
    std::fs::write(&secret, "不該帶進來").unwrap();
    let dir = s.runs.join(format!("j{}-r2", s.job));
    std::os::unix::fs::symlink(&secret, dir.join("ai-stderr.log")).unwrap();
    let p = s.pack(2, "");
    for name in [
        "說過的.md",
        "做過的動作.md",
        "交的結果.json",
        "錯誤輸出.txt",
    ] {
        assert!(p[name].starts_with("讀不到："), "{name}：{}", p[name]);
    }
    assert!(p["題目.md"].contains("去做"));
    // 執行資料夾整個不在。
    s.run(s.job, 3, AT, "broken", "停了");
    let p = s.pack(3, "");
    assert!(p["執行紀錄.md"].starts_with("讀不到："), "{p:?}");
    assert!(p["停下原因.md"].contains("停了"));
}

/// 程式做的那種：派工單、結果、輸出、報告照原名，別的檔不放。
#[test]
fn a_program_run_keeps_the_file_names() {
    let s = scene("checkup-program");
    s.run(s.job, 2, AT, "failed", "紅了");
    let wanted = [
        "output-1.txt",
        "program-order.json",
        "program-result.json",
        "report-1.json",
    ];
    for name in wanted.iter().chain(&["checks-script", "beat.json"]) {
        s.file(2, name, name);
    }
    let p = s.pack(2, "");
    for name in wanted {
        assert_eq!(p[name], name);
    }
    assert!(
        !p.contains_key("checks-script") && !p.contains_key("beat.json"),
        "{p:?}"
    );
}

/// 變的是服務檔：附的是檔案變動前後那一段服務紀錄，不是最前或最後幾行（300 行、換檔在中間）；
/// 前後那段太長時留最靠近的 60 行。拿掉 `around` 的篩時間或砍行數，這支紅。
#[test]
fn the_service_log_is_taken_around_the_change() {
    let s = scene("checkup-service");
    let units = s.root.join("systemd/user");
    std::fs::create_dir_all(&units).unwrap();
    let unit = units.join("try.service");
    let file = std::fs::File::create(&unit).unwrap();
    let at = std::time::UNIX_EPOCH + std::time::Duration::from_millis(AT.unsigned_abs());
    file.set_modified(at).unwrap();
    s.run(
        s.job,
        2,
        AT + 50 * MIN,
        "broken",
        &format!(
            "這一格跑的時候，不該動的檔變了 3 處，改動先不收：\n- {}（內容變了）\n- …很長/x（多出來的）\n- 另有 1 處\n可能是 AI 改的\n\
             另外，這一格本來就沒過：審查列了：\n- /etc/passwd（這行要改）",
            unit.display()
        ),
    );
    s.file(2, "order.json", r#"{"prompt":"去做","feedback":[]}"#);
    let ask = json!({"n": 1, "at": AT, "tool_use_id": "a", "tool": "Bash", "what": "systemctl --user restart try",
        "agent": null, "verdict": "pass", "layer": null, "rule": null, "why": null});
    s.file(2, "asks.jsonl", &format!("{ask}\n"));
    // 第 `n` 行離換檔 `(n - 150) * step` 秒，換檔在中間。
    let log = |step: i64| -> String {
        let line = |n: i64| {
            let t = 17 * 3_600 + 37 * 60 + 27 + (n - 150) * step;
            format!(
                "2026-12-28T{:02}:{:02}:{:02}+08:00 host try[1]: 第 {n} 行\n",
                t / 3_600,
                t / 60 % 60,
                t % 60
            )
        };
        (0..300).map(line).collect()
    };
    let near = |text: &str| -> Vec<i64> {
        let numbers = text
            .lines()
            .filter_map(|l| l.split_once(": 第 ")?.1.strip_suffix(" 行")?.parse().ok());
        numbers.collect()
    };
    let p = s.pack(2, &log(10));
    let text = &p["變了的檔.md"];
    assert_eq!(near(text), (144..=156).collect::<Vec<_>>(), "{text}");
    for w in [
        "2026-12-28 17:37:27 改的",
        "提到「try」的 1 個",
        "被縮短或遮過",
        "另有 1 處",
    ] {
        assert!(text.contains(w), "少了 {w}：{text}");
    }
    assert!(!text.contains("/etc/passwd"), "沒變的檔也列了：{text}");
    std::fs::remove_dir_all(s.root.join("pack-2")).unwrap();
    let many = near(&s.pack(2, &log(1))["變了的檔.md"]);
    assert_eq!((many.len(), many[0]), (60, 120), "{many:?}");
}

/// 派工單：工作資料夾就是那一包、只准讀檔，題目裡列得出有哪些檔，不多印別的段；不能問、不派小幫手、斷線不自己等。
#[test]
fn the_order_only_reads_the_pack() {
    let pack = Path::new("/tmp/pack");
    let files = ["停下原因.md".to_string(), "題目.md".to_string()];
    let o = order(
        (7, 2),
        pack.to_path_buf(),
        &files,
        places::defaults(),
        Launch::default(),
    );
    assert_eq!(o.ai.cwd.as_deref(), Some(pack));
    let guard = o.ai.guard.as_ref().unwrap();
    assert!(guard.read_only && guard.places == places::defaults());
    assert!(!o.may_ask && o.helpers == 0 && o.outage_wait_ms == Some(0));
    assert_eq!(o.step_name, "查停下的原因");
    assert_eq!(
        o.prompt,
        format!("{NOTE}\n目前的資料夾有：停下原因.md、題目.md。\n")
    );
    let text = prompt_text(&o);
    assert!(
        text.contains("目前的資料夾有：停下原因.md、題目.md。"),
        "{text}"
    );
    let titles: Vec<&str> = text.lines().filter(|l| l.starts_with("## ")).collect();
    assert_eq!(titles, ["## 這一格要交的"]);
}

fn finish(outcome: Value, did: &str, take: Option<&str>) -> Finish {
    let texts: Vec<Value> = take
        .iter()
        .map(|b| json!({"kind": "take", "body": b}))
        .collect();
    serde_json::from_value(json!({
        "format": 1, "run": 2, "outcome": outcome,
        "files_said": {"did": did, "files": []}, "form": {"texts": texts},
    }))
    .unwrap()
}

/// 只收三種判斷；字不一樣、少交、說沒查完都算沒查出來，寫過的原因照樣帶著。
#[test]
fn only_three_verdicts_are_taken() {
    let passed = json!({"kind": "passed"});
    for (word, verdict) in [
        ("碰巧", Verdict::Again),
        ("修得了", Verdict::Fixable),
        ("等使用者", Verdict::You),
    ] {
        let f = finish(
            passed.clone(),
            "原因",
            Some(&format!("判斷：{word}\n再按一次\n就好")),
        );
        let want = Found {
            verdict,
            found: "原因".into(),
            advice: "再按一次\n就好".into(),
        };
        assert_eq!(answer(&f), Ok(want));
    }
    // 冒號打成半形照收。
    let half = answer(&finish(passed.clone(), "原因", Some("判斷:等使用者\n再按")));
    assert_eq!(half.unwrap().verdict, Verdict::You);
    for take in [
        Some("判斷：大概是碰巧\n再按"),
        Some("碰巧\n再按"),
        Some("判斷：碰巧或修得了\n再按"),
        Some("判斷：碰巧"),
        Some("再按\n判斷：碰巧"),
        None,
    ] {
        let got = answer(&finish(passed.clone(), "原因", take)).unwrap_err();
        assert_eq!(got.did.as_deref(), Some("原因"), "{take:?}");
    }
    assert!(answer(&finish(passed, " ", Some("判斷：碰巧\n再按"))).is_err());
    let failed = json!({"kind": "failed", "reason": "看不完"});
    let got = answer(&finish(failed, "看了一半", Some("判斷：碰巧\n再按"))).unwrap_err();
    assert!(
        got.why.contains("看不完") && got.did.as_deref() == Some("看了一半"),
        "{got:?}"
    );
}
