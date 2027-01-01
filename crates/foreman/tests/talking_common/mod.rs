//! 他說過的話分類、還在談就不能合併的共用場景：一件走得到合併的工作、他說話、AI 分、按各種鈕。
//! `store_still_talking`、`store_unsorted`、`store_follow` 用。邊界：真的資料檔與寫入的執行緒，格子的結果由測試交。
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use super::store_common::{dump, readable};
use super::web_store::{self, World};
use foreman::store::said::{Gave, Said};
use foreman::store::sorted::{Reviewed, Sentence, SortDone, SortLine, SortWrite, ToSort};
use foreman::store::talks::TalkWrite;
use foreman::store::{
    Act, Actor, Applied, Check, GrantAct, GrantWhat, JobId, PrSaid, Readable, Resolved, StoreError,
    ThroughStop, Words, through_stop,
};
use foreman::typed::{Message, Talk};
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, ResolvedIn, Status, Why};
use foreman_core::said::{SETTLED, TALKING};
use foreman_core::table::Value as Fact;
use std::cell::Cell;
use std::collections::BTreeMap;
/// 寫計畫 → 寫程式 → 收回 → 審 → 等檢查 → 合併那關 → 合併。
pub const TABLE: &str = r#"format = 5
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

pub const PLAN: &str =
    "[[step]]\nid = \"plan\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"plan\"]\n\n";

pub struct Case {
    pub w: World,
    pub id: JobId,
    /// 還有幾分鐘到 `NOW`；每動一下過一分鐘，先後才分得出來。
    pub left: Cell<i64>,
    /// PR 現在是哪一版。
    pub head: Cell<&'static str>,
    /// 從哪一版起只多了解衝突。
    pub from: Cell<Option<&'static str>>,
}

impl Case {
    pub fn with(name: &str, table: &str) -> Case {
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

    pub fn new(name: &str) -> Case {
        Case::with(name, TABLE)
    }

    /// 走到在跑 `step`。
    pub fn at(name: &str, step: &str) -> Case {
        let c = Case::new(name);
        c.go(step);
        c
    }

    pub fn later(&self) -> i64 {
        self.left.set(self.left.get() - 1);
        self.w.at(self.left.get());
        web_store::ago(self.left.get())
    }

    pub fn now(&self) -> Readable {
        readable(self.w.reader.job(self.id).unwrap().unwrap())
    }

    /// 在哪一格、是不是在跑。
    pub fn step(&self) -> (String, bool) {
        let r = self.now();
        let (step, runs) = match r.row.job.status {
            Status::Running { step, .. } => (step, true),
            Status::WaitingYou { step, .. } => (step, false),
            other => panic!("沒停在哪一格：{other:?}"),
        };
        (r.table.unwrap().steps[step].id.clone(), runs)
    }

    #[track_caller]
    pub fn runs(&self, step: &str) {
        assert_eq!(self.step(), (step.to_string(), true));
    }

    #[track_caller]
    pub fn waits(&self, step: &str) {
        assert_eq!(self.step(), (step.to_string(), false));
    }

    pub fn pass(&self) {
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

    pub fn go(&self, until: &str) {
        for _ in 0..30 {
            let (step, runs) = self.step();
            if !runs || step == until {
                return;
            }
            self.pass();
        }
        panic!("走了 30 格還沒停");
    }

    pub fn event(&self, event: impl Fn(u64, String) -> Event) {
        self.later();
        if self.step().0 == "review" {
            let say = serde_json::json!({"look_first": "不用"});
            self.w.say(self.id, self.w.run(self.id), say);
        }
        let event = event(self.w.run(self.id), "x".to_string());
        self.w.event(self.id, event, Actor::Program);
    }

    /// 他在編輯器說一句，AI 照這樣分。
    pub fn sort(&self, kind: &str, on: Option<i64>, gist: Option<&str>) -> SortDone {
        self.try_sort(kind, on, gist).unwrap()
    }

    pub fn try_sort(
        &self,
        kind: &str,
        on: Option<i64>,
        gist: Option<&str>,
    ) -> Result<SortDone, StoreError> {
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
        self.w.h.sort_said(SortWrite { job, lines, talk })
    }

    /// 他在〔對話〕說一句，AI 讀到了。
    pub fn says(&self, text: &str) {
        self.later();
        self.w.you_said(self.id, text);
        self.w.all_heard(self.id);
    }

    /// 請審查的 AI 分的（哪一句, 可不可以不分）。
    pub fn asked(&self) -> Vec<(String, bool)> {
        let all = self.w.reader.to_sort(self.id).unwrap();
        for (i, s) in (1..).zip(&all) {
            assert_eq!(s.no, i, "從 1 編");
        }
        all.into_iter().map(|s| (s.text, s.optional)).collect()
    }

    /// 審查那格交這幾筆，過或不過。
    pub fn review(&self, passes: bool, sorted: Vec<Reviewed>) {
        self.runs("review");
        self.later();
        let run = self.w.run(self.id);
        self.w
            .say(self.id, run, serde_json::json!({"look_first": "不用"}));
        let event = if passes {
            Event::Passed {
                run,
                facts: BTreeMap::new(),
                children: None,
                report: Report::default(),
            }
        } else {
            let reason = "少一個測試".to_string();
            Event::Failed { run, reason }
        };
        let gave = Gave {
            sorted,
            ..Gave::default()
        };
        let act = Act {
            said: Some(Said::Gave(gave)),
            ..Act::new(self.id, event, Actor::Program)
        };
        let told = self.w.h.apply(act).unwrap();
        // 分出還在談的可能在同一筆叫停合併：回的要是叫停之後的樣子。
        let now = self.now().row;
        assert_eq!((told.version, &told.job), (now.version, &now.job));
    }

    /// 派工單的 `texts` 這幾句分成 `kind`，開新的一條。
    pub fn row(&self, texts: &[&str], kind: &str, gist: &str) -> Reviewed {
        let all = self.w.reader.to_sort(self.id).unwrap();
        let find = |t: &&str| {
            let s: &ToSort = all.iter().find(|s| s.text == **t).expect("派工單沒有這句");
            Sentence {
                src: s.src.clone(),
                at: s.at,
                text: s.text.clone(),
            }
        };
        Reviewed {
            words: texts.iter().map(find).collect(),
            kind: kind.to_string(),
            gist: (!gist.is_empty()).then(|| gist.to_string()),
            change: None,
            from: None,
        }
    }

    /// 分好的每一條：第幾條、哪一種、白話。
    pub fn sorted(&self) -> Vec<(i64, String, String)> {
        let all = self.w.reader.sorted(self.id).unwrap();
        all.into_iter().map(|e| (e.n, e.kind, e.gist)).collect()
    }

    pub fn talk(&self) -> SortDone {
        self.sort(TALKING, None, Some("沒貨的要不要排後面"))
    }

    pub fn settle(&self) -> SortDone {
        self.sort(SETTLED, Some(1), Some("沒貨的排後面"))
    }

    pub fn note(&self) {
        self.later();
        let seen = self.w.reader.job_talk(self.id).unwrap().map_or(0, |t| t.n);
        let write = TalkWrite {
            job: self.id,
            note: Words::new("沒貨的排後面").unwrap(),
            seen,
        };
        self.w.h.job_talk(write).unwrap();
    }

    pub fn web(&self) -> Actor {
        let seen = self.now().row.version;
        Actor::Web { seen }
    }

    /// 網頁按〔合併〕：停在合併那關是核准，停在合併那格是重跑那格，都帶看到的那一版。
    pub fn press(&self) -> Result<Applied, StoreError> {
        self.press_seen(None)
    }

    /// 同上，卡上列到第 `words_seen` 句。
    pub fn press_seen(&self, words_seen: Option<i64>) -> Result<Applied, StoreError> {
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
        self.w.h.apply(Act {
            check,
            words_seen,
            ..act
        })
    }

    pub fn retry(&self, actor: Actor) -> Result<Applied, StoreError> {
        self.later();
        let run = self.w.run(self.id);
        self.w
            .h
            .apply(Act::new(self.id, Event::Retry { run }, actor))
    }

    pub fn by_command(&self) -> Result<Applied, StoreError> {
        let seen = self.now().row.version;
        self.retry(Actor::Cli { seen })
    }

    /// 網頁勾〔檢查過了就自己合〕或按〔做到好〕。
    pub fn tick(&self, what: GrantWhat) {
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

    pub fn ticked(&self) -> bool {
        let sql = "SELECT count(*) FROM grants WHERE job_id = ?1 AND what = 'merge' AND given = 1";
        self.w
            .sql
            .query_row(sql, [self.id], |r| r.get::<_, i64>(0))
            .unwrap()
            == 1
    }

    pub fn heads(&self) -> Vec<String> {
        self.w.reader.approved_heads(self.id).unwrap()
    }

    pub fn why(&self) -> Option<ThroughStop> {
        let r = self.now();
        through_stop(&self.w.sql, self.id, r.table.as_ref().unwrap(), &r.row.job).unwrap()
    }

    /// 不收、講得出是哪一件、資料檔一個字沒變。
    #[track_caller]
    pub fn refused(&self, press: impl FnOnce(&Case) -> Result<Applied, StoreError>) {
        let before = dump(&self.w.db);
        match press(self) {
            Err(StoreError::StillTalking(why)) => {
                assert!(why.contains("沒貨的要不要排後面（"), "{why}");
                assert!(
                    why.contains("尚有 1 項未定案") && why.contains("輸入「接手 "),
                    "{why}"
                );
            }
            other => panic!("要不收：{other:?}"),
        }
        assert_eq!(before, dump(&self.w.db), "不收卻寫了");
    }

    /// 正在合的那次停下來了，手上沒有任何同意。
    #[track_caller]
    pub fn halted(&self, why: &str) {
        self.waits("land");
        match self.now().row.job.status {
            Status::WaitingYou {
                why: Why::Broken { reason, .. },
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
