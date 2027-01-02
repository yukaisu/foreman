//! 使用者在編輯器裡說了，AI 能不能替他按：六件檢查（`store/spoken.rs`）、讀對話紀錄（`typed.rs` 的 `scene`）、
//! 認得出是不是他開著的分頁、舊看板那條線結束了沒。
//!
//! 情境表一列一種說法，寫錯規則會紅的是「不收」與「要收」兩邊都有的那些：只驗不收的話，全部擋掉也會是綠的。
//! 邊界：六件檢查與名單是純函式；讀對話紀錄、認分頁、查舊看板會讀暫存資料夾裡的檔與 `/proc`。
//! 按下去寫什麼（寫入那一筆的保護）、名單對不對得上面板的按鈕、整條路由 `spoken_press.rs` 守。
//! `fixtures/talk/editor-tab.jsonl` 抄自真的前台分頁（2.1.358），欄位留著、字全部換掉；Claude Code 換了寫法這裡不會知道。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod scratch;

use foreman::cmd_board::read::still_open;
use foreman::store::codes::parse;
use foreman::store::spoken::{Ask, At, BUTTONS, Button, Kind, Named, No, button, check, ticket};
use foreman::typed::{Did, Message, Scene, What, env_background, scene};
use foreman::worker::editor::proc_start;
use foreman_core::needs_you::GateKind;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const NOW: &str = "C1038-7-aaaaaaaa";
const OLD: &str = "C1038-6-bbbbbbbb";
const OTHER: &str = "C1039-3-cccccccc";

enum On {
    /// 印了這張票。
    Ticket(&'static str),
    Said(&'static str),
    Asked(&'static str),
    Ran(&'static str),
    /// 他打的。
    You(&'static str),
    /// 他趁 AI 忙時打的。
    Queued(&'static str),
}
use On::{Asked, Queued, Ran, Said, Ticket, You};

/// 第幾刻發生什麼。
fn talk(on: &[(i64, On)]) -> Scene {
    let mut s = Scene::default();
    for (at, on) in on {
        let at = *at;
        let mut typed = |text: &str| {
            let (id, text) = (format!("m{at}"), text.to_string());
            s.talk.typed.push(Message { id, at, text });
        };
        let what = match on {
            You(t) => {
                typed(t);
                continue;
            }
            Queued(t) => {
                typed(t);
                s.queued.insert(format!("m{at}"));
                continue;
            }
            Ticket(t) => What::Printed((*t).to_string()),
            Said(t) => What::Said((*t).to_string()),
            Asked(t) => What::Asked((*t).to_string()),
            Ran(t) => What::Ran((*t).to_string()),
        };
        s.did.push(Did { at, what });
    }
    s
}

/// 還沒結束的別件：C1039（內部編號 39）與內部編號 1、2、60；C1070 只在舊看板。C1000 已經結束，其他的沒有這件。
fn open(n: Named) -> bool {
    match n {
        Named::Code(c) => [Some(c)]
            .iter()
            .any(|c| *c == parse("C1039") || *c == parse("C1070")),
        Named::Id(id) => [1, 2, 39, 60].contains(&id),
    }
}

fn approve() -> &'static Button {
    button("plan_approve", At::Gate(GateKind::ApprovePlan)).unwrap()
}

fn send_back() -> &'static Button {
    button("plan_return", At::Gate(GateKind::ApprovePlan)).unwrap()
}

fn give_up() -> &'static Button {
    button("place_drop", At::Card).unwrap()
}

fn try_it<'a>(
    scene: &'a Scene,
    button: &'a Button,
    said: &'a str,
    edit: impl FnOnce(&mut Ask<'a>),
) -> Result<String, No> {
    let mut ask = Ask {
        scene,
        front: true,
        said,
        button,
        job: 38,
        code: parse("C1038"),
        ticket: button.kind.needs_ticket().then_some(NOW),
        now: NOW,
        since: 0,
        open: &open,
        used: &[],
    };
    edit(&mut ask);
    check(&ask).map(|m| m.id.clone())
}

/// 最後一則他打的拿去按。
#[track_caller]
fn last(button: &Button, on: &[(i64, On)], want: Option<No>) {
    let s = talk(on);
    let said = s.talk.typed.last().unwrap().text.clone();
    let got = try_it(&s, button, &said, |_| {});
    assert_eq!(got.err(), want, "「{said}」");
}

/// AI 講完現在這一版，他回這一則。
fn after_told(text: &'static str) -> [(i64, On); 4] {
    [
        (1, You("接手 C1038")),
        (2, Ticket(NOW)),
        (3, Said("照這份做嗎？")),
        (9, You(text)),
    ]
}

#[test]
fn a_plain_yes_after_hearing_this_version_counts() {
    for text in [
        "好",
        "可以",
        "可以，開始吧",
        "對，就這樣",
        "C1038 可以",
        "c1038 可以",
        "沒什麼問題，可以",
        "可以，沒有腳本也能開",
        "可以，照 https://example.com/a?b=1 那樣",
        // 開著別件的檔、選取的程式碼裡有「不要」，都不是他打的。
        "<ide_opened_file>board/C1039/plan.md</ide_opened_file>可以",
        "<ide_selection>這裡不要動嗎？</ide_selection>可以",
        // 查不到的編號、已經結束的，不算別件。
        "可以，P0 先做",
        "可以，跟 C1000 一樣",
    ] {
        last(approve(), &after_told(text), None);
    }
}

#[test]
fn asking_hesitating_or_adding_a_condition_is_not_a_yes() {
    for text in [
        "C1038 的計畫可以嗎",
        "C1038 的計畫可以嗎？",
        "這樣會怎樣",
        "為什麼要三步",
        "第三點是每天跑？可以",
        "先不要",
        "再想想",
        "等等",
        "等一下",
        "先停",
        "不行",
        "C1038 不可以",
        "可以，但第三點拿掉",
        "可以，但不能改版面",
        "C1038 可以。喔不對，是 C1039",
    ] {
        last(approve(), &after_told(text), Some(No::Unsure));
    }
}

/// 整則照抄，空白換行不計；只抄一句、少抄問號、抄 AI 的話都不行。一樣的字算最晚那則。
#[test]
fn the_whole_message_must_be_his() {
    let s = talk(&after_told("可以。\n喔不對，是 C1039"));
    for part in [
        "可以",
        "照這份做嗎？",
        "",
        "<ide_selection>可以</ide_selection>",
    ] {
        assert_eq!(
            try_it(&s, approve(), part, |_| {}),
            Err(No::NotHis),
            "{part}"
        );
    }
    let s = talk(&after_told("C1038 可以\n  開始吧"));
    let got = try_it(&s, approve(), " C1038  可以 開始吧\n", |_| {});
    assert_eq!(got, Ok("m9".to_string()));
    let s = talk(&[
        (1, You("好")),
        (2, Ticket(NOW)),
        (3, Said("照這份做嗎？")),
        (4, You("好")),
    ]);
    assert_eq!(try_it(&s, approve(), "好", |_| {}), Ok("m4".to_string()));
}

#[test]
fn only_an_open_tab_counts() {
    let s = talk(&after_told("好"));
    let got = try_it(&s, approve(), "好", |a| a.front = false);
    assert_eq!(got, Err(No::NotFront));
}

#[test]
fn a_yes_must_come_after_hearing_this_version() {
    let c = "C1038 可以";
    let table: [(&str, &[(i64, On)]); 4] = [
        ("沒講過", &[(5, You(c))]),
        (
            "印了還沒開口",
            &[(1, Ticket(NOW)), (2, Queued(c)), (3, Said("照這份做嗎？"))],
        ),
        (
            "講的是上一版",
            &[(1, Ticket(OLD)), (2, Said("照這份做嗎？")), (5, You(c))],
        ),
        (
            "他說完才印現在這一版",
            &[
                (1, Ticket(OLD)),
                (2, Said("講")),
                (5, You(c)),
                (8, Ticket(NOW)),
                (9, Said("講")),
            ],
        ),
    ];
    for (name, on) in table {
        let got = try_it(&talk(on), approve(), c, |_| {});
        assert_eq!(got, Err(No::NotTold), "{name}");
    }
    // 帶來的票對不上現在的。
    let s = talk(&after_told(c));
    for t in [None, Some(OLD)] {
        assert_eq!(try_it(&s, approve(), c, |a| a.ticket = t), Err(No::Changed));
    }
    // 寫進紀錄晚、其實在 AI 開口之前就送出的。
    let mut s = talk(&after_told("好"));
    s.sent.insert("m9".to_string(), 2);
    assert_eq!(try_it(&s, approve(), "好", |_| {}), Err(No::NotTold));
}

/// 沒寫編號的「好」：那一輪從頭到尾只談這件才算。
#[test]
fn a_yes_without_a_number_needs_a_round_about_this_job_only() {
    let told = || (2, Ticket(NOW));
    let ask = || (3, Said("照這份做嗎？"));
    let good = || (9, You("好"));
    let which = Some(No::WhichOne);
    last(
        approve(),
        &[
            told(),
            (3, Ticket(OTHER)),
            (4, Said("兩件都可以嗎")),
            good(),
        ],
        which,
    );
    last(
        approve(),
        &[(1, Ticket(OTHER)), told(), ask(), good()],
        which,
    );
    last(
        approve(),
        &[told(), ask(), (4, Ran("foreman job show C1039")), good()],
        which,
    );
    for command in ["foreman job show 39; ls", "foreman job show \"39\""] {
        last(
            approve(),
            &[told(), ask(), (4, Ran(command)), good()],
            which,
        );
    }
    // 只在話裡提到、沒為它下過指令；C1070 只在舊看板。
    last(
        approve(),
        &[
            told(),
            (3, Said("照這份做嗎？另外 C1039 停下了，要重試嗎")),
            good(),
        ],
        which,
    );
    last(
        approve(),
        &[told(), (3, Said("照這份做嗎？另外 C1070 要合併嗎")), good()],
        which,
    );
    last(
        approve(),
        &[told(), ask(), (4, Asked("C1039 要重試嗎\n要")), good()],
        which,
    );
    // 他寫的是別件的編號。
    last(approve(), &[told(), ask(), (9, You("C1039 可以"))], which);
    last(
        approve(),
        &[told(), ask(), (9, You("C1070 可以合了"))],
        which,
    );
    // 趁 AI 忙時打的；不是講完後的第一則。
    last(approve(), &[told(), ask(), (9, Queued("好"))], which);
    last(
        approve(),
        &[
            told(),
            ask(),
            (5, You("第三點是什麼")),
            (6, Said("每天跑")),
            good(),
        ],
        which,
    );
    // 同一件的別顆，或中間換過內容。
    last(approve(), &[(1, Ticket(OLD)), told(), ask(), good()], which);
    // 沒編到號的件一樣靠這一輪，寫了別的數字不算指名。
    let s = talk(&[
        told(),
        ask(),
        (5, You("好")),
        (6, Said("好的")),
        (9, You("38 可以")),
    ]);
    assert_eq!(
        try_it(&s, approve(), "38 可以", |a| a.code = None),
        Err(No::WhichOne)
    );

    let table: [&[(i64, On)]; 7] = [
        // 問完別的，重講一次再問。
        &[
            told(),
            ask(),
            (5, You("第三點是什麼")),
            (6, Ticket(NOW)),
            (7, Said("照這份做嗎？")),
            good(),
        ],
        // 上一輪提過別件，這輪只講這件。
        &[
            (0, Said("C1039 停下了")),
            (1, You("先講這件")),
            told(),
            ask(),
            good(),
        ],
        // 提到的已經結束、或根本沒有這件。
        &[
            told(),
            (3, Said("C1000 做好之後才輪到這件，P0 先做，照這份做嗎")),
            good(),
        ],
        // 指令後面的數字不是工作編號。
        &[
            (1, Ran("foreman job takeover C1038 2>&1 | head -60")),
            told(),
            ask(),
            good(),
        ],
        &[(1, Ran("foreman job list 2>&1")), told(), ask(), good()],
        &[
            (1, Ran("~/.cargo/bin/foreman job show 38")),
            told(),
            ask(),
            good(),
        ],
        // 內容沒變、只是版本號往前走。
        &[(1, Ticket("C1038-6-aaaaaaaa")), told(), ask(), good()],
    ];
    for (i, on) in table.iter().enumerate() {
        assert_eq!(
            try_it(&talk(on), approve(), "好", |_| {}).err(),
            None,
            "第 {i} 列"
        );
    }
}

/// 寫了這件的編號，同一輪講過別件也算；兩件都講過才能各用一次，同一件不能用第二次。
#[test]
fn a_message_works_once_for_each_job_it_names() {
    let both = "C1038 可以，C1039 退回";
    let s = talk(&[
        (1, Ticket(NOW)),
        (2, Ran("foreman job show C1039")),
        (3, Said("講")),
        (9, You(both)),
    ]);
    let with = |text: &str, used: i64| {
        let used = [("m9".to_string(), used)];
        let s = talk(&[
            (1, Ticket(NOW)),
            (3, Said("講")),
            (9, You(if text == "好" { "好" } else { both })),
        ]);
        try_it(&s, approve(), text, |a| a.used = &used).err()
    };
    assert_eq!(try_it(&s, approve(), both, |_| {}).err(), None);
    assert_eq!(with(both, 39), None);
    assert_eq!(with(both, 38), Some(No::Used));
    assert_eq!(with("好", 38), Some(No::Used));
    assert_eq!(with("好", 39), Some(No::Used));
}

#[test]
fn sending_back_only_needs_which_job_and_something_to_change() {
    let ran = || (2, Ran("foreman job takeover C1038"));
    for text in [
        "C1038 退回，首頁先不要動",
        "接手 C1038，把第三點拿掉",
        "C1038 退回，為什麼要三步？改成一步",
        "C1038 3",
        "接手 C1038 3",
        "接手 C1038 v2",
        "接手 C1038 討論",
    ] {
        last(send_back(), &[(5, You(text))], None);
    }
    // AI 問改哪裡，他只回一個數字或版號：算說了要改什麼。
    for text in ["3", "#3", "3、5", "v2", "１２３"] {
        last(
            send_back(),
            &[ran(), (3, Said("要改第幾點？")), (5, You(text))],
            None,
        );
    }
    last(
        send_back(),
        &[
            ran(),
            (3, Said("第三點是每天跑")),
            (5, You("退回，把第三點拿掉")),
        ],
        None,
    );
    // 隔了幾輪、最近談的還是這件。
    last(
        send_back(),
        &[
            ran(),
            (3, You("第三點是什麼")),
            (4, Said("每天跑")),
            (5, You("退回，拿掉")),
        ],
        None,
    );
    for text in [
        "接手 C1038",
        "接手 C1038。",
        "規劃C1038",
        "  接手 C1038\n",
        "C1038",
        "c1038",
        "接手 c1038",
        "接手 1038",
        "Ｃ１０３８",
        "接手 Ｃ１０３８",
        // 這件的內部數字（38）也只是叫這件。
        "38",
        "#38",
        "C1038 38",
        // 編號去掉字母、前面補 0 也是這件。
        "1038",
        "１０３８",
        "038",
    ] {
        last(send_back(), &[(5, You(text))], Some(No::Nothing));
    }
    let which = Some(No::WhichOne);
    let back = |text| (9, You(text));
    last(send_back(), &[back("退回，重寫")], which);
    last(send_back(), &[ran(), (9, Queued("退回，重寫"))], which);
    last(
        send_back(),
        &[
            ran(),
            (3, Ran("foreman job show C1039")),
            back("退回，重寫"),
        ],
        which,
    );
    last(
        send_back(),
        &[ran(), (3, Said("C1039 也在等")), back("退回，重寫")],
        which,
    );
    last(
        send_back(),
        &[
            ran(),
            (3, You("那件呢")),
            (4, Ran("foreman job show 39")),
            (5, You("喔")),
            back("退回，重寫"),
        ],
        which,
    );
    // 對上一版說的，新的一版出來後不能再用。
    let s = talk(&[(5, You("C1038 退回，重寫"))]);
    let got = |since| {
        try_it(&s, send_back(), "C1038 退回，重寫", |a| {
            a.since = since
        })
        .err()
    };
    assert_eq!((got(4), got(5)), (None, Some(No::BeforeThis)));
}

/// 名單連停在哪一關一起認：同一顆在名單外的關卡不收；小修的〔開始〕、合併（關卡與只缺他按那格）、放棄（卡上畫著時）在名單上。
#[test]
fn the_same_button_at_another_gate_is_not_on_the_list() {
    let gate = At::Gate;
    assert!(button("direction_ok", gate(GateKind::ConfirmDirection)).is_some());
    assert!(button("direction_ok", gate(GateKind::ConfirmStart)).is_some());
    assert!(button("direction_change", gate(GateKind::ConfirmStart)).is_some());
    assert!(button("pr_merge", gate(GateKind::Merge)).is_some());
    assert!(button("pr_merge", At::MergeStop).is_some());
    assert!(button("place_drop", At::Card).is_some());
    for (action, at) in [
        ("direction_ok", gate(GateKind::OverSize)),
        ("pr_merge", gate(GateKind::ApprovePlan)),
        ("pr_merge", At::Card),
        ("place_drop", gate(GateKind::ApprovePlan)),
        ("plan_approve", gate(GateKind::Merge)),
        ("pr_return", At::MergeStop),
    ] {
        assert!(button(action, at).is_none(), "{action} {at:?}");
    }
}

/// 三種按法：核准與放棄要票，退回不要；放棄的是放棄那一種。
#[test]
fn approving_and_dropping_need_a_ticket_and_sending_back_does_not() {
    assert!(Kind::Approve.needs_ticket() && Kind::Drop.needs_ticket());
    assert!(!Kind::SendBack.needs_ticket());
    assert_eq!(give_up().kind, Kind::Drop);
    for b in BUTTONS {
        let want = match b.action {
            "place_drop" => Kind::Drop,
            "direction_change" | "mockup_comment" | "plan_return" | "pr_return" => Kind::SendBack,
            _ => Kind::Approve,
        };
        assert_eq!(b.kind, want, "{}", b.action);
    }
    // 放棄沒帶票、帶舊票都不收，跟核准一樣。
    let s = talk(&after_told("不要了，放棄"));
    let got =
        |t: Option<&'static str>| try_it(&s, give_up(), "不要了，放棄", |a| a.ticket = t).err();
    assert_eq!(got(None), Some(No::Changed));
    assert_eq!(got(Some(OLD)), Some(No::Changed));
    assert_eq!(got(Some(NOW)), None);
}

/// 放棄的字：整則要有「放棄」；只拿掉「放棄」前面的「不要了」這類，剩下的帶否定、要晚點、在問或猶豫就不收。
/// 拿掉「要有放棄」「只拿前面的」「看單字」任一道，都有下面的句子會紅。
#[test]
fn dropping_needs_the_word_and_no_not_or_later() {
    for text in [
        "不要了，放棄",
        "不用了，放棄吧",
        "不要做了，放棄吧",
        "不需要了，放棄",
        "T418 整件放棄了",
        "我放棄了",
        "對，放棄",
        "放棄吧",
        "這件放棄",
        "note 寫好了，放棄",
    ] {
        last(give_up(), &after_told(text), None);
    }
    for text in [
        "不要放棄",
        "不行，別放棄",
        "別放棄",
        "不用放棄，我還要",
        "不需要放棄",
        "沒必要放棄",
        "不放棄",
        "我不放棄",
        "不想放棄",
        "放棄不了",
        "沒有要放棄",
        "放棄就不用了",
        "放棄吧，不需要了",
        "先不要，再想想",
        "放棄嗎",
        "要放棄？",
        "等一下再放棄",
        "甭放棄",
        "免了，放棄吧",
        "先不要了",
        "不用了",
        "不用了，我還要",
        "不用了，就這樣",
        "不要了",
        "沒問題，放棄",
        "明天再放棄",
        "晚點放棄",
        "放棄之前先跟我講",
        "放棄以前問我",
        "放棄太可惜了，留著",
        "現在放棄太早",
        "無需放棄",
        "無須放棄",
        "勿放棄",
        "莫放棄",
        "毋須放棄",
        "未必要放棄",
        "没有要放棄",
        "別放棄啦",
        "don't 放棄",
        "No，放棄不行",
        "not 放棄",
        "can't 放棄",
        "won’t 放棄",
        "cannot 放棄",
        "stop，放棄",
        "ＮＯ，放棄",
        "休想放棄",
        "還是放棄吧",
        "如果 CI 一直紅就放棄",
        "要是不過就放棄",
        "放棄還是繼續",
        "放棄或繼續做",
        "測不過的話就放棄",
        "暫緩放棄",
        "稍後放棄",
        "改天放棄",
        "下週放棄",
    ] {
        last(give_up(), &after_told(text), Some(No::Unsure));
    }
}

#[test]
fn a_ticket_changes_with_the_button_the_content_and_the_version() {
    let base = ticket("C1038", 7, "plan_approve", &json!({"plan": "a"}));
    assert!(base.starts_with("C1038-7-") && base.len() == 16, "{base}");
    assert_eq!(
        base,
        ticket("C1038", 7, "plan_approve", &json!({"plan": "a"}))
    );
    for other in [
        ticket("C1038", 8, "plan_approve", &json!({"plan": "a"})),
        ticket("C1038", 7, "direction_ok", &json!({"plan": "a"})),
        ticket("C1038", 7, "plan_approve", &json!({"plan": "b"})),
    ] {
        assert_ne!(base, other);
    }
}

/// 一個暫存的 Claude Code 設定資料夾。
struct Home(PathBuf);

const TALK: &str = "11112222-3333-4444-5555-666677778888";

impl Home {
    fn new(test: &str, lines: &str) -> Home {
        let dir = scratch::make("foreman-ws", &format!("spoken-{test}"));
        for sub in ["projects/-work-demo", "sessions"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let at = dir.join(format!("projects/-work-demo/{TALK}.jsonl"));
        std::fs::write(at, lines).unwrap();
        Home(dir)
    }

    fn scene(&self) -> Scene {
        scene(&self.0, TALK)
    }

    /// 登記一筆：這支測試自己的程式當那段對話的程式。
    fn sign(&self, file: &str, kind: &str, edit: impl FnOnce(&mut Value)) {
        let pid = std::process::id();
        let mut v = json!({
            "sessionId": TALK, "pid": pid, "procStart": proc_start(pid).unwrap(),
            "entrypoint": "claude-vscode", "kind": kind,
        });
        edit(&mut v);
        std::fs::write(self.0.join("sessions").join(file), v.to_string()).unwrap();
    }

    fn front(&self) -> bool {
        self.scene().front(&self.0.join("sessions"), false)
    }
}

const REAL: &str = include_str!("fixtures/talk/editor-tab.jsonl");

/// 真的前台分頁那種格式：他打的、AI 說的、看到的票、排隊的都認得出來。
#[test]
fn a_real_tab_is_read_with_who_did_what_and_when() {
    let home = Home::new("real", REAL);
    let s = home.scene();
    let did: Vec<String> = s.did.iter().map(|d| format!("{:?}", d.what)).collect();
    // 被截短的那次，票只在 AI 看不到的那一欄：不算印過。讀存下來的檔才算，前面有行號也認得。
    assert_eq!(
        did,
        [
            "Ran(\"foreman job takeover C1038\")",
            "Said(\"輸出被截短了，我把整份讀完。\")",
            "Printed(\"C1038-7-aaaaaaaa\")",
            "Said(\"這份計畫把庫存加到搜尋結果。照這份做嗎？\")",
        ]
    );
    assert_eq!(s.talk.typed.len(), 4);
    assert_eq!(s.queued.iter().collect::<Vec<_>>(), ["line-7"]);
    assert!(!s.background);
    let late = s.talk.typed.last().unwrap();
    assert_eq!(late.at - s.at(late), 14_000);
    // 開著別件的檔、只打「可以」：不會被當成寫了別件的編號。
    assert_eq!(
        try_it(&s, approve(), "可以", |_| {}),
        Ok("line-6".to_string())
    );
    // 截短之後沒有把檔讀完就開口：不算講過。
    let cut: Vec<&str> = REAL
        .lines()
        .filter(|l| !l.contains("計畫最後一段"))
        .collect();
    let home = Home::new("cut", &cut.join("\n"));
    assert_eq!(
        try_it(&home.scene(), approve(), "可以", |_| {}),
        Err(No::NotTold)
    );
}

/// AI 講完之後他點了一下（點選題的選項、建議回覆），AI 沒重講就再問，之後打的「好」不是聽完回的第一則：
/// 答的可能是點的那件事（「第三點要改嗎」→ 點「改」→「那我改掉再交？」→「好」），不能拿來核准原本那份。
/// 只跳了題、他沒點，照收。
#[test]
fn a_click_after_hearing_it_makes_a_later_yes_not_the_first_reply() {
    let heard: Vec<&str> = REAL.lines().take(6).collect();
    let line = |v: Value| v.to_string();
    let at = |m: u32| format!("2026-12-31T01:{m:02}:30.000Z");
    let ai = |m: u32, content: Value| {
        line(
            json!({"type": "assistant", "isSidechain": false, "uuid": format!("a{m}"), "timestamp": at(m),
            "message": {"model": "claude-opus-5-6", "role": "assistant", "content": content}}),
        )
    };
    let asked = ai(
        5,
        json!([{"type": "tool_use", "id": "ask-1", "name": "AskUserQuestion",
        "input": {"questions": [{"question": "第三點要改成每天跑嗎", "options": [{"label": "改"}]}]}}]),
    );
    let picked = line(
        json!({"type": "user", "isSidechain": false, "uuid": "p1", "timestamp": at(6),
        "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "ask-1", "content": "改"}]}}),
    );
    let suggested = line(
        json!({"type": "user", "isSidechain": false, "uuid": "p2", "timestamp": at(6),
        "origin": {"kind": "human"}, "promptSource": "suggestion_accepted",
        "message": {"role": "user", "content": [{"type": "text", "text": "第三點改成每天跑"}]}}),
    );
    let again = ai(
        7,
        json!([{"type": "text", "text": "那我把第三點改掉再交？"}]),
    );
    let yes = line(
        json!({"type": "user", "isSidechain": false, "uuid": "u2", "timestamp": at(8),
        "origin": {"kind": "human"}, "promptSource": "sdk",
        "message": {"role": "user", "content": [{"type": "text", "text": "好"}]}}),
    );
    let run = |name: &str, rest: &[&str]| {
        let all: Vec<&str> = heard.iter().copied().chain(rest.iter().copied()).collect();
        let home = Home::new(name, &(all.join("\n") + "\n"));
        try_it(&home.scene(), approve(), "好", |_| {})
    };
    assert_eq!(
        run("picked", &[&asked, &picked, &again, &yes]),
        Err(No::WhichOne)
    );
    assert_eq!(
        run("suggested", &[&suggested, &again, &yes]),
        Err(No::WhichOne)
    );
    assert_eq!(
        run("not-picked", &[&asked, &again, &yes]),
        Ok("u2".to_string())
    );
}

/// 不是 AI 對他說的：小幫手的、連不上時補的錯誤訊息、它自己想的。
#[test]
fn only_the_ai_in_this_tab_speaking_counts() {
    let line = |edit: &dyn Fn(&mut Value)| {
        let mut v = json!({
            "type": "assistant", "timestamp": "2026-12-31T01:05:00.000Z",
            "message": {"role": "assistant", "content": [{"type": "text", "text": "照這份做嗎"}]},
        });
        edit(&mut v);
        let home = Home::new("speaking", &format!("{v}\n"));
        home.scene()
            .did
            .into_iter()
            .map(|d| d.what)
            .collect::<Vec<_>>()
    };
    assert_eq!(line(&|_| {}), [What::Said("照這份做嗎".to_string())]);
    assert_eq!(line(&|v| v["isSidechain"] = json!(true)), []);
    assert_eq!(line(&|v| v["isApiErrorMessage"] = json!(true)), []);
    assert_eq!(line(&|v| v["message"]["model"] = json!("<synthetic>")), []);
    let thinks = json!([{"type": "thinking", "thinking": "C1039 呢"}]);
    assert_eq!(line(&|v| v["message"]["content"] = thinks.clone()), []);
    let asks = json!([{"type": "tool_use", "name": "AskUserQuestion", "input": {"questions": [
        {"question": "C1039 要重試嗎", "options": [{"label": "要"}]}]}}]);
    let got = line(&|v| v["message"]["content"] = asks.clone());
    assert!(
        matches!(&got[..], [What::Asked(t)] if t.contains("C1039 要重試嗎") && t.contains('要'))
    );
    // 小幫手看到的票不算印過：它的工具結果混進主對話的檔時也一樣。
    let printed = |sidechain: bool| {
        let v = json!({"type": "user", "isSidechain": sidechain, "timestamp": "2026-12-31T01:05:00.000Z",
            "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "x",
                "content": "代按票：C1038-7-aaaaaaaa"}]}});
        Home::new("sidechain-ticket", &format!("{v}\n")).scene().did
    };
    assert_eq!(printed(false).len(), 1, "主對話的照算");
    assert_eq!(printed(true), [], "小幫手的");
}

#[test]
fn a_tab_is_one_he_has_open() {
    let home = Home::new("tab", REAL);
    assert!(!home.front(), "沒有登記");
    home.sign("1.json", "interactive", |_| {});
    assert!(home.front());
    assert!(
        !home.scene().front(&home.0.join("sessions"), true),
        "環境像背景對話"
    );
    assert!(
        !home.scene().front(&home.0.join("nowhere"), false),
        "讀不到登記"
    );
    home.sign("2.json", "bg", |_| {});
    assert!(!home.front(), "同一段另有背景的登記");
    std::fs::remove_file(home.0.join("sessions/2.json")).unwrap();
    for (name, edit) in [
        ("別段對話", ("sessionId", json!("other"))),
        ("程式已經結束", ("procStart", json!("1"))),
        ("程式開的", ("entrypoint", json!("sdk-cli"))),
        ("沒寫是哪一種", ("kind", json!(null))),
    ] {
        home.sign("1.json", "interactive", |v| v[edit.0] = edit.1);
        assert!(!home.front(), "{name}");
    }
    // 紀錄裡有一行是背景對話的。
    let bg = Home::new(
        "bg",
        &format!("{REAL}{}\n", json!({"type": "system", "sessionKind": "bg"})),
    );
    bg.sign("1.json", "interactive", |_| {});
    assert!(!bg.front());
}

#[test]
fn a_background_talk_shows_in_the_environment() {
    let env = |name: &'static str, value: &'static str| {
        env_background(&move |n: &str| (n == name).then(|| value.into()))
    };
    assert!(env("CLAUDE_JOB_DIR", "/x") && env("CLAUDE_CODE_SESSION_KIND", "bg"));
    assert!(!env("CLAUDE_CODE_SESSION_KIND", "interactive") && !env("CLAUDECODE", "1"));
}

/// 舊看板那條線結束了沒；讀不出來的當成還沒結束。
#[test]
fn a_line_on_the_old_board_is_open_until_it_is_done() {
    let home = Home::new("board", "");
    let board: &Path = &home.0;
    let put = |id: &str, body: &str| {
        std::fs::create_dir_all(board.join(id)).unwrap();
        std::fs::write(board.join(id).join("item.json"), body).unwrap();
    };
    put("C1", r#"{"id": "C1", "state": "parked"}"#);
    put("C2", r#"{"id": "C2", "state": "done"}"#);
    put("C3", "{壞掉");
    // foreman 發號時佔的位子；搬進封存的。
    std::fs::create_dir_all(board.join("C4")).unwrap();
    std::fs::create_dir_all(board.join("archive/C5")).unwrap();
    let got: Vec<bool> = (1..=6)
        .map(|n| still_open(board, &format!("C{n}")))
        .collect();
    assert_eq!(got, [true, false, true, false, false, false]);
    assert!(still_open(&board.join("nowhere"), "C6"), "整個看板讀不到");
}
