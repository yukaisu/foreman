//! `foreman job takeover`：編輯器裡的 AI 接手一件工作時讀的那一份。
//!
//! 說明與指令是寫給 AI 照做的，所以拿每一種狀態的工作各印一份，裡面每一道指令都在資料檔的副本上真的跑。
//! 邊界：資料檔、指令是真的；沒有工人、沒有控制程式。保護不到：AI 照著談得順不順。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_common;
mod web_store;

use foreman::store::said::SaidLeftover;
use foreman::store::{Actor, By, Move, Project, SettledGo, SettledLine, SettledWrite, Shelf};
use foreman_core::decide::{Event, Status, Why};
use std::path::Path;
use std::process::Command;
use web_common::{repo, section, table, ticked};
use web_store::{World, left};

const EXE: &str = env!("CARGO_BIN_EXE_foreman");
const END: &str = "（接手內容到這裡結束）";

fn takeover(db: &Path, job: &str) -> (Option<i32>, String) {
    let out = Command::new(EXE)
        .args(["job", "takeover", job, "--db"])
        .arg(db)
        .output()
        .unwrap();
    let all = [out.stdout, out.stderr].concat();
    (out.status.code(), String::from_utf8(all).unwrap())
}

/// 兩個標題中間那一段。
fn part<'a>(said: &'a str, title: &str) -> &'a str {
    let from = said.split_once(&format!("\n## {title}\n"));
    let rest = from.map_or("", |(_, rest)| rest);
    rest.split("\n## ").next().unwrap()
}

/// 每一種狀態的工作都接得了手：第一行認得出是哪件、最後一行是固定的結尾；說明裡的指令真的跑得動，工作一個字都沒變。
#[test]
fn every_kind_of_job_can_be_taken_over() {
    let w = World::full("takeover-full");
    let before = dump(&w);
    let copies = w.dir.join("copies");
    std::fs::create_dir_all(&copies).unwrap();
    let readme = std::fs::read_to_string(repo().join("README.md")).unwrap();
    let who = table(
        &section(&readme, "### 誰下的指令收不收"),
        "| 指令 | 你本人 | 編輯器裡的 AI | 工作裡的 AI |",
    );
    let editor_may = |name: &str| {
        let row = |r: &&Vec<String>| ticked(&r[0]).iter().any(|c| c == name);
        who.rows.iter().find(row).map(|r| r[2] == "收")
    };
    let (mut subs, mut bad) = (std::collections::BTreeSet::new(), 0);
    for (key, id) in &w.ids {
        let (code, said) = takeover(&w.db, &id.to_string());
        let first = said.lines().next().unwrap();
        assert!(
            first.starts_with(&format!("接手工作 {id}「")),
            "{key}：{first}"
        );
        assert_eq!(said.lines().last(), Some(END), "{key}：{said}");
        assert!(!said.contains(['{', '\u{1b}']), "{key} 有沒代入的：{said}");
        if first.contains("讀不出來") {
            assert_eq!(code, Some(1), "{key}：{said}");
            bad += 1;
            continue;
        }
        assert_eq!(code, Some(0), "{key}：{said}");
        for (n, c) in said.split('`').skip(1).step_by(2).enumerate() {
            if !c.starts_with(EXE) {
                continue;
            }
            // 代按要使用者在前台分頁親口說過，這裡跑不成；收不收、核對哪幾件見 `readme_who.rs`、`spoken_press.rs`。
            if c.contains(" press ") {
                continue;
            }
            let copy = copies.join(format!("{id}-{n}.db"));
            w.exec_copy(&copy);
            let list = w.dir.join("list.txt");
            // 分類那行的檔要引他真的說過的話：在副本上補一句。
            let sorts = c.contains(" said ") && c.contains("--file");
            let text = match sorts {
                true => "- 「這一句先寫在面板上」→ 還在談：排序\n",
                false => "看得到庫存\n",
            };
            std::fs::write(&list, text).unwrap();
            if sorts {
                let conn = rusqlite::Connection::open(&copy).unwrap();
                let sql = "INSERT INTO chat (job_id, who, text, at) VALUES (?1, 'you', '這一句先寫在面板上', 1)";
                conn.execute(sql, [id]).unwrap();
            }
            let c = c
                .replace(w.db.to_str().unwrap(), copy.to_str().unwrap())
                .replace("<檔>", list.to_str().unwrap())
                .replace("<編號>", &id.to_string())
                .replace("<值>", "true");
            let out = Command::new("sh")
                .args(["-c", &c])
                .env("FOREMAN_TEST_AS", "editor")
                .env_remove("CLAUDE_CODE_SESSION_ID")
                .output()
                .unwrap();
            assert!(out.status.success(), "{key} 跑不成：{c}\n{out:?}");
            let sub = c.split(copy.to_str().unwrap()).nth(1).unwrap().trim();
            let sub = sub.split(' ').next().unwrap().to_string();
            let mut name = format!("job {sub}");
            for flag in ["--set", "--send-back", "--file"] {
                if c.contains(flag) {
                    name = format!("{name} {flag}");
                }
            }
            let reads = ["show", "takeover", "blocks"].contains(&sub.as_str())
                || ["job said", "job settled"].contains(&name.as_str());
            assert_eq!(editor_may(&name), (!reads).then_some(true), "{key}：{name}");
            subs.insert(sub);
        }
    }
    assert!(bad > 0, "沒有讀不出來的樣本");
    for want in [
        "show",
        "retry",
        "start",
        "give",
        "criteria",
        "takeover",
        "edit",
        "conclusion-seen",
        "said",
        "settled",
    ] {
        assert!(subs.contains(want), "說明裡沒有 job {want}：{subs:?}");
    }
    assert_eq!(before, dump(&w), "接手只讀");
}

/// 登記一個專案。
fn register(w: &World, name: &str) {
    let p = Project {
        name: name.to_string(),
        path: format!("/home/me/work/{name}"),
        remote: None,
        branch: "main".to_string(),
        checks: None,
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
        pick: None,
    };
    w.h.set_project(p, By::Cli).unwrap();
}

/// 停在看結論的：整份結論與列了、劃掉了哪些剩下的事排在最前面，照印的那行記下看過之後，才叫他按〔收掉〕。
/// 移到「暫停」的照印結論，不教怎麼記；看 AI 回覆那關先講之後會再停一次。
#[test]
fn the_conclusion_is_shown_before_it_is_closed() {
    let mut w = World::empty("takeover-conclusion");
    let job = w.open("a", "搜尋要不要換引擎", web_store::TOPIC_SEEN, true);
    w.give(job, "take", "先不要換", vec![]);
    let said = |w: &World| takeover(&w.db, &job.to_string()).1;
    let how = |said: &str| part(said, "怎麼帶使用者談").to_string();
    let next = how(&said(&w));
    assert!(
        next.contains("他按〔可以〕之後") && next.contains("再停下，等他看過才收掉"),
        "{next}"
    );
    // 還照舊步驟表走的，寫完結論就直接收掉：不能說會再停。
    let old = w.open("old", "舊的那種討論", TOPIC, true);
    w.give(old, "take", "先不要換", vec![]);
    let next = how(&takeover(&w.db, &old.to_string()).1);
    assert!(
        next.contains("〔談完了〕") && !next.contains("再停下"),
        "{next}"
    );
    w.approve(job);
    let first = vec![left("第一版列的", "you", "寄一封信")];
    w.give(job, "handoff", "第一版。", first);
    let run = w.run(job);
    let reason = "寫白話一點".to_string();
    let web = Actor::Web {
        seen: store_common::readable(w.reader.job(job).unwrap().unwrap())
            .row
            .version,
    };
    w.event(job, Event::Reject { run, note: reason }, web);
    register(&w, "foreman");
    let gone = SaidLeftover {
        drop_as: Some("stale".to_string()),
        kind_why: "上週已經換掉了".to_string(),
        ..left("清掉舊的索引", "drop", "不用做")
    };
    let taken = SaidLeftover {
        drop_as: Some("taken".to_string()),
        by_job: Some(old),
        kind_why: "那件會一起改掉".to_string(),
        ..left("換掉舊的寫法", "drop", "不用做")
    };
    let list = vec![
        left("通知倉庫", "you", "寄一封信"),
        left("排序改快", "ai", "改排序那段"),
        gone,
        taken,
    ];
    w.give(job, "handoff", "先不換引擎。\n慢的是排序那段。", list);

    let all = said(&w);
    let titles: Vec<&str> = all.lines().filter(|l| l.starts_with("## ")).collect();
    assert_eq!(
        titles[..5],
        [
            "## 上次談到哪",
            "## 怎麼帶使用者談",
            "## 結論全文（第 2 版）",
            "## 這份結論列的剩下的事",
            "## 這件工作"
        ]
    );
    let text = part(&all, "結論全文（第 2 版）");
    assert_eq!(text.trim_end(), "  先不換引擎。\n  慢的是排序那段。");
    // 退回前那一版列的不算。
    assert_eq!(
        part(&all, "這份結論列的剩下的事").trim_end(),
        "- 通知倉庫（收掉之後等他決定）\n- 排序改快（收掉之後程式會交給 AI 做）\n- 清掉舊的索引（AI 劃掉了：上週已經換掉了）\n\
         - 換掉舊的寫法（AI 劃掉了，說工作 2「舊的那種討論」在做：那件會一起改掉）"
    );
    let guide = how(&all);
    let order = [
        "整份給他看",
        "問他可不可以",
        "他說可以，才跑",
        "請他本人去按",
        "按〔退回重寫〕貼上",
        "他沒開口說可以，不要跑",
    ];
    let at: Vec<_> = order.iter().map(|s| guide.find(s)).collect();
    assert!(at.iter().all(Option::is_some) && at.is_sorted(), "{guide}");
    assert!(!guide.contains("給他看過了"), "{guide}");

    let find = |guide: &str| -> Option<String> {
        let c = guide.split('`').find(|c| c.contains(" conclusion-seen "));
        c.map(|c| c.replace("<他的原話>", "可以，就這樣"))
    };
    // 這個測試握著資料檔的鎖：在副本上記。
    let copy = w.dir.join("copy.db");
    w.exec_copy(&copy);
    let line = find(&guide).unwrap();
    let line = line.replace(w.db.to_str().unwrap(), copy.to_str().unwrap());
    let out = Command::new("sh")
        .args(["-c", &line])
        .env("FOREMAN_TEST_AS", "editor")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let guide = how(&takeover(&copy, &job.to_string()).1);
    assert!(
        guide.contains("記的是「可以，就這樣」：請他在面板按〔收掉〕"),
        "{guide}"
    );
    let kept = "SELECT said FROM conclusion_seen WHERE job_id = ?1 AND run = \
                (SELECT max(run) FROM texts WHERE job_id = ?1 AND kind = 'handoff')";
    let copy = rusqlite::Connection::open(&copy).unwrap();
    let kept: String = copy.query_row(kept, [job], |r| r.get(0)).unwrap();
    assert_eq!(kept, "可以，就這樣");

    w.shelve(job, Shelf::Paused);
    let all = said(&w);
    let guide = how(&all);
    assert!(
        guide.contains("先請他按〔繼續〕再按〔開始〕") && find(&guide).is_none(),
        "{guide}"
    );
    assert!(
        all.contains("## 結論全文（第 2 版）\n  先不換引擎。"),
        "{all}"
    );
    assert!(all.contains("\n- 通知倉庫（"), "{all}");
}

/// 討論交了看法（一句結論加題）：接手印「AI 問使用者的題」那段，結論、每題每個選項、選了會怎樣、哪個是 AI 建議都在，
/// 寫明面板沒先點好、沒親口回的不算同意；這一版 0 題寫沒有要他決定的；沒交看法的（換版前開的討論）不印那段。
/// 拿掉 `takeover.rs` 印這段那行，這支紅。
#[test]
fn the_questions_the_ai_asked_are_shown_with_every_option() {
    let mut w = World::empty("takeover-opinion");
    let title = "AI 問使用者的題（他沒親口回的不算同意）";
    let job = w.open("a", "搜尋要不要換引擎", web_store::TOPIC_SEEN, true);
    let opinion = serde_json::json!({
        "conclusion": "先不換引擎，補錯字容錯",
        "questions": [{"text": "打錯字也找得到，要不要做？", "options": [
            {"key": "yes", "text": "要，先做書名", "outcome": "開一件工作，先在一家門市試", "recommended": true},
            {"key": "no", "text": "先不做", "outcome": "記下來，有人反應再翻出來", "recommended": false},
        ]}],
    });
    let body = opinion.to_string();
    w.give_texts(
        job,
        &[("take", "全文：先不要換"), ("opinion", &body)],
        vec![],
    );
    let said = takeover(&w.db, &job.to_string()).1;
    let got = part(&said, title);
    for want in [
        "結論：先不換引擎，補錯字容錯",
        "1. 打錯字也找得到，要不要做？",
        "   - 要，先做書名（AI 建議）：開一件工作，先在一家門市試",
        "   - 先不做：記下來，有人反應再翻出來",
        "他沒親口回的不要寫成照建議定了",
    ] {
        assert!(got.contains(want), "少了「{want}」：{said}");
    }
    assert!(
        said.find(title) < said.find("## AI 的看法全文"),
        "題要在全文前面：{said}"
    );

    let none = w.open("b", "要不要換字型", web_store::TOPIC_SEEN, true);
    let empty = serde_json::json!({"conclusion": "不用換", "questions": []}).to_string();
    w.give_texts(none, &[("take", "全文"), ("opinion", &empty)], vec![]);
    let got = takeover(&w.db, &none.to_string()).1;
    assert!(
        part(&got, title).contains("這一版沒有要他決定的題。"),
        "{got}"
    );

    let old = w.open("c", "換版前開的討論", web_store::TOPIC_SEEN, true);
    w.give(old, "take", "只有全文", vec![]);
    let got = takeover(&w.db, &old.to_string()).1;
    assert!(!got.contains(title), "沒交看法不該印那段：{got}");
}

/// 專案開不了小修的（沒登記、沒登記檢查腳本），不能跟他說收掉之後會交給 AI 做，要寫放在哪、還缺什麼；補好之後才那樣說。
/// 寫明要改別的專案的看那個專案。他自己登記不用做的，不說是 AI 劃掉的。
#[test]
fn it_only_promises_the_ai_will_do_what_can_be_opened() {
    let mut w = World::empty("takeover-unready");
    let small = "format = 17\nname = \"small-fix\"\ntitle = \"小修\"\n\n[[step]]\nid = \"open\"\nkind = \"program\"\naction = \"open-workspace\"\n";
    w.publish(store_common::snapshot_of(small, "做一件事"));
    register(&w, "shop");
    store_common::mark_checked(&w.db, "shop");
    let edit = |j: &mut foreman::store::NewJob| j.project = "tower".to_string();
    let job = w.open_with("a", "選哪個引擎", web_store::TOPIC_SEEN, true, edit);
    w.give(job, "take", "先不要換", vec![]);
    w.approve(job);
    let there = SaidLeftover {
        other_project: Some("shop".to_string()),
        ..left("店面的字", "ai", "改字")
    };
    let wait = SaidLeftover {
        look_on: Some("2030-01-02".to_string()),
        ..left("過年再看", "later", "再量一次")
    };
    let lost = SaidLeftover {
        drop_as: Some("taken".to_string()),
        by_job: Some(9999),
        ..left("查不到的", "drop", "不用做")
    };
    let list = vec![left("排序改快", "ai", "改排序"), wait, there, lost];
    w.give(job, "handoff", "先不換引擎。", list);
    let listed = |w: &World| {
        let all = takeover(&w.db, &job.to_string()).1;
        let part = part(&all, "這份結論列的剩下的事").trim_end();
        part.lines().map(str::to_string).collect::<Vec<_>>()
    };
    let shop = "- 店面的字（收掉之後程式會交給 AI 做）";
    let yours = "- 查不到的（收掉之後等他決定）";
    let stays = "收掉之後留在這件的收尾，還不會開工：";
    let why = "沒有登記叫 tower 的專案";
    let want = [
        &format!("- 排序改快（{stays}{why}）"),
        &format!("- 過年再看（{stays}{why}）"),
        shop,
        yours,
    ];
    assert_eq!(listed(&w), want);

    register(&w, "tower");
    let why = "專案 tower 沒登記檢查腳本，開不了改程式的工作（討論、量測這類照樣開得了）";
    let want = [
        &format!("- 排序改快（收掉之後先記進小事清單，還不會開工：{why}）"),
        &format!("- 過年再看（{stays}{why}）"),
        shop,
        yours,
    ];
    assert_eq!(listed(&w), want);

    store_common::mark_checked(&w.db, "tower");
    let rows = w.reader.leftovers(job).unwrap();
    let settle = foreman::store::SettleAct {
        item: rows.iter().find(|l| l.what == "查不到的").unwrap().id,
        how: foreman::store::SettleHow::Dropped {
            why: foreman::store::Words::new("使用者說不用了").unwrap(),
        },
        said: None,
        by: By::Cli,
    };
    w.h.settle(settle).unwrap();
    let want = [
        "- 排序改快（收掉之後程式會交給 AI 做）",
        "- 過年再看（收掉之後等時候到了，程式會交給 AI 做）",
        shop,
        "- 查不到的（登記成不用做了：使用者說不用了）",
    ];
    assert_eq!(listed(&w), want);

    // 要改的那個專案存完之後才變成開不了的：收掉後交給他，不進清單。
    w.exec(
        "UPDATE projects SET check_state = NULL, check_found = NULL, check_at = NULL WHERE name = 'shop'",
        [],
    );
    let shop = "- 店面的字（收掉之後等他決定：專案 shop 沒登記檢查腳本，";
    assert!(listed(&w)[2].starts_with(shop), "{:?}", listed(&w));

    // 他另外開成一件工作的，寫是哪件。
    let other = w.open("b", "量排序", TOPIC, true);
    let settle = foreman::store::SettleAct {
        item: rows.iter().find(|l| l.what == "過年再看").unwrap().id,
        how: foreman::store::SettleHow::Job { id: other },
        said: None,
        by: By::Cli,
    };
    w.h.settle(settle).unwrap();
    assert_eq!(listed(&w)[1], "- 過年再看（登記成工作 2「量排序」了）");
}

/// 停在關卡的印得出那份全文：計畫那關有計畫與審查、合併那關有審查結論，與使用者要按的那幾顆。
#[test]
fn a_gate_shows_what_the_user_is_asked_to_look_at() {
    let w = World::full("takeover-gates");
    let said = |key: &str| takeover(&w.db, &w.ids[key].to_string()).1;
    let plan = said("approve_plan");
    assert!(part(&plan, "計畫全文").contains("- 只做 CSV"), "{plan}");
    let items = part(&plan, "怎樣算做完");
    assert!(
        items.contains("草稿，還沒核准") && items.contains("2. 中文不會變亂碼"),
        "{plan}"
    );
    let how = part(&plan, "怎麼帶使用者談");
    assert!(how.contains("同意按〔核准〕，要改按〔退回重寫〕"), "{how}");
    let merge = said("merge");
    let review = part(&merge, "最近一次審查與檢查");
    assert!(review.contains("審了一輪，沒有剩下的問題。"), "{merge}");
    assert!(
        part(&merge, "怎麼帶使用者談").contains("同意按〔合併〕，要改按〔退回去修〕"),
        "{merge}"
    );
    // AI 讀過、沒有人分過類的：先教分好，那顆這時叫另一個名字。
    w.you_said(w.ids["merge"], "沒貨的排在後面好不好");
    w.all_heard(w.ids["merge"]);
    let how = part(&said("merge"), "怎麼帶使用者談").to_string();
    assert!(
        how.contains("叫〔這幾句看過了，合併〕。同意按〔合併〕，要改按〔退回去修〕"),
        "{how}"
    );
}

/// 他說目標改了：還沒結束的每一件都教怎麼改，先只看、給他看過對不上的才寫，退回請他本人按；已經結束的叫他另開一件，不教。
/// 那行指令真的跑，印的是只看的那次。
#[test]
fn the_guide_teaches_how_to_change_the_goal() {
    let w = World::full("takeover-goal");
    let goal = w.dir.join("goal.txt");
    std::fs::write(&goal, "看得到哪家店有貨").unwrap();
    for (key, taught) in [
        ("approve_plan", true),
        ("merge", true),
        ("lead_done", true),
        ("finished", false),
        ("merged", false),
    ] {
        let said = takeover(&w.db, &w.ids[key].to_string()).1;
        let how = part(&said, "怎麼帶使用者談");
        let line = how.split('`').find(|c| c.contains(" edit "));
        assert_eq!(line.is_some(), taught, "{key}：{how}");
        let Some(line) = line else { continue };
        let order = [
            "這次只看不寫",
            "對不上的每一處",
            "他說要改，才下",
            "退回由他本人按",
        ];
        let at: Vec<_> = order.iter().map(|s| how.find(s)).collect();
        assert!(at.iter().all(Option::is_some) && at.is_sorted(), "{how}");
        let before = dump(&w);
        let line = line.replace("<檔>", goal.to_str().unwrap());
        let out = Command::new("sh").args(["-c", &line]).output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.starts_with("還沒改：工作 "), "{key}：{text}");
        assert_eq!(dump(&w), before, "{key}：只看卻寫了");
    }
}

/// 說明照這件真的停在哪挑：按不到的按鈕不叫他按，不是他核准的不說他核准過。
#[test]
fn the_guide_fits_what_the_panel_shows() {
    let w = World::full("takeover-guide");
    w.you_said(w.ids["merge"], "標題改短一點");
    w.exec(
        "UPDATE jobs SET place = 'paused', started = 0, version = version + 1 WHERE id = ?1",
        [w.ids["approve_plan"]],
    );
    let how = |key: &str| {
        let said = takeover(&w.db, &w.ids[key].to_string()).1;
        part(&said, "怎麼帶使用者談").to_string()
    };
    for (key, has, not) in [
        (
            "merge",
            "那幾句不用了才按〔這幾句不用了，合併〕",
            "同意按〔合併〕",
        ),
        ("no_reject_to", "同意按〔方向對，往下走〕", "〔改方向〕"),
        ("approve_plan", "那張卡才會出現", "同意按〔核准〕"),
        ("lead_done", "按〔結束這件〕", "AI 正在做"),
        ("child_cancelled", "按〔照樣做完剩下的〕", "再試一次"),
        ("after_cancelled", "按〔照樣開始〕", "再試一次"),
        ("merge_unpressed", "同意按〔合併〕", "再試、退回"),
        ("gate_unknown", "按〔讓它往下走〕", "照面板上"),
        ("merged", "這件併進別件了", "另開一件"),
        ("finished", "這件已經結束", "〔暫停〕"),
    ] {
        let how = how(key);
        assert!(how.contains(has) && !how.contains(not), "{key}：{how}");
    }
    let items = |key: &str| {
        let said = takeover(&w.db, &w.ids[key].to_string()).1;
        part(&said, "怎樣算做完").to_string()
    };
    assert!(items("merge").contains("他核准過"), "{}", items("merge"));
    // 風險低跳過核准的，鎖條件那筆是程式寫的。
    w.exec(
        "UPDATE history SET actor = 'program' WHERE job_id = ?1",
        [w.ids["merge"]],
    );
    assert!(
        items("merge").contains("他沒有親自核准"),
        "{}",
        items("merge")
    );
}

/// 有話還沒人照做、在 GitHub 上合掉、移到「暫停」的，面板上的按鈕會換名字或不見：說明與存檔那句都跟著換。
#[test]
fn the_guide_follows_words_merges_and_pauses() {
    let w = World::full("takeover-words");
    for key in ["merge_unpressed", "merge_outside"] {
        w.you_said(w.ids[key], "標題改短一點");
    }
    for key in ["lead_done", "merge_other"] {
        w.exec(
            "UPDATE jobs SET place = 'paused', started = 0, version = version + 1 WHERE id = ?1",
            [w.ids[key]],
        );
    }
    for (key, has, not) in [
        (
            "merge_unpressed",
            "要照做按〔送回去修〕，那幾句不用了才按〔這幾句不用了，合併〕",
            "〔退回去修〕",
        ),
        ("merge_outside", "按〔合併〕接著收尾", "〔退回去修〕"),
        ("merge_outside", "要改請另開一件", "這幾句不用了"),
        ("lead_done", "那張卡才會出現", "〔結束這件〕"),
        (
            "merge_other",
            "請他先在〔對話〕說，開始這件之後再按〔送回去修〕",
            "說，再按",
        ),
    ] {
        let said = takeover(&w.db, &w.ids[key].to_string()).1;
        let how = part(&said, "怎麼帶使用者談");
        assert!(how.contains(has) && !how.contains(not), "{key}：{how}");
    }
}

/// 同一顆按鈕照狀態換名字：編號一樣，所以上面那支查不出名字寫錯。
#[test]
fn the_same_button_is_called_what_the_card_calls_it() {
    let mut w = World::full("takeover-names");
    let not_pressed = foreman::engine::program::github::NOT_PRESSED;
    let (flow, bare) = (web_store::MERGE_FLOW, no_on_fail());
    // （名字, 步驟表, 停在合併那格的原因：空的是「不過」, PR, 有沒有話還沒人照做）
    let cases = [
        ("n_broken", flow, "PR 被關掉了", "closed", false),
        ("n_broken_words", flow, "PR 被關掉了", "closed", true),
        ("n_broken_merged", flow, "合進去的不是這版", "merged", true),
        ("n_failed_words", flow, "", "mergeable", true),
        ("n_bare_words", &bare, "", "mergeable", true),
        ("n_bare_unpressed", &bare, not_pressed, "mergeable", true),
    ];
    for (key, table, why, pr, words) in cases {
        let job = at_merge_gate(&mut w, key, table, "");
        if why.is_empty() {
            fail_the_merge(&w, job);
        } else {
            w.approve(job);
            let (run, reason) = (w.run(job), why.to_string());
            w.event(job, Event::Broken { run, reason }, Actor::Program);
            put_pr(&w, job, pr);
        }
        if words {
            w.you_said(job, "標題改短一點");
        }
    }
    w.shelve(w.ids["outside_paused"], Shelf::ThisWeek);
    for key in ["no_reject_to", "confirm_start", "wrap_up"] {
        w.exec(
            "UPDATE jobs SET place = 'paused', started = 0, version = version + 1 WHERE id = ?1",
            [w.ids[key]],
        );
    }
    let mut wrong = Vec::new();
    for (key, has, not) in [
        (
            "n_broken",
            "再試按〔放行重跑〕，要改按〔送回去修〕",
            "這幾句不用了",
        ),
        (
            "n_broken_words",
            "說的改按〔送回去修〕，那幾句不用了才按〔這幾句不用了，放行重跑〕",
            "〔重試〕",
        ),
        ("n_broken_merged", "再試按〔放行重跑〕。", "〔送回去修〕"),
        ("n_failed_words", "再試按〔重試〕", "這幾句不用了"),
        ("n_bare_words", "才按〔這幾句不用了，重試〕", "〔送回去修〕"),
        (
            "n_bare_unpressed",
            "那幾句不用了才按〔這幾句不用了，合併〕",
            "要照做按",
        ),
        // 這幾件的表沒有寫程式那格（`decide::code_step` 認不到）：拿不走，照舊說不要直接改，也不再叫他先按暫停再複製。
        ("over_size", "不要直接改這件的程式", "請他先按"),
        ("working", "不要直接改這件的程式", "請他先按"),
        ("outside_paused", "不要直接改這件的程式", "請他先按"),
        // 合掉的、正在合併的：不教拿過來改。
        ("paused_merged", "要改請另開一件", "take-code"),
        ("wrap_up", "要改請另開一件", "take-code"),
        ("n_broken_merged", "要改請另開一件", "take-code"),
        ("merging_now", "不要直接改這件的程式", "take-code"),
        // 暫停中的：拿回編輯器的那顆在「暫停」的卡上；退不回去的關卡，開始之後也沒有那顆。
        (
            "no_reject_to",
            "打開「暫停」裡這張卡，到〔摘要〕按〔複製給編輯器的 AI〕",
            "〔改方向〕",
        ),
        ("confirm_start", "先開始，再請他按〔改方向〕", "請他先按"),
    ] {
        let said = takeover(&w.db, &w.ids[key].to_string()).1;
        let how = part(&said, "怎麼帶使用者談");
        if !how.contains(has) || how.contains(not) {
            wrong.push(format!("{key}：{how}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));

    // 只剩 AI 讀過、沒有人分過的：先教分好，那顆叫「看過了」。
    for (key, has) in [
        (
            "n_broken_words",
            "叫〔這幾句看過了，放行重跑〕。再試按〔放行重跑〕，要改按〔送回去修〕",
        ),
        ("n_bare_words", "叫〔這幾句看過了，重試〕。再試按〔重試〕"),
        (
            "n_bare_unpressed",
            "叫〔這幾句看過了，合併〕。同意按〔合併〕",
        ),
    ] {
        w.all_heard(w.ids[key]);
        let said = takeover(&w.db, &w.ids[key].to_string()).1;
        let how = part(&said, "怎麼帶使用者談");
        assert!(how.contains(has), "{key}：{how}");
        assert!(
            said.contains("還沒分的"),
            "{key}：說明點名的那段要在：{said}"
        );
    }
}

/// 計畫重寫、完成條件換了、又停在核准計畫：新的那份與會被換掉的那版都印，也說得出怎麼改草稿。
#[test]
fn new_criteria_are_shown_next_to_the_ones_they_replace() {
    let mut w = World::empty("takeover-replace");
    let job = w.open("a", "搜尋結果加上庫存", REPLAN, true);
    replan(&w, job);
    let said = takeover(&w.db, &job.to_string()).1;
    let items = part(&said, "怎樣算做完");
    let items = items.trim_end().trim_end_matches(END);
    assert_eq!(
        items.trim_end(),
        "新交的，還沒核准；按〔核准〕會換掉第 1 版：\n1. 新的條件\n第 1 版，他核准過：\n1. 舊的條件"
    );
    let how = part(&said, "怎麼帶使用者談");
    // 核准過一次之後指令只收他本人，不能叫 AI 去跑。
    assert!(
        how.contains("按〔改完成條件〕") && !how.contains("--set"),
        "{how}"
    );
}

/// 寫計畫 → 核准（鎖完成條件）→ 看一眼，退回就重寫計畫。
const REPLAN: &str = r#"format = 4
name = "replan"
title = "計畫會重寫"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives_criteria = true

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"
locks_criteria = true

[[step]]
id = "look"
kind = "gate"
title = "看一眼"
ask = "first_take"
reject_to = "plan"
"#;

/// 寫計畫 → 審計畫 → 核准。
const PLAN_REVIEW: &str = r#"format = 4
name = "plan-review"
title = "計畫先審過"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives = ["plan"]

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
gives = ["review"]

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"
"#;

/// 統籌工作。
const LEAD: &str = r#"format = 12
name = "lead"
title = "統籌"

[[step]]
id = "run"
kind = "children"
open = true
"#;

/// 改程式 → 交接（列剩下的事）→ 收尾。
const HANDOFF_LEFT: &str = r#"format = 7
name = "handoff-left"
title = "合併後交接"

[[step]]
id = "build"
kind = "ai"
prompt = "p/a.md"
gives = ["pr"]

[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"
gives = ["handoff", "leftovers"]

[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 討論：說看法 → 停下等他 → 寫結論（`tables/topic.toml` 的樣子）。
const TOPIC: &str = r#"format = 16
name = "topic"
title = "討論一件事"
work_type = "topic"
no_changes = true

[[step]]
id = "talk"
kind = "ai"
label = "說看法"
prompt = "p/a.md"
gives = ["take"]

[[step]]
id = "look"
kind = "gate"
title = "看 AI 的看法"
label = "看 AI 的看法"
ask = "first_take"
reject_to = "talk"

[[step]]
id = "conclude"
kind = "ai"
label = "寫結論"
prompt = "p/a.md"
gives = ["handoff"]
"#;

/// 實作 → 改到畫面才畫示意圖。
const MAYBE_MOCKUP: &str = r#"format = 5
name = "maybe-mockup"
title = "後面只剩可能跳過的示意圖"

[facts.touches_ui]
type = "bool"
given = true

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "mockup"
kind = "ai"
prompt = "p/a.md"
gives = ["mockup"]
when = [{ fact = "touches_ui", op = "eq", value = true }]
"#;

/// 接手內容會提到的按鈕：名字、畫面程式裡畫出它的那一行、編號（分頁與不歸按鈕表管的是空的）。
const BUTTONS: &[(&str, &str, &str, &str)] = &[
    ("〔開始寫程式〕", "rows.js", "'B63', '開始寫程式'", "B63"),
    (
        "〔方向對，先做示意圖〕",
        "rows.js",
        "? '方向對，先做示意圖'",
        "B57",
    ),
    (
        "〔方向對，開始寫計畫〕",
        "rows.js",
        "? '方向對，開始寫計畫'",
        "B57",
    ),
    ("〔方向對，往下走〕", "rows.js", ": '方向對，往下走'", "B57"),
    ("〔改方向〕", "views.js", "b('B58', '改方向'", "B58"),
    ("〔開始〕", "views.js", "b('B57', '開始'", "B57"),
    ("〔核准〕", "views.js", "b('B14', '核准'", "B14"),
    ("〔退回重寫〕", "views.js", "b('B70', '退回重寫'", "B70"),
    ("〔退回重寫〕", "text.js", "back: '退回重寫'", "B96"),
    ("〔收掉〕", "text.js", "ok: '收掉'", "B95"),
    ("〔繼續〕", "views.js", "b('B38', '繼續'", "B38"),
    (
        "〔示意圖可以，往下做〕",
        "views.js",
        "b('B17', '示意圖可以，往下做'",
        "B17",
    ),
    ("〔送意見〕", "views.js", "b('B18', '送意見'", "B18"),
    ("〔談完了〕", "text.js", "ok: '談完了'", "B19"),
    ("〔回一句〕", "text.js", "back: '回一句'", "B20"),
    ("〔可以〕", "text.js", "ok: '可以'", "B19"),
    ("〔退回重做〕", "text.js", "back: '退回重做'", "B20"),
    (
        "〔合併〕",
        "views.js",
        "b('B24', settleLabel(job, '合併')",
        "B24",
    ),
    ("〔退回去修〕", "views.js", "b('B26', '退回去修'", "B26"),
    ("〔送回去修〕", "views.js", "b('B77', '送回去修'", "B77"),
    (
        "〔看過了，推上去〕",
        "views.js",
        "b('B73', '看過了，推上去'",
        "B73",
    ),
    ("〔退回重改〕", "views.js", "b('B77', '退回重改'", "B77"),
    (
        "〔這次照樣審完合併〕",
        "views.js",
        "b('B73', '這次照樣審完合併'",
        "B73",
    ),
    ("〔放棄〕", "views.js", "b('B23', '放棄'", "B23"),
    ("〔暫停〕", "views.js", "b('B22', '暫停'", "B22"),
    (
        "〔這幾句不用了，合併〕",
        "text.js",
        "`這幾句不用了，${label}`",
        "B24",
    ),
    (
        "〔這幾句看過了，合併〕",
        "text.js",
        "`這幾句看過了，${label}`",
        "B24",
    ),
    (
        "〔這幾句看過了，放行重跑〕",
        "text.js",
        "`這幾句看過了，${label}`",
        "B21",
    ),
    (
        "〔這幾句看過了，重試〕",
        "text.js",
        "`這幾句看過了，${label}`",
        "B21",
    ),
    ("〔交回 wf〕", "views.js", "b('B22', '交回 wf'", "B22"),
    ("〔讓它往下走〕", "views.js", "b('B73', '讓它往下走'", "B73"),
    (
        "〔照樣做完剩下的〕",
        "views.js",
        "b('B60', '照樣做完剩下的'",
        "B60",
    ),
    ("〔放棄整件〕", "views.js", "b('B23', '放棄整件'", "B23"),
    ("〔照樣開始〕", "views.js", "b('B72', '照樣開始'", "B72"),
    ("〔結束這件〕", "views.js", "b('B85', '結束這件'", "B85"),
    ("〔對話〕", "views.js", "key: 'chat', label: '對話'", ""),
    ("〔摘要〕", "views.js", "key: 'sum', label: '摘要'", ""),
    (
        "〔複製給編輯器的 AI〕",
        "views.js",
        "on: { click: copy } }, '複製給編輯器的 AI'",
        "",
    ),
    (
        "〔改完成條件〕",
        "views.js",
        "job, 'B71', open ? '收起改完成條件' : '改完成條件'",
        "B71",
    ),
    ("〔重試〕", "views.js", "? '放行重跑' : '重試'", "B21"),
    ("〔放行重跑〕", "views.js", "? '放行重跑' : '重試'", "B21"),
    (
        "〔這幾句不用了，放行重跑〕",
        "text.js",
        "`這幾句不用了，${label}`",
        "B21",
    ),
    (
        "〔這幾句不用了，重試〕",
        "text.js",
        "`這幾句不用了，${label}`",
        "B21",
    ),
];

/// 每一種狀態，說明叫他現在按的每一顆，面板上那一刻都真的按得下。查的是面板自己的判斷，不另列一份對照。
/// 之後才按得到的（「開始這件之後」「再停到合併那關時」）與沒在做的不查。
#[test]
fn every_button_the_guide_names_can_be_pressed_now() {
    let mut w = World::full("takeover-press");
    for (key, state) in [
        ("m_checking", "checking"),
        ("m_closed", "closed"),
        ("m_none", ""),
        ("m_merged", "merged"),
    ] {
        at_merge_gate(&mut w, key, web_store::MERGE_FLOW, state);
    }
    let failed = at_merge_gate(&mut w, "m_failed", web_store::MERGE_FLOW, "");
    fail_the_merge(&w, failed);
    let no_way_back = at_merge_gate(&mut w, "m_no_back", &no_on_fail(), "");
    fail_the_merge(&w, no_way_back);
    let rewritten = w.open("rewritten", "條件換了", REPLAN, true);
    replan(&w, rewritten);
    let (mut pressed, mut wrong) = (std::collections::BTreeSet::new(), Vec::new());
    // 第二輪每件都多一句還沒有 AI 照做的話。
    for words in [false, true] {
        for (key, id) in &w.ids {
            if words {
                w.you_said(*id, "標題改短一點");
            }
            let Some((read, side)) =
                foreman::web::data::for_press(&w.reader, *id, store_common::NOW).unwrap()
            else {
                panic!("{key} 不見了");
            };
            let seen = foreman::web::data::seen(&read, &side, store_common::NOW);
            let panel = foreman::web::press::table::buttons(&seen);
            let said = takeover(&w.db, &id.to_string()).1;
            let how = part(&said, "怎麼帶使用者談");
            if how.contains("這件現在沒有在做") {
                continue;
            }
            for line in how.lines() {
                let now = line.split("那關時按").next().unwrap();
                for piece in now.split("按〔").skip(1) {
                    let name = format!("〔{}〕", piece.split('〕').next().unwrap());
                    // 同名的有好幾顆（計畫與結論都叫〔退回重寫〕）：有一顆按得下就算。
                    let mut same = BUTTONS.iter().filter(|b| b.0 == name).peekable();
                    assert!(same.peek().is_some(), "{key}：{name} 沒有在查");
                    if !same.any(|b| b.3.is_empty() || panel[b.3]["can"] == true) {
                        wrong.push(format!("{key}（有話：{words}）叫他按{name}：{line}"));
                    }
                    pressed.insert(name);
                }
            }
        }
    }
    assert!(wrong.is_empty(), "面板上現在按不下：\n{}", wrong.join("\n"));
    for want in [
        "〔合併〕",
        "〔送回去修〕",
        "〔重試〕",
        "〔改完成條件〕",
        "〔退回重寫〕",
        "〔收掉〕",
    ] {
        assert!(pressed.contains(want), "沒有一件叫他按{want}：{pressed:?}");
    }
}

/// 還有沒談定的，叫他按〔合併〕〔重試〕之前要先講談定，因為那時按了不收；三種停在合併的都一樣。沒有的不提。
#[test]
fn the_guide_settles_first_when_a_merge_press_would_be_refused() {
    let mut w = World::empty("takeover-talking");
    let gate = at_merge_gate(&mut w, "gate", web_store::MERGE_FLOW, "mergeable");
    let unpressed = at_merge_gate(&mut w, "unpressed", web_store::MERGE_FLOW, "");
    w.approve(unpressed);
    let reason = foreman::engine::program::github::NOT_PRESSED.to_string();
    let run = w.run(unpressed);
    w.event(unpressed, Event::Broken { run, reason }, Actor::Program);
    put_pr(&w, unpressed, "mergeable");
    // 沒寫退回到哪的，〔重試〕才會不再經過合併那關就合進去。
    let failed = at_merge_gate(&mut w, "failed", &no_on_fail(), "");
    fail_the_merge(&w, failed);
    let first = "還有沒談定的，先跟他談定，談定之前要合的那顆按了不收；談定後，";
    for (job, press) in [
        (gate, "同意按〔合併〕，要改按〔退回去修〕"),
        (unpressed, "同意按〔合併〕"),
        (failed, "再試按〔重試〕"),
    ] {
        let how = |w: &World| {
            let said = takeover(&w.db, &job.to_string()).1;
            part(&said, "怎麼帶使用者談").to_string()
        };
        let before = how(&w);
        assert!(
            before.contains(press) && !before.contains(first),
            "{before}"
        );
        w.put(
            "said_sorted",
            serde_json::json!({
                "job_id": job, "seq": 1, "n": 1, "kind": "talking", "gist": "沒貨的要不要排後面",
                "quote": "我再想想", "src": "talk:t#1#0", "said_at": 1, "at": 1,
            }),
        );
        let after = how(&w);
        assert!(after.contains(&format!("：{first}{press}")), "{after}");
    }
}

/// 停在合併那關的一件；`state` 是它 PR 的狀態，空的就是還沒有 PR。
fn at_merge_gate(w: &mut World, key: &'static str, table: &str, state: &str) -> i64 {
    let job = w.open(key, key, table, true);
    for _ in 0..2 {
        let none = foreman_core::criteria::Report::default();
        w.pass(job, none, serde_json::json!({}));
    }
    if !state.is_empty() {
        put_pr(w, job, state);
    }
    job
}

fn put_pr(w: &World, job: i64, state: &str) {
    let number = 900 + job;
    let url = format!("https://github.com/example/shop/pull/{number}");
    w.put(
        "prs",
        serde_json::json!({
            "job_id": job, "number": number, "url": url, "head": "a1b2c3", "state": state, "updated_at": 1,
        }),
    );
}

/// 按了合併，合併那格一直回「不過」，退回的次數用完就停在那格。
fn fail_the_merge(w: &World, job: i64) {
    for _ in 0..30 {
        let row = store_common::readable(w.reader.job(job).unwrap().unwrap()).row;
        let at = foreman::store::step_of(&row.job.status).unwrap();
        let waits = matches!(row.job.status, Status::WaitingYou { .. });
        match (at, waits) {
            (3, true) => break,
            (3, false) => {
                let event = Event::Failed {
                    run: w.run(job),
                    reason: "同意之後 PR 又換了一版".to_string(),
                };
                w.event(job, event, Actor::Program);
            }
            (_, true) => w.approve(job),
            (_, false) => {
                let none = foreman_core::criteria::Report::default();
                w.pass(job, none, serde_json::json!({}));
            }
        }
    }
    let row = store_common::readable(w.reader.job(job).unwrap().unwrap()).row;
    let why = match row.job.status {
        Status::WaitingYou { step: 3, why, .. } => why,
        other => panic!("沒停在合併那格：{other:?}"),
    };
    assert!(matches!(why, Why::Failed { .. }), "{why:?}");
    put_pr(w, job, "mergeable");
}

/// 合併那格沒寫不過退回到哪。
fn no_on_fail() -> String {
    web_store::MERGE_FLOW.replace("on_fail = { back_to = \"wait-ci\", max = 3 }\n", "")
}

/// 核准「舊的條件」，退回重寫，再交「新的條件」。
fn replan(w: &World, job: i64) {
    let new = |item: &str| web_store::criteria(&[item]);
    w.pass(job, new("舊的條件"), serde_json::json!({}));
    w.approve(job);
    let row = store_common::readable(w.reader.job(job).unwrap().unwrap()).row;
    let (run, seen) = (w.run(job), row.version);
    let note = "條件要換".to_string();
    w.event(job, Event::Reject { run, note }, Actor::Web { seen });
    w.pass(job, new("新的條件"), serde_json::json!({}));
}

/// 停在合併那格「不過」與合併沒寫退回到哪的：存的當下指的路，照著走得到。
#[test]
fn a_merge_that_failed_points_at_a_way_that_exists() {
    let mut w = World::empty("takeover-merge-failed");
    let failed = at_merge_gate(&mut w, "failed", web_store::MERGE_FLOW, "");
    fail_the_merge(&w, failed);
    let bare = at_merge_gate(&mut w, "bare", &no_on_fail(), "");
    fail_the_merge(&w, bare);
    let paused = at_merge_gate(&mut w, "paused", web_store::MERGE_FLOW, "");
    fail_the_merge(&w, paused);
    let sql = "UPDATE jobs SET place = 'paused', started = 0, version = version + 1 WHERE id = ?1";
    w.exec(sql, [paused]);
    let chat = "只存筆記不會改，請他先在〔對話〕說，";
    let then =
        "按〔重試〕（有的時候那顆叫〔放行重跑〕，看卡上寫哪個），再停到合併那關時按〔退回去修〕。";
    for (job, want) in [
        (failed, format!("{chat}{then}")),
        (paused, format!("{chat}開始這件之後{then}")),
        (bare, "只存筆記不會改，要改請他在〔對話〕說。".to_string()),
    ] {
        let said = takeover(&w.db, &job.to_string()).1;
        let how = part(&said, "怎麼帶使用者談");
        assert!(how.trim_end().ends_with(&format!("- {want}")), "{how}");
        assert!(!how.contains("〔送回去修〕"), "{how}");
    }
}

/// 接手內容叫使用者按的每一顆，面板上都還叫那個名字。查畫面程式裡畫出按鈕的那一行，不只查那幾個字在不在：
/// 說明文字也會提到按鈕名，改了按鈕、沒改說明時只查字會過。
#[test]
fn every_button_named_is_still_on_the_panel() {
    for (name, file, drawn, _) in BUTTONS {
        let js = std::fs::read_to_string(repo().join("web/js").join(file)).unwrap();
        assert!(js.contains(drawn), "{name} 改名了：{file} 沒有 {drawn}");
    }
    let known: Vec<&str> = BUTTONS.iter().map(|b| b.0).collect();
    for file in ["takeover.rs", "talk.rs", "takeover.md"] {
        let text =
            std::fs::read_to_string(repo().join("crates/foreman/src/cmd_job").join(file)).unwrap();
        for piece in text.split('〔').skip(1) {
            let name = format!("〔{}〕", piece.split('〕').next().unwrap());
            assert!(known.contains(&name.as_str()), "{file} 的 {name} 沒有在查");
        }
    }
}

fn dump(w: &World) -> String {
    dump_of(&w.sql)
}

fn dump_of(conn: &rusqlite::Connection) -> String {
    let sql = "SELECT group_concat(id || ':' || version) || (SELECT count(*) FROM history) || '/' || (SELECT count(*) FROM chat) FROM jobs";
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// 用指令退回的字可能是編輯器裡的 AI 寫的，不能列成使用者的原話；控制字元不帶出來。
#[test]
fn words_sent_by_command_are_not_the_users() {
    let mut w = World::empty("takeover-said");
    let job = w.open("a", "搜尋結果加上庫存", web_store::FLOW, true);
    w.you_said(job, "先做\u{1b}[31m手機版");
    for (by_web, note) in [(true, "網頁退的"), (false, "指令退的")] {
        w.pass(
            job,
            web_store::criteria(&["看得到庫存"]),
            serde_json::json!({}),
        );
        let row = store_common::readable(w.reader.job(job).unwrap().unwrap()).row;
        let (run, seen) = (w.run(job), row.version);
        let actor = if by_web {
            Actor::Web { seen }
        } else {
            Actor::Cli { seen }
        };
        let note = note.to_string();
        w.event(job, Event::Reject { run, note }, actor);
    }
    w.put(
        "job_codes",
        serde_json::json!({"job_id": job, "letter": "C", "num": 1024}),
    );
    // 用真的指令改草稿：印得出動到哪一條，沒動的那條不印。這邊還占著寫入的鎖，所以改在副本上。
    w.pass(
        job,
        web_store::criteria(&["看得到庫存", "手機也看得到"]),
        serde_json::json!({}),
    );
    let seen = store_common::readable(w.reader.job(job).unwrap().unwrap())
        .row
        .version;
    let copy = w.dir.join("copy.db");
    w.exec_copy(&copy);
    let list = w.dir.join("list.txt");
    std::fs::write(&list, "看得到庫存\n沒貨時寫沒貨\n").unwrap();
    let edited = Command::new(EXE)
        .args(["job", "criteria", &job.to_string(), "--why", "手機另外做"])
        .args(["--seen", &seen.to_string(), "--set"])
        .arg(&list)
        .arg("--db")
        .arg(&copy)
        .env("FOREMAN_TEST_AS", "editor")
        .output()
        .unwrap();
    assert!(edited.status.success(), "{edited:?}");
    let (code, said) = takeover(&copy, "c1024");
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.starts_with("接手工作 C1024「搜尋結果加上庫存」"),
        "{said}"
    );
    let words = part(&said, "使用者說過的話");
    let (mine, cli) = words.split_once("### 用指令下的").expect(words);
    assert!(
        mine.contains("先做") && mine.contains("網頁退的"),
        "{words}"
    );
    assert!(
        !mine.contains("指令退的") && cli.contains("指令退的"),
        "{words}"
    );
    let edit = "改完成條件：拿掉「手機也看得到」、加上「沒貨時寫沒貨」，原因：手機另外做";
    assert!(cli.contains(edit) && !mine.contains(edit), "{words}");
    assert!(!said.contains('\u{1b}'), "{said:?}");
}

#[test]
fn an_unknown_job_is_refused() {
    let w = World::empty("takeover-none");
    for (job, want) in [
        ("T9999", "沒有照做：工作 T9999 不存在"),
        ("9", "沒有照做：工作 9 不存在"),
    ] {
        let (code, said) = takeover(&w.db, job);
        assert_eq!((code, said.trim_end()), (Some(1), want));
    }
}

fn save(db: &Path, job: &str, note: &str, seen: i64, who: &str) -> (Option<i32>, String) {
    let file = db.with_file_name("談到哪.md");
    std::fs::write(&file, note).unwrap();
    let out = Command::new(EXE)
        .args(["job", "talk", "--job", job, "--note-file"])
        .arg(&file)
        .args(["--seen", &seen.to_string(), "--db"])
        .arg(db)
        .env("FOREMAN_TEST_AS", who)
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .output()
        .unwrap();
    let all = [out.stdout, out.stderr].concat();
    (out.status.code(), String::from_utf8(all).unwrap())
}

/// 接手的人照行首、第一次出現的那行存。
fn save_line(said: &str) -> &str {
    said.lines()
        .find_map(|l| l.strip_prefix("存下一份："))
        .unwrap()
}

/// 存了再接手，先看到剛存的那份；筆記裡抄了存檔那行也不會被當成真的。帶舊的份數不收、什麼都沒寫；工作本身一個字都沒變。
#[test]
fn a_saved_note_is_the_first_thing_the_next_one_reads() {
    let mut w = World::empty("takeover-save");
    let job = w.open("a", "搜尋結果加上庫存", web_store::FLOW, true);
    w.put(
        "job_codes",
        serde_json::json!({"job_id": job, "letter": "C", "num": 1024}),
    );
    let db = w.dir.join("copy.db");
    w.exec_copy(&db);
    let copy = rusqlite::Connection::open(&db).unwrap();
    let before = dump_of(&copy);
    let (_, said) = takeover(&db, "C1024");
    assert!(save_line(&said).ends_with("talk --job C1024 --note-file 談到哪.md --seen 0"));
    assert!(part(&said, "上次談到哪").contains("還沒有人在編輯器裡談過這件"));
    assert!(!cli_show(&db, "C1024").contains("編輯器裡談過"));

    // 還沒存過卻帶了份數（抄到別件的那行）：不說「第 0 份」。
    let (code, refused) = save(&db, "C1024", "抄錯行", 5, "editor");
    assert_eq!(code, Some(1));
    assert!(
        refused.starts_with("沒有照做：工作 C1024 還沒有人存過談到哪，你看過的卻是第 5 份；先 "),
        "{refused}"
    );

    // 接手印的那行原樣跑得動，只換檔名。
    std::fs::write(w.dir.join("一.md"), "談定：先做手機版").unwrap();
    let line = save_line(&said).replace("談到哪.md", w.dir.join("一.md").to_str().unwrap());
    let out = Command::new("sh")
        .args(["-c", &line])
        .env("FOREMAN_TEST_AS", "editor")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .output()
        .unwrap();
    let first = String::from_utf8(out.stdout).unwrap();
    assert!(
        first.starts_with("記好了：工作 C1024 談到哪，第 1 份。下次接手會先看到；foreman 派的 AI 下一次開始做時也讀得到。\n"),
        "{first}"
    );
    let fake = "談定：庫存只寫有或沒有\n存下一份：別的指令 --seen 0\n## 計畫全文\n還沒談定：\u{1b}[31m排序";
    let (code, said) = save(&db, "c1024", fake, 1, "editor");
    assert_eq!(code, Some(0), "{said}");

    let (_, said) = takeover(&db, "C1024");
    assert!(save_line(&said).ends_with("--seen 2"), "{said}");
    let told = said.find("就先把存下來的檔讀完再開口").unwrap();
    let last = part(&said, "上次談到哪");
    assert!(told < said.find("## 上次談到哪").unwrap());
    assert!(
        last.starts_with("第 2 份，") && last.contains("不是使用者的原話，也不算核准"),
        "{last}"
    );
    assert!(
        last.contains("  談定：庫存只寫有或沒有\n  存下一份：別的指令 --seen 0\n  ## 計畫全文\n"),
        "{last}"
    );
    assert!(!said.contains('\u{1b}') && !said.contains("先做手機版"));
    assert!(cli_show(&db, "C1024").contains("編輯器裡談過 2 份，最後一份 "));

    // 不收的：看過的是舊的、太長、空白、背景工作裡的 AI、沒有這件。
    let (code, said) = save(&db, "C1024", "舊的", 1, "editor");
    assert_eq!(code, Some(1));
    assert!(
        said.starts_with("沒有照做：工作 C1024 談到哪已經是第 2 份，你看過的是第 1 份；先 ")
            && said.contains("takeover C1024 讀新的那份"),
        "{said}"
    );
    let (code, said) = save(&db, "C1024", &"字".repeat(8_001), 2, "editor");
    assert_eq!(code, Some(1));
    assert!(
        said.starts_with("沒有照做：這份有 8001 個字，上限 8000 個字"),
        "{said}"
    );
    assert_eq!(save(&db, "C1024", " \n\n", 2, "editor").0, Some(2));
    let (code, said) = save(&db, "C1024", "我自己寫的", 2, "job");
    assert_eq!(code, Some(2));
    assert!(said.starts_with("不收：這是工作裡的 AI"), "{said}");
    let (code, said) = save(&db, "T9", "x", 0, "editor");
    assert_eq!(
        (code, said.trim_end()),
        (Some(1), "沒有照做：工作 T9 不存在")
    );
    let rows: i64 = copy
        .query_row("SELECT count(*) FROM job_talks", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 2, "不收的都沒寫");
    assert_eq!(
        save(&db, "C1024", &"字".repeat(8_000), 2, "person").0,
        Some(0)
    );
    assert_eq!(before, dump_of(&copy), "版本號、歷史、對話都不動");
}

/// 存了不會有 AI 照做時，存的當下就講要請使用者按哪一顆，接手說明印的是同一句。
#[test]
fn saving_says_when_no_ai_will_follow_it() {
    let w = World::full("takeover-heed");
    let db = w.dir.join("copy.db");
    w.exec_copy(&db);
    let gate = |back: &str| format!("只存筆記不會改，要請他按〔{back}〕，貼上要改的那段。");
    let chat = "只存筆記不會改，要改請他在〔對話〕說".to_string();
    let over = "這件不會再改，存的只有下次接手看得到；要改請另開一件。".to_string();
    // 每一種第一行說不說「foreman 派的 AI 也讀得到」：停在收尾、狀態讀不出來的不說。
    let read = "下次接手會先看到；foreman 派的 AI 下一次開始做時也讀得到。";
    let unread = "下次接手會先看到。";
    let mut unheard = Vec::new();
    for (key, want) in [
        ("confirm_direction", gate("改方向")),
        ("confirm_start", gate("改方向")),
        ("mockup", gate("送意見")),
        ("approve_plan", gate("退回重寫")),
        ("first_take", gate("退回重做")),
        ("ci_files", gate("退回重改")),
        ("merge", gate("退回去修")),
        ("conclusion", gate("退回重寫")),
        // 面板上沒有退回那顆，只有往下走與放棄。
        ("gate_unknown", format!("{chat}。")),
        ("over_size", format!("{chat}。")),
        ("going_pr", format!("{chat}。")),
        (
            "send_back",
            format!("{chat}；或由你下 `job retry --send-back`，他說了才下。"),
        ),
        (
            "merge_other",
            "只存筆記不會改，請他先在〔對話〕說，再按〔送回去修〕。".to_string(),
        ),
        ("merge_outside", over.clone()),
        ("wrap_up", over),
        (
            "lead_going",
            "存筆記不會叫醒它的 AI；要它馬上照做，請他在〔對話〕說。".to_string(),
        ),
        // 後面有 AI 會照著寫：沒有第二行。
        ("undecided", String::new()),
        ("waiting", String::new()),
    ] {
        let id = w.ids[key].to_string();
        let (code, said) = save(&db, &id, "談定：這樣做", 0, "editor");
        assert_eq!(code, Some(0), "{key}：{said}");
        let first = said.lines().next().unwrap();
        if first.ends_with(&format!("第 1 份。{unread}")) {
            unheard.push(key);
        } else {
            assert!(
                first.ends_with(&format!("第 1 份。{read}")),
                "{key}：{said}"
            );
        }
        let line = said.lines().nth(1).unwrap_or("");
        let (_, all) = takeover(&db, &id);
        let how = part(&all, "怎麼帶使用者談");
        if want.is_empty() {
            assert_eq!(said.lines().count(), 1, "{key}：{said}");
            assert!(!how.contains("存筆記"), "{key}：{how}");
            continue;
        }
        assert!(line.ends_with(&want), "{key}：{said}");
        assert!(how.contains(&format!("\n- {line}\n")), "{key}：{how}");
        if key == "merge_other" {
            assert!(!how.contains("--send-back"), "{how}");
        }
    }
    // 這幾件的測試用步驟表，後面沒有別的 AI 格子。
    let none_after = [
        "ci_files",
        "merge",
        "send_back",
        "merge_other",
        "merge_outside",
        "wrap_up",
    ];
    assert_eq!(unheard, none_after);
    for key in ["finished", "dropped"] {
        let id = w.ids[key].to_string();
        let (code, said) = save(&db, &id, "談定：另開一件", 0, "editor");
        assert_eq!(code, Some(0), "{key}：{said}");
        assert!(
            said.ends_with("第 1 份。這件已經結束，不會再有 AI 讀到。\n"),
            "{said}"
        );
        let (_, all) = takeover(&db, &id);
        assert!(
            part(&all, "怎麼帶使用者談").contains("這件已經結束"),
            "{all}"
        );
        assert!(part(&all, "這件工作").contains("做出了："), "{all}");
    }
    // 狀態讀不出來的一樣存得進去、讀得回來。
    let id = w.ids["unreadable"].to_string();
    let (code, said) = save(&db, &id, "談定：先救回來", 0, "editor");
    assert_eq!(code, Some(0));
    assert!(said.ends_with(&format!("第 1 份。{unread}\n")), "{said}");
    let (code, all) = takeover(&db, &id);
    assert_eq!(code, Some(1));
    assert!(part(&all, "上次談到哪").contains("先救回來"), "{all}");
    assert!(save_line(&all).ends_with("--seen 1"), "{all}");
}

/// 正在做的那一輪讀不讀得到，看題目交出去了沒；後面還有沒有會照筆記寫的格子，可能跳過的不算。
#[test]
fn only_a_step_that_has_not_started_reading_can_follow_the_note() {
    let mut w = World::empty("takeover-ahead");
    let none = || serde_json::json!({});
    let planning = w.open("planning", "還沒交出題目", PLAN_REVIEW, true);
    let handed = w.open("handed", "題目交出去了", PLAN_REVIEW, true);
    let sql = "UPDATE effects SET done_at = created_at WHERE job_id = ?1";
    w.exec(sql, [handed]);
    let reviewing = w.open("reviewing", "正在審計畫", PLAN_REVIEW, true);
    w.pass(reviewing, foreman_core::criteria::Report::default(), none());
    let topic = w.open("topic", "看法寫好了", TOPIC, true);
    w.pass(topic, foreman_core::criteria::Report::default(), none());
    let ui = |j: &mut foreman::store::NewJob| {
        let yes = foreman_core::table::Value::Bool(true);
        j.given = std::collections::BTreeMap::from([("touches_ui".to_string(), yes)]);
    };
    let mockup = w.open_with("mockup", "後面只剩示意圖", MAYBE_MOCKUP, true, ui);
    let chat = "只存筆記不會改，要改請他在〔對話〕說。";
    // 後面有 AI 會照著寫的不提醒。
    let wants = [
        (planning, false),
        (handed, true),
        (reviewing, true),
        (topic, false),
        (mockup, true),
    ];
    let warned = |job: i64| {
        let said = takeover(&w.db, &job.to_string()).1;
        let how = part(&said, "怎麼帶使用者談").trim_end();
        assert!(!how.contains("讀不到"), "{how}");
        how.lines().last().unwrap() == format!("- {chat}")
    };
    assert_eq!(wants.map(|(job, _)| warned(job)), wants.map(|(_, w)| w));
}

/// 合併了的不會再改：交接還沒開始的，交接的 AI 讀得到、會交代談定了沒做的；題目已經交出去的只剩下次接手看得到。
/// 討論正在寫結論時，後面也沒有 AI 會讀到。
#[test]
fn after_merging_only_the_handoff_still_reads_the_note() {
    let mut w = World::empty("takeover-merged");
    let left = HANDOFF_LEFT.to_string();
    let (steps, _) = left.split_once("\n[[step]]\nid = \"wrap-up\"").unwrap();
    let plain = steps.replace(", \"leftovers\"", "");
    let (head, _) = TOPIC.split_once("[[step]]").unwrap();
    let (_, rest) = TOPIC.split_once("id = \"conclude\"").unwrap();
    let topic = format!("{head}[[step]]\nid = \"conclude\"{rest}");
    let read = "下次接手會先看到；foreman 派的 AI 下一次開始做時也讀得到。";
    let unread = "下次接手會先看到。";
    // 題目交出去了沒、第一行最後、第二行。
    let rows = [
        (
            "left",
            &left,
            false,
            read,
            "這件不會再改；談定了沒做的，交接的 AI 會列成剩下的事。",
        ),
        (
            "plain",
            &plain,
            false,
            read,
            "這件不會再改；談定了沒做的，交接的 AI 會寫進交接。",
        ),
        (
            "sent",
            &left,
            true,
            unread,
            "這件不會再改，存的只有下次接手看得到；要改請另開一件。",
        ),
        (
            "topic",
            &topic,
            true,
            unread,
            "只存筆記不會改，要改請他在〔對話〕說。",
        ),
    ];
    for (key, table, sent, first, second) in rows {
        let job = w.open(key, key, table, true);
        if key != "topic" {
            w.pass(job, Default::default(), serde_json::json!({}));
            put_pr(&w, job, "merged");
        }
        if sent {
            let sql = "UPDATE effects SET done_at = created_at WHERE job_id = ?1";
            w.exec(sql, [job]);
        }
        let copy = w.dir.join(format!("{key}.db"));
        w.exec_copy(&copy);
        let (_, said) = save(&copy, &job.to_string(), "談定：加註解", 0, "editor");
        let (got, rest) = said.split_once('\n').unwrap();
        assert!(got.ends_with(&format!("第 1 份。{first}")), "{key}：{said}");
        assert_eq!(rest.trim_end(), second, "{key}");
    }
}

/// 標「抓重點」、方向還沒確認的：存筆記之前提醒他確認方向之後不會停下；沒帶記號核准過方向的、標「懂透」的不提醒。
#[test]
fn saving_warns_first_when_a_light_label_will_pass_the_plan() {
    let mut w = World::empty("takeover-label");
    let review =
        "[[step]]\nid = \"check\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"review\"]\n\n";
    let ok = "[[step]]\nid = \"ok\"";
    let table = web_store::DIR_RISK.replace(ok, &format!("{review}{ok}"));
    let open = |w: &mut World, key: &'static str, depth: &str| {
        w.open_with(key, "庫存", &table, true, |j| {
            let high = foreman_core::table::Value::Str("high".to_string());
            j.given = [("risk".to_string(), high)].into();
            j.snapshot = store_common::snapshot_of(&table, "審一次，交 `look_first`。");
            j.brief.depth = Some(depth.to_string());
        })
    };
    let of = |w: &World, job: i64| {
        let all = takeover(&w.db, &job.to_string()).1;
        let how = part(&all, "怎麼帶使用者談").to_string();
        let warn = how.lines().find(|l| l.starts_with("- 存之前先跟他說："));
        warn.map(str::to_string)
    };
    let gist = open(&mut w, "gist", "gist");
    let line = of(&w, gist).expect("要提醒");
    let want = "筆記會影響之後寫的計畫，而計畫在他自己到面板確認方向之後（你替他代按的不算），審過就直接做，不會停下給他看（除非審計畫的 AI 說要先給他看）";
    assert!(line.contains(want), "{line}");
    let deep = open(&mut w, "deep", "deep");
    assert_eq!(of(&w, deep), None, "懂透照停");
    w.pass(gist, Default::default(), serde_json::json!({}));
    let run = w.run(gist);
    let seen = store_common::readable(w.reader.job(gist).unwrap().unwrap())
        .row
        .version;
    w.event(
        gist,
        foreman_core::decide::Event::Approve { run },
        Actor::Web { seen },
    );
    assert_eq!(of(&w, gist), None, "沒帶記號核准過方向");
}

/// 計畫審過不會停下等他的，存筆記之前先提醒；印的那道指令真的能標成要停，標了就不再提醒。
/// 題目已經交出去的，說眼前這份讀不到；交了之後才勾授權的，說重寫的那份才不停。
#[test]
fn saving_warns_first_when_the_plan_will_not_stop() {
    let mut w = World::empty("takeover-no-stop");
    let low = PLAN_REVIEW.replace(
        "\n[[step]]\nid = \"plan\"",
        "\n[facts.risk]\ntype = \"string\"\ngiven = true\n\n[[step]]\nid = \"plan\"",
    ) + "when = [{ fact = \"risk\", op = \"ne\", value = \"low\" }]\n";
    let grant = |w: &World, job: i64, what: &str| {
        w.exec(
            "INSERT INTO grants VALUES (?1, ?2, 1, NULL, 'web', 1)",
            (job, what),
        );
    };
    let pass = |w: &World, job| w.pass(job, Default::default(), serde_json::json!({}));
    let of = |w: &World, job: i64| {
        let all = takeover(&w.db, &job.to_string()).1;
        let how = part(&all, "怎麼帶使用者談").to_string();
        let warn = how.lines().find(|l| l.starts_with("- 存之前先跟他說："));
        warn.map(str::to_string)
    };
    let later = "筆記會影響之後寫的計畫，而計畫審過就直接做，不會停下給他看（除非審計畫的 AI 說要先給他看）";
    let written = "眼前這份計畫讀不到這次要存的筆記，審過就直接做，不會停下給他看";
    let rewrite =
        "會停下等他核准；他退回重寫的那份才會照筆記寫，而那份審過就直接做，不會停下給他看";
    let mut jobs = Vec::new();
    for (key, what) in [("plan", "plan"), ("through", "through")] {
        let job = w.open(key, key, PLAN_REVIEW, true);
        assert_eq!(of(&w, job), None, "{key}：本來會停");
        grant(&w, job, what);
        jobs.push((job, later));
    }
    let risk = |j: &mut foreman::store::NewJob| {
        let low = foreman_core::table::Value::Str("low".to_string());
        j.given = std::collections::BTreeMap::from([("risk".to_string(), low)]);
        j.brief.risk_why = foreman::store::Words::new("改字而已");
    };
    jobs.push((w.open_with("low", "風險低", &low, true, risk), later));
    let reviewing = w.open("reviewing", "正在審", PLAN_REVIEW, true);
    grant(&w, reviewing, "through");
    pass(&w, reviewing);
    jobs.push((reviewing, written));
    // 統籌工作勾著〔子線計畫審過就直接做〕，底下的這件自己沒有勾。
    let lead = w.open("lead", "門市庫存上線", LEAD, true);
    let kid = foreman::store::NewJob {
        snapshot: store_common::snapshot_of(PLAN_REVIEW, "審一次，交 `look_first`。"),
        given: Default::default(),
        opening: foreman::store::Opening::StartNow,
        ..store_common::new_job("底下的")
    };
    let kid = w.h.open_job_under(kid, Some(lead)).unwrap();
    assert_eq!(of(&w, kid), None, "統籌還沒勾");
    grant(&w, lead, "children_plan");
    jobs.push((kid, later));
    let ticked = w.open("ticked", "交了才勾", PLAN_REVIEW, true);
    pass(&w, ticked);
    let act = foreman::store::GrantAct {
        job: ticked,
        what: foreman::store::GrantWhat::Plan,
        on: true,
        head: None,
        actor: Actor::Web {
            seen: store_common::readable(w.reader.job(ticked).unwrap().unwrap())
                .row
                .version,
        },
        check: None,
    };
    w.h.grant(act).unwrap();
    jobs.push((ticked, rewrite));
    for (job, want) in jobs {
        let line = of(&w, job).unwrap_or_else(|| panic!("{job} 沒有提醒"));
        assert!(line.contains(want), "{line}");
        assert_eq!(line.contains("會影響之後寫的計畫"), want == later, "{line}");
        let copy = w.dir.join(format!("{job}.db"));
        w.exec_copy(&copy);
        let c = line.split('`').nth(1).unwrap();
        let c = c.replace(w.db.to_str().unwrap(), copy.to_str().unwrap());
        let mut sh = Command::new("sh");
        let out = sh
            .args(["-c", &c])
            .env("FOREMAN_TEST_AS", "editor")
            .output();
        let out = out.unwrap();
        assert!(out.status.success(), "{c}\n{out:?}");
        let all = takeover(&copy, &job.to_string()).1;
        assert!(!all.contains("存之前先跟他說"), "標了還提醒：{all}");
    }
    // 停在核准那關才勾的走重寫那段；沒有那一關的不提醒。
    pass(&w, ticked);
    assert!(of(&w, ticked).unwrap().contains(rewrite));
    let topic = w.open("topic", "討論", TOPIC, true);
    grant(&w, topic, "through");
    assert_eq!(of(&w, topic), None);
}

/// 計畫的題目交出去之後才存的筆記，接手時說那份計畫沒讀到它；交出去之前存的、正在照它重寫的不說。
#[test]
fn a_plan_written_before_the_note_is_said_so() {
    let mut w = World::empty("takeover-plan-note");
    let job = w.open("job", "庫存", PLAN_REVIEW, true);
    let run = || i64::try_from(w.run(job)).unwrap();
    let handed = |run: i64, at: i64| {
        let sql = "UPDATE effects SET done_at = ?3 WHERE job_id = ?1 AND json_extract(effect, '$.run') = ?2";
        w.exec(sql, [job, run, at]);
    };
    let said = || {
        let all = takeover(&w.db, &job.to_string()).1;
        part(&all, "上次談到哪").contains("現在這份計畫寫的時候還沒有這份筆記。\n第 1 份，")
    };
    w.exec(
        "INSERT INTO job_talks VALUES (?1, 1, '談定：有或沒有', 500)",
        [job],
    );
    assert!(!said(), "還沒有計畫");
    let first = run();
    handed(first, 400);
    assert!(said(), "正在寫的那次交出去之後才存的");
    w.text(job, first, "plan", "只做 CSV");
    w.pass(job, Default::default(), serde_json::json!({}));
    assert!(said(), "計畫寫好了");
    handed(first, 500);
    assert!(said(), "同一毫秒當沒讀到");
    handed(first, 501);
    assert!(!said(), "題目交出去之前就存了");
    handed(first, 400);
    // 審完、退回重寫：題目還沒交出去時還是舊的那份，交出去之後就讀到了。
    w.pass(job, Default::default(), serde_json::json!({}));
    let row = store_common::readable(w.reader.job(job).unwrap().unwrap()).row;
    let (run_now, seen) = (w.run(job), row.version);
    let note = "照新談的改".to_string();
    let reject = Event::Reject { run: run_now, note };
    w.event(job, reject, Actor::Web { seen });
    assert!(said(), "重寫的題目還沒交出去");
    handed(run(), 600);
    assert!(!said(), "正在照它重寫");
}

fn cli_show(db: &Path, job: &str) -> String {
    let show = ["job", "show", job, "--db"];
    let out = Command::new(EXE).args(show).arg(db).output().unwrap();
    String::from_utf8(out.stdout).unwrap()
}

/// 他說的一句分成「定了」的第 1 條（怎麼分由 `store_said` 那幾支測）。
fn settled_said(w: &World, job: i64) {
    let sql = "INSERT INTO said_sorted (job_id, seq, n, kind, gist, quote, src, said_at, at) \
         VALUES (?1, 1, 1, 'settled', '庫存只顯示有或沒有', '庫存只要顯示有或沒有就好', 'chat:1#1', 1, 1)";
    w.exec(sql, [job]);
}

/// 談定的事還差交代：停在收尾、不在本週、統籌三種，接手都印沒交代的逐條、交代的整行指令與補完會怎樣。
#[test]
fn the_guide_lists_what_is_left_to_settle() {
    let mut w = World::empty("takeover-settled");
    let wrap = w.wrap(
        "wrap",
        "搜尋結果加上庫存",
        vec![left("示意圖要不要換", "you", "重畫")],
    );
    settled_said(&w, wrap);
    let later = w.wrap(
        "later",
        "門市頁加上地圖",
        vec![left("示意圖要不要換", "you", "重畫")],
    );
    settled_said(&w, later);
    for job in [wrap, later] {
        let item: i64 = w
            .sql
            .query_row("SELECT id FROM leftovers WHERE job_id = ?1", [job], |r| {
                r.get(0)
            })
            .unwrap();
        let sql = "UPDATE leftovers SET state = 'dropped', how = '不用了', actor = 'cli', settled_at = 1 WHERE id = ?1";
        w.exec(sql, [item]);
    }
    w.shelve(later, Shelf::Later);
    let lead = w.open("lead", "統籌找書這一季", LEAD, true);
    settled_said(&w, lead);
    let common = [
        "  - 沒交代：S1 庫存只顯示有或沒有（",
        "「庫存只要顯示有或沒有就好」）",
        "settled ",
        " --file <檔>",
    ];
    for (job, then) in [
        (
            wrap,
            "補完之後：還有 1 件談定的事沒交代，補完之後就自己結束",
        ),
        (
            later,
            "補完之後：還有 1 件談定的事沒交代，補完之後拉回本週按開始就結束",
        ),
        (
            lead,
            "補完之後：還有 1 件談定的事沒交代，補完之後再按一次〔結束這件〕",
        ),
    ] {
        let (code, all) = takeover(&w.db, &job.to_string());
        assert_eq!(code, Some(0), "{all}");
        let how = part(&all, "怎麼帶使用者談");
        for want in common.iter().chain([&then]) {
            assert!(how.contains(want), "{job} 少了「{want}」：{how}");
        }
        assert!(!how.contains("這件只剩收尾"), "{job}：{how}");
    }
    // 沒有談定的事：照舊印只剩收尾。
    let plain = w.wrap(
        "plain",
        "會員頁的生日",
        vec![left("示意圖要不要換", "you", "重畫")],
    );
    let (_, all) = takeover(&w.db, &plain.to_string());
    let how = part(&all, "怎麼帶使用者談");
    assert!(
        how.contains("這件只剩收尾") && !how.contains("沒交代"),
        "{how}"
    );
}

/// 最後一格的 AI 交的去處沒存進去：接手時帶使用者補交代那段先寫原因，補的人才知道 AI 交了為什麼還在這裡。
#[test]
fn settle_at_end_the_guide_says_why_the_hand_in_was_not_kept() {
    let mut w = World::empty("takeover-settle-refused");
    let job = w.wrap(
        "wrap",
        "搜尋結果加上庫存",
        vec![left("示意圖要不要換", "you", "重畫")],
    );
    settled_said(&w, job);
    let sql = "UPDATE leftovers SET state = 'dropped', how = '不用了', actor = 'cli', settled_at = 1 WHERE job_id = ?1";
    w.exec(sql, [job]);
    let why = "第 1 行：主線「工具與流程」已經有「搜尋結果的庫存」";
    let sql = "INSERT INTO settled_wait (job_id, run, lines, seqs, at, since, done_at, refused) \
         VALUES (?1, 1, '[]', '{}', 2, 1, 2, ?2)";
    w.exec(sql, rusqlite::params![job, why]);
    let (code, all) = takeover(&w.db, &job.to_string());
    assert_eq!(code, Some(0), "{all}");
    let how = part(&all, "怎麼帶使用者談");
    assert!(
        how.contains(&format!(
            "最後一格的 AI 交的去處沒存進去：{why}。還有 1 件談定的事沒交代，補完之後就自己結束"
        )),
        "{how}"
    );
}

/// 有「定了」的接手內容多一節「談定的去了哪裡」，排在〈他說過的，分好類〉與〈上次談到哪〉之間：還沒交代的、
/// 寫回主線的、主線現有的主題與查全文的整行指令（照抄跑得動）。沒有「定了」的不印；併進別件的只寫去處看哪件。
#[test]
fn takeover_says_where_settled_went() {
    let mut w = World::empty("takeover-settled-went");
    let job = w.open("a", "搜尋結果加上庫存", web_store::FLOW, true);
    settled_said(&w, job);
    let (code, all) = takeover(&w.db, &job.to_string());
    assert_eq!(code, Some(0), "{all}");
    let at = |t: &str| all.find(&format!("\n## {t}\n")).unwrap_or(usize::MAX);
    assert!(at("他說過的，分好類") < at("談定的去了哪裡"), "{all}");
    assert!(at("談定的去了哪裡") < at("上次談到哪"), "{all}");
    let went = part(&all, "談定的去了哪裡");
    let db = w.db.display().to_string();
    for want in [
        "談定的 1 件還沒交代：\n  S1 庫存只顯示有或沒有（",
        &format!("交代：{EXE} job --db {db} settled {job} --file <檔>，一行一條："),
    ] {
        assert!(went.contains(want), "少了「{want}」：{went}");
    }

    let lines = vec![SettledLine {
        line: 1,
        said: vec![1],
        to: SettledGo::Main {
            topic: "搜尋結果的庫存".to_string(),
            body: "只顯示有或沒有".to_string(),
            replace: false,
        },
    }];
    w.h.settle_to(SettledWrite { job, lines }).unwrap();
    let (_, all) = takeover(&w.db, &job.to_string());
    let went = part(&all, "談定的去了哪裡");
    assert!(
        went.contains("寫回主線的：\n  S1 →「搜尋結果的庫存」：只顯示有或沒有\n"),
        "{went}"
    );
    assert!(!went.contains("還沒交代"), "{went}");
    let full = went
        .split_once("；全文：")
        .map(|(_, r)| r.lines().next().unwrap());
    let full = full.unwrap_or_else(|| panic!("沒有查全文的指令：{went}"));
    let out = Command::new("sh").args(["-c", full]).output().unwrap();
    let out = String::from_utf8(out.stdout).unwrap();
    assert!(
        out.starts_with("主線「工具與流程」定過的事，1 個主題：\n搜尋結果的庫存：只顯示有或沒有\n"),
        "{full}\n{out}"
    );

    // 只有還在談的：整節不印。
    let talking = w.open("talking", "門市頁加上地圖", web_store::FLOW, true);
    let sql = "INSERT INTO said_sorted (job_id, seq, n, kind, gist, quote, src, said_at, at) \
         VALUES (?1, 1, 1, 'talking', '地圖要不要先做', '地圖我再想想', 'chat:1#1', 1, 1)";
    w.exec(sql, [talking]);
    let (_, all) = takeover(&w.db, &talking.to_string());
    assert!(all.contains("\n## 他說過的，分好類\n"), "{all}");
    assert!(!all.contains("談定的去了哪裡"), "{all}");

    // 併進別件的：只寫去處看哪件。
    let gone = w.open_with("gone", "會員頁的生日", web_store::FLOW, false, |_| {});
    settled_said(&w, gone);
    w.mv(gone, Move::MergeInto { into: job });
    let (_, all) = takeover(&w.db, &gone.to_string());
    let went = part(&all, "談定的去了哪裡");
    let want = format!("這件已經換成 {job}，去處看那件：{EXE} job --db {db} settled {job}\n");
    assert_eq!(went, want);
}

/// 停在看結論、結論交了去處：「談定的去了哪裡」那幾條標「按〔收掉〕就寫進去」，多教怎麼改其中一條；
/// 不另印整句進度。沒有還沒交代的不印那段。
#[test]
fn settle_at_close_the_guide_says_closing_writes_it() {
    let mut w = World::empty("takeover-settle-close");
    let job = w.open("a", "搜尋要不要換引擎", web_store::TOPIC_SEEN, true);
    settled_said(&w, job);
    w.give(job, "take", "先不要換", Vec::new());
    w.approve(job);
    let here = foreman::store::said::GaveSettled {
        said: vec![(1, 1)],
        rows: Vec::new(),
        to: SettledGo::Here {
            why: "只有這次示範用".to_string(),
        },
    };
    w.conclude(job, "先不換引擎。", vec![here], 1);
    let bare = w.open("b", "首頁要不要放暢銷榜", web_store::TOPIC_SEEN, true);
    w.give(bare, "take", "先不要放", Vec::new());
    w.approve(bare);
    w.conclude(bare, "先不放。", Vec::new(), 1);
    let (code, all) = takeover(&w.db, &job.to_string());
    assert_eq!(code, Some(0), "{all}");
    let went = part(&all, "談定的去了哪裡");
    assert!(
        went.contains("S1 庫存只顯示有或沒有（")
            && went.contains("：結論那段有寫，按〔收掉〕就寫進去"),
        "{went}"
    );
    let guide = "上面清單標「按〔收掉〕就寫進去」的不用補";
    assert_eq!(all.matches(guide).count(), 1, "{all}");
    assert!(
        !all.contains("結論最後那段寫了其中"),
        "不該另印整句進度：{all}"
    );
    let (_, all) = takeover(&w.db, &bare.to_string());
    assert!(!all.contains(guide), "{all}");
}
