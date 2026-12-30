//! 他說過、還沒談定的事，在談定之前一律不能合併；談定之後也要他再按一次（`store/sorted.rs`）。
//!
//! 會合進去的路一條一例：按〔合併〕、停在合併那格重試（網頁與指令）、〔做到好〕、解完衝突照先前的同意、〔檢查過了就自己合〕、
//! 正在合的當下。沒有合併那關的步驟表要真的派工才看得到，在 `github_flow.rs`。
//! 把哪一處的 `still_talking` 拿掉，那一例就會紅；`just_settled` 拿掉，談定後那幾例會紅。
//!
//! 邊界：真的資料檔與寫入的執行緒，格子的結果由測試交。他說的話直接給（從對話紀錄認出來由 `typed_words` 驗）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::sorted::{SortDone, SortLine, SortWrite, Taken};
use foreman::store::talks::TalkWrite;
use foreman::store::{
    Act, Actor, Applied, Check, GrantAct, GrantWhat, JobId, PrSaid, Readable, Resolved, StoreError,
    ThroughStop, Words, through_stop,
};
use foreman::typed::{Message, Talk};
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, ResolvedIn, Status, Why};
use foreman_core::said::{CASUAL, DROPPED, SETTLED, TALKING};
use foreman_core::table::Value as Fact;
use std::cell::Cell;
use std::collections::BTreeMap;
use store_common::{dump, readable};
use web_store::World;

/// 寫計畫 → 寫程式 → 收回 → 審 → 等檢查 → 合併那關 → 合併。
const TABLE: &str = r#"format = 5
name = "talking"
title = "還在談就不能合併"

[facts.guarded]
type = "string"
set_by = "collect"

[[step]]
id = "workspace"
kind = "program"
action = "open-workspace"

[[step]]
id = "branch"
kind = "program"
action = "open-branch"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives = ["plan"]

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
gives = ["pr"]
keeps_changes = true

[[step]]
id = "collect"
kind = "program"
action = "collect-changes"
sets = ["guarded"]

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
gives = ["review"]
on_fail = { back_to = "code", max = 3 }

[[step]]
id = "ci"
kind = "program"
action = "fake-external"
on_fail = { back_to = "code", max = 3 }

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"
reject_to = "code"

[[step]]
id = "land"
kind = "program"
action = "merge"
on_fail = { back_to = "ci", max = 3 }
on_conflict = { back_to = "code", max = 2 }
"#;

const PLAN: &str =
    "[[step]]\nid = \"plan\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"plan\"]\n\n";

struct Case {
    w: World,
    id: JobId,
    /// 還有幾分鐘到 `NOW`；每動一下過一分鐘，先後才分得出來。
    left: Cell<i64>,
    /// PR 現在是哪一版。
    head: Cell<&'static str>,
    /// 從哪一版起只多了解衝突。
    from: Cell<Option<&'static str>>,
}

impl Case {
    fn with(name: &str, table: &str) -> Case {
        let mut w = World::empty(name);
        let id = w.open("a", "搜尋結果加上庫存", table, true);
        Case {
            w,
            id,
            left: Cell::new(2_900),
            head: Cell::new("a1"),
            from: Cell::new(None),
        }
    }

    fn new(name: &str) -> Case {
        Case::with(name, TABLE)
    }

    /// 走到在跑 `step`。
    fn at(name: &str, step: &str) -> Case {
        let c = Case::new(name);
        c.go(step);
        c
    }

    fn later(&self) -> i64 {
        self.left.set(self.left.get() - 1);
        self.w.at(self.left.get());
        web_store::ago(self.left.get())
    }

    fn now(&self) -> Readable {
        readable(self.w.reader.job(self.id).unwrap().unwrap())
    }

    /// 在哪一格、是不是在跑。
    fn step(&self) -> (String, bool) {
        let r = self.now();
        let (step, runs) = match r.row.job.status {
            Status::Running { step, .. } => (step, true),
            Status::WaitingYou { step, .. } => (step, false),
            other => panic!("沒停在哪一格：{other:?}"),
        };
        (r.table.unwrap().steps[step].id.clone(), runs)
    }

    #[track_caller]
    fn runs(&self, step: &str) {
        assert_eq!(self.step(), (step.to_string(), true));
    }

    #[track_caller]
    fn waits(&self, step: &str) {
        assert_eq!(self.step(), (step.to_string(), false));
    }

    fn pass(&self) {
        self.later();
        let (name, run) = (self.step().0, self.w.run(self.id));
        if name == "review" {
            let say = serde_json::json!({"look_first": "不用"});
            self.w.say(self.id, run, say);
        }
        if name == "plan" {
            // 題目交出去的時間：寫計畫的 AI 讀得到在這之前存的筆記。
            let sql = "UPDATE effects SET done_at = ?2 WHERE job_id = ?1 AND kind = 'run' \
                 AND json_extract(effect, '$.run') = ?3";
            let run = i64::try_from(run).unwrap();
            self.w.exec(sql, [self.id, self.later(), run]);
            self.w.text(
                self.id,
                run,
                "plan",
                &"計畫".repeat(usize::try_from(run).unwrap()),
            );
        }
        let facts = match name.as_str() {
            "collect" => BTreeMap::from([("guarded".to_string(), Fact::Str(String::new()))]),
            _ => BTreeMap::new(),
        };
        let event = Event::Passed {
            run,
            facts,
            children: None,
            report: Report::default(),
        };
        let resolved = self.from.get().map(|from| {
            Box::new(Resolved {
                from: from.to_string(),
                at: self.head.get().to_string(),
                main: "m9".to_string(),
                places: vec![ResolvedIn {
                    path: "src/a.rs".to_string(),
                    n: 1,
                    lines: 3,
                }],
            })
        });
        let pr = (name == "ci").then(|| PrSaid {
            number: 7,
            url: "https://github.com/example/shop/pull/7".to_string(),
            head: self.head.get().to_string(),
            state: "mergeable".to_string(),
            updated_at: None,
            carried: false,
            others: Some(Vec::new()),
            latest: true,
            local_only: false,
            resolved,
            only_you: None,
        });
        let act = Act {
            pr,
            ..Act::new(self.id, event, Actor::Program)
        };
        self.w.h.apply(act).unwrap();
    }

    fn go(&self, until: &str) {
        for _ in 0..30 {
            let (step, runs) = self.step();
            if !runs || step == until {
                return;
            }
            self.pass();
        }
        panic!("走了 30 格還沒停");
    }

    fn event(&self, event: impl Fn(u64, String) -> Event) {
        self.later();
        if self.step().0 == "review" {
            let say = serde_json::json!({"look_first": "不用"});
            self.w.say(self.id, self.w.run(self.id), say);
        }
        let event = event(self.w.run(self.id), "x".to_string());
        self.w.event(self.id, event, Actor::Program);
    }

    /// 他在編輯器說一句，AI 照這樣分。
    fn sort(&self, kind: &str, on: Option<i64>, gist: Option<&str>) -> SortDone {
        let at = self.later();
        let quote = format!("第 {at} 刻說的那一句話");
        let mut talk = Talk::default();
        talk.talk = "t".to_string();
        talk.typed.push(Message {
            id: at.to_string(),
            at,
            text: quote.clone(),
        });
        let line = SortLine {
            line: 1,
            quote,
            kind: kind.to_string(),
            on,
            gist: gist.map(str::to_string),
        };
        self.later();
        let job = self.id;
        let lines = vec![line];
        self.w.h.sort_said(SortWrite { job, lines, talk }).unwrap()
    }

    fn talk(&self) -> SortDone {
        self.sort(TALKING, None, Some("沒貨的要不要排後面"))
    }

    fn settle(&self) -> SortDone {
        self.sort(SETTLED, Some(1), Some("沒貨的排後面"))
    }

    fn note(&self) {
        self.later();
        let seen = self.w.reader.job_talk(self.id).unwrap().map_or(0, |t| t.n);
        let write = TalkWrite {
            job: self.id,
            note: Words::new("沒貨的排後面").unwrap(),
            seen,
        };
        self.w.h.job_talk(write).unwrap();
    }

    fn web(&self) -> Actor {
        let seen = self.now().row.version;
        Actor::Web { seen }
    }

    /// 網頁按〔合併〕：停在合併那關是核准，停在合併那格是重跑那格，都帶看到的那一版。
    fn press(&self) -> Result<Applied, StoreError> {
        self.later();
        let run = self.w.run(self.id);
        let event = match self.step().0.as_str() {
            "merge" => Event::Approve { run },
            _ => Event::Retry { run },
        };
        let check = Some(Check::Pr {
            number: 7,
            head: Some(self.head.get().to_string()),
            approve: true,
        });
        let act = Act::new(self.id, event, self.web());
        self.w.h.apply(Act { check, ..act })
    }

    fn retry(&self, actor: Actor) -> Result<Applied, StoreError> {
        self.later();
        let run = self.w.run(self.id);
        self.w
            .h
            .apply(Act::new(self.id, Event::Retry { run }, actor))
    }

    fn by_command(&self) -> Result<Applied, StoreError> {
        let seen = self.now().row.version;
        self.retry(Actor::Cli { seen })
    }

    /// 網頁勾〔檢查過了就自己合〕或按〔做到好〕。
    fn tick(&self, what: GrantWhat) {
        self.later();
        let head = (what == GrantWhat::Merge).then(|| self.head.get().to_string());
        let act = GrantAct {
            job: self.id,
            what,
            on: true,
            head,
            actor: self.web(),
            check: None,
        };
        self.w.h.grant(act).unwrap();
    }

    fn ticked(&self) -> bool {
        let sql = "SELECT count(*) FROM grants WHERE job_id = ?1 AND what = 'merge' AND given = 1";
        self.w
            .sql
            .query_row(sql, [self.id], |r| r.get::<_, i64>(0))
            .unwrap()
            == 1
    }

    fn heads(&self) -> Vec<String> {
        self.w.reader.approved_heads(self.id).unwrap()
    }

    fn why(&self) -> Option<ThroughStop> {
        let r = self.now();
        through_stop(&self.w.sql, self.id, r.table.as_ref().unwrap(), &r.row.job).unwrap()
    }

    /// 不收、講得出是哪一件、資料檔一個字沒變。
    #[track_caller]
    fn refused(&self, press: impl FnOnce(&Case) -> Result<Applied, StoreError>) {
        let before = dump(&self.w.db);
        match press(self) {
            Err(StoreError::StillTalking(why)) => {
                assert!(why.contains("沒貨的要不要排後面（"), "{why}");
                assert!(
                    why.contains("還有 1 件沒談定") && why.contains("打「接手 "),
                    "{why}"
                );
            }
            other => panic!("要不收：{other:?}"),
        }
        assert_eq!(before, dump(&self.w.db), "不收卻寫了");
    }

    /// 正在合的那次停下來了，手上沒有任何同意。
    #[track_caller]
    fn halted(&self, why: &str) {
        self.waits("land");
        match self.now().row.job.status {
            Status::WaitingYou {
                why: Why::Broken { reason },
                ..
            } => assert!(reason.contains(why), "{reason}"),
            other => panic!("{other:?}"),
        }
        let sql = "SELECT count(*) FROM runs WHERE job_id = ?1 AND ended_at IS NULL";
        let open: i64 = self.w.sql.query_row(sql, [self.id], |r| r.get(0)).unwrap();
        assert_eq!(open, 0, "那次執行要收掉");
        assert_eq!(self.heads(), Vec::<String>::new());
    }
}

fn still() -> Option<ThroughStop> {
    Some(ThroughStop::StillTalking("沒貨的要不要排後面".to_string()))
}

fn settled() -> Option<ThroughStop> {
    Some(ThroughStop::JustSettled("沒貨的排後面".to_string()))
}

#[test]
fn the_merge_button_waits_until_it_is_settled() {
    for kind in [SETTLED, DROPPED] {
        let c = Case::at(&format!("talking-gate-{kind}"), "land");
        c.waits("merge");
        assert_eq!(c.talk().taken, Taken::default(), "還沒答應過，沒有東西收回");
        // 還沒照做的話同時在：先講沒談定的，按鈕帶的「這幾句不用了」也沒有收。
        c.w.you_said(c.id, "字再大一點");
        c.refused(Case::press);
        assert_eq!(c.w.reader.unsent_chat(c.id).unwrap().len(), 1);
        c.w.all_heard(c.id);
        c.sort(kind, Some(1), None);
        c.press().unwrap();
        c.runs("land");
        assert_eq!(c.heads(), ["a1"]);
    }
}

/// 停在合併那格：三種重試都不收，先前按過的〔合併〕也收回；談定後重試合不進去，按〔合併〕才合。
#[test]
fn trying_the_merge_step_again_waits_too() {
    let c = Case::at("talking-step", "land");
    c.press().unwrap();
    c.event(|run, reason| Event::Broken { run, reason });
    assert_eq!(c.heads(), ["a1"]);
    let taken = c.talk().taken;
    assert_eq!((taken.agreed, taken.halted), (true, false));
    c.refused(Case::press);
    c.refused(|c| c.retry(c.web()));
    c.refused(Case::by_command);
    c.settle();
    c.by_command().unwrap();
    c.runs("land");
    assert_eq!(c.heads(), Vec::<String>::new(), "合併那格會停在沒按過");
    c.event(|run, reason| Event::Broken { run, reason });
    c.press().unwrap();
    assert_eq!(c.heads(), ["a1"]);
}

/// 〔做到好〕：還在談停、剛談定也停；中間為了別的原因再改幾輪照停，按〔合併〕才合。
#[test]
fn carrying_through_stops_while_talking_and_right_after() {
    let c = Case::new("talking-through");
    c.tick(GrantWhat::Through);
    c.go("review");
    c.talk();
    c.settle();
    c.event(|run, reason| Event::Failed { run, reason });
    c.go("ci");
    c.event(|run, reason| Event::Failed { run, reason });
    c.go("ci");
    c.sort(TALKING, None, Some("字要多大"));
    c.go("land");
    c.waits("merge");
    let gist = "字要多大".to_string();
    assert_eq!(c.why(), Some(ThroughStop::StillTalking(gist)));
    // 又談定一件：兩件都還沒按過，都列。
    c.sort(DROPPED, Some(2), None);
    c.waits("merge");
    let both = "沒貨的排後面\n字要多大".to_string();
    assert_eq!(c.why(), Some(ThroughStop::JustSettled(both)));
    // 還有話沒照做時先講剛談定的。
    c.w.you_said(c.id, "謝謝");
    assert!(matches!(c.why(), Some(ThroughStop::JustSettled(_))));
    c.w.all_heard(c.id);
    c.press().unwrap();
    c.runs("land");
    // 按過之後就不算剛談定：碰到衝突、解完，照樣自己合。
    c.event(|run, reason| Event::Conflicted { run, reason });
    c.head.set("b2");
    c.from.set(Some("a1"));
    c.go("land");
    c.runs("land");
    assert_eq!(c.heads(), ["b2"]);
}

/// 寫計畫之前就談定、也存進筆記的不停：寫計畫的 AI 讀得到。其他三種（沒存、談定前存的、計畫的題目交出去才存）都停；
/// 沒有寫計畫那格的表也停。
#[test]
fn only_a_plan_written_after_the_saved_note_carries_what_was_settled() {
    for (name, before, after, late, goes) in [
        ("saved", false, true, false, true),
        ("none", false, false, false, false),
        ("old", true, false, false, false),
        ("late", false, false, true, false),
    ] {
        let c = Case::new(&format!("talking-plan-{name}"));
        c.tick(GrantWhat::Through);
        c.talk();
        if before {
            c.note();
        }
        c.settle();
        if after {
            c.note();
        }
        c.go("code");
        if late {
            c.note();
        }
        c.go("land");
        assert_eq!(c.step().1, goes, "{name}");
        assert_eq!(c.why(), if goes { None } else { settled() }, "{name}");
    }
    let c = Case::with("talking-no-plan", &TABLE.replace(PLAN, ""));
    c.tick(GrantWhat::Through);
    c.talk();
    c.settle();
    c.note();
    c.go("land");
    c.waits("merge");
    assert_eq!(c.why(), settled());
}

/// 按過〔合併〕、碰到衝突，解的時候說「我再想想」：解完不照先前的同意合，談定後也不會。
#[test]
fn the_earlier_consent_does_not_carry_over_a_conflict_once_he_wants_to_think() {
    for talks in [false, true] {
        let c = Case::at(&format!("talking-conflict-{talks}"), "land");
        c.press().unwrap();
        c.event(|run, reason| Event::Conflicted { run, reason });
        c.runs("code");
        c.head.set("b2");
        c.from.set(Some("a1"));
        if talks {
            assert!(c.talk().taken.agreed);
        }
        c.go("land");
        assert_eq!(c.step().1, !talks);
        if talks {
            c.settle();
            c.waits("merge");
            assert_eq!(c.heads(), Vec::<String>::new());
            c.press().unwrap();
        }
        assert!(c.heads().contains(&"b2".to_string()));
    }
}

/// 解衝突時說了「我再想想」、接著又勾〔檢查過了就自己合〕：收回過的同意又有了一份，解完還是停在合併那關。
#[test]
fn ticking_while_still_talking_does_not_carry_over_a_conflict() {
    let c = Case::at("talking-conflict-tick", "land");
    c.press().unwrap();
    c.event(|run, reason| Event::Conflicted { run, reason });
    c.talk();
    c.tick(GrantWhat::Merge);
    c.head.set("b2");
    c.from.set(Some("a1"));
    c.go("land");
    c.waits("merge");
}

/// 程式自己把主分支併進來推的那一版（`carried_head`）也算先前的同意，一起收回：漏了的話，談定後重試就合進去。
#[test]
fn the_version_the_program_carried_is_taken_back_too() {
    let c = Case::at("talking-carried", "land");
    c.press().unwrap();
    c.event(|run, reason| Event::Broken { run, reason });
    let sql = "UPDATE prs SET head = 'b2', carried_head = 'b2'";
    c.w.exec(sql, []);
    assert!(c.heads().contains(&"b2".to_string()));
    c.talk();
    c.settle();
    assert_eq!(c.heads(), Vec::<String>::new());
}

/// 〔檢查過了就自己合〕：還在談的時候勾的不會合，談定時一起收回；談定後才勾的照合，勾完內容又改的再收回。
#[test]
fn agreeing_ahead_never_merges_what_is_still_being_talked_about() {
    let c = Case::at("talking-tick", "land");
    c.press().unwrap();
    c.event(|run, reason| Event::Failed { run, reason });
    c.runs("ci");
    c.talk();
    c.tick(GrantWhat::Merge);
    c.pass();
    c.waits("merge");
    assert!(c.ticked());
    assert!(c.settle().taken.agreed);
    c.waits("merge");
    assert!(!c.ticked());

    for again in [false, true] {
        let c = Case::at(&format!("talking-tick-{again}"), "land");
        c.press().unwrap();
        c.event(|run, reason| Event::Failed { run, reason });
        c.talk();
        c.settle();
        c.tick(GrantWhat::Merge);
        if again {
            c.sort(SETTLED, Some(1), Some("沒貨的不列"));
        }
        assert_eq!(c.ticked(), !again);
        c.pass();
        assert_eq!(c.step().1, !again, "談定後才勾的照合，勾完又改的不合");
    }
}

/// 正在合的當場停下，三種同意各一次；談定後指令重試合不進去，按〔合併〕才合。
#[test]
fn a_running_merge_is_stopped_whichever_way_he_agreed() {
    for how in ["press", "tick", "through", "conflict"] {
        let c = Case::new(&format!("talking-halt-{how}"));
        match how {
            "through" => c.tick(GrantWhat::Through),
            "tick" => {
                c.go("land");
                c.press().unwrap();
                c.event(|run, reason| Event::Failed { run, reason });
                c.tick(GrantWhat::Merge);
            }
            _ => {
                c.go("land");
                c.press().unwrap();
            }
        }
        if how == "conflict" {
            c.event(|run, reason| Event::Conflicted { run, reason });
            c.head.set("b2");
            c.from.set(Some("a1"));
        }
        c.go("land");
        c.runs("land");
        assert!(c.heads().iter().any(|h| h == c.head.get()), "{how}");
        let taken = c.talk().taken;
        assert_eq!((taken.agreed, taken.halted), (true, true), "{how}");
        // 這句存進紀錄，談定後照樣印在卡上，所以講的是那時候。
        let then = "那時還有 1 件沒談定（沒貨的要不要排後面），所以停下；談定後再按";
        c.halted(then);
        c.refused(Case::by_command);
        c.settle();
        c.halted(then);
        c.by_command().unwrap();
        assert_eq!(c.heads(), Vec::<String>::new(), "{how}");
        c.event(|run, reason| Event::Broken { run, reason });
        c.press().unwrap();
        assert_eq!(c.heads(), [c.head.get()], "{how}");
    }
}

/// 談定、按了〔合併〕，等檢查時又改了談定的內容：他按的是改之前的，當場停下。
#[test]
fn changing_what_was_settled_stops_the_merge_he_just_pressed() {
    let c = Case::at("talking-again", "land");
    c.talk();
    c.settle();
    c.press().unwrap();
    assert!(c.sort(SETTLED, Some(1), Some("沒貨的不列")).taken.halted);
    c.halted("談定的內容剛改過");
    c.by_command().unwrap();
    assert_eq!(c.heads(), Vec::<String>::new());
}

/// 不該多擋的：一開始就說定的改內容、隨口的、PR 已經合掉的、別件的。
#[test]
fn what_was_never_open_or_is_already_merged_is_left_alone() {
    let c = Case::at("talking-never", "land");
    c.sort(SETTLED, None, Some("只顯示有沒有貨"));
    c.press().unwrap();
    assert_eq!(
        c.sort(SETTLED, Some(1), Some("改寫幾本")).taken,
        Taken::default()
    );
    c.sort(CASUAL, None, None);
    c.runs("land");
    assert_eq!(c.heads(), ["a1"]);
    c.w.exec("UPDATE prs SET state = 'merged'", []);
    assert_eq!(c.talk().taken, Taken::default());
    c.runs("land");
    assert!(c.w.reader.still_talking_at_merge(c.id).unwrap().is_none());
    c.event(|run, reason| Event::Broken { run, reason });
    c.retry(c.web()).unwrap();

    // 剛說定的不停〔做到好〕。
    let c = Case::new("talking-through-never");
    c.tick(GrantWhat::Through);
    c.go("ci");
    c.sort(SETTLED, None, Some("只顯示有沒有貨"));
    c.go("land");
    c.runs("land");

    let mut c = Case::at("talking-other", "land");
    c.talk();
    assert_eq!(c.why(), still());
    let other = c.w.open("b", "別件", TABLE, true);
    c.id = other;
    c.go("land");
    c.press().unwrap();
}
