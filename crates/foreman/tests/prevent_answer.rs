//! 每件工作結束前那一題「以後怎麼防」怎麼問、怎麼查、答不出來怎麼辦。
//!
//! 邊界：真的步驟表、真的資料檔；查答案那段直接餵 AI 交的表格，請 AI 補一輪那支用真的工人（AI 是一小段 `/bin/sh`）。
//! 要讓正式的四份表停在交接那格，狀態直接寫進資料檔（走一遍要真的 GitHub 與好幾分鐘，那條路由 `small_fix_flow` 等走）。
//! 保護不到：AI 寫的有沒有道理；卡上的字（`web/tests/panels.test.mjs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod leftovers_common;
mod prevent_common;
mod store_common;
mod worker_common;

use foreman::store::prevent_rows::{Evidence, ITEMS_MAX, Prevented, Setback, empty_talk};
use foreman::store::said::Gave;
use foreman::store::{By, JobId, StoreError, asks_here};
use foreman::web::data;
use foreman::worker::gave;
use foreman::worker::message::{
    CriteriaSaid, Finish, FormSaid, Order, Outcome, read_finish, write_order,
};
use foreman::worker::prevent::{ASK_TITLE, OrderPrevent};
use foreman::worker::run::prompt_text;
use foreman_core::decide::{Event, Job, Status};
use foreman_core::table::Table;
use leftovers_common::T;
use prevent_common::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use store_common::{no_lesson, send};
use worker_common::{order, run_worker, sh};

const TABLES: [&str; 4] = ["code-change", "small-fix", "topic", "report"];

/// 一件照正式那份表開的，直接擺成「交剩下的事那格在跑」；前面每一格都進過（合併也算過）。
fn at_handoff(t: &T, table: &str) -> (JobId, Table, usize) {
    let (snapshot, frozen) = foreman::shipped::freeze_one(table).unwrap();
    let new = foreman::store::NewJob {
        given: foreman::store::risk::cautious(&frozen.table, None),
        snapshot,
        opening: foreman::store::Opening::StartNow,
        ..store_common::new_job("改存檔失敗的提示")
    };
    let job = t.h.open_job(new).unwrap();
    let step = frozen
        .table
        .steps
        .iter()
        .position(foreman_core::table::Step::gives_leftovers)
        .unwrap();
    let mut state: Job = t.row(job).job;
    let run = state.last_run + 1;
    state.last_run = run;
    state.status = Status::Running { step, run };
    for k in 0..=step {
        state.entries.insert(k, 1);
    }
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let state = serde_json::to_string(&state).unwrap();
    let sql = "UPDATE jobs SET state = ?1, version = version + 1 WHERE id = ?2";
    conn.execute(sql, rusqlite::params![state, job]).unwrap();
    conn.execute(
        "UPDATE runs SET ended_at = 1, result = 'passed' WHERE job_id = ?1",
        [job],
    )
    .unwrap();
    let sql = "INSERT INTO runs (job_id, run, step, entry, started_at) VALUES (?1, ?2, ?3, 1, 1)";
    let (run, at) = (i64::try_from(run).unwrap(), i64::try_from(step).unwrap());
    conn.execute(sql, [job, run, at]).unwrap();
    (job, frozen.table, step)
}

/// 專案登記了檢查腳本、查過跑得起來：改程式的那兩份表才開得了。
fn checks_ready(name: &str) -> T {
    let t = rig(name);
    let project = foreman::store::Project {
        checks: Some("scripts/check.sh".to_string()),
        ..leftovers_common::project()
    };
    t.h.set_project(project, By::Cli).unwrap();
    store_common::mark_checked(&t.db, "foreman");
    t
}

/// 真的工人：第一輪交 `first`、被請補時交 `fix`；回結果與補正那輪收到的話。
fn worked(name: &str, ask: OrderPrevent, first: &Value, fix: &Value) -> (Finish, String) {
    let dir = worker_common::temp_dir(&format!("prevent-{name}"));
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let say = |form: &Value| {
        let line = json!({"type": "result", "outcome": {"kind": "passed"}, "form": form});
        std::fs::write(
            dir.join(if form == first { "a" } else { "b" }),
            format!("{line}\n"),
        )
        .unwrap();
        dir.join(if form == first { "a" } else { "b" })
            .display()
            .to_string()
    };
    let (a, b) = (say(first), say(fix));
    let asked = dir.join("fix").display().to_string();
    let script = format!(
        r#"printf '{{"type":"session","id":"%s"}}\n' "$1"; IFS= read -r line; case "$line" in *你說這一格過了*) printf '%s' "$line" > '{asked}'; cat '{b}' ;; *) cat '{a}' ;; esac; cat > /dev/null"#
    );
    let mut o = order("寫交接", sh(&script));
    o.ai.cwd = Some(work);
    o.gives = vec!["leftovers".to_string()];
    o.prevent = Some(ask);
    write_order(&dir, &o).unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let said = std::fs::read_to_string(&asked).unwrap_or_default();
    (read_finish(&dir).unwrap().unwrap(), said)
}

/// 正式的四份表都在交剩下的事那格問；沒答就請 AI 補一次，還是沒有就停在那格；停下時四種都按得到跳過。
#[test]
fn no_answer_does_not_pass() {
    let t = checks_ready("gate");
    for name in TABLES {
        let (job, table, step) = at_handoff(&t, name);
        let asks: Vec<usize> = (0..table.steps.len())
            .filter(|k| asks_here(&table, &table.steps[*k]))
            .collect();
        assert_eq!(asks, [step], "{name} 要在交接那格問、別格不問");
        // 資料檔那層的底線：說過了卻沒答案，整筆不收。
        let none = Gave {
            leftovers: Some(Vec::new()),
            ..Gave::default()
        };
        let r = t.pass(job, none);
        assert!(
            matches!(&r, Err(StoreError::Db(why)) if why.contains("以後怎麼防")),
            "{name}：{r:?}"
        );
        assert!(matches!(t.status(job), Status::Running { .. }), "{name}");
        if table.no_changes {
            // 討論與量測不會停在這裡：工人補過還沒有就交「沒答成」，見 `skipping_goes_to_the_background`。
            continue;
        }
        // 改程式與小修：工人補一次還沒有，那格算不過，停下，按得到〔跳過交接〕。
        let reason = "請 AI 補過一次還是少了：以後怎麼防同樣的錯".to_string();
        let run = t.run(job);
        send(
            &t.h,
            job,
            Event::Failed { run, reason },
            foreman::store::Actor::Program,
        )
        .unwrap();
        assert!(
            matches!(t.status(job), Status::WaitingYou { step: at, .. } if at == step),
            "{name}"
        );
        let row = page_row(&t, job);
        assert_eq!(row["you"]["detail"]["skip"], "handoff", "{name}");
        assert_eq!(row["buttons"]["B82"]["can"], true, "{name}：按得到跳過");
        assert!(
            !row["buttons"]["B23"].is_object(),
            "{name}：合併過的不給放棄"
        );
    }
    // 真的工人：第一輪沒答，在同一段對話請它補一次。
    let bare = json!({"leftovers": []});
    let good = json!({"leftovers": [], "prevent": {"none_why": "只改了一行說明文字，沒有動到程式，也沒有被退回過。"}});
    let (f, asked) = worked("fixed", OrderPrevent::default(), &bare, &good);
    assert_eq!(f.outcome, Outcome::Passed { children: None });
    assert!(
        asked.contains("以後怎麼防同樣的錯（放進 prevent"),
        "{asked}"
    );
    assert!(
        f.prevent
            .unwrap()
            .none_why
            .unwrap()
            .starts_with("只改了一行")
    );
    let (f, asked) = worked(
        "never",
        OrderPrevent::default(),
        &bare,
        &json!({"leftovers": [], "x": 1}),
    );
    assert!(!asked.is_empty(), "要請它補一次");
    let Outcome::Failed { reason } = &f.outcome else {
        panic!("該停住：{:?}", f.outcome);
    };
    assert!(reason.contains("以後怎麼防"), "{reason}");
    assert_eq!(f.prevent, None);
    // 討論、量測、寫文件的派工單准照收：補過還沒有，照過、交「沒答成」，資料檔那層不存答案。拿掉 `let_through` 會紅。
    let lets = OrderPrevent {
        let_through: true,
        ..OrderPrevent::default()
    };
    let (f, asked) = worked(
        "let-through",
        lets,
        &bare,
        &json!({"leftovers": [], "x": 1}),
    );
    assert!(!asked.is_empty(), "照收之前也要先請它補一次");
    assert_eq!(f.outcome, Outcome::Passed { children: None });
    assert!(f.prevent.is_some_and(|p| p.gave_up && p.items.is_empty()));
}

fn page_row(t: &T, job: JobId) -> Value {
    let home = data::home(&t.reader(), t.now).unwrap();
    let jobs = home["jobs"].as_array().unwrap();
    jobs.iter()
        .find(|j| j["id"] == job)
        .cloned()
        .unwrap_or_default()
}

/// 答不出來之後：改程式與小修按了〔跳過交接〕往下走；討論與量測照收結論往下走（使用者 12-31 選的）。
/// 兩種都是那件結束後才在背景補答，停在看結論那關時還沒有。
#[test]
fn skipping_goes_to_the_background() {
    for name in TABLES {
        let mut t = checks_ready(&format!("skip-{name}"));
        let (job, table, step) = at_handoff(&t, name);
        if table.no_changes {
            let gave_up = Gave {
                leftovers: Some(Vec::new()),
                prevent: Some(Box::new(Prevented {
                    gave_up: true,
                    ..Prevented::default()
                })),
                ..Gave::default()
            };
            t.pass(job, gave_up).unwrap();
            assert!(
                matches!(t.status(job), Status::WaitingYou { step: at, .. } if at > step),
                "{name} 沒往下走到看結論：{:?}",
                t.status(job)
            );
            assert!(t.answer(job).is_none(), "{name}：沒答成不存答案");
            assert!(t.owed().is_empty(), "{name}：還沒結束就記了欠答");
            assert!(t.ticks(1).is_empty(), "{name}：還沒結束就開了補答");
            t.drop_it(job);
        } else {
            let reason = "少了：以後怎麼防".to_string();
            let run = t.run(job);
            send(
                &t.h,
                job,
                Event::Failed { run, reason },
                foreman::store::Actor::Program,
            )
            .unwrap();
            let row = page_row(&t, job);
            let sent = json!({"format": 4, "button": "B82", "action": "skip_after_merge", "job": job,
                "version": row["version"], "check": row["buttons"]["B82"]["check"], "input": null});
            let got = foreman::web::press::once(&t.db, &t.h, &sent, t.now).0;
            assert_eq!(got["ok"], true, "{name}：{got}");
            assert!(
                !matches!(t.status(job), Status::WaitingYou { step: at, .. } if at == step),
                "{name} 沒往下走"
            );
            // 改程式的後面還有清資料夾那格。
            if matches!(t.status(job), Status::Running { .. }) {
                t.pass(job, Gave::default()).unwrap();
            }
            let left = t.reader().leftovers(job).unwrap();
            assert!(
                left[0].what.contains("交接沒寫成"),
                "{name}：{}",
                left[0].what
            );
            t.h.settle(foreman::store::SettleAct {
                item: left[0].id,
                how: foreman::store::SettleHow::Done {
                    how: said("看過了"),
                },
                said: None,
                by: By::Cli,
            })
            .unwrap();
            assert_eq!(t.status(job), Status::Done, "{name}");
        }
        assert_eq!(t.owed()[0].job, job, "{name}");
        let ask = t.ticks(1);
        assert_eq!(ask.len(), 1, "{name} 沒開補答");
        t.pass(
            ask[0],
            Gave {
                prevent: Some(Box::new(no_lesson())),
                ..Gave::default()
            },
        )
        .unwrap();
        assert_eq!(t.answer(job).unwrap().how, "asked", "{name}");
    }
}

fn setback(job: JobId, text: &str) -> Setback {
    Setback {
        job,
        text: text.to_string(),
    }
}

/// 有兩件途中出過的事、清單上有一筆的題目。
fn asking() -> OrderPrevent {
    OrderPrevent {
        of: 7,
        setbacks: vec![
            setback(
                7,
                "「跑檢查」退回 2 次，最後一次：重畫時間的測試在慢機器上紅了",
            ),
            setback(7, "使用者在「合併」退回 1 次，最後一次說：手機版的字被切掉"),
        ],
        known: vec![(4, "測試拿秒數判斷（3 次）：任何新寫的測試".to_string())],
        texts: vec!["plan".to_string(), "review".to_string()],
        ..OrderPrevent::default()
    }
}

/// 合格的一份：一筆講第 1 項、第 2 項寫為什麼不值得。
fn good() -> Value {
    json!({
        "items": [{
            "title": "測試拿秒數判斷，電腦一忙就紅",
            "happened": "重畫時間那支測試規定要在固定秒數內畫完，機器一慢就紅",
            "evidence": [{"setback": 1}],
            "again": "任何新寫的測試，只要用幾秒內要做完來判對錯",
            "make": "check",
            "proposal": "測試檔裡出現拿秒數比大小的寫法就紅",
            "scope": "project",
            "same_as": 4,
            "setbacks": [1],
        }],
        "passed_over": [{"n": 2, "why": "那支手機的寬度很少見，已經補了截圖"}],
    })
}

/// 照這份答案查一次：（缺什麼, 合格的話存下來的樣子）。設了產出資料夾。
fn checked(ask: &OrderPrevent, said: &Value, work: &Path) -> (Vec<String>, Option<Prevented>) {
    checked_in(ask, said, work, Some(work.join("staging")))
}

fn checked_in(
    ask: &OrderPrevent,
    said: &Value,
    work: &Path,
    staging: Option<PathBuf>,
) -> (Vec<String>, Option<Prevented>) {
    let mut o: Order = order("寫交接", Vec::new());
    o.prevent = Some(ask.clone());
    o.staging = staging;
    let form = json!({"prevent": said});
    let (form, bad) = FormSaid::read(Some(&form));
    assert!(bad.is_empty(), "{bad:?}");
    let done = Outcome::Passed { children: None };
    let g = gave::check(&o, &done, &form, &CriteriaSaid::default(), work, &[]);
    (g.short, g.prevent)
}

#[test]
fn empty_words_are_sent_back() {
    let work = worker_common::temp_dir("prevent-empty");
    let (short, kept) = checked(&asking(), &good(), &work);
    assert_eq!(short, [] as [String; 0]);
    let kept = kept.unwrap();
    assert_eq!(kept.items[0].same_as, Some(4));
    assert!(
        matches!(&kept.items[0].evidence[0], Evidence::Setback { job: 7, say } if say.contains("慢機器"))
    );
    let one = |key: &str, v: Value| {
        let mut said = good();
        said["items"][0][key] = v;
        said
    };
    let none = |why: &str| {
        json!({"items": [], "none_why": why, "passed_over": [
            {"n": 1, "why": "機器剛好在更新，重跑就過了"}, {"n": 2, "why": "那支手機的寬度很少見"}]})
    };
    let mut four = good();
    let item = four["items"][0].clone();
    four["items"] = json!(vec![item; ITEMS_MAX + 1]);
    // 第二筆換掉標題、same_as；`None` 是標題照抄、不寫 same_as。
    let two = |title: Option<&str>, same_as: Option<i64>| {
        let mut said = good();
        let mut item = said["items"][0].clone();
        item["same_as"] = json!(same_as);
        if let Some(title) = title {
            item["title"] = json!(title);
        }
        said["items"].as_array_mut().unwrap().push(item);
        said
    };
    let (short, kept) = checked(&asking(), &two(Some("字被切掉"), None), &work);
    assert_eq!(
        (short.len(), kept.unwrap().items.len()),
        (0, 2),
        "兩種事照收"
    );
    let rows: Vec<(&str, Value, &str)> = vec![
        ("只寫無", none("無"), "none_why 要寫為什麼沒有"),
        (
            "只寫空話",
            none("沒有，一切順利，都很順利，沒有問題，正常。"),
            "none_why 要寫為什麼沒有",
        ),
        (
            "沒寫發生什麼",
            one("happened", json!("")),
            "happened（這次真的發生了什麼）不到 10 個字",
        ),
        (
            "沒寫哪裡再犯",
            one("again", json!("以後")),
            "again（以後哪裡會再犯）不到 10 個字",
        ),
        (
            "建議是空話",
            one("proposal", json!("更小心。")),
            "proposal（建議怎麼防）不到 10 個字",
        ),
        (
            "沒說檢查還是規則",
            one("make", json!("")),
            "make 要寫 check",
        ),
        (
            "規則太長",
            {
                let mut said = one("make", json!("rule"));
                said["items"][0]["proposal"] = json!("規則".repeat(101));
                said
            },
            "規則有 202 個字，最多 200 字",
        ),
        ("沒附證據", one("evidence", json!([])), "沒附證據"),
        (
            "證據指到沒有的檔",
            one("evidence", json!([{"file": "沒有.log"}])),
            "沒有 沒有.log 這個檔",
        ),
        (
            "證據指到沒列的事",
            one("evidence", json!([{"setback": 3}])),
            "setback 寫的第 3 項，題目只列了 2 項",
        ),
        (
            "證據指到沒交過的文字",
            one("evidence", json!([{"text": "take"}])),
            "text 寫的 take 不是那件交過的",
        ),
        (
            "證據不是 GitHub",
            one("evidence", json!([{"link": "https://example.com/a"}])),
            "https://github.com/ 開頭",
        ),
        (
            "說是同一種卻不在清單",
            one("same_as", json!(9)),
            "same_as 寫的 9 不在題目列的清單裡",
        ),
        ("一次太多", four, "一次交了 4 筆，最多 3 筆"),
        (
            "兩筆說是清單上同一筆",
            two(Some("字被切掉"), Some(4)),
            "第 1 筆與第 2 筆的 same_as 都是 4",
        ),
        (
            "兩筆標題一樣",
            two(None, None),
            "第 1 筆與第 2 筆的標題一樣",
        ),
        ("格式不對", json!({"items": "無"}), "prevent）的格式不對"),
        ("null", Value::Null, "以後怎麼防同樣的錯（放進 prevent"),
    ];
    for (name, said, want) in rows {
        let (short, kept) = checked(&asking(), &said, &work);
        assert!(short.iter().any(|s| s.contains(want)), "{name}：{short:?}");
        assert_eq!(kept, None, "{name}：不合格的不能存");
    }
    let file = one("evidence", json!([{"file": "沒有.log"}]));
    let (short, _) = checked_in(&asking(), &file, &work, None);
    assert!(short[0].contains("沒設產出資料夾"), "{short:?}");
    assert!(!empty_talk("只改了一行說明文字，沒有動到程式。"));
}

/// 證據檔只收 AI 資料夾裡真的文字檔或圖：捷徑、外面的檔、網頁開不了的種類各寫得出是哪裡不對。
#[test]
fn bad_evidence_files_are_named() {
    let work = worker_common::temp_dir("prevent-bad-files");
    let logs = work.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join("跑一次.log"), "第一行\n").unwrap();
    std::os::unix::fs::symlink("跑一次.log", logs.join("連.log")).unwrap();
    std::fs::write(logs.join("x.bin"), [0u8, 1]).unwrap();
    let outside = worker_common::temp_dir("prevent-bad-files-outside").join("外面.txt");
    std::fs::write(&outside, "外面的").unwrap();
    let mut said = good();
    said["items"][0]["evidence"] =
        json!([{"file": "logs/連.log"}, {"file": outside}, {"file": "logs/x.bin"}]);
    let (short, kept) = checked(&asking(), &said, &work);
    assert_eq!(kept, None, "不合格的不能存");
    let short = short.join("；");
    for why in ["是捷徑", "不在目前所在的資料夾裡", "不是文字也不是圖"] {
        assert!(short.contains(why), "{why}：{short}");
    }
    said["items"][0]["evidence"] = json!([{"file": "logs/跑一次.log"}]);
    let (short, kept) = checked(&asking(), &said, &work);
    assert_eq!((short, kept.is_some()), (Vec::<String>::new(), true));
}

#[test]
fn every_setback_needs_a_word() {
    let work = worker_common::temp_dir("prevent-setbacks");
    // 漏交代第 2 項、交代的理由太短、交代了沒有的一項。
    let mut said = good();
    said["passed_over"] = json!([]);
    let (short, _) = checked(&asking(), &said, &work);
    assert!(
        short[0].contains("漏了途中出過的第 2 項（使用者在「合併」退回 1 次"),
        "{short:?}"
    );
    said["passed_over"] =
        json!([{"n": 2, "why": "還好"}, {"n": 5, "why": "這一項其實沒有列出來過"}]);
    let (short, _) = checked(&asking(), &said, &work);
    assert!(
        short
            .iter()
            .any(|s| s.contains("第 2 項不值得防，why 不到 8 個字")),
        "{short:?}"
    );
    assert!(
        short.iter().any(|s| s.contains("passed_over 寫的第 5 項")),
        "{short:?}"
    );
    // 題目印得出每一項與現有清單。
    let mut o = order("寫交接", Vec::new());
    o.prevent = Some(asking());
    let text = prompt_text(&o);
    for want in [
        ASK_TITLE,
        "- 出過的第 2 項：使用者在「合併」退回 1 次",
        "- 4：測試拿秒數判斷（3 次）",
    ] {
        assert!(text.contains(want), "少了「{want}」：{text}");
    }
}

/// 途中出過的事從歷史來：同一格同一種合成一條、寫最後一次的原因；討論的「回一句」不算，量測的〔退回重做〕算。
#[test]
fn setbacks_come_from_what_really_happened() {
    let t = rig("setbacks");
    let job = t.open(FLOW, "被退回過的");
    let reject = |job: JobId, note: &str| {
        let run = t.run(job);
        let seen = t.row(job).version;
        let event = Event::Reject {
            run,
            note: note.to_string(),
        };
        send(&t.h, job, event, foreman::store::Actor::Web { seen }).unwrap();
    };
    for note in ["字太小", "手機版的字被切掉"] {
        t.pass(job, Gave::default()).unwrap();
        reject(job, note);
    }
    let run = t.run(job);
    let reason = "做超過時限".to_string();
    send(
        &t.h,
        job,
        Event::Broken { run, reason },
        foreman::store::Actor::Program,
    )
    .unwrap();
    let all: Vec<String> = t
        .reader()
        .setbacks(job)
        .unwrap()
        .into_iter()
        .map(|s| s.text)
        .collect();
    assert_eq!(
        all,
        [
            "使用者在「看一眼」退回 2 次，最後一次說：手機版的字被切掉",
            "停在「實作」 1 次，最後一次：做超過時限",
        ]
    );
    for (name, wants) in [("topic", 0), ("report", 1)] {
        let (snapshot, _) = foreman::shipped::freeze_one(name).unwrap();
        let new = foreman::store::NewJob {
            snapshot,
            given: Default::default(),
            opening: foreman::store::Opening::StartNow,
            ..store_common::new_job("談一件事")
        };
        let job = t.h.open_job(new).unwrap();
        t.pass(job, Gave::default()).unwrap();
        reject(job, foreman::store::said::REPLIED);
        assert_eq!(t.reader().setbacks(job).unwrap().len(), wants, "{name}");
    }
}
