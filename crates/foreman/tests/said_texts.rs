//! AI 交的文字、短句、示意圖存不存得到：上半照一份步驟表真的走（`flow_common`），下半用真的工人看少交時怎麼補。
//!
//! 邊界：上半 AI 是測試的函式，資料檔、巡查、派工單、收結果是真的；下半 AI 是一小段 `/bin/sh`，工人、圖檔是真的。
//! 保護不到：真的 Claude Code 交不交得齊；圖檔之後搬去哪（不是這裡的事）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;
mod worker_common;

use flow_common::{Answer, flow, full};
use foreman::store::said::{Gave, Image, Said};
use foreman::store::{Act, Actor, Brief};
use foreman::worker::message::{Finish, Order, Outcome, read_finish, write_order};
use foreman_core::decide::{Event, Status};
use foreman_core::table::FileError;
use std::path::{Path, PathBuf};
use worker_common::{order, run_worker, sh};

fn any_file(rel: &str) -> Result<String, FileError> {
    Ok(format!("（{rel} 的內容）"))
}

/// 交計畫 → 審（不過退回）→ 等你 → 交示意圖 → 核准示意圖（退回重做）。
const TABLE: &str = r#"format = 4
name = "t"
title = "t"
[[step]]
id = "plan"
kind = "ai"
prompt = "plan.md"
gives = ["plan"]
[[step]]
id = "review"
kind = "ai"
prompt = "review.md"
gives = ["review"]
reads = ["plan"]
on_fail = { back_to = "plan", max = 2 }
[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
[[step]]
id = "draw"
kind = "ai"
prompt = "draw.md"
gives = ["mockup"]
on_fail = { back_to = "draw", max = 2 }
[[step]]
id = "look"
kind = "gate"
title = "核准示意圖"
reject_to = "draw"
"#;

#[test]
fn texts_are_kept_whether_the_step_passed_or_not_and_the_next_step_reads_the_latest() {
    let mut f = flow("said", |o| {
        let mut form = full(o);
        // 沒被要求的也交一份：只留在結果檔。
        let extra = serde_json::json!({"kind": "pr", "body": "沒叫我交"});
        form["texts"].as_array_mut().unwrap().push(extra);
        form["summary"]["want"] = "沒叫我交".into();
        if o.step_name == "review" && o.entry == 1 {
            return Answer::failed("少了退法", form);
        }
        form["deleted_tests"] = serde_json::json!([{"test": "t1", "why": "重複"}]);
        Answer::passed(form)
    });
    let job = f.open(TABLE, &any_file, &[], Brief::default());
    f.until_gate(job, "ok");
    assert_eq!(
        f.sql("SELECT run, step, entry, kind, body, length(sha) FROM texts ORDER BY run"),
        [
            "1|plan|1|plan|plan第 1 次寫的plan|64",
            "2|review|1|review|review第 1 次寫的review|64",
            "3|plan|2|plan|plan第 2 次寫的plan|64",
            "4|review|2|review|review第 2 次寫的review|64",
        ],
        "不過的那份審查也要留著，多交的 pr 不存"
    );
    assert_eq!(
        f.sql("SELECT name, value FROM lines WHERE run = 3 ORDER BY name"),
        [
            r#"deleted_tests|[{"test":"t1","why":"重複"}]"#,
            r#"did|"照題目做完了""#,
            r#"how|["plan第 2 次寫的how"]"#,
            r#"intended|"plan第 2 次寫的intended""#,
            r#"not_doing|"plan第 2 次寫的not_doing""#,
            r#"outcome|"plan第 2 次寫的outcome""#,
        ]
    );
    // 後面的格讀得到前面那格最新的那一份，不是舊的。
    let (first, second) = (f.asked("review", 1), f.asked("review", 2));
    assert!(
        first.contains("### plan 那格交的計畫（第 1 次寫的那份）\nplan第 1 次寫的plan\n"),
        "{first}"
    );
    assert!(second.contains("plan第 2 次寫的plan"), "{second}");
    assert!(!second.contains("plan第 1 次寫的plan"), "{second}");
}

fn said(body: &str) -> Option<Said> {
    Some(Said::Gave(Gave {
        texts: vec![("plan".to_string(), body.to_string())],
        ..Gave::default()
    }))
}

/// 執行編號換掉的、算沒做完的，一個字都不存；收下的才存。
#[test]
fn nothing_is_kept_when_the_event_is_refused_or_the_step_broke() {
    let f = flow("refused", |_| panic!("這支不叫 AI"));
    let job = f.open(TABLE, &any_file, &[], Brief::default());
    let send = |event, body| {
        f.h.apply(Act {
            said: said(body),
            ..Act::new(job, event, Actor::Program)
        })
    };
    send(store_common::passed(99, None), "舊的那次").unwrap_err();
    let reason = "逾時".to_string();
    send(Event::Broken { run: 1, reason }, "沒做完的").unwrap();
    assert_eq!(f.sql("SELECT body FROM texts"), [""; 0]);
    let run = f.status(job).run().unwrap();
    let seen = f.row(job).version;
    let retry = Event::Retry { run };
    store_common::send(&f.h, job, retry, Actor::Cli { seen }).unwrap();
    let run = f.status(job).run().unwrap();
    send(store_common::passed(run, None), "這次的").unwrap();
    assert_eq!(f.sql("SELECT body FROM texts"), ["這次的"]);
}

/// 示意圖第幾版只算「過」的；整版的指紋是各張指紋照順序接起來再算一次。
#[test]
fn only_a_passed_drawing_takes_a_version_number() {
    let image = |name: &str, c: char| Image {
        name: name.to_string(),
        sha: c.to_string().repeat(64),
        w: 390,
        h: 844,
    };
    let (a, b) = (image("phone.png", 'a'), image("desktop.png", 'b'));
    let both = vec![a.clone(), b.clone()];
    let mut f = flow("drawing", move |o| {
        let form = serde_json::json!({"mockups": ["x.png"]});
        let mut answer = match (o.step_name.as_str(), o.entry) {
            ("draw", 2) => Answer::failed("畫錯頁", form),
            ("draw", _) => Answer::passed(form),
            _ => return Answer::passed(full(o)),
        };
        answer.mockups = both.clone();
        answer
    });
    let job = f.open(TABLE, &any_file, &[], Brief::default());
    f.until_gate(job, "ok");
    f.approve(job);
    f.until_gate(job, "look");
    let Status::WaitingYou { run, .. } = f.status(job) else {
        panic!()
    };
    let seen = f.row(job).version;
    let reject = Event::Reject {
        run,
        note: "字太小".to_string(),
    };
    store_common::send(&f.h, job, reject, Actor::Cli { seen }).unwrap();
    f.until_gate(job, "look");
    assert_eq!(f.times("draw"), 3, "退回一次、自己說不過一次");
    let runs = f.sql("SELECT n, run, sha FROM mockups ORDER BY n");
    let sha = {
        use sha2::{Digest, Sha256};
        let all = format!("{}{}", a.sha, b.sha);
        let hex: String = (Sha256::digest(all).iter())
            .map(|b| format!("{b:02x}"))
            .collect();
        hex
    };
    assert_eq!(runs, [format!("1|4|{sha}"), format!("2|7|{sha}")]);
    let images = f.sql("SELECT images FROM mockups WHERE n = 1").remove(0);
    let images: Vec<Image> = serde_json::from_str(&images).unwrap();
    assert_eq!(images, [a, b]);
}

// ---- 下半：真的工人 ----

/// 一張只有檔頭的 PNG（工人只看檔頭的長寬）。
fn png(w: u32, h: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    bytes.extend(w.to_be_bytes());
    bytes.extend(h.to_be_bytes());
    bytes
}

/// 跑一次工人：第一輪交 `first`、補正那一輪交 `fix`。回結果與補正的題目（沒補正是空的）。
fn worked(name: &str, gives: &[&str], first: &str, fix: &str, session: bool) -> (Finish, String) {
    worked_with(name, gives, first, fix, session, |_| {})
}

/// 同上，起工人前先讓測試改派工單。
fn worked_with(
    name: &str,
    gives: &[&str],
    first: &str,
    fix: &str,
    session: bool,
    set: impl FnOnce(&mut Order),
) -> (Finish, String) {
    let top = worker_common::temp_dir(&format!("gave-{name}"));
    let (dir, work) = (top.join("j7-r2"), top.join("work"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(work.join("shots")).unwrap();
    std::fs::write(work.join("a.png"), png(1280, 800)).unwrap();
    std::fs::write(work.join("shots/a.png"), png(390, 844)).unwrap();
    std::fs::write(work.join("shots/b.png"), png(390, 900)).unwrap();
    std::fs::write(work.join("fake.png"), "不是圖").unwrap();
    std::fs::write(top.join("outside.png"), png(1, 1)).unwrap();
    let say = |form: &str| {
        format!(r#"echo '{{"type":"result","outcome":{{"kind":"passed"}},"form":{form}}}'"#)
    };
    let open = if session {
        r#"printf '{"type":"session","id":"%s"}\n' "$1";"#
    } else {
        ""
    };
    let script = format!(
        r#"{open} IFS= read -r line; case "$line" in
*你說這一格過了*) printf '%s' "$line" > '{}'; {} ;;
*) {} ;;
esac; cat > /dev/null"#,
        dir.join("fix").display(),
        say(fix),
        say(first)
    );
    let mut o = order("寫計畫", sh(&script));
    o.ai.cwd = Some(work);
    o.gives = gives.iter().map(|g| (*g).to_string()).collect();
    o.lines = foreman_core::said::lines_for(gives.iter().copied())
        .into_iter()
        .map(str::to_string)
        .collect();
    set(&mut o);
    write_order(&dir, &o).unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    (finish(&dir), read_or_empty(&dir.join("fix")))
}

fn finish(dir: &Path) -> Finish {
    read_finish(dir).unwrap().unwrap()
}

fn read_or_empty(path: &PathBuf) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn failed(f: &Finish) -> &str {
    match &f.outcome {
        Outcome::Failed { reason } => reason,
        other => panic!("該算不過：{other:?}"),
    }
}

const PLAN: &str = r#""texts":[{"kind":"plan","body":"計畫"}]"#;
const REST: &str = r#""intended":"想","not_doing":"不","outcome":"看到""#;

/// 少交：同一段對話補一次，題目只列少的；補齊就過，第一輪交過的沿用。
#[test]
fn missing_pieces_are_asked_for_once_and_the_rest_is_kept() {
    let first = format!(r#"{{"summary":{{{REST}}}}}"#);
    let fix = format!(r#"{{{PLAN},"summary":{{"how":["做"]}}}}"#);
    let (f, asked) = worked("fixed", &["plan"], &first, &fix, true);
    assert_eq!(f.outcome, Outcome::Passed { children: None });
    assert!(asked.contains("- 計畫全文\\n- 怎麼做\\n"), "{asked}");
    assert!(!asked.contains("- 不做"), "有交的不用列：{asked}");
    let form = f.form.unwrap();
    assert_eq!(form.texts[0].body, "計畫");
    assert_eq!(form.summary.lines().len(), 4, "{form:?}");
}

/// 補一次還少：算不過、原因寫少了哪幾樣；接不回對話就不補、直接算不過。
#[test]
fn still_missing_after_one_try_fails_the_step() {
    let first = format!(r#"{{"summary":{{{REST}}}}}"#);
    let fix = format!("{{{PLAN}}}");
    let (f, asked) = worked("short", &["plan"], &first, &fix, true);
    assert!(!asked.is_empty());
    assert_eq!(failed(&f), "請 AI 補過一次還是少了：怎麼做");
    let (f, asked) = worked("no-talk", &["plan"], &first, &fix, false);
    assert_eq!(asked, "", "沒有對話編號接不回去");
    assert!(
        failed(&f).ends_with("少了：計畫全文、怎麼做"),
        "{}",
        failed(&f)
    );
}

/// 小事湊成的一批：漏講一件就請 AI 補，題目寫是哪一號；補的那輪只講漏的，前面講過的留著、改口的照新的。
/// 補了還少就停在這一格。
#[test]
fn a_batch_item_nobody_mentioned_is_asked_for_once() {
    let batch = |o: &mut Order| {
        let brief = serde_json::json!({"title": "一次清掉 4 件小事",
            "batch": [[3, "錯字"], [5, "空行"], [8, "舊圖"], [9, "名單"]]});
        o.brief = Some(serde_json::from_value(brief).unwrap());
    };
    let left = |n: i64, kind: &str| {
        format!(
            r#"{{"what":"第 {n} 件","why":"會看錯","kind":"{kind}","kind_why":"試過","advice":"再試","same_as":{n}}}"#
        )
    };
    let (three, five) = (left(3, "ai"), left(5, "you"));
    let first = format!(r#"{{"leftovers":[{three},{five}],"chores_done":[8]}}"#);
    // 補的那輪：漏的 9 說做完；5 改口成這次沒動手。
    let fix = r#"{"leftovers":[],"chores_done":[9],"chores_skipped":[5]}"#;
    let (f, asked) = worked_with("batch", &["leftovers"], &first, fix, true, batch);
    assert_eq!(f.outcome, Outcome::Passed { children: None });
    assert!(asked.contains("- 清單第 9 件怎麼了（名單："), "{asked}");
    assert!(!asked.contains("清單第 3 件"), "講過的不用再列：{asked}");
    let form = f.form.unwrap();
    let kept: Vec<_> = (form.leftovers.iter().flatten())
        .map(|x| x.same_as)
        .collect();
    assert_eq!(kept, [Some(3)]);
    assert_eq!(
        (form.chores_done, form.chores_skipped),
        (vec![9, 8], vec![5])
    );

    let (f, _) = worked_with("batch-short", &["leftovers"], &first, "{}", true, batch);
    let why = failed(&f);
    assert!(
        why.starts_with("請 AI 補過一次還是少了：清單第 9 件怎麼了"),
        "{why}"
    );
}

/// 剩下的事：沒交、有一件填壞都請 AI 補一次；交空的算交了。
#[test]
fn a_missing_or_broken_leftover_list_is_asked_for_once() {
    let one = |advice: &str| {
        format!(
            r#"{{"leftovers":[{{"what":"示意圖","why":"舊了","kind":"you","kind_why":"要選","advice":"{advice}"}}]}}"#
        )
    };
    for (name, first) in [
        ("none", "{}".to_string()),
        ("broken", one("")),
        ("unseen", one("\u{200b}")),
    ] {
        let (f, asked) = worked(
            &format!("left-{name}"),
            &["leftovers"],
            &first,
            &one("換"),
            true,
        );
        assert_eq!(f.outcome, Outcome::Passed { children: None }, "{name}");
        assert!(
            asked.contains("- 剩下的事（放進 leftovers"),
            "{name}：{asked}"
        );
        assert_eq!(f.form.unwrap().leftovers.unwrap()[0].advice, "換");
    }
    // 時候沒到：沒寫在等什麼、寫了不存在的日子，都算沒填好；補了還是不對就停在這一格。
    let later = |more: &str| {
        format!(
            r#"{{"leftovers":[{{"what":"店名","why":"舊了","kind":"later","kind_why":"後台沒上線","advice":"換"{more}}}]}}"#
        )
    };
    let (feb30, good) = (r#","look_on":"2027-02-30""#, r#","look_on":"2027-02-28""#);
    for (name, more) in [("blind", ""), ("feb30", feb30)] {
        let ran = |fix: &str| {
            let name = format!("left-{name}-{}", fix.len());
            worked(&name, &["leftovers"], &later(more), &later(fix), true)
        };
        let (f, asked) = ran(good);
        assert!(
            asked.contains("時候沒到的要寫 wait_job 或 look_on"),
            "{asked}"
        );
        let list = f.form.unwrap().leftovers.unwrap();
        assert_eq!(list[0].look_on.as_deref(), Some("2027-02-28"));
        assert!(failed(&ran(more).0).contains("剩下的事"), "{name}");
    }
    let (f, asked) = worked(
        "left-empty",
        &["leftovers"],
        r#"{"leftovers":[]}"#,
        "{}",
        true,
    );
    assert_eq!(
        (asked.as_str(), f.form.unwrap().leftovers),
        ("", Some(Vec::new()))
    );
    // 補一次還是沒有：停在那一格，不當成沒有剩下的。
    let (f, _) = worked("left-never", &["leftovers"], "{}", "{}", true);
    assert!(failed(&f).contains("剩下的事"), "{}", failed(&f));
}

/// 能不能自己做：派工單要才查；沒交、原因空白都請 AI 補一次，補正那輪沒再填就沿用前一輪的。
#[test]
fn the_check_before_starting_is_asked_for_once_and_kept() {
    let ran = |name: &str, first: &str, fix: &str, check: bool| {
        let gives = ["plan"];
        worked_with(name, &gives, first, fix, true, |o| {
            o.lines.clear();
            o.check_first = check;
        })
    };
    let said = r#""start_check":{"go":true,"why":"改一行字"}"#;
    let both = format!("{{{PLAN},{said}}}");
    let plan = format!("{{{PLAN}}}");
    let blank = format!(r#"{{{PLAN},"start_check":{{"go":true,"why":" "}}}}"#);
    let feb30 = r#""start_check":{"go":false,"why":"還沒上線","look_on":"2027-02-30"}"#;
    let feb30 = format!("{{{PLAN},{feb30}}}");
    for (name, first, fix, want) in [
        (
            "check-none",
            &plan,
            &both,
            "- 能不能自己做（放進 start_check",
        ),
        (
            "check-blank",
            &blank,
            &both,
            "- 能不能自己做（放進 start_check",
        ),
        ("check-feb30", &feb30, &both, "就要是真的有的日子"),
        ("check-kept", &format!("{{{said}}}"), &plan, "- 計畫全文"),
    ] {
        let (f, asked) = ran(name, first, fix, true);
        assert_eq!(f.outcome, Outcome::Passed { children: None }, "{name}");
        assert!(asked.contains(want), "{name}：{asked}");
        let check = f.form.unwrap().start_check.unwrap();
        assert_eq!((check.go, check.why.as_str()), (true, "改一行字"), "{name}");
    }
    assert!(failed(&ran("check-never", &plan, &plan, true).0).contains("能不能自己做"));
    assert_eq!(
        ran("check-off", &plan, &plan, false).1,
        "",
        "沒要它看就不查"
    );
}

/// 派工單要講解：漏交、空白、交兩份都照樣過，不多叫一輪請 AI 補。
#[test]
fn a_missing_explanation_is_never_asked_for() {
    let review = r#"{"kind":"review","body":"沒有要改的"}"#;
    let note = r#""summary":{"review_note":"沒有要改的地方"}"#;
    let good = r#"{"kind":"explain","body":"一個匯出指令"}"#;
    let blank = r#"{"kind":"explain","body":" "}"#;
    for (name, more) in [
        ("none", String::new()),
        ("blank", format!(",{blank}")),
        ("twice", format!(",{good},{good}")),
    ] {
        let form = format!(r#"{{"texts":[{review}{more}],{note}}}"#);
        let name = format!("explain-{name}");
        let (f, asked) = worked_with(&name, &["review"], &form, "{}", true, |o| o.explain = true);
        assert_eq!(asked, "", "{name} 多叫了一輪");
        assert_eq!(f.outcome, Outcome::Passed { children: None }, "{name}");
    }
}

/// 示意圖：量得到指紋與長寬；不是 PNG、在資料夾外、同一版檔名重複都不收。
#[test]
fn drawings_are_measured_and_bad_ones_are_refused() {
    let good = r#"{"mockups":["a.png","shots/b.png"]}"#;
    let (f, asked) = worked("drawn", &["mockup"], good, "{}", true);
    assert_eq!(asked, "");
    let sizes: Vec<_> = (f.mockup_files.iter())
        .map(|m| (m.name.as_str(), m.w, m.h, m.sha.len()))
        .collect();
    assert_eq!(sizes, [("a.png", 1280, 800, 64), ("b.png", 390, 900, 64)]);

    let bad =
        r#"{"mockups":["a.png","shots/a.png","fake.png","../outside.png","none.png","shots"]}"#;
    let (f, asked) = worked("bad", &["mockup"], bad, "{}", true);
    for want in [
        "示意圖 shots/a.png（檔名跟另一張重複）",
        "示意圖 fake.png（不是 PNG 圖檔）",
        "示意圖 ../outside.png（不在目前所在的資料夾裡）",
        "示意圖 none.png（沒有這個檔）",
        "示意圖 shots（不是檔案）",
    ] {
        assert!(asked.contains(want), "題目少了「{want}」：{asked}");
        assert!(failed(&f).contains(want), "原因少了「{want}」");
    }
    assert!(f.mockup_files.is_empty(), "不能用的一版不能留下");
    let (f, _) = worked("none", &["mockup"], "{}", good, true);
    assert_eq!(f.mockup_files.len(), 2, "補了就算數");
}

/// 要交改完的畫面的一次工人：資料夾裡有示意圖（`drawn/`，兩張）、給 AI 參考的舊圖、很久以前的檔。
/// `say` 是第一輪、補正那輪列的圖。
fn shot(name: &str, first: &[&str], fix: &[&str]) -> (Finish, String) {
    let list = |all: &[&str]| format!(r#"{{"mockups":{}}}"#, serde_json::json!(all));
    let opened = foreman::cmd_job::now();
    worked_with(name, &["shots"], &list(first), &list(fix), true, |o| {
        let work = o.ai.cwd.clone().unwrap();
        let put = |rel: &str, w: u32, h: u32| {
            let p = work.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, png(w, h)).unwrap();
        };
        put("phone.png", 1081, 1);
        put("Desktop.PNG", 1280, 2);
        put("desktop-same.png", 1081, 3);
        put("desktop-small.png", 999, 4);
        put("phone-desktop.png", 390, 5);
        put("page.png", 390, 6);
        put("phone-drawn.png", 390, 7);
        put("drawn-copy.png", 390, 7);
        put("desktop-drawn.png", 1280, 8);
        put("foreman-from-user/kept/phone.png", 390, 9);
        put("old/phone.png", 390, 10);
        let old = std::fs::File::options()
            .write(true)
            .open(work.join("old/phone.png"))
            .unwrap();
        old.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1))
            .unwrap();
        let drawn = work.parent().unwrap().join("drawn");
        std::fs::create_dir_all(&drawn).unwrap();
        for f in ["phone-drawn.png", "desktop-drawn.png"] {
            std::fs::write(drawn.join(f), std::fs::read(work.join(f)).unwrap()).unwrap();
        }
        o.opened_at = Some(opened - 1_000);
        let brief = serde_json::json!({"title": "t", "mockup": {"n": 1, "dir": drawn}});
        o.brief = Some(serde_json::from_value(brief).unwrap());
    })
}

fn names(f: &Finish) -> Vec<&str> {
    f.mockup_files.iter().map(|m| m.name.as_str()).collect()
}

/// 改完的畫面：一列一種不收的，都當沒交、請 AI 補一次；補了還少算沒做完（不是不過，不退回實作），原因是給使用者看的話。
#[test]
fn ui_shots_that_do_not_count_stop_the_step() {
    let (f, asked) = shot("shots-ok", &["phone.png", "Desktop.PNG"], &[]);
    assert_eq!(
        (f.outcome.clone(), asked.as_str()),
        (Outcome::Passed { children: None }, "")
    );
    assert_eq!(
        names(&f),
        ["phone.png", "Desktop.PNG"],
        "檔名不分大小寫、高解析度手機圖也算"
    );

    const PHONE: &str = "手機寬度那張";
    const DESKTOP: &str = "桌機寬度那張";
    const BOTH: &str = "手機與桌機寬度各一張";
    let cases: [(&str, &[&str], &str, &str); 9] = [
        ("none", &[], "手機寬度那張（檔名要有 phone", BOTH),
        (
            "one",
            &["Desktop.PNG"],
            "手機寬度那張（檔名要有 phone",
            PHONE,
        ),
        (
            "wide",
            &["phone.png"],
            "手機那張寬 1081，桌機要比它寬",
            DESKTOP,
        ),
        (
            "same",
            &["phone.png", "desktop-same.png"],
            "沒有比桌機那張窄",
            PHONE,
        ),
        (
            "small",
            &["phone.png", "desktop-small.png"],
            "只有 999 像素寬",
            DESKTOP,
        ),
        (
            "both-names",
            &["phone-desktop.png", "Desktop.PNG"],
            "檔名看不出是手機還是桌機",
            PHONE,
        ),
        (
            "no-name",
            &["page.png", "Desktop.PNG"],
            "檔名看不出是手機還是桌機",
            PHONE,
        ),
        (
            "given",
            &["foreman-from-user/kept/phone.png", "Desktop.PNG"],
            "給你參考的舊圖",
            PHONE,
        ),
        (
            "old",
            &["old/phone.png", "Desktop.PNG"],
            "這一步開始之前就有的檔",
            PHONE,
        ),
    ];
    for (name, list, ask, short) in cases {
        let (f, asked) = shot(&format!("shots-{name}"), list, list);
        assert!(asked.contains(ask), "{name}：{asked}");
        assert!(
            asked.contains("did 第一句再寫一次為什麼拍不到"),
            "{name}：{asked}"
        );
        let Outcome::Broken { reason } = &f.outcome else {
            panic!("{name} 該算沒做完：{:?}", f.outcome);
        };
        assert!(
            reason.starts_with(&format!("少了改完的畫面：{short}")),
            "{name}：{reason}"
        );
        assert!(f.mockup_files.is_empty(), "{name}");
    }
}

/// 直接拿示意圖來交：第一輪請它重拍；重拍後還是一模一樣就收（畫面真的做得跟示意圖一樣）。
#[test]
fn ui_shots_same_as_the_drawing_are_taken_once_more() {
    let list = ["phone-drawn.png", "desktop-drawn.png"];
    let (f, asked) = shot("shots-drawn", &list, &list);
    assert!(asked.contains("跟示意圖是同一張"), "{asked}");
    assert_eq!(f.outcome, Outcome::Passed { children: None });
    assert_eq!(names(&f), list);
}

/// 檔名也不對的那張：改了名再交是同一張，擋過一次了，收。
#[test]
fn ui_shots_same_as_the_drawing_count_after_a_rename() {
    let (f, asked) = shot(
        "shots-renamed",
        &["drawn-copy.png", "Desktop.PNG"],
        &["phone-drawn.png"],
    );
    assert!(
        asked.contains("跟示意圖是同一張") && asked.contains("檔名要有 phone"),
        "{asked}"
    );
    assert_eq!(f.outcome, Outcome::Passed { children: None });
    assert_eq!(names(&f), ["Desktop.PNG", "phone-drawn.png"]);
}

/// 補交時才第一次拿示意圖來充數的照擋：它還沒重拍過。
#[test]
fn ui_shots_drawing_first_handed_in_when_asked_again_does_not_count() {
    let (f, _) = shot("shots-late-drawn", &["Desktop.PNG"], &["phone-drawn.png"]);
    assert!(
        matches!(f.outcome, Outcome::Broken { .. }),
        "{:?}",
        f.outcome
    );
}

/// 先交桌機、補的時候只交手機：算交齊，兩張都在；第一輪沒收的那張不會跟著回來。
#[test]
fn ui_shots_from_both_rounds_count() {
    let (f, _) = shot(
        "shots-two",
        &["Desktop.PNG", "old/phone.png"],
        &["phone.png"],
    );
    assert_eq!(f.outcome, Outcome::Passed { children: None });
    assert_eq!(names(&f), ["Desktop.PNG", "phone.png"]);
}

/// 拍不到的原因是拍的 AI 說的那句，接在少了哪張後面。
#[test]
fn ui_shots_reason_carries_what_the_ai_said() {
    let did = r#""files_said":{"did":"這一頁是手機 App 的，打不開","files":[]}"#;
    let say = format!(r#"{{"type":"result","outcome":{{"kind":"passed"}},{did},"form":{{}}}}"#);
    let (f, _) = worked_with("shots-did", &["shots"], "{}", "{}", true, |o| {
        o.ai.argv = sh(&format!(
            r#"printf '{{"type":"session","id":"%s"}}\n' "$1"; IFS= read -r line; echo '{say}'; cat > /dev/null"#
        ));
    });
    let want = "少了改完的畫面：手機與桌機寬度各一張\n拍的 AI 說：這一頁是手機 App 的，打不開";
    assert_eq!(
        f.outcome,
        Outcome::Broken {
            reason: want.to_string()
        }
    );
}
