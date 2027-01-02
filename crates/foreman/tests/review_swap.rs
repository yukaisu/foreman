//! 審查累計退回好幾次還沒過，就換一個沒參與的 AI 接手審；還是沒過才停下等你。
//! 兩份正式步驟表（`tables/`）真的走：派工單、題目、歷史、資料檔、網頁資料都是真的，AI 換成測試給的，
//! 開資料夾、推、GitHub 那幾格換成假的對外動作。
//!
//! 保護不到：真的 AI 會不會照題目逐條交代前一個說的問題；換人之後照樣不會自己合的另一半在 `small_fix_flow.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;

use flow_common::{Answer, Flow, brief, flow_with, full};
use foreman::cmd_table::read_under;
use foreman::store::{
    Act, Actor, By, Check, JobId, Publish, SwitchAct, SwitchHow, ThroughStop, Words, through_stop,
};
use foreman::web::data;
use foreman::web::source::Ask;
use foreman::worker::message::{Order, TookOver};
use foreman::worker::parts::TOOK_OVER_TITLE;
use foreman::worker::talks::remember;
use foreman_core::criteria::Verdict;
use foreman_core::decide::{Event, Status, Why};
use foreman_core::snapshot::freeze;
use foreman_core::table::{FileError, Value as Fact};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use store_common::send;

const SMALL: &str = "small-fix.toml";
const GENERAL: &str = "code-change.toml";
/// 外面的動作換成什麼都不交的假動作：重做也沒有副作用，所以換版時不會因為它們被擋。
const EMPTY: &str = "action = \"fake-facts\"\nscript = \"nothing.json\"";
/// 停下那張卡程式寫的兩句。
const SWAPPED: &str = "中途換過沒參與的 AI 重新審，還是沒過。";
const WAYS: &str =
    "按〔重試〕會先修再審，最多再審 10 次；不做了就放棄這件；想改方向，在〔對話〕說一句。";
/// 只有接手後第一次審的題目有這句。
const EACH: &str = "那裡的每一條，在審查全文各寫一行";

fn tables() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables")
}

/// 正式的表，要連外面的動作換成假的。
fn formal(file: &str) -> String {
    let mut t = std::fs::read_to_string(tables().join(file)).unwrap();
    for (from, to) in [
        ("action = \"open-workspace\"", EMPTY),
        ("action = \"open-branch\"", EMPTY),
        ("keeps_changes = true", "keeps_changes = false"),
        ("action = \"run-checks\"", "action = \"fake-facts\""),
        (
            "action = \"collect-changes\"",
            "action = \"fake-facts\"\nscript = \"facts.json\"",
        ),
        ("action = \"push-branch\"", EMPTY),
        ("action = \"open-pr\"", EMPTY),
        ("action = \"wait-ci\"", EMPTY),
    ] {
        assert!(t.contains(from), "{file} 沒有 {from}，這支測試要跟著改");
        t = t.replace(from, to);
    }
    let at = t.find("id = \"wait-ci\"").unwrap();
    let (head, tail) = t.split_at(at);
    format!("{head}{}", tail.replacen("on_conflict = ", "# ", 1))
}

fn read(rel: &str) -> Result<String, FileError> {
    match rel {
        "nothing.json" | "checks/run.sh" => Ok(json!({"facts": {}}).to_string()),
        "facts.json" => Ok(json!({"facts": {
            "changed_lines": 61, "outside": false, "scope_note": "", "ui_changed": false,
        }})
        .to_string()),
        "general.json" => Ok(json!({"facts": {
            "changed_lines": 61, "guarded": "", "ci_files": "", "ui_changed": false,
        }})
        .to_string()),
        other => read_under(&tables(), other),
    }
}

/// `from` 剛好出現一次才換，換不到就紅。
fn swap_text(t: &str, from: &str, to: &str) -> String {
    assert_eq!(t.matches(from).count(), 1, "{from}");
    t.replace(from, to)
}

type Orders = Rc<RefCell<Vec<Order>>>;

struct Walk {
    f: Flow,
    job: JobId,
    /// 每次叫 AI 的派工單，照先後。
    orders: Orders,
    /// 每次執行的資料夾放在哪（對話編號也記在那裡）。
    runs: PathBuf,
}

/// 審查那格第 `entry` 次說不過的原因。
fn refused(entry: u32) -> String {
    format!("第 {entry} 次的毛病：少一個測試")
}

fn stuck(entry: u32) -> String {
    format!("卡在哪：第 {entry} 次還是互相打架。建議：先決定留哪一條。")
}

/// 照要求交；`bad` 說哪一格第幾次不過，不過的都順手寫一句 `asks`。
fn ai(bad: impl Fn(&str, u32) -> bool + 'static) -> impl FnMut(&Order) -> Answer + 'static {
    move |o| {
        let mut a = Answer::passed(full(o));
        if bad(&o.step_name, o.entry) {
            a = Answer::failed(&refused(o.entry), full(o));
            a.form["summary"]["asks"] = stuck(o.entry).into();
            if o.checks_criteria {
                a.verdict = Some(Verdict::NotMet);
            }
            return a;
        }
        if o.gives_criteria {
            a.criteria = Some(vec!["最後一行有總數".to_string()]);
        }
        if o.checks_criteria {
            a.verdict = Some(Verdict::Met);
        }
        a
    }
}

fn walk(name: &str, table: &str, mut ai: impl FnMut(&Order) -> Answer + 'static) -> Walk {
    let orders: Orders = Rc::default();
    let seen = orders.clone();
    let mut runs = PathBuf::new();
    let f = flow_with(
        &format!("swap-{name}"),
        move |o| {
            seen.borrow_mut().push(o.clone());
            ai(o)
        },
        |c| runs = c.run_root.clone(),
    );
    let general = table.contains("name = \"code-change\"");
    let table = match general {
        true => table.replace("facts.json", "general.json"),
        false => table.to_string(),
    };
    let publish = Publish {
        snapshot: freeze(&table, &read).unwrap().0,
        trial: false,
        why: Words::new("測試").unwrap(),
    };
    f.h.publish_table(publish, By::Cli).unwrap();
    let given = [
        ("touches_ui", Fact::Bool(false)),
        ("risk", Fact::Str("high".to_string())),
    ];
    let given = if general { &given[..] } else { &given[..0] };
    let job = f.open(&table, &read, given, brief("", "", ""));
    Walk {
        f,
        job,
        orders,
        runs,
    }
}

impl Walk {
    /// 巡到停下等你；一直不過的要走一百多輪，所以不用 `until_it_stops`。
    fn stop(&mut self) -> (String, Why) {
        for _ in 0..600 {
            if let Status::WaitingYou { step, why, .. } = self.f.status(self.job) {
                return (self.f.step_name(self.job, step), why);
            }
            self.f.tick_after(1_000);
        }
        panic!("走了 600 輪還沒停：{:?}", self.f.status(self.job));
    }

    /// 一路同意到停在 `gate`。
    fn until(&mut self, gate: &str) {
        for _ in 0..6 {
            let (at, why) = self.stop();
            assert_eq!(why, Why::Gate, "停在 {at}");
            if at == gate {
                return;
            }
            self.approve();
        }
        panic!("走不到 {gate}");
    }

    /// 小修走過〔開始〕、一般工作走過核准計畫，再走到停下。
    fn past(&mut self, gate: &str) -> (String, Why) {
        self.until(gate);
        self.approve();
        self.stop()
    }

    /// 停在〔開始〕的照網頁那樣按（要帶看到的那一份）。
    fn approve(&self) {
        let row = self.f.row(self.job);
        let run = row.job.status.run().unwrap();
        let texts = self.f.reader().texts_shown(&[self.job]).unwrap();
        let sha = (texts.get(&self.job).into_iter().flatten())
            .find(|t| t.kind == "direction")
            .map(|t| t.sha.clone());
        let act = Act {
            check: Some(Check::Texts(vec![("direction".to_string(), sha)])),
            ..Act::new(
                self.job,
                Event::Approve { run },
                Actor::Web { seen: row.version },
            )
        };
        self.f.h.apply(act).unwrap();
    }

    fn retry(&self) {
        let row = self.f.row(self.job);
        let run = row.job.status.run().unwrap();
        let by = Actor::Web { seen: row.version };
        send(&self.f.h, self.job, Event::Retry { run }, by).unwrap();
    }

    /// 發布 `table` 當新的一版、換過去接著走。
    fn switch(&self, table: &str) {
        let publish = Publish {
            snapshot: freeze(table, &read).unwrap().0,
            trial: false,
            why: Words::new("調次數").unwrap(),
        };
        let to = self.f.h.publish_table(publish, By::Cli).unwrap().version;
        let act = SwitchAct {
            job: self.job,
            to,
            how: SwitchHow::MoveOn,
            why: Words::new("調次數").unwrap(),
            seen: self.f.row(self.job).version,
            by: By::Cli,
        };
        self.f.h.switch_table(act).unwrap();
    }

    /// 某一格每次派工用哪段對話。
    fn talks(&self, step: &str) -> Vec<String> {
        (self.orders.borrow().iter())
            .filter(|o| o.step_name == step)
            .map(|o| o.conversation.clone().unwrap())
            .collect()
    }

    fn took_over(&self, step: &str) -> Vec<Option<TookOver>> {
        (self.orders.borrow().iter())
            .filter(|o| o.step_name == step)
            .map(|o| o.took_over)
            .collect()
    }

    fn panel(&self) -> Value {
        let got = data::panel(&self.f.reader(), Ask::Job(self.job), self.f.now());
        got.unwrap_or_else(|_| panic!("面板讀不出來"))["panel"].clone()
    }

    fn you(&self) -> Value {
        data::home(&self.f.reader(), self.f.now()).unwrap()["jobs"][0]["you"].clone()
    }

    fn raw(&self) -> String {
        self.you()["detail"]["raw"].as_str().unwrap().to_string()
    }

    fn note(&self) -> Value {
        self.panel()["summary"]["review_note"].clone()
    }
}

/// 〔做到好〕開著的話，停在合併會是因為什麼。
fn through(w: &Walk) -> Option<ThroughStop> {
    let db = Connection::open(&w.f.db).unwrap();
    // 這裡的 PR 是假的：補一筆「可合、就是最後做出來那一版」，只剩審過沒要看。
    db.execute_batch(
        "INSERT OR REPLACE INTO prs (job_id, number, url, state, head, latest, others, updated_at) \
             VALUES (1, 1, 'https://github.com/a/b/pull/1', 'mergeable', 'a1', 1, '[]', 1)",
    )
    .unwrap();
    let row = w.f.row(w.job);
    let table = store_common::readable(w.f.reader().job(w.job).unwrap().unwrap())
        .table
        .unwrap();
    through_stop(&db, w.job, &table, &row.job).unwrap()
}

fn same(name: &str, n: usize) -> Vec<String> {
    vec![name.to_string(); n]
}

fn swapped(after: u32, n: u32) -> String {
    format!("（每累計退回 {after} 次就換一個 AI 審，換過 {n} 次。）")
}

/// 一直不過：前 6 次同一個 AI，第 7～10 次換成另一個，第 10 次才停；停下時沒有 AI 在跑，卡上寫得出卡在哪與三條路。
#[test]
fn ten_refusals_use_two_reviewers_and_then_stop_with_the_ways_out() {
    let mut w = walk("all", &formal(SMALL), ai(|s, _| s == "code-review"));
    let (at, why) = w.past("start-ok");
    assert_eq!(at, "code-review");
    let mut want = same("code-reviewer", 6);
    want.extend(same("code-reviewer#2", 4));
    assert_eq!(w.talks("code-review"), want);
    let after = |first| Some(TookOver { after: 6, first });
    let mut turns = vec![None; 6];
    turns.extend([after(true), after(false), after(false), after(false)]);
    assert_eq!(w.took_over("code-review"), turns);

    // 第 7 次的題目：前一個 AI 最後的原因剛好一次，也只有它要逐條交代。
    for n in 1..=10 {
        let asked = w.f.asked("code-review", n);
        assert_eq!(asked.contains(TOOK_OVER_TITLE), n > 6, "第 {n} 次");
        assert_eq!(asked.contains(EACH), n == 7, "第 {n} 次");
        assert_eq!(asked.contains("累計退回 6 次還沒過"), n > 6, "第 {n} 次");
    }
    let seventh = w.f.asked("code-review", 7);
    assert_eq!(seventh.matches(&refused(6)).count(), 1, "{seventh}");

    // 停下：沒有還開著的執行，存的原因是 AI 寫的那句、沒有程式接的兩句。
    let open = "SELECT count(*) FROM runs WHERE result IS NULL AND ended_at IS NULL";
    assert_eq!(w.f.sql(open), ["0"]);
    let Why::Failed { reason } = why else {
        panic!("{why:?}")
    };
    assert_eq!(reason, refused(10));
    let raw = w.raw();
    assert_eq!(raw, format!("{}\n\n{SWAPPED}\n{WAYS}", refused(10)));
    let you = w.you();
    assert_eq!(you["asks"], stuck(10));
    assert_eq!(you["detail"]["why_stopped"], "used_up");
    assert_eq!(you["detail"]["count"], 9);
    // 「卡在哪」只給使用者看：換人之前寫的不留，寫程式的 AI 一次都沒收到。
    let kept = w.f.sql("SELECT count(*) FROM lines WHERE name = 'asks'");
    assert_eq!(kept, ["4"]);
    for n in 1..=10 {
        assert!(!w.f.asked("implement", n).contains("互相打架"), "第 {n} 次");
    }
}

/// 停下按〔重試〕：接著最後那個 AI 審；又累計退回 6 次再換一個。
#[test]
fn a_retry_goes_on_with_the_last_reviewer_and_counts_again() {
    let mut w = walk("retry", &formal(SMALL), ai(|s, _| s == "code-review"));
    w.past("start-ok");
    w.retry();
    let (at, _) = w.stop();
    assert_eq!(at, "code-review");
    let mut want = same("code-reviewer#2", 6);
    want.extend(same("code-reviewer#3", 4));
    assert_eq!(w.talks("code-review")[10..], want);
    assert!(w.took_over("code-review")[16].unwrap().first);
    assert!(!w.f.asked("implement", 11).contains("按〔重試〕"));
    assert_eq!(w.raw(), format!("{}\n\n{SWAPPED}\n{WAYS}", refused(20)));
}

/// 換人之後過了：合併卡的審查那句寫換過幾次，次數照數；「卡在哪」不留在合併卡上。沒換過的一字不差。
#[test]
fn the_merge_card_says_how_many_times_the_reviewer_changed() {
    let bad = |last: u32| ai(move |s, n| s == "code-review" && n <= last);
    let mut w = walk("pass-8", &formal(SMALL), bad(7));
    let stop = w.past("start-ok");
    assert_eq!(stop, ("approve-merge".to_string(), Why::Gate));
    let said = "code-review第 8 次寫的review_note";
    assert_eq!(w.note(), format!("{}{said}", swapped(6, 1)));
    assert_eq!(w.panel()["facts"]["review"]["times"], 8);
    assert_eq!(w.you()["asks"], Value::Null);

    for last in [0, 5] {
        let mut w = walk(&format!("pass-{last}"), &formal(SMALL), bad(last));
        let stop = w.past("start-ok");
        assert_eq!(stop, ("approve-merge".to_string(), Why::Gate));
        let said = format!("code-review第 {} 次寫的review_note", last + 1);
        assert_eq!(w.note(), said);
    }
}

/// 換來的 AI 沒寫審查那句時，只放換過人這句，不空著。
#[test]
fn a_missing_review_note_still_says_the_reviewer_changed() {
    let mut one = ai(|s, n| s == "code-review" && n <= 6);
    let mut w = walk("no-note", &formal(SMALL), move |o| {
        let mut a = one(o);
        if o.step_name == "code-review" {
            a.form["summary"]
                .as_object_mut()
                .unwrap()
                .remove("review_note");
        }
        a
    });
    w.past("start-ok");
    assert_eq!(w.note(), swapped(6, 1));
}

/// 審計畫同一套：第 5 次換人；過了之後核准計畫那張卡寫換過 1 次、不留「卡在哪」。審程式照樣從原本那個開始。
#[test]
fn the_plan_review_changes_reviewer_too_and_leaves_the_code_review_alone() {
    let mut w = walk(
        "plan",
        &formal(GENERAL),
        ai(|s, n| s == "plan-review" && n <= 5),
    );
    w.until("approve-plan");
    let mut want = same("plan-reviewer", 4);
    want.extend(same("plan-reviewer#2", 2));
    assert_eq!(w.talks("plan-review"), want);
    assert!(w.f.asked("plan-review", 5).contains("累計退回 4 次還沒過"));
    let said = "plan-review第 6 次寫的review_note";
    assert_eq!(w.note(), format!("{}{said}", swapped(4, 1)));
    // 真的存過那句，只是這一關不給。
    let kept = w.f.sql("SELECT count(*) FROM lines WHERE name = 'asks'");
    assert_eq!(kept, ["1"]);
    assert_eq!(w.you()["asks"], Value::Null);
    w.approve();
    assert_eq!(w.stop().0, "approve-merge");
    assert_eq!(w.talks("code-review"), ["code-reviewer"]);
    assert_eq!(w.note(), "code-review第 1 次寫的review_note");
}

/// 審計畫 8 次都沒過才停。
#[test]
fn eight_refused_plans_stop() {
    let mut w = walk("plan-stop", &formal(GENERAL), ai(|s, _| s == "plan-review"));
    w.until("confirm-ok");
    w.approve();
    assert_eq!(w.stop().0, "plan-review");
    assert_eq!(w.talks("plan-review").len(), 8);
    let ways = WAYS.replace("10 次", "8 次");
    assert_eq!(w.raw(), format!("{}\n\n{SWAPPED}\n{ways}", refused(8)));
}

/// 接手的工人半路不見、重派：還是同一段新對話，照樣是第一次的寫法。
#[test]
fn a_lost_worker_does_not_use_up_the_first_turn() {
    let mut w = walk(
        "lost",
        &formal(SMALL),
        ai(|s, n| s == "code-review" && n <= 7),
    );
    w.f.sys
        .vanish
        .borrow_mut()
        .push(("code-review".to_string(), 7));
    let (at, why) = w.past("start-ok");
    assert_eq!((at.as_str(), why), ("approve-merge", Why::Gate));
    assert!(w.f.sys.vanish.borrow().is_empty(), "真的不見過一次");
    let first: Vec<_> = (w.took_over("code-review")[6..].iter())
        .map(|t| t.unwrap().first)
        .collect();
    assert_eq!(first, [true, true, false], "第 7 次兩張派工單、第 8 次");
    assert_eq!(w.talks("code-review")[6..], same("code-reviewer#2", 3));
}

/// 換人之後改完、還沒再審：不算審過，開著〔做到好〕也不會自己合。
/// 前一個 AI 說過「要先給使用者看」的，換來的說「不用」也照樣停在合併。
#[test]
fn a_swap_loosens_nothing_about_what_may_merge() {
    let mut one = ai(|s, n| s == "code-review" && n <= 7);
    let mut w = walk("fresh", &formal(SMALL), move |o| {
        let mut a = one(o);
        if o.step_name == "code-review" && o.entry == 2 {
            a.form["summary"]["look_first"] = "要：改到登入".into();
        }
        a
    });
    w.until("start-ok");
    w.approve();
    for _ in 0..600 {
        if w.talks("implement").len() == 8 && w.talks("code-review").len() == 7 {
            break;
        }
        w.f.tick_after(1_000);
    }
    assert_eq!(w.talks("implement").len(), 8);
    assert_eq!(through(&w), Some(ThroughStop::NotReviewed(None)));
    assert_eq!(w.stop().0, "approve-merge");
    let look = ThroughStop::LookFirst("要：改到登入".to_string());
    assert_eq!(through(&w), Some(look), "審過了，剩前一個 AI 說要先看");
}

/// 舊表停在第 6 次、改版時換到新表：其實沒換過人，不寫換過；〔重試〕那句照寫。
#[test]
fn a_job_stopped_on_the_old_table_never_claims_a_swap() {
    let new = formal(SMALL);
    let old = swap_text(&new, "max = 9 }\nfresh_after = 6\n", "max = 5 }\n");
    let mut w = walk("old", &old, ai(|s, _| s == "code-review"));
    w.past("start-ok");
    assert_eq!(w.raw(), refused(6), "沒寫 fresh_after 的表一字不差");
    // 沒寫的表：對話名照舊、派工單沒有那一欄、「卡在哪」不留。
    assert_eq!(w.talks("code-review"), same("code-reviewer", 6));
    assert_eq!(w.took_over("code-review"), vec![None; 6]);
    assert_eq!(
        w.f.sql("SELECT count(*) FROM lines WHERE name = 'asks'"),
        ["0"]
    );
    // 新表的次數比已經退回的還少，也一樣沒換過。
    w.switch(&new);
    assert_eq!(w.raw(), format!("{}\n\n{WAYS}", refused(6)));
    w.switch(&swap_text(&new, "fresh_after = 6\n", "fresh_after = 4\n"));
    assert_eq!(w.raw(), format!("{}\n\n{WAYS}", refused(6)));
}

/// 剛換人、換來的還沒審完就停在別格：面板放的還是前一個 AI 的審查，不寫換過。
#[test]
fn the_note_waits_until_the_new_reviewer_has_reviewed() {
    let mut one = ai(|s, _| s == "code-review");
    let mut w = walk("waits", &formal(SMALL), move |o| {
        if o.step_name == "implement" && o.entry == 7 {
            return Answer::failed("做不出來", full(o));
        }
        one(o)
    });
    assert_eq!(w.past("start-ok").0, "implement");
    assert_eq!(w.note(), "code-review第 6 次寫的review_note");
}

/// 換來的 AI 第一次就說過、你在合併退回：改完還沒再審不算審過；再審是同一個 AI，不再叫它從頭逐條交代。
#[test]
fn after_a_pass_the_new_reviewer_is_no_longer_new_and_a_change_needs_review() {
    let mut w = walk(
        "passed",
        &formal(SMALL),
        ai(|s, n| s == "code-review" && n <= 6),
    );
    assert_eq!(w.past("start-ok").0, "approve-merge");
    assert_ne!(through(&w), Some(ThroughStop::NotReviewed(None)), "審過了");
    let row = w.f.row(w.job);
    let run = row.job.status.run().unwrap();
    let note = "欄名改短一點".to_string();
    let by = Actor::Web { seen: row.version };
    send(&w.f.h, w.job, Event::Reject { run, note }, by).unwrap();
    for _ in 0..600 {
        // 改完、正在推上去之前的檢查：還沒輪到審程式。
        if let Status::Running { step, .. } = w.f.status(w.job)
            && w.talks("implement").len() == 8
            && w.f.step_name(w.job, step) != "implement"
        {
            break;
        }
        w.f.tick_after(1_000);
    }
    assert_eq!(w.talks("code-review").len(), 7, "還沒再審");
    assert_eq!(through(&w), Some(ThroughStop::NotReviewed(None)));
    assert_eq!(w.stop().0, "approve-merge");
    assert_eq!(w.talks("code-review")[6..], same("code-reviewer#2", 2));
    let first: Vec<_> = (w.took_over("code-review")[6..].iter())
        .map(|t| t.unwrap().first)
        .collect();
    assert_eq!(first, [true, false]);
}

/// 做到一半換到「比較少次就換人」的表：已經退回的次數超過了，下一次退回之後要真的換人，卡片那句才不是假的。
#[test]
fn a_smaller_number_in_a_new_table_still_changes_the_reviewer() {
    let table = formal(SMALL);
    let mut one = ai(|s, _| s == "code-review");
    let mut w = walk("smaller", &table, move |o| {
        // 第 6 次實作說做不出來：停下，正好換表。
        if o.step_name == "implement" && o.entry == 6 {
            return Answer::failed("先停一下", full(o));
        }
        one(o)
    });
    assert_eq!(w.past("start-ok").0, "implement");
    assert_eq!(w.talks("code-review").len(), 5);
    w.switch(&swap_text(&table, "fresh_after = 6\n", "fresh_after = 4\n"));
    w.retry();
    assert_eq!(w.stop().0, "code-review");
    let mut want = same("code-reviewer", 6);
    want.extend(same("code-reviewer#2", 4));
    assert_eq!(w.talks("code-review"), want);
    assert!(w.raw().contains(SWAPPED));
}

/// 你在編輯器開著的要是真的要接回的那段才擋：換人之後，開著前一個 AI 的對話不擋，開著現在這個的才擋。
#[test]
fn only_the_current_reviewers_open_conversation_holds_the_next_review() {
    for (open, held) in [("sess-1", false), ("sess-2", true)] {
        let mut w = walk(
            &format!("editor-{open}"),
            &formal(SMALL),
            ai(|s, n| s == "code-review" && n <= 7),
        );
        w.until("start-ok");
        remember(&w.runs, w.job, "code-reviewer", "sess-1").unwrap();
        remember(&w.runs, w.job, "code-reviewer#2", "sess-2").unwrap();
        w.approve();
        for _ in 0..600 {
            if w.talks("code-review").len() == 7 {
                break;
            }
            w.f.tick_after(1_000);
        }
        let dir = w.f.root.join("sessions");
        std::fs::create_dir_all(&dir).unwrap();
        let pid = std::process::id();
        let start = foreman::worker::editor::proc_start(pid).unwrap();
        let session = json!({
            "pid": pid, "sessionId": open, "procStart": start,
            "kind": "interactive", "entrypoint": "claude-vscode",
        });
        std::fs::write(dir.join("1.json"), session.to_string()).unwrap();
        for _ in 0..60 {
            w.f.tick_after(1_000);
        }
        let want = if held { 7 } else { 8 };
        assert_eq!(w.talks("code-review").len(), want, "開著 {open}");
        assert_eq!(w.f.gate().blocked(w.job).is_some(), held, "開著 {open}");
    }
}

/// 歷史讀不回來：停下說原因，不默默換回原本那個 AI。
#[test]
fn an_unreadable_history_stops_instead_of_guessing_the_reviewer() {
    let mut w = walk("history", &formal(SMALL), ai(|_, _| false));
    w.until("start-ok");
    w.approve();
    // 實作派出去之後才弄壞：只有會換人的審查那格要讀歷史決定找誰。
    while w.talks("implement").is_empty() {
        w.f.tick_after(1_000);
    }
    let db = Connection::open(&w.f.db).unwrap();
    let sql = "UPDATE history SET note = '{\"壞掉\":1}' WHERE seq = (SELECT min(seq) FROM history)";
    assert_eq!(db.execute(sql, []).unwrap(), 1);
    let (at, why) = w.stop();
    assert_eq!(at, "code-review");
    assert!(matches!(why, Why::Broken { .. }), "{why:?}");
    assert!(w.talks("code-review").is_empty(), "沒有起 AI");
}
