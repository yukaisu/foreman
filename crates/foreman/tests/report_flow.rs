//! 量測、寫文件那份步驟表（`tables/report.toml`）從開始走到收掉：AI 做出成品 → 停下等你 → 退回一句重做 → 可以 → 結論 →
//! 停下等你看過 → 收掉。
//!
//! 守的：退回後第二次做時手上有上一版的檔、產出資料夾的檔留著；複製專案進來再刪掉不會停；沒有分支與 PR；
//! 專案沒登記時，剩下要改程式的事不會多開一件註定停住的小修，留在清單上寫明原因；等日子的到了自己開始、做完停下等你；
//! 專案在保護清單上（只擋寫）時，AI 用指令看、複製、`git clone` 都准，寫不准；
//! AI 交成品只交全文（`take_plain`，不附結論與題）照樣過：量測那一格被誤要求交題時，這裡會紅。
//! 邊界：見 `take_common`（真的步驟表、提示詞、巡查、工人，假的只有 AI）。
//! 保護不到：真的 Claude Code 照不照提示詞做、等不等背景程式跑完；畫面（`web/tests`、`scripts/web-check.mjs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod take_common;
mod workspace_common;

use foreman::cmd_job;
use foreman::guard::{Place, PlaceKind};
use foreman::store::Words;
use foreman_core::decide::{Status, Why};
use serde_json::{Value, json};
use take_common::{Rig, SAVES, names, passed, take_plain, wraps};

const CSV: &str = "搜尋秒數.csv";

#[test]
fn a_measurement_is_sent_back_once_then_accepted() {
    let mut rig = Rig::new("report-walk");
    let user = rig.site.user.display().to_string();
    let clone = format!("fake: sh mkdir copy && git clone -q '{user}' copy/demo");
    let first = format!("fake: sh mkdir -p foreman-to-user && echo 第一版 > foreman-to-user/{CSV}");
    let again = format!(
        "fake: sh mkdir -p foreman-to-user && cp foreman-from-user/outputs/{CSV} foreman-to-user/ && echo 第二版 >> foreman-to-user/{CSV}"
    );
    rig.script(
        "do",
        1,
        &[&clone, &first, &take_plain("三次是 1.2、1.3、1.2 秒")],
    );
    rig.script("do", 2, &[&again, &take_plain("五次的中位數 1.2 秒")]);
    rig.script("conclude", 1, &[SAVES, &wraps(&[])]);
    let job = rig.open("report", "demo");

    rig.until_look(job);
    let row = rig.row(job);
    assert_eq!(row["ai"]["chat_mode"], "reply");
    // 畫面靠這格分得出不是討論（`takeWords`）。
    assert_ne!(row["progress"]["track"], "topic", "{row}");
    assert_eq!(rig.panel(job)["summary"]["take"], "三次是 1.2、1.3、1.2 秒");

    let sent = rig.press(job, "B20", "take_comment", json!({"text": "再多量兩次"}));
    assert_eq!(sent["ok"], true, "{sent}");
    rig.until_look(job);
    let second = rig.asked("do", 2);
    assert_eq!(second.matches("再多量兩次").count(), 1, "{second}");
    assert_eq!(rig.panel(job)["summary"]["take"], "五次的中位數 1.2 秒");

    let done = rig.press(job, "B19", "take_accept", Value::Null);
    assert_eq!(done["ok"], true, "{done}");
    rig.until_conclusion(job);
    rig.close(job, 1);
    passed(&rig.until_it_stops(job));
    assert_eq!(rig.outputs(job), [CSV, "結論.md"]);
    let dir = rig.reader().output_dir(job).unwrap().unwrap();
    let csv = std::fs::read_to_string(std::path::Path::new(&dir).join(CSV)).unwrap();
    assert_eq!(csv, "第一版\n第二版\n", "第二次手上沒有上一版");
    assert!(!rig.site.places.ai(job).join("copy").exists());
    rig.nothing_touched_the_project(job);
}

/// 專案沒登記，結論列了一件 AI 做得了的：小修發布過也不開，停在收尾寫明原因。
#[test]
fn a_leftover_of_an_unregistered_project_waits_with_the_reason() {
    let mut rig = Rig::new("report-left");
    rig.publish("small-fix");
    rig.script("do", 1, &[&take_plain("量好了")]);
    rig.script("conclude", 1, &[SAVES, &wraps(&["提示寫錯"])]);
    let job = rig.open("report", "不分專案");
    rig.until_look(job);
    let ok = rig.press(job, "B19", "take_accept", Value::Null);
    assert_eq!(ok["ok"], true, "{ok}");
    rig.until_conclusion(job);
    rig.close(job, 1);
    let s = rig.until_it_stops(job);
    let Status::WaitingYou {
        why: Why::WrapUp, ..
    } = s
    else {
        panic!("該停在收尾：{s:?}");
    };
    for _ in 0..3 {
        rig.tick(cmd_job::now());
    }
    assert!(rig.reader().job(job + 1).unwrap().is_none(), "開了小修");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["job", "show", &job.to_string(), "--db"])
        .arg(&rig.db)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&out.stdout);
    for want in [
        "尚未自動建立：專案 不分專案 還沒登記",
        "結論寫好了，還有 1 件剩下的事沒處理",
    ] {
        assert!(out.contains(want), "少了「{want}」：{out}");
    }
    assert!(!out.contains("程式已合併"), "{out}");
}

/// 等日子：還沒到時不叫 AI、點開看得到交代與等到哪天；到了自己開始，做完停下等你。
#[test]
fn a_dated_job_starts_by_itself_and_stops_for_you() {
    let mut rig = Rig::new("report-date");
    rig.script("do", 1, &[&take_plain("還是 1.2 秒")]);
    let at = cmd_job::now() + 3_000;
    let job = rig.open_with("report", "demo", |j| {
        j.not_before = Some(at);
        j.brief.about = Words::new("一月底再量一次");
    });
    rig.tick(cmd_job::now());
    assert_eq!(rig.status(job), Status::Pending);
    assert_eq!(rig.row(job)["waits_for"]["until"], at);
    assert_eq!(rig.panel(job)["about"], "一月底再量一次");
    rig.until("自己開始", |r| r.status(job) != Status::Pending);
    assert!(cmd_job::now() >= at, "還沒到就開始");
    rig.until_look(job);
    assert!(rig.asked("do", 1).contains("一月底再量一次"));
}

/// 專案在保護清單上（只擋寫）：看、複製、`git clone` 都准，寫那份不准。
#[test]
fn a_write_protected_project_can_be_read_and_copied() {
    let mut rig = Rig::with("report-guard", |site, config| {
        config.guard_fake = true;
        let why = "使用者自己那份";
        let place = Place::write_only(&site.user, why, PlaceKind::OldTools, true);
        config.own_places.push(place);
    });
    let user = rig.site.user.display().to_string();
    let bash = |command: String| format!("fake: tool Bash {}", json!({"command": command}));
    rig.script_deaf(
        "do",
        1,
        &[
            &bash(format!("head -1 {user}/README.md > 看到的.txt")),
            &bash(format!("cp {user}/README.md 複製的.md")),
            &bash(format!("git clone -q {user} copy/demo")),
            &bash(format!("touch {user}/動到了")),
            &take_plain("量好了"),
        ],
    );
    let job = rig.open("report", "demo");
    rig.until_look(job);
    let ai = rig.site.places.ai(job);
    let read = |p: &str| std::fs::read_to_string(ai.join(p)).unwrap_or_default();
    assert_eq!(read("看到的.txt"), "示範 repo\n");
    assert_eq!(read("複製的.md"), "示範 repo\n");
    assert!(names(&ai.join("copy/demo")).contains(&"README.md".to_string()));
    assert_eq!(rig.panel(job)["denied"]["total"], 1, "該只擋下寫的那一次");
    rig.nothing_touched_the_project(job);
}

/// 〔對話〕說的一句，寫結論那格分得到類；分成還在談時授權沒變、照常停在看結論那一關。
#[test]
fn settle_at_end_a_measurement_sorts_a_chat_line_when_concluding() {
    take_common::a_chat_line_is_sorted_at_the_end("report", "do");
}

/// 量測寫結論的 AI 交代談定的事：結論最後列出來，網頁按〔收掉〕才寫進去。
#[test]
fn settle_at_close_a_measurement_tells_where_and_closing_writes_it() {
    take_common::a_settled_line_is_told_at_close("report", "do");
}
