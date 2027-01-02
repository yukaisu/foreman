//! 替使用者按整條路（`inbox/spoken.rs` 的 `press`，指令 `job press`）：讀這件、名單、跟面板一樣判、算票、
//! 讀真的對話紀錄核對六件、記一列、走網頁按鈕同一段程式寫入，寫入那一筆再查一次那一列。
//!
//! 每一種「不收」旁邊都有一個只差那一樣、會收的：只驗不收的話，全部擋掉也會是綠的。
//! 邊界：六件檢查每一列說法在 `spoken_rules.rs`（純函式）；這裡驗的是接起來之後：資料檔、對話紀錄檔、
//! 舊看板資料夾、誰下的（開發版的「當成誰」開關）都是真的。控制程式開著、從通道進來那條只有一支
//! （`the_door_turns_away_everyone_but_the_front_tab_ai`）真的起 `foreman run`，驗誰下的、像不像背景、設定資料夾
//! 從連進來那支程式認；那條路上舊看板資料夾從寫入那支問（`Request::Board`），這裡沒驗。
//! 工作拿到編輯器改、還沒交還時代按也不收，在 `code_loan.rs`。
//! 例外：`a_web_refusal_comes_back_as_the_right_store_error` 是純函式，拿手寫的錯組回應，只驗換回的種類與原因。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::inbox::spoken::{
    From, NOTE_FIRST, WORDS_FIRST, listed, press, refused as back_from_web, row_of, spoken_check,
    where_now,
};
use foreman::inbox::wire::PressAsk;
use foreman::store::codes::label;
use foreman::store::read::Reader;
use foreman::store::spoken::{At, BUTTONS, NOT_LISTED, No, SpokenWrite, button, ticket};
use foreman::store::{
    Actor, By, HistoryRow, JobId, Millis, Read, SettleAct, SettleHow, StoreError,
};
use foreman::web::data;
use foreman::web::press::{once_gated, table};
use foreman::worker::editor::proc_start;
use foreman::worker::gate::Gate;
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Note, Status};
use foreman_core::place::Place;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use web_store::{MERGE_FLOW, START_FLOW, World, ago, left};

/// 方向 → 示意圖 → 計畫 → PR 合併，四關都停下等你。
const TABLE: &str = r#"format = 4
name = "spoken"
title = "代按"

[[step]]
id = "say"
kind = "ai"
prompt = "p/a.md"
gives = ["direction"]

[[step]]
id = "dir"
kind = "gate"
title = "方向確認"
ask = "confirm_direction"
reject_to = "say"

[[step]]
id = "draw"
kind = "ai"
prompt = "p/a.md"
gives = ["mockup"]

[[step]]
id = "look"
kind = "gate"
title = "看示意圖"
ask = "mockup"
reject_to = "draw"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives = ["plan"]

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
gives = ["pr"]

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"
reject_to = "code"
"#;

const TALK: &str = "11112222-3333-4444-5555-666677778888";

/// 面板上不能代按的每一顆（`table::ROWS` 的動作名）。面板加了按鈕，這裡或 `BUTTONS` 沒登記就紅。
const NOT_SPOKEN: &[&str] = &[
    "chat_send",
    "children_go_on",
    "children_plan_pass",
    "ci_pass",
    "ci_return",
    "conclusion_accept",
    "conclusion_comment",
    "criteria_edit",
    "fact_give",
    "gate_pass",
    "job_merge_into",
    "job_merge_undo",
    "job_reopen",
    "job_restart",
    "job_retry",
    "job_send_back",
    "job_start",
    "job_through",
    "lane_wrap",
    "lead_finish",
    "place_later",
    "place_pause",
    "place_this_week",
    "plan_pass",
    "press_undo",
    "pr_merge_agree",
    "question_answer",
    "question_rediscuss",
    "risk_raise",
    "skip_after_merge",
    "snooze_clear",
    "priority_set",
    "snooze_set",
    "start_anyway",
    "take_accept",
    "take_comment",
    "type_set",
    "wait_clear",
    "wait_set",
];

/// 一支測試的場地：資料檔、Claude Code 設定資料夾（這段對話的紀錄、登記成開著的前台分頁）、可選的舊看板。
/// 時間：每一輪往後一分鐘（資料檔的時鐘跟著撥），輪裡每件事再往後一秒，先後跟真的一樣。
struct Stage {
    w: World,
    home: PathBuf,
    lines: Vec<String>,
    minute: i64,
    second: i64,
    mockups: i64,
    board: Option<PathBuf>,
}

impl Stage {
    fn new(test: &str) -> Stage {
        let w = World::empty(&format!("spoken-press-{test}"));
        let home = w.dir.join("claude");
        for sub in ["projects/-work-demo", "sessions"] {
            std::fs::create_dir_all(home.join(sub)).unwrap();
        }
        // 這支測試自己的程式當那段對話的程式：活著、登記成前台分頁。
        let pid = std::process::id();
        let sign = json!({
            "sessionId": TALK, "pid": pid, "procStart": proc_start(pid).unwrap(),
            "entrypoint": "claude-vscode", "kind": "interactive",
        });
        std::fs::write(home.join("sessions/1.json"), sign.to_string()).unwrap();
        let mut s = Stage {
            w,
            home,
            lines: Vec::new(),
            minute: 200,
            second: 0,
            mockups: 0,
            board: None,
        };
        s.round();
        s
    }

    fn round(&mut self) {
        self.minute -= 1;
        self.second = 0;
        self.w.at(self.minute);
    }

    fn tick(&mut self) -> Millis {
        self.second += 1;
        ago(self.minute) + self.second * 1000
    }

    fn line(&mut self, mut v: Value) {
        let at = self.tick();
        v["uuid"] = json!(format!("line-{}", self.lines.len()));
        v["timestamp"] = json!(iso(at));
        v["isSidechain"] = json!(false);
        self.lines.push(v.to_string());
        let file = self.home.join(format!("projects/-work-demo/{TALK}.jsonl"));
        std::fs::write(file, self.lines.join("\n") + "\n").unwrap();
    }

    /// 他在這個分頁打字送出的一則。
    fn you(&mut self, text: &str) {
        self.line(json!({
            "type": "user", "promptSource": "sdk", "origin": {"kind": "human"},
            "message": {"role": "user", "content": [{"type": "text", "text": text}]},
        }));
    }

    fn ran(&mut self, command: &str) {
        self.line(json!({
            "type": "assistant",
            "message": {"model": "claude-opus-5-6", "role": "assistant",
                "content": [{"type": "tool_use", "id": "x", "name": "Bash", "input": {"command": command}}]},
        }));
    }

    /// 指令結果：AI 看得到的那一欄。
    fn result(&mut self, text: &str) {
        self.line(json!({
            "type": "user",
            "message": {"role": "user", "content": [{"tool_use_id": "x", "type": "tool_result", "content": text}]},
        }));
    }

    fn said(&mut self, text: &str) {
        self.line(json!({
            "type": "assistant",
            "message": {"model": "claude-opus-5-6", "role": "assistant", "content": [{"type": "text", "text": text}]},
        }));
    }

    /// 在跑的那格交回「過」，附它該交的東西；之後停在下一關。
    fn pass(&mut self, job: JobId) {
        self.round();
        let run = self.w.run(job);
        let r = readable(&self.w, job);
        let Status::Running { step, .. } = r.row.job.status else {
            panic!("工作 {job} 沒在跑：{:?}", r.row.job.status)
        };
        let id = r.table.as_ref().unwrap().steps[step].id.clone();
        // 小修的 brief 要交完成條件，不然停在「該交完成條件卻沒交」。
        let report = match id.as_str() {
            "brief" => web_store::criteria(&["匯出一次，第三欄標題對了"]),
            _ => Report::default(),
        };
        self.w.pass(job, report, json!({}));
        let run = i64::try_from(run).unwrap();
        // 每一格交什麼照上面兩張表：寫方向（小修的 brief 也是）、畫示意圖、寫計畫、開 PR。
        let give = match id.as_str() {
            "say" | "brief" => "direction",
            "draw" => "mockup",
            "plan" => "plan",
            "code" => "pr",
            other => panic!("表裡沒有 {other} 這格"),
        };
        match give {
            "mockup" => {
                self.mockups += 1;
                self.w.mockup(job, self.mockups, ["p.png", "d.png"]);
            }
            "pr" => {
                let url = "https://github.com/example/shop/pull/12";
                let pr = json!({"job_id": job, "number": 12, "url": url, "head": "a1b2c3", "state": "mergeable", "updated_at": ago(self.minute)});
                self.w.put("prs", pr);
            }
            kind => self.w.text(job, run, kind, &format!("第 {run} 輪的{kind}")),
        }
    }

    /// 現在這一版、這一顆的票：跟 `job press <編號> <顆>` 印的同一個算法。
    fn ticket(&self, job: JobId, action: &str) -> String {
        self.ticket_note(job, action, None)
    }

    /// 同上，放棄要帶原因。
    fn ticket_note(&self, job: JobId, action: &str, note: Option<&str>) -> String {
        let reader = Reader::open(&self.w.db).unwrap();
        let now = ago(self.minute);
        let (read, side) = data::for_press(&reader, job, now).unwrap().unwrap();
        let Read::Ok(r) = &read else {
            panic!("讀不出來")
        };
        let seen = data::seen(&read, &side, now);
        let b = listed(action, &where_now(&read, &seen)).unwrap();
        let check = spoken_check(b, row_of(b).unwrap(), &seen, note).unwrap();
        let code = reader.code(job).unwrap();
        ticket(&label(job, code.as_deref()), r.row.version, action, &check)
    }

    /// 核准：AI 看了現在這一版、印出票、講給他聽、問一句。`extra` 是 AI 順口講的別的事。
    fn tell(&mut self, job: JobId, action: &str, extra: &str) -> String {
        self.round();
        self.you(&format!("接手 {job}"));
        let t = self.ticket(job, action);
        self.ran(&format!("foreman job press {job} {action}"));
        self.result(&format!("## 計畫全文\n第一段\n代按票：{t}"));
        self.said(&format!("這份要做的是加庫存。照這份做嗎？{extra}"));
        t
    }

    /// 放棄：AI 帶原因看了現在這一版、講給他聽。
    fn tell_note(&mut self, job: JobId, note: &str) -> String {
        self.round();
        self.you(&format!("接手 {job}"));
        let t = self.ticket_note(job, "place_drop", Some(note));
        self.ran(&format!(
            "foreman job press {job} place_drop --note '{note}'"
        ));
        self.result(&format!("## 放棄\n原因記成：{note}\n代按票：{t}"));
        self.said("放棄會關掉 PR、一天後刪資料夾。要放棄嗎？");
        t
    }

    /// 退回：AI 看過這件，他說要改什麼。
    fn show(&mut self, job: JobId) {
        self.round();
        self.you(&format!("接手 {job}"));
        self.ran(&format!("foreman job show {job}"));
        self.said("現在停在這一關，要照這版還是改？");
    }

    fn press(
        &mut self,
        job: JobId,
        action: &str,
        said: &str,
        ticket: Option<&str>,
    ) -> Result<i64, StoreError> {
        self.press_with(job, action, said, ticket, None, false)
    }

    fn press_with(
        &mut self,
        job: JobId,
        action: &str,
        said: &str,
        ticket: Option<&str>,
        note: Option<&str>,
        background: bool,
    ) -> Result<i64, StoreError> {
        let now = self.tick();
        let from = From {
            talk: Some(TALK),
            background,
            board: self.board.as_deref(),
            config: Some(&self.home),
        };
        let ask = PressAsk {
            job,
            action: action.to_string(),
            said: said.to_string(),
            ticket: ticket.map(str::to_string),
            note: note.map(str::to_string),
        };
        press(&self.w.db, &self.w.h, &Gate::new(true), &from, &ask, now)
    }

    fn history(&self, job: JobId) -> Vec<HistoryRow> {
        self.w.reader.history(job).unwrap()
    }
}

fn readable(w: &World, job: JobId) -> foreman::store::Readable {
    store_common::readable(w.reader.job(job).unwrap().unwrap())
}

/// 毫秒換成紀錄裡的寫法（UTC）：`2026-12-08T23:10:01.000Z`。
fn iso(ms: Millis) -> String {
    let (secs, milli) = (ms.div_euclid(1000), ms.rem_euclid(1000));
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // 從 1970-01-01 起算第幾天換成年月日（Howard Hinnant 的算法）。
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let (h, min, s) = (rest / 3600, rest % 3600 / 60, rest % 60);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}.{milli:03}Z")
}

/// 最後那次寫入：第一筆是「代按、他說了什麼」，記成指令。
#[track_caller]
fn pressed_for_you(s: &Stage, job: JobId, said: &str) -> Vec<HistoryRow> {
    let all = s.history(job);
    let last = all.last().unwrap().version;
    let batch: Vec<HistoryRow> = all.into_iter().filter(|h| h.version == last).collect();
    match &batch[0].note {
        Note::PressedForYou { said: got, .. } => assert_eq!(got, said),
        other => panic!("最後那次寫入第一筆是 {other:?}"),
    }
    assert!(batch.iter().all(|h| h.actor == "cli"), "{batch:?}");
    batch
}

#[track_caller]
fn refused(got: Result<i64, StoreError>, why: &str) {
    match got {
        Err(StoreError::SpokenRefused { why: w, .. }) => assert_eq!(w, why),
        other => panic!("要不收（{why}），卻是 {other:?}"),
    }
}

#[test]
fn iso_matches_what_the_talk_file_writes() {
    assert_eq!(iso(1_798_678_800_120), "2026-12-31T01:00:00.120Z");
    assert_eq!(iso(0), "1970-01-01T00:00:00.000Z");
}

/// 核准三顆、退回四顆各收一次；歷史在核准、退回前面寫代按與他打的整則，退回的字分開寫「使用者說的」。
#[test]
fn every_listed_button_presses_once_and_history_keeps_his_words() {
    let mut s = Stage::new("seven");
    let a = s.w.open("a", "加庫存", TABLE, true);
    let b = s.w.open("b", "改排序", TABLE, true);
    s.pass(a);
    s.pass(b);

    // 甲一路核准到合併，最後退回 PR。
    let t = s.tell(a, "direction_ok", "");
    s.you("可以");
    s.press(a, "direction_ok", "可以", Some(&t)).unwrap();
    let batch = pressed_for_you(&s, a, "可以");
    assert!(matches!(batch[1].note, Note::Approved { .. }), "{batch:?}");
    s.pass(a);
    let t = s.tell(a, "mockup_accept", "");
    s.you("好，就這樣");
    s.press(a, "mockup_accept", "好，就這樣", Some(&t)).unwrap();
    pressed_for_you(&s, a, "好，就這樣");
    s.pass(a);
    let t = s.tell(a, "plan_approve", "");
    s.you("沒什麼問題，開始吧");
    s.press(a, "plan_approve", "沒什麼問題，開始吧", Some(&t))
        .unwrap();
    pressed_for_you(&s, a, "沒什麼問題，開始吧");
    s.pass(a);
    s.show(a);
    s.you("PR 先退回，按鈕顏色換掉");
    s.press(a, "pr_return", "PR 先退回，按鈕顏色換掉", None)
        .unwrap();
    let batch = pressed_for_you(&s, a, "PR 先退回，按鈕顏色換掉");
    let rest = format!("{:?}", &batch[1..]);
    assert!(
        rest.contains("使用者說的：PR 先退回，按鈕顏色換掉"),
        "{rest}"
    );

    // 乙三關都退回一次。
    s.show(b);
    s.you("方向改成只做手機版");
    s.press(b, "direction_change", "方向改成只做手機版", None)
        .unwrap();
    pressed_for_you(&s, b, "方向改成只做手機版");
    s.pass(b);
    s.w.approve(b);
    s.pass(b);
    s.show(b);
    s.you("圖上的字太小");
    s.press(b, "mockup_comment", "圖上的字太小", None).unwrap();
    pressed_for_you(&s, b, "圖上的字太小");
    s.pass(b);
    s.w.approve(b);
    s.pass(b);
    s.show(b);
    s.you("計畫第三點拿掉");
    s.press(b, "plan_return", "計畫第三點拿掉", None).unwrap();
    pressed_for_you(&s, b, "計畫第三點拿掉");
    // 代按過之後，用原本那支走網頁按鈕同一條路按一下，照舊記成網頁：代按用的是複本，沒漏到原本那支。
    s.pass(b);
    let now = ago(s.minute);
    let reader = Reader::open(&s.w.db).unwrap();
    let (read, side) = data::for_press(&reader, b, now).unwrap().unwrap();
    let row = (table::ROWS.iter())
        .find(|r| r.action == "plan_approve")
        .unwrap();
    let check = (row.check_now(&data::seen(&read, &side, now))).unwrap_or_else(|| json!({}));
    let version = readable(&s.w, b).row.version;
    let all = json!({"button": row.button, "action": row.action, "job": b, "version": version, "check": check, "input": {}});
    let (reply, done) = once_gated(&s.w.db, &s.w.h, &Gate::new(true), &all, now);
    assert!(done.is_some(), "{reply}");
    let history = s.history(b);
    let last = (history.iter().rev())
        .find(|h| matches!(h.note, Note::Approved { .. }))
        .unwrap();
    assert_eq!(last.actor, "web", "{history:?}");
}

/// 複本記成代按，原本那支照舊記成網頁。
#[test]
fn only_the_copy_presses_for_you() {
    let s = Stage::new("copy");
    assert_eq!(s.w.h.actor(5), Actor::Web { seen: 5 });
    assert_eq!(
        s.w.h.for_spoken(9).actor(5),
        Actor::Spoken { seen: 5, id: 9 }
    );
    assert_eq!(s.w.h.actor(5), Actor::Web { seen: 5 }, "做了複本之後");
}

/// 換過版就不收：講給他聽的那張票對不上現在這一版；對上一版說的退回，新的一版出來後也不能用。
#[test]
fn a_new_version_after_he_heard_it_is_refused() {
    let mut s = Stage::new("changed");
    let a = s.w.open("a", "加庫存", TABLE, true);
    for _ in 0..2 {
        s.pass(a);
        s.w.approve(a);
    }
    s.pass(a);
    let old = s.tell(a, "plan_approve", "");
    s.you("可以");
    // 他回之前計畫被退回重寫、又交了一版。
    let run = s.w.run(a);
    s.w.event(
        a,
        Event::Reject {
            run,
            note: "重寫".to_string(),
        },
        Actor::Web {
            seen: readable(&s.w, a).row.version,
        },
    );
    s.pass(a);
    refused(
        s.press(a, "plan_approve", "可以", Some(&old)),
        No::Changed.why(),
    );
    // 上一版時說的退回，這一版不能拿來用。
    s.show(a);
    let run = s.w.run(a);
    s.you("第二點改掉");
    s.w.event(
        a,
        Event::Reject {
            run,
            note: "重寫".to_string(),
        },
        Actor::Web {
            seen: readable(&s.w, a).row.version,
        },
    );
    s.pass(a);
    refused(
        s.press(a, "plan_return", "第二點改掉", None),
        No::BeforeThis.why(),
    );
    let pressed = |all: &[HistoryRow]| {
        (all.iter())
            .filter(|h| matches!(h.note, Note::PressedForYou { .. }))
            .count()
    };
    assert_eq!(pressed(&s.history(a)), 0, "不收的那兩次寫了東西");
    // 重講一次就收。
    let now = s.tell(a, "plan_approve", "");
    s.you("可以");
    s.press(a, "plan_approve", "可以", Some(&now)).unwrap();
    pressed_for_you(&s, a, "可以");
}

/// 小修停在〔開始〕：看過「要改什麼」、他說好，代按會開始；沒看就送、背景對話送的不收，什麼都沒寫。同一關的退回去改照收。
/// 拿掉寫入那一筆「指令沒帶看到的方向就不收」對代按的放行（`apply.rs` 的 `unseen_start`），收的那次會紅。
#[test]
fn the_small_fix_start_is_pressed_once_he_heard_what_changes() {
    let mut s = Stage::new("start");
    let a = s.w.open("a", "匯出的欄名寫錯", START_FLOW, true);
    s.pass(a);
    let t = s.tell(a, "direction_ok", "");
    s.you("可以，開始改");
    let before = s.history(a);
    refused(
        s.press(a, "direction_ok", "可以，開始改", None),
        No::Changed.why(),
    );
    refused(
        s.press_with(a, "direction_ok", "可以，開始改", Some(&t), None, true),
        No::NotFront.why(),
    );
    assert_eq!(s.history(a).len(), before.len(), "不收卻寫了");
    s.press(a, "direction_ok", "可以，開始改", Some(&t))
        .unwrap();
    let batch = pressed_for_you(&s, a, "可以，開始改");
    assert!(matches!(batch[1].note, Note::Approved { .. }), "{batch:?}");
    let status = readable(&s.w, a).row.job.status;
    assert!(matches!(status, Status::Running { .. }), "{status:?}");

    let b = s.w.open("b", "匯入的欄名寫錯", START_FLOW, true);
    s.pass(b);
    s.show(b);
    s.you("欄名照新的那份改");
    s.press(b, "direction_change", "欄名照新的那份改", None)
        .unwrap();
    pressed_for_you(&s, b, "欄名照新的那份改");
}

/// 停在合併那關：看過 PR 這一版、他說合，代按會合，而且算他按過這一版（`prs.approved_head`）；
/// 看完之後 PR 多了一個提交，不收；卡上有他說過、還沒有 AI 照做的話，不收，那幾句原樣留著。
#[test]
fn a_merge_he_heard_is_pressed_and_a_newer_head_or_his_words_are_not() {
    let mut s = Stage::new("merge");
    let [a, b, c] = ["a", "b", "c"].map(|k| s.w.open(k, "加庫存", TABLE, true));
    for job in [a, b, c] {
        for _ in 0..3 {
            s.pass(job);
            s.w.approve(job);
        }
        s.pass(job);
    }
    let approved = |s: &Stage, job: JobId| -> Option<String> {
        let conn = rusqlite::Connection::open(&s.w.db).unwrap();
        let sql = "SELECT approved_head FROM prs WHERE job_id = ?1";
        conn.query_row(sql, [job], |r| r.get(0)).unwrap()
    };
    let t = s.tell(a, "pr_merge", "");
    s.you("合吧");
    s.press(a, "pr_merge", "合吧", Some(&t)).unwrap();
    let batch = pressed_for_you(&s, a, "合吧");
    assert!(matches!(batch[1].note, Note::Approved { .. }), "{batch:?}");
    assert_eq!(approved(&s, a).as_deref(), Some("a1b2c3"));

    let t = s.tell(b, "pr_merge", "");
    s.w.exec("UPDATE prs SET head = 'd4e5f6' WHERE job_id = ?1", [b]);
    s.you("合吧");
    refused(s.press(b, "pr_merge", "合吧", Some(&t)), No::Changed.why());
    assert_eq!(approved(&s, b), None);

    s.w.you_said(c, "按鈕改成藍色");
    let t = s.tell(c, "pr_merge", "");
    s.you("合吧");
    let before = s.history(c).len();
    refused(s.press(c, "pr_merge", "合吧", Some(&t)), WORDS_FIRST);
    assert_eq!(s.history(c).len(), before, "不收卻寫了");
    let conn = rusqlite::Connection::open(&s.w.db).unwrap();
    let sql = "SELECT count(*) FROM chat WHERE job_id = ?1 AND settled_at IS NULL";
    let left: i64 = conn.query_row(sql, [c], |r| r.get(0)).unwrap();
    assert_eq!(left, 1, "那句被記成不用了");
}

/// 停在合併那格、缺的只是他按〔合併〕（不是關卡）：代按也收，那格重跑，記成他按過這一版。
#[test]
fn a_merge_stopped_only_for_his_press_is_pressed_too() {
    let mut s = Stage::new("merge-stop");
    let a = s.w.open("a", "加庫存", MERGE_FLOW, true);
    for _ in 0..2 {
        s.round();
        s.w.pass(a, Report::default(), json!({}));
    }
    s.w.approve(a);
    let reason = foreman::engine::program::github::NOT_PRESSED.to_string();
    let run = s.w.run(a);
    s.w.event(a, Event::Broken { run, reason }, Actor::Program);
    let url = "https://github.com/example/shop/pull/12";
    let pr = json!({"job_id": a, "number": 12, "url": url, "head": "a1b2c3", "state": "mergeable", "updated_at": ago(s.minute)});
    s.w.put("prs", pr);
    s.w.exec("UPDATE prs SET approved_head = NULL WHERE job_id = ?1", [a]);
    let t = s.tell(a, "pr_merge", "");
    s.you("合吧");
    s.press(a, "pr_merge", "合吧", Some(&t)).unwrap();
    let batch = pressed_for_you(&s, a, "合吧");
    assert!(matches!(batch[1].note, Note::Retried { .. }), "{batch:?}");
    let conn = rusqlite::Connection::open(&s.w.db).unwrap();
    let sql = "SELECT approved_head FROM prs WHERE job_id = ?1";
    let head: Option<String> = conn.query_row(sql, [a], |r| r.get(0)).unwrap();
    assert_eq!(head.as_deref(), Some("a1b2c3"));
}

/// 放棄：沒帶原因、送的原因跟看的時候不同、他說「不要放棄」都不收；看過、他說「不要了，放棄」才收。
/// 變成它的那件剩事記成不用做，記成指令（代按）下的，不是網頁。
#[test]
fn a_drop_needs_the_reason_he_heard_and_the_word() {
    let mut s = Stage::new("drop");
    let a = s.w.open("a", "匯出的欄名寫錯", START_FLOW, true);
    s.pass(a);
    let src = s.w.wrap(
        "src",
        "整理匯出",
        vec![left("欄名", "you", "開一件"), left("欄寬", "you", "留著")],
    );
    let item = s.w.reader.leftovers(src).unwrap()[0].id;
    let job = SettleHow::Job { id: a };
    let act = SettleAct {
        item,
        how: job,
        said: None,
        by: By::Web,
    };
    s.w.h.settle(act).unwrap();
    let why = "使用者說不需要這個功能了";
    let before = s.history(a).len();

    refused(s.press(a, "place_drop", "不要了，放棄", None), NOTE_FIRST);
    let t = s.tell_note(a, why);
    s.you("不要放棄");
    refused(
        s.press_with(a, "place_drop", "不要放棄", Some(&t), Some(why), false),
        No::Unsure.why(),
    );
    let t = s.tell_note(a, why);
    s.you("不要了，放棄");
    refused(
        s.press_with(
            a,
            "place_drop",
            "不要了，放棄",
            Some(&t),
            Some("別的原因"),
            false,
        ),
        No::Changed.why(),
    );
    assert_eq!(s.history(a).len(), before, "不收卻寫了");
    s.press_with(a, "place_drop", "不要了，放棄", Some(&t), Some(why), false)
        .unwrap();
    pressed_for_you(&s, a, "不要了，放棄");
    assert_eq!(readable(&s.w, a).row.place, Place::Dropped);
    let conn = rusqlite::Connection::open(&s.w.db).unwrap();
    let sql = "SELECT state, actor, how FROM leftovers WHERE id = ?1";
    let got: (String, String, String) = conn
        .query_row(sql, [item], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert_eq!(
        (got.0.as_str(), got.1.as_str()),
        ("dropped", "cli"),
        "{got:?}"
    );
    assert!(got.2.contains(why), "{got:?}");
}

/// 放棄的票比 PR 開著、合了、關了三種：看完之後 PR 被關掉，不收。還沒決定要不要做的（放棄要填懂多少）不代按。
#[test]
fn a_drop_after_the_pr_closed_or_on_an_undecided_job_is_refused() {
    let mut s = Stage::new("drop-pr");
    let a = s.w.open("a", "加庫存", TABLE, true);
    for _ in 0..3 {
        s.pass(a);
        s.w.approve(a);
    }
    s.pass(a);
    let t = s.tell_note(a, "不做了");
    s.w.exec("UPDATE prs SET state = 'closed' WHERE job_id = ?1", [a]);
    s.you("放棄吧");
    refused(
        s.press_with(a, "place_drop", "放棄吧", Some(&t), Some("不做了"), false),
        No::Changed.why(),
    );
    // 看的時候已經是關掉的，就收。
    let t = s.tell_note(a, "不做了");
    s.you("放棄吧");
    s.press_with(a, "place_drop", "放棄吧", Some(&t), Some("不做了"), false)
        .unwrap();
    pressed_for_you(&s, a, "放棄吧");

    let u = s.w.open("u", "改排序", TABLE, false);
    assert_eq!(readable(&s.w, u).row.place, Place::Undecided);
    // 票照放棄那顆的算法算（名單認不到這件，`ticket_note` 用不了）：檢查拿掉時會收，才驗得到擋的是「還沒決定去處」。
    let t = {
        let reader = Reader::open(&s.w.db).unwrap();
        let now = ago(s.minute);
        let (read, side) = data::for_press(&reader, u, now).unwrap().unwrap();
        let seen = data::seen(&read, &side, now);
        let b = button("place_drop", At::Card).unwrap();
        let check = spoken_check(b, row_of(b).unwrap(), &seen, Some("不做了")).unwrap();
        ticket(
            &label(u, reader.code(u).unwrap().as_deref()),
            readable(&s.w, u).row.version,
            "place_drop",
            &check,
        )
    };
    let said = format!("{} 放棄吧", label(u, None));
    s.round();
    s.you(&format!("接手 {u}"));
    s.ran(&format!("foreman job press {u} place_drop --note 不做了"));
    s.result(&format!("代按票：{t}"));
    s.said("要放棄嗎？");
    s.you(&said);
    let got = s.press_with(u, "place_drop", &said, Some(&t), Some("不做了"), false);
    assert!(
        matches!(got, Err(StoreError::SpokenRefused { .. })),
        "{got:?}"
    );
    assert_eq!(readable(&s.w, u).row.place, Place::Undecided);
}

/// 寫入那一筆再查一次核對過的那一列：沒有、別件的、用過的、太久的都不寫。
#[test]
fn the_write_takes_the_checked_row_once() {
    let mut s = Stage::new("take");
    let a = s.w.open("a", "加庫存", TABLE, true);
    let b = s.w.open("b", "改排序", TABLE, true);
    s.pass(a);
    s.pass(b);
    let send = |s: &Stage, job: JobId, id: Option<i64>| {
        let reader = Reader::open(&s.w.db).unwrap();
        let now = ago(s.minute);
        let (read, side) = data::for_press(&reader, job, now).unwrap().unwrap();
        let row = (table::ROWS.iter())
            .find(|r| r.action == "direction_change")
            .unwrap();
        let check = row.check_now(&data::seen(&read, &side, now));
        let version = readable(&s.w, job).row.version;
        let all = json!({"button": row.button, "action": row.action, "job": job, "version": version, "check": check, "input": {"text": "改"}});
        let h = id.map_or_else(|| s.w.h.clone(), |id| s.w.h.for_spoken(id));
        once_gated(&s.w.db, &h, &Gate::new(true), &all, now)
    };
    let write = |s: &Stage, job: JobId| {
        let said = SpokenWrite {
            job,
            action: "direction_change".to_string(),
            said_id: format!("line-{job}"),
            said: "改".to_string(),
            said_at: ago(s.minute),
        };
        s.w.h.spoken(said).unwrap()
    };
    let raw = |reply: &Value| reply["raw"].as_str().unwrap_or_default().to_string();

    let (reply, done) = send(&s, a, Some(999));
    assert!(
        done.is_none() && raw(&reply).contains("沒有核對過使用者那句話"),
        "{reply}"
    );
    let of_b = write(&s, b);
    let (reply, done) = send(&s, a, Some(of_b));
    assert!(
        done.is_none() && raw(&reply).contains("核對過的那句話是別件的"),
        "{reply}"
    );
    let stale = write(&s, a);
    s.round();
    s.round();
    let (reply, done) = send(&s, a, Some(stale));
    assert!(
        done.is_none() && raw(&reply).contains("核對完太久了"),
        "{reply}"
    );
    let fresh = write(&s, a);
    let (reply, done) = send(&s, a, Some(fresh));
    assert!(done.is_some(), "{reply}");
    pressed_for_you(&s, a, "改");
    s.pass(a);
    let (reply, done) = send(&s, a, Some(fresh));
    assert!(
        done.is_none() && raw(&reply).contains("已經用過一次了"),
        "{reply}"
    );
}

/// 他只說「好」時，AI 那一輪提到的別件不管在資料檔還是只在舊看板，還沒結束就要問；結束了的不算。
/// 他打的是別件的編號，也不能拿來按這件。指令後面接的 `2>&1 | head -2` 不算提到別件。
#[test]
fn another_open_job_on_the_old_board_makes_a_bare_yes_ambiguous() {
    let mut s = Stage::new("board");
    let board = s.w.dir.join("board");
    let put = |id: &str, state: &str| {
        std::fs::create_dir_all(board.join(id)).unwrap();
        let body = json!({"id": id, "state": state}).to_string();
        std::fs::write(board.join(id).join("item.json"), body).unwrap();
    };
    put("C1070", "parked");
    put("C1071", "done");
    s.board = Some(board);
    let a = s.w.open("a", "加庫存", TABLE, true);
    let other = s.w.open("b", "改排序", TABLE, true);
    assert_eq!((a, other), (1, 2), "下面那道指令寫死了編號");
    s.pass(a);
    let before = s.history(a).len();

    let t = s.tell(a, "direction_ok", "另外 C1070 要合併嗎？");
    s.you("好");
    refused(
        s.press(a, "direction_ok", "好", Some(&t)),
        No::WhichOne.why(),
    );
    let t = s.tell(a, "direction_ok", "");
    s.you("C1070 可以合了");
    refused(
        s.press(a, "direction_ok", "C1070 可以合了", Some(&t)),
        No::WhichOne.why(),
    );
    // 不知道舊看板在哪（控制程式沒開），資料檔沒有的編號都當成還沒結束。
    s.board = None;
    let t = s.tell(a, "direction_ok", "C1071 已經做完了。");
    s.you("好");
    refused(
        s.press(a, "direction_ok", "好", Some(&t)),
        No::WhichOne.why(),
    );
    assert_eq!(s.history(a).len(), before, "不收卻寫了");

    s.board = Some(s.w.dir.join("board"));
    s.round();
    s.you("接手 1");
    let t = s.ticket(a, "direction_ok");
    s.ran("foreman job takeover 1 2>&1 | head -2");
    s.result(&format!("接手工作 1\n代按票：{t}"));
    s.said("方向是加庫存，C1071 已經做完了。照這份做嗎？");
    s.you("好");
    s.press(a, "direction_ok", "好", Some(&t)).unwrap();
    pressed_for_you(&s, a, "好");
}

/// 資料檔查得到的照資料檔：做完、取消、放棄的算結束，狀態讀不出來的當沒結束；查不到的編號才問舊看板，
/// 不知道看板在哪就當沒結束。內部數字編號只查資料檔。
#[test]
fn a_named_job_is_looked_up_in_the_store_before_the_old_board() {
    use foreman::store::spoken::Named;
    let mut s = Stage::new("open");
    let ids: Vec<JobId> = ["a", "b", "c", "d", "e"]
        .into_iter()
        .map(|k| s.w.open(k, k, TABLE, true))
        .collect();
    for (n, id) in ids.iter().enumerate() {
        let num = i64::try_from(n).unwrap() + 1;
        s.w.put(
            "job_codes",
            json!({"job_id": id, "letter": "C", "num": num}),
        );
    }
    // 資料檔規定：放棄＝去處 dropped＝狀態 cancelled，三樣一起改；放到「做完」的不算按過開始。
    let set = |kind: &str, place: &str| {
        format!(
            "UPDATE jobs SET state = json_set(state, '$.status.kind', '{kind}'), place = '{place}', \
             started = 0, version = version + 1 WHERE id = ?1"
        )
    };
    s.w.exec(&set("done", "this_week"), [ids[1]]);
    s.w.exec(&set("cancelled", "dropped"), [ids[2]]);
    s.w.exec(&set("done", "done"), [ids[3]]);
    // 狀態是從 state 算出來的欄位，拿掉 status 就讀不出來。
    s.w.exec(
        "UPDATE jobs SET state = json_remove(state, '$.status'), version = version + 1 WHERE id = ?1",
        [ids[4]],
    );
    let board = s.w.dir.join("board");
    std::fs::create_dir_all(board.join("C9")).unwrap();
    std::fs::write(
        board.join("C9/item.json"),
        r#"{"id": "C9", "state": "done"}"#,
    )
    .unwrap();
    // 舊看板上寫沒結束，資料檔寫做完了：照資料檔。
    std::fs::create_dir_all(board.join("C2")).unwrap();
    std::fs::write(
        board.join("C2/item.json"),
        r#"{"id": "C2", "state": "parked"}"#,
    )
    .unwrap();
    let r = Reader::open(&s.w.db).unwrap();
    let code = |n: i64| Named::Code(('C', n));
    let on = Some(board.as_path());
    let got: Vec<bool> = (1..=5).map(|n| r.still_open(code(n), on)).collect();
    assert_eq!(got, [true, false, false, false, true]);
    assert!(!r.still_open(code(9), on), "舊看板上做完的");
    assert!(r.still_open(code(9), None), "不知道舊看板在哪");
    assert!(
        r.still_open(code(8), Some(Path::new("/nowhere"))),
        "看板讀不到"
    );
    assert!(r.still_open(Named::Id(ids[0]), None));
    assert!(!r.still_open(Named::Id(ids[1]), None));
    assert!(!r.still_open(Named::Id(999), None), "資料檔沒有的內部編號");
}

/// 面板上每一顆都登記過能不能代按：名單上的每一顆都在面板上，面板加了按鈕沒登記就紅。
#[test]
fn every_panel_button_is_listed_as_spoken_or_not() {
    for row in table::ROWS.iter() {
        let listed = BUTTONS.iter().any(|b| b.action == row.action);
        let not = NOT_SPOKEN.contains(&row.action);
        assert!(
            listed != not,
            "{} 要在 BUTTONS 或 NOT_SPOKEN 剛好一處",
            row.action
        );
    }
    for b in BUTTONS {
        assert!(
            table::ROWS.iter().any(|r| r.action == b.action),
            "{} 不在面板上",
            b.action
        );
    }
    for n in NOT_SPOKEN {
        assert!(table::ROWS.iter().any(|r| r.action == *n), "{n} 不在面板上");
    }
}

/// 從指令走：看的那步印的票就是核對用的那張；你本人、工作裡的 AI、背景對話送的都不收，什麼都沒寫；
/// 前台分頁的 AI 送的收（控制程式沒開，指令自己跑同一支）。
#[test]
fn the_command_turns_away_everyone_but_the_front_tab_ai() {
    let mut s = Stage::new("cli");
    let a = s.w.open("a", "加庫存", TABLE, true);
    for _ in 0..2 {
        s.pass(a);
        s.w.approve(a);
    }
    s.pass(a);
    let job = a.to_string();
    let (db, dir, home) = (s.w.db.clone(), s.w.dir.clone(), s.home.clone());
    let run = |who: &str, args: &[&str], bg: bool| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
        c.args(["job", "press", &job])
            .args(args)
            .args(["--db", db.to_str().unwrap()]);
        c.env("HOME", &dir).env("FOREMAN_TEST_AS", who);
        c.env("CLAUDE_CONFIG_DIR", &home)
            .env("CLAUDE_CODE_SESSION_ID", TALK);
        c.env_remove("CLAUDE_JOB_DIR")
            .env_remove("CLAUDE_CODE_SESSION_KIND");
        if bg {
            c.env("CLAUDE_CODE_SESSION_KIND", "bg");
        }
        c.stdout(Stdio::piped()).stderr(Stdio::piped());
        let o = c.output().unwrap();
        let text =
            String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
        (o.status.code(), text)
    };
    let (code, list) = run("editor", &[], false);
    assert_eq!(code, Some(0), "{list}");
    assert!(
        list.contains("plan_approve（核准計畫）") && list.contains("plan_return（退回計畫）"),
        "{list}"
    );
    let (code, look) = run("editor", &["plan_approve"], false);
    assert_eq!(code, Some(0), "{look}");
    let t = look
        .lines()
        .last()
        .unwrap()
        .strip_prefix("代按票：")
        .unwrap()
        .to_string();
    assert_eq!(t, s.ticket(a, "plan_approve"), "{look}");
    // 接手最後附的也是同一張票，送出那行帶的就是它。
    let o = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["job", "takeover", &job, "--db", db.to_str().unwrap()])
        .env("HOME", &dir)
        .env("FOREMAN_TEST_AS", "editor")
        .output()
        .unwrap();
    let took = String::from_utf8_lossy(&o.stdout).into_owned();
    assert_eq!(o.status.code(), Some(0), "{took}");
    assert!(took.contains("## 替他按"), "{took}");
    assert!(
        took.contains(&format!("plan_approve --ticket {t} ")),
        "{took}"
    );
    assert!(took.lines().any(|l| l == format!("代按票：{t}")), "{took}");

    s.round();
    s.you(&format!("接手 {a}"));
    s.ran(&format!("foreman job press {a} plan_approve"));
    s.result(&look);
    s.said("這份要做的是加庫存。照這份做嗎？");
    s.you("可以");
    let before = s.history(a).len();
    let version = readable(&s.w, a).row.version;
    let send = ["plan_approve", "--ticket", &t, "--said", "可以"];
    // 指令要拿寫入權：先放掉這支測試的。
    drop(s.w);
    for (who, bg, code, says) in [
        ("person", false, 2, "你本人請直接在面板按"),
        ("job", false, 2, "工作裡的 AI 下的指令"),
        ("editor", true, 1, "這段對話不是使用者開著的編輯器分頁"),
    ] {
        let (got, text) = run(who, &send, bg);
        assert_eq!(got, Some(code), "{who}：{text}");
        assert!(text.contains(says), "{who}：{text}");
    }
    let reader = Reader::open(&db).unwrap();
    assert_eq!(reader.history(a).unwrap().len(), before, "不收卻寫了");
    let (got, text) = run("editor", &send, false);
    assert_eq!(got, Some(0), "{text}");
    assert!(
        text.contains(&format!("替使用者核准計畫了工作 {a}")),
        "{text}"
    );
    let after = reader.history(a).unwrap();
    assert!(
        after.iter().any(|h| h.version > version
            && matches!(&h.note, Note::PressedForYou { said, .. } if said == "可以")),
        "{after:?}"
    );
}

/// 從指令看合併與放棄：印出 PR、卡上沒人照做的話與「代按不收」、放棄會做什麼與原因，票跟核對用的同一張；
/// 放棄沒帶原因不印票，底下還有沒結束的子工作時寫會跟著放棄。接手停在合併、小修〔開始〕時不附票（要 AI 先看），也不再說只收他本人在面板按。
/// 開著〔做到好〕、程式已經自己退回滿 3 次又停在合併：代按說明講得出退滿了，退回次數那行寫「程式自己退回」。
#[test]
fn looking_at_a_merge_says_the_program_returned_it_itself() {
    let mut s = Stage::new("cli-look-auto");
    let a = s.w.open("a", "加庫存", TABLE, true);
    for _ in 0..3 {
        s.pass(a);
        s.w.approve(a);
    }
    s.pass(a);
    s.w.you_said(a, "按鈕改成藍色");
    let sql = "INSERT INTO grants (job_id, what, given, head, actor, at) VALUES (?1, 'through', 1, NULL, 'web', ?2)";
    s.w.exec(sql, [a, ago(300)]);
    for n in 0..3 {
        let note = json!({"kind": "auto_returned", "step": 7, "to": 6, "why": "words_waiting", "head": format!("h{n}"), "said": n, "from": "gate"});
        let sql = "INSERT INTO history (job_id, seq, at, actor, note, version) \
                   SELECT ?1, max(seq) + 1, 1, 'program', ?2, 1 FROM history WHERE job_id = ?1";
        s.w.exec(sql, rusqlite::params![a, note.to_string()]);
    }
    // 除了沒讀到的那句，別的都不擋：PR 是最新那一版、改到的檔查過了。
    s.w.exec("UPDATE prs SET latest = 1 WHERE job_id = ?1", [a]);
    let fact = "UPDATE jobs SET state = json_set(state, '$.facts.guarded', ''), version = version + 1 WHERE id = ?1";
    s.w.exec(fact, [a]);
    let o = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["job", "press", &a.to_string(), "pr_merge"])
        .args(["--db", s.w.db.to_str().unwrap()])
        .env("HOME", &s.w.dir)
        .env("FOREMAN_TEST_AS", "editor")
        .output()
        .unwrap();
    let look =
        String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{look}");
    for want in ["已經自動退回 3 次，這次停下等他", "程式自己退回 3 次"] {
        assert!(look.contains(want), "少了「{want}」：{look}");
    }
}

#[test]
fn looking_at_a_merge_or_a_drop_prints_what_pressing_does() {
    let mut s = Stage::new("cli-look");
    let a = s.w.open("a", "加庫存", TABLE, true);
    for _ in 0..3 {
        s.pass(a);
        s.w.approve(a);
    }
    s.pass(a);
    let f = s.w.open("f", "匯出的欄名寫錯", START_FLOW, true);
    s.pass(f);
    s.w.you_said(a, "按鈕改成藍色");
    let (p, _) = s.w.parent("p", "整理首頁", &["換字", "換圖"]);
    let (db, dir) = (s.w.db.clone(), s.w.dir.clone());
    let run = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["job"])
            .args(args)
            .args(["--db", db.to_str().unwrap()])
            .env("HOME", &dir)
            .env("FOREMAN_TEST_AS", "editor")
            .output()
            .unwrap();
        let text =
            String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
        (o.status.code(), text)
    };
    let last_ticket = |text: &str| {
        text.lines()
            .last()
            .unwrap()
            .strip_prefix("代按票：")
            .map(str::to_string)
    };
    let job = a.to_string();
    let (code, list) = run(&["press", &job]);
    assert_eq!(code, Some(0), "{list}");
    assert!(
        list.contains("pr_merge（合併）") && list.contains("place_drop（放棄）"),
        "{list}"
    );
    let (code, look) = run(&["press", &job, "pr_merge"]);
    assert_eq!(code, Some(0), "{look}");
    for want in ["## 合併", "PR #12", "按鈕改成藍色", WORDS_FIRST] {
        assert!(look.contains(want), "少了「{want}」：{look}");
    }
    assert_eq!(last_ticket(&look), Some(s.ticket(a, "pr_merge")), "{look}");
    let (code, bare) = run(&["press", &job, "place_drop"]);
    assert_eq!(code, Some(1), "{bare}");
    assert!(
        bare.contains(NOTE_FIRST) && !bare.contains("代按票"),
        "{bare}"
    );
    let why = "使用者說不需要了";
    let (code, look) = run(&["press", &job, "place_drop", "--note", why]);
    assert_eq!(code, Some(0), "{look}");
    for want in ["## 放棄", "關掉 PR #12", &format!("原因記成：{why}")] {
        assert!(look.contains(want), "少了「{want}」：{look}");
    }
    assert_eq!(
        last_ticket(&look),
        Some(s.ticket_note(a, "place_drop", Some(why))),
        "{look}"
    );

    let (code, look) = run(&["press", &p.to_string(), "place_drop", "--note", why]);
    assert_eq!(code, Some(0), "{look}");
    assert!(look.contains("底下還沒結束的 2 件"), "{look}");

    for id in [a, f] {
        let (code, took) = run(&["takeover", &id.to_string()]);
        assert_eq!(code, Some(0), "{took}");
        assert!(
            !took.contains("## 替他按") && !took.contains("代按票"),
            "{id}：{took}"
        );
        assert!(
            !took.contains("只收他本人在 foreman 面板按"),
            "{id}：{took}"
        );
        assert!(
            took.contains("合併、放棄、小修的〔開始〕也照上一條"),
            "{id}：{took}"
        );
    }
    let (_, look) = run(&["press", &f.to_string(), "direction_ok"]);
    assert!(look.contains("按〔開始〕"), "{look}");
}

/// 方向確認之後只剩一個不問種類的關卡：通道那支測試按下去之後沒有 AI 格子要起。
const TABLE_THEN_GATE: &str = r#"format = 4
name = "spoken-door"
title = "代按走通道"

[[step]]
id = "say"
kind = "ai"
prompt = "p/a.md"
gives = ["direction"]

[[step]]
id = "dir"
kind = "gate"
title = "方向確認"
ask = "confirm_direction"
reject_to = "say"

[[step]]
id = "end"
kind = "gate"
title = "收尾"
"#;

/// 跑著的控制程式；測試中途紅了也一定收掉。
struct Daemon(std::process::Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// 控制程式開著時，指令把代按交給通道，由控制程式認連進來的是誰、讀那支程式環境裡的設定資料夾：
/// 背景對話送的、設定資料夾指到別處的、工作裡的 AI 送的都不收，什麼都沒寫；前台分頁的 AI 送的收。
/// 控制程式自己的 `HOME` 底下沒有對話紀錄，所以只照它自己的環境認的話，前台那次也會不收。
#[test]
fn the_door_turns_away_everyone_but_the_front_tab_ai() {
    let mut s = Stage::new("door");
    let a = s.w.open("a", "匯入的欄名", TABLE_THEN_GATE, true);
    s.pass(a);
    let (db, dir, home) = (s.w.db.clone(), s.w.dir.clone(), s.home.clone());
    // 控制程式要拿寫入權：先放掉這支測試的（換一個用不到的進來，對話紀錄照樣寫得了）。
    drop(std::mem::replace(
        &mut s.w,
        World::empty("spoken-press-door-spare"),
    ));
    let elsewhere = dir.join("not-claude");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::create_dir_all(dir.join("t")).unwrap();
    let log = dir.join("run.out");
    let child = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["run", "--web-port", "0", "--every", "100", "--ledger"])
        .arg(dir.join("ledger"))
        .arg("--tables")
        .arg(dir.join("t"))
        .arg("--db")
        .arg(&db)
        .env("HOME", &dir)
        .env("XDG_DATA_HOME", &dir)
        .env_remove("CLAUDE_CONFIG_DIR")
        .stdout(std::fs::File::create(&log).unwrap())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let _d = Daemon(child);
    let said = || std::fs::read_to_string(&log).unwrap_or_default();
    let start = std::time::Instant::now();
    while !said().contains("指令通道：") {
        assert!(
            // 秒數只防卡死：等控制程式印出通道那一行，正常不到一秒。
            start.elapsed() < std::time::Duration::from_secs(10),
            "控制程式 10 秒還沒開好通道：\n{}",
            said()
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let job = a.to_string();
    // 控制程式開著時看的那步也走通道（它會替這件編上號，票跟著換名字）：AI 拿印出來的票講給他聽，他說可以。
    let o = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args([
            "job",
            "press",
            &job,
            "direction_ok",
            "--db",
            db.to_str().unwrap(),
        ])
        .env("HOME", &dir)
        .env("FOREMAN_TEST_AS", "editor")
        .env("CLAUDE_CONFIG_DIR", &home)
        .env("CLAUDE_CODE_SESSION_ID", TALK)
        .output()
        .unwrap();
    let look = String::from_utf8_lossy(&o.stdout).into_owned();
    assert_eq!(o.status.code(), Some(0), "{look}");
    let t = (look.lines().last().and_then(|l| l.strip_prefix("代按票："))).expect(&look);
    s.round();
    s.you(&format!("接手 {a}"));
    s.ran(&format!("foreman job press {a} direction_ok"));
    s.result(&look);
    s.said("這件要改匯入的欄名，照這個方向做嗎？");
    s.you("可以");
    let before = Reader::open(&db).unwrap().history(a).unwrap().len();
    let run = |who: &str, config: &Path, bg: bool| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
        c.args(["job", "press", &job, "direction_ok", "--ticket", t])
            .args(["--said", "可以", "--db", db.to_str().unwrap()]);
        c.env("HOME", &dir).env("FOREMAN_TEST_AS", who);
        c.env("CLAUDE_CONFIG_DIR", config)
            .env("CLAUDE_CODE_SESSION_ID", TALK);
        c.env_remove("CLAUDE_JOB_DIR")
            .env_remove("CLAUDE_CODE_SESSION_KIND");
        if bg {
            c.env("CLAUDE_CODE_SESSION_KIND", "bg");
        }
        let o = c.output().unwrap();
        let text =
            String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
        (o.status.code(), text)
    };
    for (who, config, bg) in [
        ("editor", &home, true),
        ("editor", &elsewhere, false),
        ("job", &home, false),
    ] {
        let (got, text) = run(who, config, bg);
        assert_ne!(got, Some(0), "{who} {} {bg}：{text}", config.display());
    }
    let reader = Reader::open(&db).unwrap();
    assert_eq!(reader.history(a).unwrap().len(), before, "不收卻寫了");
    let (got, text) = run("editor", &home, false);
    assert_eq!(got, Some(0), "{text}\n控制程式：\n{}", said());
    assert!(said().contains("替你按"), "沒走通道：\n{}", said());
    let after = reader.history(a).unwrap();
    assert!(
        after
            .iter()
            .any(|h| matches!(&h.note, Note::PressedForYou { said, .. } if said == "可以")),
        "{after:?}"
    );
}

/// 代按走網頁按鈕那段程式，回的不收換回資料檔的錯（`inbox/spoken.rs` 的 `refused`）：
/// 種類照回應的 `error` 欄，原因照 `raw`，資料檔出錯的開頭不重複。
#[test]
fn a_web_refusal_comes_back_as_the_right_store_error() {
    use foreman::web::press::reply::{of_store, stale};
    let spoken = |why: &str| StoreError::SpokenRefused {
        job: 1,
        why: why.to_string(),
    };
    let cases = [
        (of_store(&spoken(NOT_LISTED)), spoken(NOT_LISTED)),
        (stale(Some(3)), spoken(No::Changed.why())),
        (
            of_store(&StoreError::Db("disk full".to_string())),
            StoreError::Db("disk full".to_string()),
        ),
        (
            of_store(&StoreError::LaneRefused("這條不能動".to_string())),
            spoken("這條不能動"),
        ),
    ];
    for (reply, want) in cases {
        assert_eq!(back_from_web(1, &reply), want, "{reply}");
    }
}
