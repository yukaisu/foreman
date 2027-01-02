//! 看 AI 有沒有卡住的 AI（`worker/stall.rs`）：還在跑的那次整理成一包有哪些檔、裡面有什麼、截在某一刻時後來的事進不進包；
//! 派工單只准讀檔；答案只收三種判斷；說明改了要重考（指紋）；什麼時候響（`rings`：安靜太久、每做滿 90 分鐘）的邊界；
//! 停下等你的原因怎麼組（`store/stall.rs` 的 `stop_reason`）。
//! 執行紀錄直接寫進暫存的資料檔，執行資料夾的檔自己擺。
//! 保護不到：AI 看得準不準（`claude_real.rs` 的 `stall_exam`，要有人在本機考）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::guard::places;
use foreman::store::Millis;
use foreman::store::stall::Ring;
use foreman::worker::checkup::{answer_with, order_with};
use foreman::worker::message::{Finish, Launch, step_at, step_line};
use foreman::worker::stall::{
    LONG_MIN, Live, Look, NOTE, QUIET_MIN, Why, gather_live, long_words, look_code, rings,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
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

/// 一件工作，第 2 次執行從 `AT - 30 分` 交給 AI；這次已經結束（考題取自跑完的），結果與原因不該進包。
fn scene(name: &str) -> Scene {
    let root = temp_dir(name);
    let writer = open_writer(&root);
    let job = writer.handle().open_job(new_job("修排隊")).unwrap();
    drop(writer);
    let (db, runs) = (root.join("foreman.db"), root.join("runs"));
    std::fs::create_dir_all(&runs).unwrap();
    let s = Scene {
        root,
        db,
        runs,
        job,
    };
    s.sql(
        "INSERT INTO runs (job_id, run, step, entry, started_at, ended_at, result, reason) \
         VALUES (?1, 2, 0, 1, ?2, ?3, 'halted', '後來才寫的停下原因')",
        params![job, AT - 30 * MIN, AT + 60 * MIN],
    );
    s
}

impl Scene {
    fn sql(&self, sql: &str, p: impl rusqlite::Params) {
        Connection::open(&self.db).unwrap().execute(sql, p).unwrap();
    }

    fn file(&self, name: &str, text: &str) {
        let dir = self.runs.join(format!("j{}-r2", self.job));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), text).unwrap();
    }

    fn you(&self, text: &str, at: Millis) {
        self.sql(
            "INSERT INTO chat (job_id, who, text, at, run) VALUES (?1, 'you', ?2, ?3, 2)",
            params![self.job, text, at],
        );
    }

    /// 整理第 2 次的那一包，回每一份的內容。
    fn pack(&self, name: &str, why: &Why, upto: Option<Millis>) -> BTreeMap<String, String> {
        let into = self.root.join(name);
        let names = gather_live(&self.db, &self.runs, (self.job, 2), why, upto, &into).unwrap();
        let read = |n: String| (n.clone(), std::fs::read_to_string(into.join(n)).unwrap());
        names.into_iter().map(read).collect()
    }
}

fn why(before: Vec<String>) -> Why {
    Why {
        ring: "同一個動作連續做了 3 次".into(),
        since: AT - 20 * MIN,
        handed_at: AT - 30 * MIN,
        now: AT,
        before,
    }
}

fn ask(id: &str, at: Millis, what: &str) -> String {
    let a = json!({"n": 1, "at": at, "tool_use_id": id, "tool": "Bash", "what": what, "agent": null,
        "verdict": "pass", "layer": null, "rule": null, "why": null});
    format!("{a}\n")
}

fn said(at: Millis, text: &str) -> String {
    format!("{}\n", json!({"n": 1, "at": at, "text": text}))
}

/// 還在跑的那次：剛好那九份；「為什麼叫你來」寫了工作、格子、交給 AI 的時刻、現在、原因；
/// 那次後來的結果與停下原因不在任何一份；遮字照遮；還沒交結果時那份寫沒有這個檔。
#[test]
fn a_live_run_becomes_a_pack() {
    let s = scene("stall-live");
    let long = long_word();
    s.file("order.json", r#"{"prompt":"去修排隊","feedback":[]}"#);
    s.file("ai-said.jsonl", &said(AT - MIN, "再排一次"));
    s.file("asks.jsonl", &ask("a", AT - MIN, "flock -w 600 x"));
    s.file(
        "worker-steps.log",
        &format!("{}\n", step_line(AT - 29 * MIN, &format!("起 AI {long}"))),
    );
    let p = s.pack("pack", &why(Vec::new()), None);
    let names: Vec<&str> = p.keys().map(String::as_str).collect();
    let mut want = vec![
        "為什麼叫你來.md",
        "使用者說過的話.md",
        "題目.md",
        "說過的.md",
        "做過的動作.md",
        "交的結果.json",
        "錯誤輸出.txt",
        "工人步驟.md",
        "這次之前看過的.md",
    ];
    want.sort_unstable();
    assert_eq!(names, want);
    let called = &p["為什麼叫你來.md"];
    for w in [
        "工作：修排隊",
        "在「a」這一格，2026-12-28 17:07:27 交給 AI 做，現在 2026-12-28 17:37:27（做了 30 分鐘）",
        "為什麼叫你來：同一個動作連續做了 3 次（從 2026-12-28 17:17:27 起）",
    ] {
        assert!(called.contains(w), "少了 {w}：{called}");
    }
    for (name, text) in &p {
        for no in ["後來才寫的停下原因", "halted", "18:37:27", long.as_str()] {
            assert!(!text.contains(no), "{name} 有 {no}：{text}");
        }
    }
    assert_eq!(
        p["工人步驟.md"],
        "2026-12-28 17:08:27 起 AI 〔長字串 32 字〕"
    );
    assert_eq!(p["交的結果.json"], "讀不到：沒有 result.json 這個檔");
}

/// 截在某一刻：說過的、做過的動作、工人步驟、使用者說過的話，那一刻之後的不在，剛好在那一刻與之前的在；
/// 錯誤輸出與交的結果的內容不在，交的結果跟還沒交時一字不差。沒給那一刻時錯誤輸出照給、拆不出時刻的步驟照原樣留。
/// 拿掉任一份的截法，這支紅。
#[test]
fn a_pack_cut_at_a_moment_shows_nothing_later() {
    let s = scene("stall-cut");
    let three = |f: &dyn Fn(Millis, &str) -> String| {
        [(AT - MIN, "之前"), (AT, "剛好"), (AT + MIN, "之後")]
            .map(|(at, w)| f(at, &format!("{w}的")))
            .concat()
    };
    s.file("order.json", r#"{"prompt":"去修排隊","feedback":[]}"#);
    s.file(
        "ai-said.jsonl",
        &format!(
            "{}讀不懂的一行說過的\n",
            three(&|at, w| said(at, &format!("{w}話")))
        ),
    );
    s.file(
        "asks.jsonl",
        &three(&|at, w| ask(w, at, &format!("echo {w}動作"))),
    );
    s.file(
        "worker-steps.log",
        &format!(
            "{}讀不懂的一行步驟\n",
            three(&|at, w| format!("{}\n", step_line(at, &format!("{w}步驟"))))
        ),
    );
    for (at, w) in [(AT - MIN, "之前"), (AT, "剛好"), (AT + MIN, "之後")] {
        s.you(&format!("{w}的交代"), at);
    }
    s.file(
        "result.json",
        r#"{"outcome":"passed","note":"交的結果的內容"}"#,
    );
    s.file("ai-stderr.log", "錯誤輸出的內容");

    let p = s.pack("cut", &why(Vec::new()), Some(AT));
    for (name, kind) in [
        ("說過的.md", "話"),
        ("做過的動作.md", "動作"),
        ("工人步驟.md", "步驟"),
        ("使用者說過的話.md", "交代"),
    ] {
        let text = &p[name];
        assert!(
            text.contains(&format!("之前的{kind}")) && text.contains(&format!("剛好的{kind}")),
            "{name}：{text}"
        );
        assert!(!text.contains(&format!("之後的{kind}")), "{name}：{text}");
        assert!(!text.contains("讀不懂"), "{name}：{text}");
    }
    for text in p.values() {
        assert!(!text.contains("交的結果的內容") && !text.contains("錯誤輸出的內容"));
    }
    assert_eq!(p["交的結果.json"], "讀不到：沒有 result.json 這個檔");

    let whole = s.pack("whole", &why(Vec::new()), None);
    assert_eq!(whole["錯誤輸出.txt"], "錯誤輸出的內容");
    assert!(whole["工人步驟.md"].ends_with("\n讀不懂的一行步驟"));
    assert!(whole["做過的動作.md"].contains("之後的動作"));
}

/// 叫的人給的「現在」比交給 AI 的時刻早（時鐘或叫法出錯）：寫做了 0 分鐘，不寫負的。拿掉 `max(0)` 這支紅。
#[test]
fn minutes_never_go_negative() {
    let s = scene("stall-negative");
    let early = Why {
        now: AT - 30 * MIN - 30_000,
        ..why(Vec::new())
    };
    let p = s.pack("early", &early, Some(early.now));
    let called = &p["為什麼叫你來.md"];
    assert!(called.contains("（做了 0 分鐘）"), "{called}");
}

/// 「這次之前看過的」：有就一列一行，沒有寫還沒看過。
#[test]
fn the_looks_before_are_listed() {
    let s = scene("stall-before");
    let p = s.pack("none", &why(Vec::new()), Some(AT));
    assert_eq!(p["這次之前看過的.md"], "這次執行還沒看過");
    let before = vec!["17:20 沒卡住".to_string(), "17:30 看不出來".to_string()];
    let p = s.pack("two", &why(before), Some(AT));
    assert_eq!(p["這次之前看過的.md"], "17:20 沒卡住\n17:30 看不出來");
}

fn finish(did: &str, take: Option<&str>) -> Finish {
    let texts: Vec<Value> = take
        .iter()
        .map(|b| json!({"kind": "take", "body": b}))
        .collect();
    serde_json::from_value(json!({
        "format": 1, "run": 2, "outcome": {"kind": "passed"},
        "files_said": {"did": did, "files": []}, "form": {"texts": texts},
    }))
    .unwrap()
}

/// 只收三種判斷；停下那份的字、沒寫建議、沒寫看到什麼都算沒看出來。
#[test]
fn only_three_looks_are_taken() {
    for (look, word) in Look::ALL {
        let got = answer_with(
            &finish("看到的", Some(&format!("判斷：{word}\n停掉重做"))),
            &Look::ALL,
        );
        assert_eq!(
            got,
            Ok((look, "看到的".to_string(), "停掉重做".to_string()))
        );
    }
    let half = answer_with(&finish("看到的", Some("判斷:卡住了\n停掉")), &Look::ALL);
    assert_eq!(half.unwrap().0, Look::Stuck);
    for (did, take) in [
        ("看到的", Some("判斷：碰巧\n再按")),
        ("看到的", Some("判斷：卡住了")),
        ("看到的", None),
        (" ", Some("判斷：卡住了\n停掉")),
    ] {
        assert!(
            answer_with(&finish(did, take), &Look::ALL).is_err(),
            "{take:?}"
        );
    }
}

/// 派工單：步驟名與說明照給、只准讀檔、工作資料夾就是那一包。
#[test]
fn the_order_reads_the_pack_with_the_note() {
    let pack = Path::new("/tmp/pack");
    let files = ["為什麼叫你來.md".to_string()];
    let o = order_with(
        ("看有沒有卡住", NOTE),
        (7, 2),
        pack.to_path_buf(),
        &files,
        places::defaults(),
        Launch::default(),
    );
    assert_eq!(o.step_name, "看有沒有卡住");
    assert_eq!(
        o.prompt,
        format!("{NOTE}\n目前的資料夾有：為什麼叫你來.md。\n")
    );
    assert_eq!(o.ai.cwd.as_deref(), Some(pack));
    assert!(o.ai.guard.as_ref().unwrap().read_only);
}

/// 存資料檔的代號三個各不同；說明裡寫的判斷字跟正本一致。
#[test]
fn the_look_words_match_the_note() {
    let codes: std::collections::BTreeSet<&str> = Look::ALL.map(|(l, _)| look_code(l)).into();
    assert_eq!(codes.len(), 3);
    for (_, word) in Look::ALL {
        assert!(
            NOTE.contains(&format!("「判斷：{word}」")),
            "說明少了 {word}"
        );
    }
}

/// 工人步驟一行：寫了讀得回同樣的時刻與字。
#[test]
fn a_step_line_reads_back() {
    let line = step_line(AT, "起 AI 等了 3 秒");
    assert_eq!(step_at(&line), Some((AT, "起 AI 等了 3 秒")));
    assert_eq!(step_at("不是時刻 起 AI"), None);
}

/// 說明考過才用：改一個字就紅，要重考。
#[test]
fn the_note_is_the_one_examined() {
    let sha: String = Sha256::digest(NOTE)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        sha, "1743d626128e6c5a31a1e58dff93bfb90216a835c79b7fe9c1fdfbbd1ad95307",
        "改了 worker/stall.md 要照 README〈看 AI 有沒有卡住的 AI〉重考，考過再更新這個值"
    );
}

/// 第 7 件第 2 次執行，`AT` 交給工人，最後一次有動作在 `last`。
fn live(last: Option<Millis>) -> Live {
    Live {
        job: 7,
        run: 2,
        handed_at: AT,
        last_output_at: last,
    }
}

/// 滿 15 分鐘沒有新動作才響：14:59 不響、15:00 響；第幾回是安靜開始的那一刻。
#[test]
fn quiet_rings_at_fifteen_minutes() {
    let quiet = QUIET_MIN * MIN;
    let last = AT + 3 * MIN;
    let l = [live(Some(last))];
    assert!(rings(last + quiet - 1_000, 0, &l).is_empty());
    assert_eq!(rings(last + quiet, 0, &l), vec![(7, 2, Ring::Quiet, last)]);
}

/// 有新動作就從新的那一刻重算，第幾回也換成新的：同一段安靜只有一列，打斷後再安靜滿 15 分鐘是另一列。
#[test]
fn a_new_move_starts_over() {
    let quiet = QUIET_MIN * MIN;
    let now = AT + quiet + 5 * MIN;
    assert_eq!(rings(now, 0, &[live(None)]), vec![(7, 2, Ring::Quiet, AT)]);
    let moved = AT + quiet + MIN;
    assert!(rings(now, 0, &[live(Some(moved))]).is_empty());
    assert_eq!(
        rings(moved + quiet, 0, &[live(Some(moved))]),
        vec![(7, 2, Ring::Quiet, moved)]
    );
}

/// 還沒有過動作從交給工人算（排隊的時間不算，還沒交給工人的根本不會進來）。
#[test]
fn no_move_yet_counts_from_handing() {
    let quiet = QUIET_MIN * MIN;
    assert!(rings(AT + quiet - 1_000, 0, &[live(None)]).is_empty());
    assert_eq!(rings(AT + quiet, 0, &[live(None)]).len(), 1);
}

/// 控制程式停著的時間不算：剛回來那一刻之後才開始算 15 分鐘；但第幾回照舊是安靜開始的那一刻，重開後還是同一列。
#[test]
fn time_away_does_not_count() {
    let quiet = QUIET_MIN * MIN;
    let last = AT + MIN;
    let back = last + 2 * quiet;
    let l = [live(Some(last))];
    assert!(rings(back, back, &l).is_empty());
    assert!(rings(back + quiet - 1_000, back, &l).is_empty());
    assert_eq!(
        rings(back + quiet, back, &l),
        vec![(7, 2, Ring::Quiet, last)]
    );
}

/// 停下等你的原因：沒看成的原因自己帶句號不疊兩個；看不出來又什麼都沒寫，不留一個空的「另一個 AI 看過：」；
/// 看過 3 次只列真的看完的 3 次，排不到的那列不算。
#[test]
fn stop_reasons_read_cleanly() {
    use foreman::store::stall::{Key, StallCheck, State, stop_reason};
    let row = |mark: Millis, state: State, look: Option<Look>, why: Option<&str>| StallCheck {
        key: Key {
            job: 1,
            run: 1,
            ring: Ring::Quiet,
            mark,
        },
        state,
        look,
        found: (state == State::Done).then(|| "在寫檔".to_string()),
        advice: None,
        why: why.map(str::to_string),
        at: mark,
        started_at: None,
        ended_at: None,
        action: None,
        no_fault: false,
        detail: None,
    };
    let gave_up = row(1, State::GaveUp, None, Some("查的 AI 出錯。"));
    assert!(stop_reason(&gave_up, &[]).ends_with("沒看成：查的 AI 出錯。"));
    let mut unsure = row(1, State::Done, Some(Look::Unsure), None);
    unsure.found = None;
    assert!(stop_reason(&unsure, &[]).ends_with("（叫它去看的原因：15 分鐘內沒有新動作）。"));
    let mut repeat = unsure;
    repeat.key.ring = Ring::Repeat;
    repeat.detail = Some("同一個動作、同樣的結果出現了 6 次。動作：Bash cargo test".to_string());
    assert!(
        stop_reason(&repeat, &[]).contains(
            "（叫它去看的原因：同一個動作、同樣的結果出現了 6 次。動作：Bash cargo test）"
        ),
        "重複那種沒寫重複了什麼"
    );
    let fine = |m| row(m, State::Done, Some(Look::Fine), None);
    let mut lapsed = row(3, State::GaveUp, None, Some("排了 30 分鐘還沒派出去"));
    lapsed.no_fault = true;
    let capped = row(5, State::Capped, None, None);
    let rows = [fine(1), fine(2), lapsed, fine(4), capped.clone()];
    let got = stop_reason(&capped, &rows);
    assert_eq!(got.matches("判斷：沒卡住").count(), 3, "{got}");
    assert!(!got.contains("排了 30 分鐘"), "{got}");
}

/// 每做滿 `LONG_MIN` 分鐘響一次，從交給工人那刻算：差一秒不響、剛好滿響第 1 回、滿兩倍響第 2 回；
/// 一直有動作也照響（它要抓的是一直在動卻沒往前走的），安靜那種同一輪也成立時兩列都回。
#[test]
fn long_rings_every_ninety_minutes() {
    let long = LONG_MIN * MIN;
    let moving = |now: Millis| live(Some(now - 1_000));
    assert!(rings(AT + long - 1_000, 0, &[moving(AT + long - 1_000)]).is_empty());
    assert_eq!(
        rings(AT + long, 0, &[moving(AT + long)]),
        vec![(7, 2, Ring::Long, 1)]
    );
    assert_eq!(
        rings(AT + 2 * long, 0, &[moving(AT + 2 * long)]),
        vec![(7, 2, Ring::Long, 2)]
    );
    assert_eq!(
        rings(AT + long, 0, &[live(None)]),
        vec![(7, 2, Ring::Quiet, AT), (7, 2, Ring::Long, 1)],
        "一直沒動作：兩種都響"
    );
    assert_eq!(long_words(2), format!("這一格做滿 {} 分鐘", 2 * LONG_MIN));
    assert_eq!(
        long_words(1),
        "這一格做滿 90 分鐘",
        "跟考查的 AI 的題目同字"
    );
}

/// 控制程式停過：做滿幾分鐘照交給工人那刻算，不看回來那一刻；中間錯過的回不補，只回現在這一回。
#[test]
fn long_counts_from_handing_even_after_time_away() {
    let now = AT + 290 * MIN;
    let back = AT + 100 * MIN;
    let got = rings(now, back, &[live(Some(now - 1_000))]);
    assert_eq!(
        got,
        vec![(7, 2, Ring::Long, 3)],
        "從 100 分鐘停到 290 分鐘，只排第 3 回"
    );
}

/// 做滿幾分鐘那種有存細節時，停下原因與前幾次那行都寫做滿幾分鐘（不是「這一格做很久了」）。
#[test]
fn long_reasons_say_how_long() {
    use foreman::store::stall::{Key, StallCheck, State, before_line, stop_reason};
    let row = StallCheck {
        key: Key {
            job: 1,
            run: 1,
            ring: Ring::Long,
            mark: 2,
        },
        state: State::Done,
        look: Some(Look::Unsure),
        found: None,
        advice: None,
        why: None,
        at: AT,
        started_at: None,
        ended_at: None,
        action: None,
        no_fault: false,
        detail: Some(long_words(2)),
    };
    let got = stop_reason(&row, &[]);
    assert!(
        got.contains("（叫它去看的原因：這一格做滿 180 分鐘）"),
        "{got}"
    );
    let line = before_line(&row).unwrap();
    assert!(line.contains("這一格做滿 180 分鐘"), "{line}");
}
