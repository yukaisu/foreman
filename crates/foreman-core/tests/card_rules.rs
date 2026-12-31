//! 看板上一張卡的規則（`card`）：說明卡的字數與必填、放哪一欄、過期的字還給不給看。
//!
//! 邊界：拿 repo 裡四張正式的步驟表，狀態是手填的（停在哪一格、為什麼停），不經資料檔。
//! 保護不到：AI 真的交得出來、退回改說明那一輪：這兩樣還沒做。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::card::{Card, FIELDS, check, column, fresh, shown, type_for};
use foreman_core::decide::{Job, Status, Why, new_job};
use foreman_core::table::{FactSource, FactType, Table, Value, parse};
use std::collections::BTreeMap;

fn real(name: &str) -> Table {
    let path = format!("{}/../../tables/{name}.toml", env!("CARGO_MANIFEST_DIR"));
    parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn step(t: &Table, id: &str) -> usize {
    let at = t.steps.iter().position(|s| s.id == id);
    at.unwrap_or_else(|| panic!("{} 沒有 {id}", t.name))
}

fn job(t: &Table, status: Status) -> Job {
    let given: BTreeMap<String, Value> = (t.facts.iter())
        .filter(|(_, f)| f.source == FactSource::Given)
        .map(|(name, f)| {
            let value = match f.ty {
                FactType::Bool => Value::Bool(true),
                FactType::Int => Value::Int(1),
                FactType::String => Value::Str("low".to_string()),
            };
            (name.clone(), value)
        })
        .collect();
    Job {
        status,
        ..new_job(t, given).unwrap()
    }
}

fn running(t: &Table, id: &str) -> Job {
    let step = step(t, id);
    job(t, Status::Running { step, run: 9 })
}

fn stopped(t: &Table, id: &str, why: Why) -> Job {
    let step = step(t, id);
    job(t, Status::WaitingYou { step, run: 9, why })
}

/// 五列都寫好、合格的一張。
fn good() -> Card {
    let text = |s: &str| Some(s.to_string());
    Card {
        name: text("室內定位｜技術選型"),
        change: text("選出門市內定位的做法，讓顧客能被帶到書櫃"),
        origin: text("要確認 Beacon 能否把顧客帶到書櫃，先在辦公室比較三種算法的誤差。"),
        progress: text("合格標準已定：八成的測試點誤差在 3 公尺內。"),
        stuck: text("測試點數尚未決定，點數太少時合格與否可能改變。"),
        todo: text("辦公室量測要設幾個測試點？"),
        after: text("AI 依你選的點數安排量測，日後仍可補錄。"),
        ..Card::default()
    }
}

fn with(key: &str, value: Option<String>) -> Card {
    let mut raw = serde_json::to_value(good()).unwrap();
    raw[key] = serde_json::to_value(value).unwrap();
    serde_json::from_value(raw).unwrap()
}

fn bad(card: &Card, asks: bool) -> Vec<&'static str> {
    check(card, asks, &[]).into_iter().map(|(k, _)| k).collect()
}

/// 每一格剛好上限過、多一字不過；一個中文字算一個。
#[test]
fn each_field_allows_exactly_its_limit() {
    assert_eq!(bad(&good(), true), Vec::<&str>::new());
    let limits = [16, 30, 80, 80, 80, 24, 60, 60];
    for ((key, _, max), limit) in FIELDS.iter().zip(limits) {
        assert_eq!(*max, limit, "{key}");
        let fill = |n: usize| match *key {
            "name" => format!("前｜{}", "字".repeat(n - 2)),
            _ => "字".repeat(n),
        };
        assert_eq!(bad(&with(key, Some(fill(limit))), true), Vec::<&str>::new());
        let over = with(key, Some(fill(limit + 1)));
        assert_eq!(bad(&over, true), [*key]);
        let why = &check(&over, true, &[])[0].1;
        let want = format!("{} 字，上限 {limit}", limit + 1);
        assert!(why.contains(&want), "{why}");
        // 備註以外都要寫。
        let none: &[&str] = if *key == "note" { &[] } else { &[*key] };
        assert_eq!(bad(&with(key, None), true), none);
    }
}

#[test]
fn a_name_needs_one_bar_and_words_on_both_sides() {
    for name in ["室內定位技術選型", "｜選型", "定位｜ ", "定｜位｜選型"] {
        assert_eq!(
            bad(&with("name", Some(name.into())), true),
            ["name"],
            "{name}"
        );
    }
    assert_eq!(bad(&with("after", Some("一\n二".into())), true), ["after"]);
    for text in [
        "前\u{200b}",
        "前\u{2028}後",
        "前\u{2066}後",
        "\u{200d}",
        "\u{ad}",
        "\u{3164}",
        "\u{2800}",
    ] {
        assert_eq!(bad(&with("after", Some(text.into())), true), ["after"]);
    }
    // 接成一個表情符號用的那個字不算看不見的字。
    let family = with("after", Some("👨\u{200d}👩 都看得到".into()));
    assert_eq!(bad(&family, true), Vec::<&str>::new());
    let card = with("after", Some("重跑也冪等".into()));
    let why = check(&card, true, &["冪等".to_string()]);
    assert_eq!(why.len(), 1);
    assert!(why[0].1.contains("「冪等」"), "{why:?}");
}

/// 接著往下走的格子：多寫的「卡在哪裡」「你要做的」拿掉，不退回；沒寫也不缺。
#[test]
fn a_step_that_goes_on_drops_what_it_should_not_say() {
    let card = good().tidy(false, None);
    assert_eq!((&card.stuck, &card.todo), (&None, &None));
    assert_eq!(bad(&card, false), Vec::<&str>::new());
    assert_eq!(bad(&card, true), ["stuck", "todo"]);
}

/// 沒寫的只有名稱、改變、起因拿上一張補；進度與備註不補，免得舊的一直留著。
#[test]
fn only_what_stays_true_is_carried_over() {
    let before = Card {
        note: Some("舊備註".into()),
        ..good()
    };
    let new = Card {
        change: Some("  ".into()),
        progress: Some(" 新進度 ".into()),
        ..Card::default()
    };
    let card = new.tidy(true, Some(&before));
    assert_eq!(card.name, before.name);
    assert_eq!(card.change, before.change);
    assert_eq!(card.progress.as_deref(), Some("新進度"));
    assert_eq!((card.after.as_ref(), card.note.as_ref()), (None, None));

    // 還是不合格：壞的清空，名稱有上一張的就用它，其他留空。
    let long = Card {
        name: Some("沒有分隔".into()),
        after: Some("字".repeat(61)),
        ..good()
    };
    let kept = long.clone().keep_good(Some(&before), true, &[]);
    assert_eq!(kept.name, before.name);
    assert_eq!(kept.after, None);
    assert_eq!(kept.progress, long.progress);
    assert!(kept.incomplete);
    // 上一張的名稱自己就不合格：不拿來補。
    let kept = Card::default().keep_good(Some(&long), true, &[]);
    assert_eq!((kept.name, kept.change), (None, long.change));
    // 改過的那份蓋上去，沒重寫（只有空白也算）的留原本的。
    let patched = good().patched(
        Card {
            origin: Some("  ".into()),
            after: Some("新的".into()),
            ..Card::default()
        },
        true,
    );
    assert_eq!(patched.after.as_deref(), Some("新的"));
    assert_eq!(patched.origin, good().origin);
    // 接著往下走的格子，改的時候多寫的一樣拿掉。
    let goes_on = good().tidy(false, None).patched(good(), false);
    assert_eq!((goes_on.stuck, goes_on.todo), (None, None));
}

#[test]
fn a_fix_never_sits_in_the_goal_column() {
    for name in ["code-change", "small-fix"] {
        let t = real(name);
        for s in &t.steps {
            let at = |ty| column(&t, &running(&t, &s.id), Some(ty), false).unwrap();
            let written = s.column.as_deref().unwrap();
            assert_eq!(at("feature"), (written, false), "{name} {}", s.id);
            let want = if written == "goal" { "answer" } else { written };
            assert_eq!(at("fix"), (want, false), "{name} {}", s.id);
        }
    }
    let t = real("code-change");
    // 還沒開始看第一格；結束了沒有欄。
    let col = |status| column(&t, &job(&t, status), Some("feature"), true);
    assert_eq!(col(Status::Pending), Some(("goal", false)));
    assert_eq!(col(Status::Halted { step: 6 }), Some(("answer", false)));
    assert_eq!(col(Status::Done), None);
    assert_eq!(col(Status::Cancelled), None);
}

/// 沒指定類型：改程式的表看標題開頭，看不出來、或不是改程式的表照步驟表。指定的永遠優先。
#[test]
fn the_title_says_which_kind_only_for_code() {
    for (title, small, change) in [
        ("docs(review): 拿怪輸入試一次", "document", "document"),
        ("docs（範圍）！：少一句", "document", "document"),
        ("docs(審查（小修）): 少一句", "document", "document"),
        ("docs: 改說明", "document", "document"),
        ("feat(web)!: 多一顆按鈕", "feature", "feature"),
        ("feat：多一顆按鈕", "feature", "feature"),
        ("fix(cli): 只印那一個", "fix", "fix"),
        ("chore(ci): 換一版", "fix", "feature"),
        ("ci: 少跑一次", "fix", "feature"),
        ("一次清掉 3 件小事", "fix", "feature"),
        ("feature 這個字不算開頭", "fix", "feature"),
        ("docs 沒有冒號", "fix", "feature"),
        ("feat(沒關: 括號", "fix", "feature"),
    ] {
        let of = |name: &str| real(name).work_type.unwrap();
        assert_eq!(
            type_for(None, title, Some(&of("small-fix"))),
            Some(small),
            "{title}"
        );
        assert_eq!(
            type_for(None, title, Some(&of("code-change"))),
            Some(change),
            "{title}"
        );
        assert_eq!(
            type_for(Some("measure"), title, Some("fix")),
            Some("measure")
        );
        assert_eq!(
            type_for(None, title, Some("topic")),
            Some("topic"),
            "{title}"
        );
        assert_eq!(type_for(None, title, None), None, "{title}");
    }
    // `docs`、`feat` 開頭的小修，開工前那幾步放「定目標」；`fix` 開頭的改程式放「找答案」。
    for (name, title, want) in [
        ("small-fix", "docs: 改說明", "goal"),
        ("small-fix", "feat: 多一顆按鈕", "goal"),
        ("small-fix", "改錯字", "answer"),
        ("code-change", "fix: 算錯", "answer"),
        ("code-change", "改版", "goal"),
    ] {
        let t = real(name);
        let ty = type_for(None, title, t.work_type.as_deref());
        let at = column(&t, &job(&t, Status::Pending), ty, true);
        assert_eq!(at, Some((want, false)), "{name} {title}");
    }
}

/// 以前開的工作（表上沒寫欄）照進度段估。新首頁那邊沒拿到資料時也照這張估，那邊的測試寫死同一張。
#[test]
fn old_tables_are_guessed_from_the_progress_part() {
    let one = |progress: &str| {
        let text = format!(
            "format = 2\nname = \"t\"\ntitle = \"x\"\n[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"a.md\"\n{progress}"
        );
        parse(&text).unwrap()
    };
    for (part, want) in [
        ("plan", "goal"),
        ("approve", "answer"),
        ("implement", "make"),
        ("review", "result"),
        ("merge", "result"),
        ("research", "answer"),
        ("first_take", "answer"),
        ("conclude", "answer"),
    ] {
        let t = one(&format!("progress = \"{part}\"\n"));
        for not_begun in [true, false] {
            let got = column(&t, &running(&t, "a"), None, not_begun);
            assert_eq!(got, Some((want, true)), "{part}");
        }
    }
    let t = one("");
    let at = |not_begun| column(&t, &running(&t, "a"), None, not_begun);
    assert_eq!(at(true), Some(("goal", true)));
    assert_eq!(at(false), Some(("make", true)));
}

/// 四張正式的表：（哪張, 誰寫的卡, 現在在哪格, 寫卡之後有沒有關卡核准過, 「目前進度」那幾格還算不算數）。
#[test]
fn words_about_now_go_stale_when_the_job_moves_on() {
    let rows = [
        // 核准過就過期，還沒核准、在關卡前面查用詞的時候算數。
        (
            "code-change",
            "confirm",
            "check-direction-words",
            false,
            true,
        ),
        ("code-change", "confirm", "confirm-ok", false, true),
        ("code-change", "confirm", "plan", true, false),
        ("code-change", "mockup", "approve-mockup", false, true),
        ("code-change", "mockup", "plan", true, false),
        ("code-change", "plan", "plan-review", false, true),
        ("code-change", "plan-review", "approve-plan", false, true),
        ("code-change", "plan-review", "open-branch", true, false),
        // 風險低的跳過核准計畫，沒有「核准過」這筆紀錄：靠「不超過第一個關卡」。
        ("code-change", "plan-review", "open-branch", false, false),
        ("code-change", "plan-review", "implement", false, false),
        ("code-change", "implement", "checks", false, true),
        ("code-change", "implement", "push", true, true),
        ("code-change", "code-review", "wait-ci", false, true),
        ("code-change", "code-review", "approve-merge", false, true),
        // 審程式退回實作、審計畫退回重寫、退回同一格重做。
        ("code-change", "code-review", "implement", false, false),
        ("code-change", "plan-review", "plan", false, false),
        ("code-change", "confirm", "confirm", false, false),
        // 合併沒過退回等檢查：位置又落在審程式與合併之間，靠「之後核准過」。
        ("code-change", "code-review", "wait-ci", true, false),
        ("code-change", "code-review", "approve-merge", true, false),
        ("code-change", "code-review", "merge", true, false),
        ("code-change", "handoff", "wrap-up", false, true),
        ("small-fix", "brief", "start-ok", false, true),
        ("small-fix", "brief", "mockup", true, false),
        ("small-fix", "mockup", "mockup-ok", false, true),
        ("small-fix", "mockup", "implement", true, false),
        ("small-fix", "implement", "over-size", false, true),
        ("small-fix", "code-review", "approve-merge", false, true),
        ("small-fix", "code-review", "implement", false, false),
        ("small-fix", "code-review", "wait-ci", true, false),
        ("topic", "talk", "look", false, true),
        ("topic", "talk", "talk", false, false),
        ("topic", "talk", "conclude", true, false),
        ("topic", "conclude", "conclusion-ok", false, true),
        ("topic", "conclude", "wrap-up", false, false),
        ("report", "do", "look", false, true),
        ("report", "do", "do", false, false),
        ("report", "do", "conclude", true, false),
        ("report", "conclude", "conclusion-ok", false, true),
        ("report", "conclude", "wrap-up", false, false),
    ];
    for (name, wrote, now, approved, want) in rows {
        let t = real(name);
        let card = Card {
            step: Some(wrote.to_string()),
            ..good()
        };
        let got = fresh(&t, &running(&t, now), &card, approved);
        assert_eq!(
            got, want,
            "{name}：{wrote} 寫的，現在在 {now}，核准過 {approved}"
        );
        let seen = shown(Some(&t), &running(&t, now), card, approved);
        assert_eq!(seen.progress.is_some(), want, "{name} {wrote} {now}");
        assert_eq!(seen.after.is_some(), want, "{name} {wrote} {now}");
        // 名稱、改變、起因一直都在；AI 在跑時沒有要你做的。
        assert_eq!((seen.name, seen.origin), (good().name, good().origin));
        assert_eq!(
            (seen.stuck, seen.todo),
            (None, None),
            "{name} {wrote} {now}"
        );
    }
    // 沒寫是哪一格寫的、換了表找不到那一格：當過期。
    let t = real("topic");
    assert!(!fresh(&t, &running(&t, "look"), &good(), false));
    // 結束的只剩不會過期的。
    let card = Card {
        step: Some("conclude".into()),
        ..good()
    };
    let done = shown(None, &job(&t, Status::Done), card, true);
    assert_eq!((done.name, done.progress), (good().name, None));
}

/// 「卡在哪裡」「你要做的」只有真的停在關卡等使用者才給：出錯停下、AI 在跑都不給。
#[test]
fn what_to_do_only_shows_at_the_gate() {
    let t = real("code-change");
    let card = Card {
        step: Some("code-review".into()),
        ..good()
    };
    let at = |job: Job| shown(Some(&t), &job, card.clone(), false);
    let gate = at(stopped(&t, "approve-merge", Why::Gate));
    assert_eq!((gate.stuck, gate.todo), (good().stuck, good().todo));
    let reason = "檢查沒跑完".to_string();
    let broken = at(stopped(
        &t,
        "wait-ci",
        Why::Broken {
            reason,
            doubt: None,
        },
    ));
    assert_eq!((broken.stuck, broken.todo), (None, None));
    assert_eq!(broken.progress, good().progress);
}

/// 統籌工作（新面板的子專案）的卡要使用者處理時才出現，放「看結果」；還沒開始的也是。
#[test]
fn a_lead_sits_under_results() {
    let lead = real("lead");
    let waiting = Status::WaitingChildren {
        step: 0,
        run: 1,
        open: true,
    };
    for (status, not_begun) in [(waiting, false), (Status::Pending, true)] {
        let got = column(&lead, &job(&lead, status), None, not_begun);
        assert_eq!(got, Some(("result", true)));
    }
}
