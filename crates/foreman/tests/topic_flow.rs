//! 討論那份步驟表（`tables/topic.toml`）從開始走到收掉：AI 說看法 → 停下等你 → 回一句再說 → 談完了 → 結論 →
//! 停下等你看過 → 退回重寫 → 收掉。
//!
//! 守的：來回那幾格，你說的每一句只交給 AI 一次、接的是同一段對話，寫結論那格再全部列一遍；在〔對話〕打一句等於按〔回覆〕；舊畫面按〔結束討論〕不算；
//! AI 複製專案進自己的資料夾、沒列改了哪些檔也不會停；寫好結論不會自己收，
//! 退回的那句與寫結論途中才到的那句重寫時都讀得到、結論檔換成新的，舊的那版看過不算；全程沒有分支與 PR；專案沒登記的也開得了、暫停得了、放棄收得掉。
//! 邊界：見 `take_common`（真的步驟表、提示詞、巡查、工人，假的只有 AI）。
//! 保護不到：真的 Claude Code 照不照提示詞做；畫面上按鈕的字與位置（`web/tests`、`scripts/web-check.mjs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod take_common;
mod workspace_common;

use foreman::cmd_job;
use foreman::store::MarkAct;
use foreman_core::place::Place;
use serde_json::{Value, json};
use take_common::{Rig, SAVES, SAVES_AGAIN, names, passed, take, without_sorting, wraps};

#[test]
fn a_discussion_goes_back_and_forth_and_ends_with_a_conclusion() {
    let mut rig = Rig::new("topic-walk");
    let user = rig.site.user.display().to_string();
    let clone =
        format!("fake: sh mkdir copy && git clone -q '{user}' copy/demo && echo 記著 > 草稿.txt");
    let give = "fake: sh mkdir -p foreman-to-user && echo 第一版 > foreman-to-user/比較表.md";
    rig.script("talk", 1, &[&clone, give, &take("先不要換")]);
    rig.script(
        "talk",
        2,
        &["fake: sh test -d copy/demo", &take("那就只換排序")],
    );
    rig.script("talk", 3, &[&take("下個月再看")]);
    rig.script("conclude", 1, &[SAVES, &wraps(&[])]);
    rig.script("conclude", 2, &[SAVES_AGAIN, &wraps(&[])]);
    let job = rig.open("topic", "demo");

    // 第一次：題目寫專案在哪，不叫它列改檔。
    rig.until_look(job);
    let first = rig.asked("talk", 1);
    assert!(
        first.contains(&format!("這個專案在使用者電腦上的位置：{user}")),
        "{first}"
    );
    for not in ["files 只列", "files 與文字照整格交"] {
        assert!(!first.contains(not), "叫它列改檔了（{not}）：{first}");
    }
    assert_eq!(rig.panel(job)["summary"]["take"], "先不要換");
    assert_eq!(rig.row(job)["ai"]["chat_mode"], "reply");
    let old = rig.row(job)["buttons"]["B19"]["check"].clone();

    // 按〔回覆〕：同一段對話、那句只出現一次、上一輪交的檔放回來給它。
    let sent = rig.press(job, "B20", "take_comment", json!({"text": "只換排序呢"}));
    assert_eq!(sent["ok"], true, "{sent}");
    rig.until_look(job);
    let second = rig.asked("talk", 2);
    assert_eq!(second.matches("只換排序呢").count(), 1, "{second}");
    assert!(
        second.contains("foreman-from-user/outputs/：\n比較表.md"),
        "{second}"
    );

    // 舊畫面按〔結束討論〕：不算，還停在這關。
    let stale = rig.press_seen(job, ("B19", "take_accept"), old, Value::Null);
    assert_eq!(stale["error"], "stale", "{stale}");
    rig.until_look(job);

    // 在〔對話〕打一句，跟按〔回覆〕一樣；前面說過的不再帶一次。
    let said = rig.press(job, "B37", "chat_send", json!({"text": "先放著吧"}));
    assert_eq!(said["ok"], true, "{said}");
    rig.until_look(job);
    let third = rig.asked("talk", 3);
    assert_eq!(third.matches("先放著吧").count(), 1, "{third}");
    assert!(!third.contains("只換排序呢"), "{third}");

    // AI 交完才到的一句（還沒送到）：按〔結束討論〕時一起帶給寫結論的那格。
    let late = "記得寫為什麼";
    let say = |rig: &Rig, text: &str| {
        let (text, now) = (text.to_string(), cmd_job::now());
        rig.h.mark(MarkAct::Say { job, text, now }).unwrap();
    };
    say(&rig, late);
    let done = rig.press(job, "B19", "take_accept", Value::Null);
    assert_eq!(done["ok"], true, "{done}");
    rig.until_conclusion(job);
    assert_eq!(rig.panel(job)["summary"]["conclusion"], "結論全文");
    let last = rig.asked("conclude", 1);
    // 請它分類那段會再列一次他說的（`without_sorting`），那段不算「交給 AI」。
    assert_eq!(without_sorting(&last).matches(late).count(), 1, "{last}");
    assert!(!last.contains("已經合併"), "{last}");
    // 中途說過的每一句，寫結論那格再列一次（對話太長被濃縮、換新對話時只剩這裡有）；程式自己寫的退回原因不算他說的。
    assert!(
        last.contains(
            "使用者中途說過的話（舊的在前）：\n- 只換排序呢\n- 先放著吧\n這些話優先於你先前的看法"
        ),
        "{last}"
    );

    // 看過第 1 版、說要改：退回的那句與寫結論途中才到的那句，重寫的那次都讀得到；交出第 2 版，要再看一次才收。
    let (more, fix) = ("也寫下個月誰看", "第一句寫白話一點");
    say(&rig, more);
    let seen = foreman::store::SeenWrite {
        job,
        n: 1,
        said: "大致可以".to_string(),
    };
    rig.h.conclusion_seen(seen).unwrap();
    let old = rig.row(job)["buttons"]["B95"]["check"].clone();
    let back = rig.press(job, "B96", "conclusion_comment", json!({"text": fix}));
    assert_eq!(back["ok"], true, "{back}");
    rig.until_conclusion(job);
    let again = rig.asked("conclude", 2);
    for said in [more, fix] {
        let once = without_sorting(&again).matches(said).count();
        assert_eq!(once, 1, "{said}：{again}");
    }
    let stale = rig.press_seen(job, ("B95", "conclusion_accept"), old, Value::Null);
    assert_eq!(stale["ok"], false, "{stale}");
    let dir = rig.reader().output_dir(job).unwrap().unwrap();
    let file = std::fs::read_to_string(std::path::Path::new(&dir).join("結論.md")).unwrap();
    assert_eq!(file, "重寫的結論\n");
    rig.close(job, 2);
    passed(&rig.until_it_stops(job));

    // 結論全文在產出、〔對話〕是完整的來回（AI 平常說的話不比，只看看法與你說的）。
    assert_eq!(rig.outputs(job), ["比較表.md", "結論.md"]);
    let ours = [
        "先不要換",
        "只換排序呢",
        "那就只換排序",
        "先放著吧",
        "下個月再看",
        late,
        more,
        fix,
    ];
    let mut chat = rig.chat(job);
    chat.retain(|(_, text, _)| ours.contains(&text.as_str()));
    assert_eq!(
        chat.iter().map(|(_, t, _)| t.as_str()).collect::<Vec<_>>(),
        ours
    );
    assert!(chat.iter().all(|(_, _, read)| *read), "{chat:?}");
    let talks = std::fs::read_to_string(rig.runs.join(format!("j{job}-talks.json"))).unwrap();
    let talks: Value = serde_json::from_str(&talks).unwrap();
    assert_eq!(
        talks["talks"].as_object().map(serde_json::Map::len),
        Some(1),
        "{talks}"
    );
    rig.nothing_touched_the_project(job);
}

/// 專案沒登記：開得了，題目請它照說明的路徑找；停著等你時暫停得了、回來還在同一關；放棄後資料夾真的刪掉、收尾收完。
#[test]
fn a_discussion_about_no_registered_project_can_be_paused_and_dropped() {
    let mut rig = Rig::new("topic-drop");
    rig.script(
        "talk",
        1,
        &[
            "fake: sh mkdir copy && echo 大檔 > copy/x",
            &take("先不要換"),
        ],
    );
    let job = rig.open("topic", "不分專案");
    rig.until_look(job);
    let asked = rig.asked("talk", 1);
    assert!(asked.contains("這個專案沒有登記位置"), "{asked}");
    let ai = rig.site.places.ai(job);
    assert_eq!(names(&ai.join("copy")), ["x"]);

    let ok = |v: Value| assert_eq!(v["ok"], true, "{v}");
    ok(rig.press(job, "B22", "place_pause", Value::Null));
    assert_eq!(rig.row(job)["ai"]["chat_mode"], "later", "暫停的只存著");
    ok(rig.press(job, "B38", "place_this_week", Value::Null));
    ok(rig.press(job, "B33", "job_start", Value::Null));
    rig.until_look(job);

    ok(rig.press(job, "B23", "place_drop", json!({"reason": "不談了"})));
    rig.until_tidied(job);
    assert!(!ai.exists(), "放棄後 AI 的資料夾還在");
    let row = rig.reader().job(job).unwrap().unwrap();
    let foreman::store::Read::Ok(row) = row else {
        panic!("讀不出來");
    };
    assert_eq!(row.row.place, Place::Dropped);
}

/// 回一句之後 AI 讀到了卻沒交看法，按〔重試〕：那句送過了，題目不再有那一段，提示詞要講那時去哪裡看；
/// 退回的原因也印在歷史給使用者看，只寫發生什麼。
#[test]
fn retrying_after_a_reply_does_not_point_at_a_missing_section() {
    let mut rig = Rig::new("topic-retry");
    rig.script("talk", 1, &[&take("先不要換")]);
    rig.script("talk", 2, &[]);
    rig.script("talk", 3, &[&take("那就只換排序")]);
    let job = rig.open("topic", "demo");
    rig.until_look(job);
    let ok = |v: Value| assert_eq!(v["ok"], true, "{v}");
    ok(rig.press(job, "B20", "take_comment", json!({"text": "只換排序呢"})));
    rig.until_it_stops(job);
    assert_eq!(rig.row(job)["you"]["kind"], "failed");

    ok(rig.press(job, "B21", "job_retry", Value::Null));
    rig.until_look(job);
    let again = rig.asked("talk", 3);
    let section = foreman::worker::parts::CHAT_TITLE;
    assert!(
        !again.contains(section),
        "前提變了，那段又帶了一次：{again}"
    );
    assert!(again.contains("- 使用者回了一句\n"), "{again}");
    assert!(
        again.contains("沒有那一段，就是你在這段對話裡讀過了"),
        "{again}"
    );
}

/// 〔對話〕說的一句，寫結論那格分得到類；分成還在談時授權沒變、照常停在看結論那一關。
#[test]
fn settle_at_end_a_discussion_sorts_a_chat_line_when_concluding() {
    take_common::a_chat_line_is_sorted_at_the_end("topic", "talk");
}

/// 第 1 版問兩題、回一句、第 2 版只列一題、談完了：面板配的是最新那版，寫結論那格拿到兩版問過的每一題，並寫明沒回的不算同意。
/// 拿掉巡查填派工單那段（`watch.rs` 的 `asked`），寫結論的題目少了第 1 版的「甲」，這支紅。
#[test]
fn concluding_gets_every_question_asked_in_any_version() {
    let q = |text: &str| {
        json!({"text": text, "options": [
            {"key": "yes", "text": "要", "outcome": "開一件", "recommended": true},
            {"key": "no", "text": "先不做", "outcome": "記下來", "recommended": false},
        ]})
    };
    let mut rig = Rig::new("topic-asked");
    rig.script(
        "talk",
        1,
        &[&take_common::take_asking(
            "第一版",
            &json!([q("甲要不要做？"), q("乙要不要做？")]),
        )],
    );
    rig.script(
        "talk",
        2,
        &[&take_common::take_asking(
            "第二版",
            &json!([q("乙要不要做？")]),
        )],
    );
    rig.script("conclude", 1, &[SAVES, &wraps(&[])]);
    let job = rig.open("topic", "demo");
    rig.until_look(job);
    assert!(rig.asked("talk", 1).contains("## 一句結論與要他決定的題"));
    let shown = &rig.panel(job)["summary"]["opinion"];
    assert_eq!(shown["questions"].as_array().unwrap().len(), 2, "{shown}");
    let sent = rig.press(
        job,
        "B20",
        "take_comment",
        json!({"text": "回你問的題：\n甲要不要做？ → 要\n乙要不要做？ → 沒回（不算同意）"}),
    );
    assert_eq!(sent["ok"], true, "{sent}");
    rig.until_look(job);
    let shown = &rig.panel(job)["summary"]["opinion"];
    assert_eq!(shown["questions"][0]["text"], "乙要不要做？", "{shown}");
    let done = rig.press(job, "B19", "take_accept", Value::Null);
    assert_eq!(done["ok"], true, "{done}");
    rig.until_conclusion(job);
    let last = rig.asked("conclude", 1);
    assert!(last.contains("## 這次討論你問過的題"), "{last}");
    assert!(
        last.contains("1. 甲要不要做？") && last.contains("2. 乙要不要做？"),
        "{last}"
    );
    assert!(last.contains("他沒回的不算同意"), "{last}");
}

/// 看法的格式兩輪都不合格（兩個選項都標建議，請補那輪照樣交一樣的）：不照收，停在沒做完那張卡，
/// 原因寫得出請補過、缺的是看法的哪一題哪裡，〔重試〕從這一格重來。拿掉 `gave::check` 查看法那段，這支紅。
#[test]
fn a_bad_opinion_twice_stops_and_says_what_is_missing() {
    let both = json!([{"text": "甲要不要做？", "options": [
        {"key": "yes", "text": "要", "outcome": "開一件", "recommended": true},
        {"key": "no", "text": "先不做", "outcome": "記下來", "recommended": true},
    ]}]);
    let mut rig = Rig::new("topic-bad-opinion");
    rig.script("talk", 1, &[&take_common::take_asking("看法", &both)]);
    let job = rig.open("topic", "demo");
    rig.until_it_stops(job);
    let you = &rig.row(job)["you"];
    assert_eq!(you["kind"], "failed", "{you}");
    let raw = you["detail"]["raw"].as_str().unwrap_or_default();
    assert!(
        raw.starts_with("請 AI 補過一次還是少了：")
            && raw.contains(
                "opinion 的 questions 第 1 題的 recommended 要剛好一個是 true（現在 2 個）"
            ),
        "{you}"
    );
    assert_eq!(you["detail"]["retry_from"], "想一想、回你", "{you}");
    assert!(
        rig.panel(job)["summary"]["opinion"].is_null(),
        "不合格的看法被存起來給面板畫"
    );
}

/// 討論寫結論的 AI 交代談定的事：結論最後列出來，網頁按〔收掉〕才寫進去。
#[test]
fn settle_at_close_a_discussion_tells_where_and_closing_writes_it() {
    take_common::a_settled_line_is_told_at_close("topic", "talk");
}
