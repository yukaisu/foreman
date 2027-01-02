//! `foreman job edit`：編輯器裡的 AI 換掉一件工作的目標、說明，或改它掛的主線、挑的子專案。不帶版本號只是看，印的那一行照抄就能寫；寫完說得出
//! 照舊目標寫的要不要重寫、請使用者按哪一顆、正在做的 AI 讀的是哪一份。
//!
//! 邊界：資料檔、指令是真的；沒有工人、沒有控制程式。要寫的都跑在副本上，這邊還占著寫入的鎖。
//! 保護不到：AI 照著談得順不順、清單寫得對不對。換目標、說明收不收的每一種在 `store_brief.rs`，改主線的在 `store_edit.rs`，改子專案的在 `subproject.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::{Act, Actor, Check, MainlineSet, Move, SubRest, SubprojectSet, Words};
use foreman_core::criteria::Report;
use foreman_core::decide::Event;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;
use store_common::dump;
use web_store::{FLOW, World, criteria};

const EXE: &str = env!("CARGO_BIN_EXE_foreman");
const END: &str = "（內容到這裡結束）";
const CLASH: &str = "計畫第 2 節：只查總倉\n完成條件第 1 條：沒有店名";

struct Site {
    w: World,
    /// 要寫的跑在這份副本上。
    db: PathBuf,
}

impl Site {
    fn new(w: World) -> Site {
        let db = w.dir.join("copy.db");
        w.exec_copy(&db);
        let s = Site { w, db };
        s.file("新 目標.txt", "看得到哪家店有貨\n");
        s.file("對不上.md", CLASH);
        s
    }

    fn file(&self, name: &str, body: &str) -> String {
        let path = self.w.dir.join(name);
        std::fs::write(&path, body).unwrap();
        path.to_str().unwrap().to_string()
    }

    fn run(&self, db: &Path, who: &str, args: &[&str]) -> (Option<i32>, String) {
        let out = Command::new(EXE)
            .args(["job", "edit"])
            .args(args)
            .arg("--db")
            .arg(db)
            .current_dir(&self.w.dir)
            .env("FOREMAN_TEST_AS", who)
            .output()
            .unwrap();
        let all = [out.stdout, out.stderr].concat();
        (out.status.code(), String::from_utf8(all).unwrap())
    }

    fn look(&self, job: i64) -> String {
        let purpose = ["--purpose-file", "新 目標.txt"];
        let (code, said) = self.run(
            &self.db,
            "editor",
            &[&[&*job.to_string()], &purpose[..]].concat(),
        );
        assert_eq!(code, Some(0), "{said}");
        said
    }

    fn version(&self, job: i64) -> i64 {
        let sql = "SELECT version FROM jobs WHERE id = ?1";
        let db = rusqlite::Connection::open(&self.db).unwrap();
        db.query_row(sql, [job], |r| r.get(0)).unwrap()
    }

    /// 照只看時印的那一行寫；回改完印的，第一行之後的。
    fn write(&self, job: i64) -> String {
        let said = self.look(job);
        let line = said
            .lines()
            .find_map(|l| l.strip_prefix("他說要改就下："))
            .unwrap_or_else(|| panic!("沒有照抄的指令：{said}"));
        let out = Command::new("sh")
            .args(["-c", &line.replace("<他的話>", "他說改成看哪家店")])
            .current_dir(&self.w.dir)
            .env("FOREMAN_TEST_AS", "editor")
            .output()
            .unwrap();
        assert!(out.status.success(), "{line}\n{out:?}");
        let said = String::from_utf8(out.stdout).unwrap();
        let (first, rest) = said.split_once('\n').unwrap();
        assert!(
            first.starts_with("改好了：工作 ") && first.contains(" 換了目標（現在是第 "),
            "{first}"
        );
        rest.to_string()
    }
}

/// 只看：每種狀態第一行、最後一行都固定，資料檔一個字都沒變；印的那行照抄真的寫得進去，寫完說得出要按哪一顆。
#[test]
fn looking_writes_nothing_and_the_printed_line_works() {
    let s = Site::new(World::full("edit-full"));
    let before = dump(&s.db);
    for (key, id) in &s.w.ids {
        let read = s.w.reader.job(*id).unwrap().unwrap();
        if !matches!(read, foreman::store::Read::Ok(_)) {
            let args = [&*id.to_string(), "--purpose-file", "新 目標.txt"];
            let (code, said) = s.run(&s.db, "editor", &args);
            assert!(said.contains("這件的狀態讀不出來"), "{key}：{said}");
            assert_eq!(code, Some(1), "{key}");
            continue;
        }
        let said = s.look(*id);
        assert!(said.starts_with(&format!("還沒改：工作 {id}「")), "{said}");
        assert_eq!(said.lines().last(), Some(END), "{said}");
        assert_eq!(
            said.contains("逐份對過"),
            said.contains("照舊目標寫好的"),
            "{said}"
        );
        assert_eq!(
            said.contains("--clash-file"),
            said.contains("逐份對過"),
            "{said}"
        );
    }
    assert_eq!(dump(&s.db), before, "只看不寫");

    let said = s.look(s.w.ids["approve_plan"]);
    for want in [
        "目標\n  改前：（沒寫）\n  改後：看得到哪家店有貨\n說明：不變\n",
        "照舊目標寫好的：計畫、怎樣算做完的草稿。先讀全文（",
        "- 先把改前改後給使用者看，他說要改才下。\n",
    ] {
        assert!(said.contains(want), "少了「{want}」：{said}");
    }

    let paste = "，貼這段（清單寫都對得上就不用按）：\n  計畫第 2 節：只查總倉\n  完成條件第 1 條：沒有店名\n";
    let back = |wrote: &str, press: &str| {
        format!("照舊目標寫的沒有退回：{wrote}。要重寫，請使用者按〔{press}〕{paste}")
    };
    let redo = "退回重寫時 AI 會交新的一份，使用者核准才換上；不重寫，就還是照這份判做完沒有。\n";
    let chat = |by: &str| format!("它照{by}做；要改請他在〔對話〕說。\n");
    let same = "怎樣算做完第 1 版沒有跟著改，還是照這份判做完沒有。\n";
    let over = "這件不會再改；要做新目標請另開一件。\n".to_string();
    let ended = "這件已經結束，不會有 AI 照著做；重新開啟時才用得到。\n".to_string();
    let plan = "怎樣算做完的草稿沒有跟著改，";
    let bare = "停在這一關的那份是照舊目標做的，沒有退回；要重做，請使用者按〔退回重寫〕，寫一句哪裡要改。\n"
        .to_string();
    let merge = back("示意圖第 2 版、計畫、怎樣算做完第 1 版", "退回去修");
    for (key, want) in [
        (
            "approve_plan",
            back("計畫、怎樣算做完的草稿", "退回重寫") + plan + redo,
        ),
        (
            "confirm_start",
            back("「要改什麼」、怎樣算做完的草稿", "改方向") + plan + redo,
        ),
        ("mockup", back("示意圖第 1 版", "送意見")),
        ("first_take", back("AI 的看法", "退回重做")),
        // 沒有要對的，也就沒有清單可以貼。
        ("upgrade_on", bare),
        // 退回去只重寫程式，完成條件不會再交一份。
        ("merge", merge + same),
        ("gate_unknown", chat("舊的目標")),
        ("going_pr", chat("舊的目標") + same),
        (
            "merge_other",
            "這件照舊目標做好了；要改，請他先在〔對話〕說，再按〔送回去修〕。\n".to_string(),
        ),
        ("merge_outside", over.clone()),
        ("wrap_up", over),
        (
            "lead_going",
            "不會叫醒它，下次起來看時才讀到；底下的工作沒有跟著改。\n".to_string(),
        ),
        // 後面的 AI 會照新的寫：不用再說。
        ("undecided", String::new()),
        ("waiting", String::new()),
        ("finished", ended.clone()),
        ("dropped", ended),
    ] {
        assert_eq!(s.write(s.w.ids[key]), want, "{key}");
    }
}

/// 照目標寫東西、改程式的那幾格正在做時（題目交出去了才算），說它讀的是哪一份。
#[test]
fn a_step_that_already_has_its_prompt_is_said_to_read_the_old_one() {
    let mut w = World::empty("edit-running");
    let small = FLOW
        .replace("format = 4", "format = 8")
        .replace("progress = \"plan\"\n", "gives = [\"direction\"]\n")
        .replace("ask = \"approve_plan\"", "ask = \"confirm_start\"");
    let dir = web_store::DIR_RISK;
    let topic = "format = 16\nname = \"topic\"\ntitle = \"討論\"\nwork_type = \"topic\"\nno_changes = true\n\n\
        [[step]]\nid = \"end\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"handoff\"]\n";
    let low = |j: &mut foreman::store::NewJob| {
        let low = foreman_core::table::Value::Str("low".to_string());
        j.given = [("risk".to_string(), low)].into();
        j.brief.risk_why = foreman::store::Words::new("改字");
    };
    let pass = |w: &World, job, with: bool| {
        let items = if with {
            criteria(&["看得到有貨"])
        } else {
            Report::default()
        };
        w.pass(job, items, json!({}));
    };
    let flow = |j: &mut foreman::store::NewJob| {
        let no = foreman_core::table::Value::Bool(false);
        low(j);
        j.given.extend([
            ("touches_ui".to_string(), no.clone()),
            ("hold".to_string(), no),
        ]);
    };
    let queued = w.open_with("queued", "排隊等著寫計畫", FLOW, true, flow);
    let planning = w.open_with("planning", "正在寫計畫", FLOW, true, flow);
    let coding = w.open_with("coding", "照計畫寫程式", FLOW, true, flow);
    let fixing = w.open_with("fixing", "照小修寫程式", &small, true, flow);
    let reviewed = w.open_with("dir", "停在方向", dir, true, low);
    let ending = w.open("ending", "正在寫結論", topic, true);
    for (job, kind) in [(coding, "plan"), (fixing, "direction")] {
        w.text(job, 1, kind, "照舊的寫");
        pass(&w, job, true);
        let run = w.run(job);
        // 小修的〔開始〕要帶看到的是哪一份。
        let sql = "SELECT sha FROM texts WHERE job_id = ?1";
        let sha: String = w.sql.query_row(sql, [job], |r| r.get(0)).unwrap();
        let seen = store_common::readable(w.reader.job(job).unwrap().unwrap())
            .row
            .version;
        let act = Act::new(job, Event::Approve { run }, Actor::Web { seen });
        let check = Some(Check::Texts(vec![(kind.to_string(), Some(sha))]));
        w.h.apply(Act { check, ..act }).unwrap();
    }
    w.text(reviewed, 1, "direction", "照舊的寫");
    pass(&w, reviewed, false);
    let sql = "UPDATE effects SET done_at = created_at WHERE job_id = ?1";
    for job in [planning, coding, fixing, ending] {
        w.exec(sql, [job]);
    }
    let s = Site::new(w);
    let now = "它這一輪讀的是舊的；要這一輪就照新的做，請他在〔對話〕說。\n";
    let same =
        "怎樣算做完第 1 版沒有跟著改，還是照這份判做完沒有。\n現在正在做的那個 AI 讀的是舊的。\n";
    assert_eq!(s.write(queued), "");
    assert_eq!(s.write(planning), now);
    assert_eq!(s.write(ending), now);
    for (job, by) in [(coding, "原來的計畫"), (fixing, "原來那份「要改什麼」")] {
        let want = format!("它照{by}做；要改請他在〔對話〕說。\n{same}");
        assert_eq!(s.write(job), want);
    }
    let said = s.write(reviewed);
    assert!(said.contains("請使用者按〔改方向〕"), "{said}");
    assert!(said.ends_with("不退回的話，計畫會照新目標寫。\n"), "{said}");
}

/// 計畫審過不會停下等他的，改之前先講；印的那道標記指令真的下得了，標了就不再講。
#[test]
fn a_plan_that_will_not_stop_is_said_before_changing() {
    let mut w = World::empty("edit-no-stop");
    let review =
        "[[step]]\nid = \"check\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"review\"]\n\n";
    let ok = "[[step]]\nid = \"ok\"";
    let table = web_store::DIR_RISK.replace(ok, &format!("{review}{ok}"));
    let high = |j: &mut foreman::store::NewJob| {
        let high = foreman_core::table::Value::Str("high".to_string());
        j.given = [("risk".to_string(), high)].into();
    };
    let job = w.open_with("a", "庫存", &table, true, high);
    let quiet = |said: &str| !said.contains("問他要不要停");
    let plain = w.open_with("b", "庫存", &table, true, high);
    let sql = "INSERT INTO grants VALUES (?1, 'plan', 1, NULL, 'web', 1)";
    w.exec(sql, [job]);
    let s = Site::new(w);
    assert!(quiet(&s.look(plain)));
    let said = s.look(job);
    let line = said.lines().find(|l| l.contains("問他要不要停")).unwrap();
    assert!(line.starts_with("- 這件的計畫審過"), "{line}");
    let hold = line.split('`').nth(1).unwrap();
    let out = Command::new("sh").args(["-c", hold]).output().unwrap();
    assert!(out.status.success(), "{hold}\n{out:?}");
    assert!(quiet(&s.look(job)), "標了還問");
}

/// 標「抓重點」、方向還沒確認的：改之前先講他按了〔方向對〕之後不會停下；沒帶記號核准過方向的、標「要能自己改」的不講。
/// 方向還在寫時拿掉「要你先看」的標記，不說照舊停下。
#[test]
fn a_light_label_is_said_before_the_direction_is_confirmed() {
    let mut w = World::empty("edit-label");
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
    let gist = open(&mut w, "gist", "gist");
    let edit = open(&mut w, "edit", "edit");
    let held = open(&mut w, "held", "gist");
    let past = open(&mut w, "past", "gist");
    w.pass(past, Report::default(), json!({}));
    let run = w.run(past);
    let seen = store_common::readable(w.reader.job(past).unwrap().unwrap())
        .row
        .version;
    w.event(past, Event::Approve { run }, Actor::Web { seen });
    let s = Site::new(w);
    let quiet = |said: &str| !said.contains("問他要不要停");
    let said = s.look(gist);
    let line = said.lines().find(|l| l.contains("問他要不要停"));
    let want = "- 他按了〔方向對〕之後（你替他代按的不算），這件的計畫審過就直接做，不會停下給他看。問他要不要停；";
    assert!(line.is_some_and(|l| l.starts_with(want)), "{said}");
    assert!(quiet(&s.look(edit)), "標要能自己改的不講");
    assert!(quiet(&s.look(past)), "沒帶記號核准過方向的不講");
    let hold = |more: &[&str], who: &str| {
        let (job, seen) = (held.to_string(), s.version(held).to_string());
        let out = Command::new(EXE)
            .args(["job", "hold-plan", &job, "--seen", &seen])
            .args(more)
            .arg("--db")
            .arg(&s.db)
            .env("FOREMAN_TEST_AS", who)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    hold(&["--why", "先看"], "editor");
    let said = hold(&["--off"], "person");
    assert!(!said.contains("計畫照舊停下等使用者核准"), "{said}");
}

/// 指揮線的勾過不了照舊目標寫的那份：正在寫計畫時，先講眼前這份會停、重寫的那份不會；還沒走到寫計畫的，換了也不會停。
#[test]
fn a_plan_the_lead_would_let_through_is_said_to_stop_once() {
    let w = World::empty("edit-lead");
    let lead = "format = 12\nname = \"lead\"\ntitle = \"統籌\"\n\n[[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\n";
    let step = |id: &str, gives: &str| {
        format!(
            "[[step]]\nid = \"{id}\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"{gives}\"]\n\n"
        )
    };
    let gate = "[[step]]\nid = \"ok\"\nkind = \"gate\"\ntitle = \"核准計畫\"\nask = \"approve_plan\"\nreject_to = \"plan\"\n";
    let table = format!(
        "format = 5\nname = \"kid\"\ntitle = \"一件\"\n\n{}{}{}{gate}",
        step("say", "direction"),
        step("plan", "plan"),
        step("review", "review")
    );
    let new = |table: &str| foreman::store::NewJob {
        snapshot: store_common::snapshot_of(table, "審一次，交 `look_first`。"),
        given: Default::default(),
        opening: foreman::store::Opening::StartNow,
        ..store_common::new_job("庫存")
    };
    let top = w.h.open_job(new(lead)).unwrap();
    let kids = [(); 2].map(|()| w.h.open_job_under(new(&table), Some(top)).unwrap());
    let sql = "INSERT INTO grants VALUES (?1, 'children_plan', 1, NULL, 'web', 1)";
    w.exec(sql, [top]);
    w.pass(kids[1], Report::default(), json!({}));
    let s = Site::new(w);
    let line = |job: i64| {
        let said = s.look(job);
        let line = said.lines().find(|l| l.contains("問他要不要停"));
        line.unwrap_or_else(|| panic!("{said}")).to_string()
    };
    let before = "- 這件的計畫審過就直接做，不會停下給他看。問他要不要停；";
    let writing =
        "- 現在這份計畫審過會停下等他核准；審不過退回重寫的那份，審過就直接做。問他要不要停；";
    assert!(line(kids[0]).starts_with(before), "{}", line(kids[0]));
    assert!(line(kids[1]).starts_with(writing), "{}", line(kids[1]));

    // 換過之後拿掉「要使用者本人看」的標記：這份照樣會停，拿掉那句要講。還沒寫計畫的審過就做，不講。
    for (kid, stops) in [(kids[1], true), (kids[0], false)] {
        s.write(kid);
        let hold = |more: &[&str], who: &str| {
            let (kid, seen) = (kid.to_string(), s.version(kid).to_string());
            let out = Command::new(EXE)
                .args(["job", "hold-plan", &kid, "--seen", &seen])
                .args(more)
                .arg("--db")
                .arg(&s.db)
                .env("FOREMAN_TEST_AS", who)
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        hold(&["--why", "先看"], "editor");
        let said = hold(&["--off"], "person");
        assert_eq!(said.contains("計畫照舊停下等使用者核准"), stops, "{said}");
    }
}

/// 誰下的：使用者與編輯器裡的 AI 都收、歷史分得出來；工作裡的 AI 不收（連只看也擋的那道在 `guard_control.rs`）。說明裡的反引號、換行原樣留著，控制字元不印出來。
#[test]
fn both_people_can_change_it_and_the_history_keeps_every_word() {
    let mut w = World::empty("edit-who");
    let job = w.open("a", "庫存", FLOW, false);
    let s = Site::new(w);
    let body = "用 `SELECT *` 查 \"總倉\"\n\n  $HOME 不換掉\u{1b}[31m";
    let about = s.file("about.md", &format!("\u{feff}\n{body}\n\n"));
    let id = job.to_string();
    let base = [&*id, "--about-file", &about];
    let before = dump(&s.db);
    let write = ["--why", "他說的", "--seen", "1"];
    let (code, said) = s.run(&s.db, "job", &[&base[..], &write].concat());
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("不收：這是工作裡的 AI 下的指令"), "{said}");
    assert_eq!(dump(&s.db), before);

    let (code, said) = s.run(&s.db, "person", &[&base[..], &write].concat());
    assert_eq!(code, Some(0), "{said}");
    let conn = rusqlite::Connection::open(&s.db).unwrap();
    let saved = |sql: &str| {
        conn.query_row(sql, [job], |r| r.get::<_, String>(0))
            .unwrap()
    };
    assert_eq!(saved("SELECT about FROM jobs WHERE id = ?1"), body);
    // 舊的版本號：說現在是第幾版，不寫。
    let (code, said) = s.run(&s.db, "editor", &[&base[..], &write].concat());
    assert_eq!(code, Some(1), "{said}");
    s.write(job);
    let show = Command::new(EXE)
        .args(["job", "show", &id, "--db"])
        .arg(&s.db)
        .output()
        .unwrap();
    let show = String::from_utf8(show.stdout).unwrap();
    for want in [
        "使用者改了說明，原因：「他說的」",
        "說明改前：（沒寫）",
        "用 `SELECT *` 查 \"總倉\"",
        "編輯器裡的 AI 改了目標，原因：「他說改成看哪家店」",
        "目標改後：看得到哪家店有貨",
    ] {
        assert!(show.contains(want), "少了「{want}」：{show}");
    }
    let (_, history) = show.split_once("歷史（").unwrap();
    assert!(!history.contains('\u{1b}'), "{history:?}");
}

/// 檔讀不到、空白、少給或多給旗標：結束碼 2，什麼都沒寫。
#[test]
fn wrong_arguments_are_told_apart_and_write_nothing() {
    let mut w = World::empty("edit-args");
    w.open("a", "庫存", FLOW, false);
    let s = Site::new(w);
    s.file("空.md", "\u{feff} \n");
    let before = dump(&s.db);
    let new = ["1", "--purpose-file", "新 目標.txt"];
    let with = |more: &[&'static str]| [&new[..], more].concat();
    for (args, says) in [
        (vec!["1"], "至少一個"),
        (vec!["1", "--purpose-file", "沒有.md"], "讀不到 沒有.md"),
        (vec!["1", "--about-file", "空.md"], "空.md 是空白的"),
        (with(&["--why", "他說的"]), "要改才給 --why"),
        (with(&["--clash-file", "對不上.md"]), "要改才給 --why"),
        (with(&["--seen", "1"]), "就要給 --why"),
        (with(&["--seen", "1", "--why", " "]), "就要給 --why"),
    ] {
        let (code, said) = s.run(&s.db, "editor", &args);
        assert_eq!(code, Some(2), "{args:?}：{said}");
        assert!(said.contains(says), "{args:?}：{said}");
    }
    assert_eq!(dump(&s.db), before);
}

/// 改主線：只看印改前改後與照抄的那行、什麼都沒寫；照抄寫得進去，原因與編輯器裡的 AI 下的記進歷史。
/// 認不得的名字只看、要寫都結束碼 1、列出現有主線、不教人登記（登記了刪不掉）；
/// 跟換目標的旗標一起給、空白、要寫沒給原因都是結束碼 2。每種不收的都什麼都沒寫。
#[test]
fn the_mainline_can_be_changed_and_a_wrong_name_lists_the_real_ones() {
    let mut w = World::empty("edit-stream");
    let job = w.open("a", "庫存", FLOW, false);
    let line = |name: &str, projects: &[&str]| MainlineSet {
        name: Words::new(name).unwrap(),
        projects: projects.iter().map(|p| Words::new(p).unwrap()).collect(),
        olds: Vec::new(),
    };
    w.h.set_mainline(line("工具與流程", &["foreman"])).unwrap();
    w.h.set_mainline(line("書店線", &[])).unwrap();
    let s = Site::new(w);
    let id = job.to_string();
    let before = dump(&s.db);
    let v = s.version(job);

    let (code, said) = s.run(&s.db, "editor", &[&id, "--stream", "書店線"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.starts_with(&format!("還沒改：工作 {id}「庫存」（第 {v} 版）")),
        "{said}"
    );
    assert!(said.contains("主線：工具與流程 → 書店線"), "{said}");
    assert_eq!(said.lines().last(), Some(END), "{said}");
    assert_eq!(dump(&s.db), before, "只看不寫");

    for args in [
        vec![&*id, "--stream", "書點線"],
        vec![&*id, "--stream", "書點線", "--seen", "1", "--why", "他說的"],
    ] {
        let (code, said) = s.run(&s.db, "editor", &args);
        assert_eq!(code, Some(1), "{args:?}：{said}");
        assert!(said.contains("沒有叫「書點線」的主線"), "{said}");
        assert!(said.contains("工具與流程、書店線"), "{said}");
        assert!(!said.contains("mainline set"), "不教人登記：{said}");
        assert_eq!(dump(&s.db), before, "{args:?}");
    }
    let target = ["--purpose-file", "新 目標.txt"];
    for (args, says) in [
        (
            vec![&*id, "--stream", "書店線", target[0], target[1]],
            "要單獨下",
        ),
        (vec![&*id, "--stream", " "], "不能是空白"),
        (
            vec![&*id, "--stream", "書店線", "--seen", "1"],
            "就要給 --why",
        ),
        (
            vec![&*id, "--stream", "書店線", "--why", "他說的"],
            "要改才給 --why",
        ),
    ] {
        let (code, said) = s.run(&s.db, "editor", &args);
        assert_eq!(code, Some(2), "{args:?}：{said}");
        assert!(said.contains(says), "{args:?}：{said}");
        assert_eq!(dump(&s.db), before, "{args:?}");
    }

    // 照抄只看時印的那行。
    let printed = said_line(&said_of(&s, &id));
    let out = Command::new("sh")
        .args(["-c", &printed.replace("<他的話>", "他說這件算書店的")])
        .current_dir(&s.w.dir)
        .env("FOREMAN_TEST_AS", "editor")
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{printed}\n{said}");
    let want = format!(
        "改好了：工作 {id} 的主線：工具與流程 → 書店線（現在是第 {} 版）",
        v + 1
    );
    assert!(said.starts_with(&want), "{said}");
    let show = Command::new(EXE)
        .args(["job", "show", &id, "--db"])
        .arg(&s.db)
        .output()
        .unwrap();
    let show = String::from_utf8(show.stdout).unwrap();
    let want = "編輯器裡的 AI 改的：主線從「工具與流程」改成「書店線」，原因：「他說這件算書店的」";
    assert!(show.contains(want), "{show}");

    // 改成現在那條（寫舊名字也一樣）：只看、要寫都說不用改，要寫的結束碼 1、什麼都沒寫。
    let before = dump(&s.db);
    let v = (v + 1).to_string();
    let (code, said) = s.run(&s.db, "editor", &[&id, "--stream", "書店線"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("主線本來就是這條，不用改"), "{said}");
    let write = [
        &*id,
        "--stream",
        "書店線",
        "--seen",
        &v,
        "--why",
        "再改一次",
    ];
    let (code, said) = s.run(&s.db, "editor", &write);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("主線本來就是這條，不用改"), "{said}");
    assert_eq!(dump(&s.db), before);
}

/// 改子專案：只看印改前改後、照抄那行寫得進去、歷史記原因；名單外只列現有的；跟別的一起給、兩個都給、少了 `--why`
/// 是結束碼 2；跟現在挑的一樣說不用改。每種不收的都什麼都沒寫。
#[test]
fn the_sub_can_be_picked_and_put_back_and_a_wrong_name_lists_the_real_ones() {
    let mut w = World::empty("edit-sub");
    let job = w.open("a", "庫存", FLOW, false);
    // 場地開的工作都在 foreman 這個專案底下。
    let sub = |name: &str, scopes: &[&str], rest| SubprojectSet {
        project: Words::new("foreman").unwrap(),
        name: Words::new(name).unwrap(),
        scopes: scopes.iter().map(|s| Words::new(s).unwrap()).collect(),
        projects: Vec::new(),
        rest,
    };
    w.h.set_subproject(sub("後台", &["admin"], None)).unwrap();
    w.h.set_subproject(sub("本體", &[], Some(SubRest::Plain)))
        .unwrap();
    let s = Site::new(w);
    let id = job.to_string();
    let before = dump(&s.db);
    let v = s.version(job);

    let (code, said) = s.run(&s.db, "editor", &[&id, "--sub", "後台"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.starts_with(&format!("還沒改：工作 {id}「庫存」（第 {v} 版）")),
        "{said}"
    );
    assert!(
        said.contains("子專案：本體（其他都算這個） → 後台（挑的）"),
        "{said}"
    );
    assert_eq!(said.lines().last(), Some(END), "{said}");
    assert_eq!(dump(&s.db), before, "只看不寫");

    for args in [
        vec![&*id, "--sub", "後抬"],
        vec![&*id, "--sub", "後抬", "--seen", "1", "--why", "他說的"],
    ] {
        let (code, said) = s.run(&s.db, "editor", &args);
        assert_eq!(code, Some(1), "{args:?}：{said}");
        assert!(said.contains("沒有叫「後抬」的子專案"), "{said}");
        assert!(said.contains("後台、本體"), "{said}");
        assert!(!said.contains("subproject set"), "不教人登記：{said}");
        assert_eq!(dump(&s.db), before, "{args:?}");
    }
    for (args, says) in [
        (
            vec![&*id, "--sub", "後台", "--stream", "書店線"],
            "要單獨下",
        ),
        (vec![&*id, "--sub", "後台", "--sub-auto"], "只能給一個"),
        (vec![&*id, "--sub", " "], "不能是空白"),
        (vec![&*id, "--sub-auto", "--seen", "1"], "就要給 --why"),
        (
            vec![&*id, "--sub", "後台", "--why", "他說的"],
            "要改才給 --why",
        ),
        (
            vec![
                &*id,
                "--due",
                "2099-01-08",
                "--sub-auto",
                "--seen",
                "1",
                "--why",
                "x",
            ],
            "要單獨下",
        ),
    ] {
        let (code, said) = s.run(&s.db, "editor", &args);
        assert_eq!(code, Some(2), "{args:?}：{said}");
        assert!(said.contains(says), "{args:?}：{said}");
        assert_eq!(dump(&s.db), before, "{args:?}");
    }
    // 照標題分到的就是本體、還沒挑過：改回照標題算不用改。
    let (code, said) = s.run(&s.db, "editor", &[&id, "--sub-auto"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("本來就沒挑子專案、照標題算，不用改"),
        "{said}"
    );

    // 照抄只看時印的那行。
    let printed = said_line(&s.run(&s.db, "editor", &[&id, "--sub", "後台"]).1);
    let out = Command::new("sh")
        .args(["-c", &printed.replace("<他的話>", "他說這件是後台的")])
        .current_dir(&s.w.dir)
        .env("FOREMAN_TEST_AS", "editor")
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{printed}\n{said}");
    let want = format!(
        "改好了：工作 {id} 的子專案：本體（其他都算這個） → 後台（挑的）（現在是第 {} 版）",
        v + 1
    );
    assert!(said.starts_with(&want), "{said}");
    let show = Command::new(EXE)
        .args(["job", "show", &id, "--db"])
        .arg(&s.db)
        .output()
        .unwrap();
    let show = String::from_utf8(show.stdout).unwrap();
    let want = "編輯器裡的 AI 改的：子專案挑成「後台」，原因：「他說這件是後台的」";
    assert!(show.contains(want), "{show}");

    // 挑成現在挑的那個：只看、要寫都說不用改，要寫的結束碼 1、什麼都沒寫；改回照標題算印得出往回的箭頭。
    let before = dump(&s.db);
    let v = (v + 1).to_string();
    let write = [&*id, "--sub", "後台", "--seen", &v, "--why", "再改一次"];
    let (code, said) = s.run(&s.db, "editor", &write);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("的子專案本來就挑「後台」，不用改"), "{said}");
    assert_eq!(dump(&s.db), before);
    let (code, said) = s.run(&s.db, "editor", &[&id, "--sub-auto"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("子專案：後台（挑的） → 本體（其他都算這個）"),
        "{said}"
    );
    assert!(
        said.contains(&format!("--sub-auto --seen {v} --why")),
        "{said}"
    );
}

/// 挑過的名字後來不在名單上（這裡直接改資料檔演）：照標題算，改前那格點出存著的舊名字；
/// `--sub-auto` 照收，把存著的清成空的。
#[test]
fn a_kept_name_off_the_list_shows_and_sub_auto_clears_it() {
    let mut w = World::empty("edit-sub-stale");
    let job = w.open("a", "庫存", FLOW, false);
    w.h.set_subproject(SubprojectSet {
        project: Words::new("foreman").unwrap(),
        name: Words::new("本體").unwrap(),
        scopes: Vec::new(),
        projects: Vec::new(),
        rest: Some(SubRest::Plain),
    })
    .unwrap();
    w.exec(
        "UPDATE jobs SET sub = '舊分類', version = version + 1 WHERE id = ?1",
        [job],
    );
    let s = Site::new(w);
    let id = job.to_string();
    let stored = || -> Option<String> {
        let c = rusqlite::Connection::open(&s.db).unwrap();
        c.query_row("SELECT sub FROM jobs WHERE id = ?1", [job], |r| r.get(0))
            .unwrap()
    };
    let (code, said) = s.run(&s.db, "editor", &[&id, "--sub-auto"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("子專案：本體（其他都算這個），存著挑過的「舊分類」不在名單上、沒生效 → 本體（其他都算這個）"),
        "{said}"
    );
    let v = s.version(job).to_string();
    let (code, said) = s.run(
        &s.db,
        "editor",
        &[&id, "--sub-auto", "--seen", &v, "--why", "清掉舊的"],
    );
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("改好了"), "{said}");
    assert_eq!(stored(), None);
}

/// 根本不能挑子專案的三種（專案沒登記子專案、指揮線、已結束）：只看時先講原因、結束碼 1，
/// 不印照抄就能下的那行，什麼都沒寫。
#[test]
fn a_job_that_cannot_have_a_sub_says_why_before_the_line() {
    let mut bare = World::empty("edit-sub-cannot-bare");
    let plain = bare.open("a", "庫存", FLOW, false);
    let bare = Site::new(bare);

    let mut w = World::empty("edit-sub-cannot");
    w.h.set_subproject(SubprojectSet {
        project: Words::new("foreman").unwrap(),
        name: Words::new("後台").unwrap(),
        scopes: Vec::new(),
        projects: Vec::new(),
        rest: Some(SubRest::Plain),
    })
    .unwrap();
    // 指揮線的表：有開著的子工作格。
    let lead_table = "title = \"統籌\"\nname = \"lead-demo\"\nformat = 12\n\n[[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\n";
    let lead = w.open("lead", "統籌", lead_table, true);
    let gone = w.open("gone", "不要了的", FLOW, false);
    w.mv(
        gone,
        Move::Drop {
            reason: Words::new("不要了").unwrap(),
        },
    );
    let s = Site::new(w);

    for (site, job, why) in [
        (&bare, plain, "沒有登記子專案，沒得挑"),
        (&s, lead, "是指揮線，指揮線不分子專案"),
        (&s, gone, "已經結束了，結束的不改子專案"),
    ] {
        let id = job.to_string();
        let before = dump(&site.db);
        let (code, said) = site.run(&site.db, "editor", &[&id, "--sub", "後台"]);
        assert_eq!(code, Some(1), "{why}：{said}");
        assert!(said.contains(why), "{why}：{said}");
        assert!(!said.contains("--seen"), "不該印照抄就能下的那行：{said}");
        assert_eq!(dump(&site.db), before, "{why}");
    }
}

fn said_of(s: &Site, id: &str) -> String {
    s.run(&s.db, "editor", &[id, "--stream", "書店線"]).1
}

fn said_line(said: &str) -> String {
    said.lines()
        .find_map(|l| l.strip_prefix("他說要改就下："))
        .unwrap_or_else(|| panic!("沒有照抄的指令：{said}"))
        .to_string()
}

/// 截止日：填、改、拿掉一定要寫，印得出改前改後、版本號不變，`job show` 多一行；跟別的旗標一起給、少了 `--seen`／`--why`
/// 是結束碼 2；日期不存在、已經過了、版本號對不上是結束碼 1。每種不收的都什麼都沒寫。工作裡的 AI 下的擋在 `guard_control.rs`。
#[test]
fn the_due_date_is_set_changed_and_removed_in_one_step() {
    let mut w = World::empty("edit-due");
    let job = w.open("a", "庫存", FLOW, false);
    let s = Site::new(w);
    let id = job.to_string();
    let v = s.version(job).to_string();
    let before = dump(&s.db);
    let target = ["--purpose-file", "新 目標.txt"];
    for (args, says) in [
        (
            vec![&*id, "--due", "2099-01-08", target[0], target[1]],
            "--due 要單獨下",
        ),
        (
            vec![&*id, "--due", "2099-01-08", "--stream", "書店線"],
            "--due 要單獨下",
        ),
        (vec![&*id, "--due", "2099-01-08"], "要給 --why"),
        (
            vec![&*id, "--due", "2099-01-08", "--seen", &v],
            "要給 --why",
        ),
        (
            vec![&*id, "--due", "2099-01-08", "--why", "1/8 要"],
            "要給 --why",
        ),
        (
            vec![&*id, "--due", "2099-01-08", "--seen", &v, "--why", " "],
            "不能是空白",
        ),
    ] {
        let (code, said) = s.run(&s.db, "editor", &args);
        assert_eq!(code, Some(2), "{args:?}：{said}");
        assert!(said.contains(says), "{args:?}：{said}");
        assert_eq!(dump(&s.db), before, "{args:?}");
    }
    let stale = (s.version(job) + 1).to_string();
    for (due, seen, says) in [
        ("2099-02-30", &*v, "2099-02-30 這天不存在"),
        ("2020-01-08", &*v, "2020-01-08 已經過了，年份打錯了嗎"),
        ("2099-01-08", &*stale, "你看到的已經是舊的"),
    ] {
        let args = [&*id, "--due", due, "--seen", seen, "--why", "1/8 要"];
        let (code, said) = s.run(&s.db, "editor", &args);
        assert_eq!(code, Some(1), "{due}：{said}");
        assert!(said.contains(says), "{due}：{said}");
        assert_eq!(dump(&s.db), before, "{due}");
    }

    let set = |due: &str, why: &str| {
        let args = [&*id, "--due", due, "--seen", &v, "--why", why];
        let (code, said) = s.run(&s.db, "editor", &args);
        assert_eq!(code, Some(0), "{due}：{said}");
        said
    };
    let said = set("2099-01-08", "1/8 Mac 要到手");
    assert!(
        said.starts_with(&format!(
            "改好了：工作 {id} 截止日改成 2099-01-08（原本沒有）。"
        )),
        "{said}"
    );
    assert!(said.contains(&format!("版本號還是第 {v} 版")), "{said}");
    assert_eq!(s.version(job).to_string(), v, "改截止日不加版本號");
    let said = set("2099-01-15", "Mac 晚一週");
    assert!(
        said.contains("截止日改成 2099-01-15（原本是 2099-01-08）"),
        "{said}"
    );
    let show = |s: &Site| {
        let o = Command::new(EXE)
            .args(["job", "show", &id, "--db"])
            .arg(&s.db)
            .output()
            .unwrap();
        String::from_utf8(o.stdout).unwrap()
    };
    let got = show(&s);
    assert!(got.contains("截止日：2099-01-15（"), "{got}");
    assert!(got.contains(" 編輯器裡的 AI 改：Mac 晚一週）"), "{got}");
    let conn = rusqlite::Connection::open(&s.db).unwrap();
    let who: String = conn
        .query_row("SELECT who FROM dues ORDER BY id DESC LIMIT 1", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(who, "editor", "編輯器裡的 AI 下的記成 editor");
    // 使用者本人在終端機改的，show 寫使用者。
    let args = [
        &*id,
        "--due",
        "2099-01-20",
        "--seen",
        &v,
        "--why",
        "再晚一點",
    ];
    let (code, said) = s.run(&s.db, "person", &args);
    assert_eq!(code, Some(0), "{said}");
    assert!(show(&s).contains(" 使用者改：再晚一點）"), "{}", show(&s));

    // 跟現在一樣：不收、什麼都沒寫。
    let before = dump(&s.db);
    let args = [
        &*id,
        "--due",
        "2099-01-20",
        "--seen",
        &v,
        "--why",
        "再填一次",
    ];
    let (code, said) = s.run(&s.db, "editor", &args);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("截止日本來就是 2099-01-20"), "{said}");
    assert_eq!(dump(&s.db), before);

    let said = set("無", "不趕了");
    assert!(
        said.starts_with(&format!(
            "改好了：工作 {id} 拿掉截止日（原本是 2099-01-20）。"
        )),
        "{said}"
    );
    let got = show(&s);
    assert!(!got.contains("截止日："), "拿掉後不印：{got}");
}
