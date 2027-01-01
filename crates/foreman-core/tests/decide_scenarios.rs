//! 照表走的判斷（`decide`）：每種狀態收哪些事、每種停下原因能做哪些事、每條規則的劇本。
//!
//! 邊界：小表是寫在這裡的假表，用 `table::parse` 讀（不查提示詞檔在不在）；兩份範例表讀 repo 裡真的檔。
//! 「發生的事」全由測試手送，沒有真的 AI、程式動作或子工作。比對一律比列舉的種類，不比訊息字串。
//! 「收／不收」表（`ACCEPTS`）是照計畫的兩張表手寫的：前 7 列對第一張（「被停掉」那列與「停下」「工人不見」「要等的被取消」三欄是後來加的），「等你:」那 6 列對第二張（「要等的被取消」那列是後來加的）；
//! 不從程式讀，程式裡沒有第二份。
//! 新增一種停下、拒絕、跳過原因時，`names!` 產生的 match 先編譯不過；補了一列，名字就在清單裡，
//! 劇本沒走到它這裡就紅。
//! 「拒絕時工作沒動」不在這裡測：`decide` 只拿得到 `&Job`、拒絕時不回新的一份，這件事由簽名保證。
//! 保護不到：存資料、計時、真的叫 AI 或開子工作（之後的線）；一長串亂序事件下的不變量在
//! `decide_random.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::criteria::Report;
use foreman_core::decide::{
    ChildSpec, Decision, Effect, Event, Feedback, Job, MAX_LOST, MERGE_UNSEEN, MergeDoubt,
    NOT_MERGED, Note, Recover, RecoverHow, Refusal, Skip, Status, WakeSeen, WakeWhy, Was, Why,
    can_skip, cancel, decide, merge_doubt, new_job, retry_to, wake_again_after,
};
use foreman_core::table::{Body, FileError, Op, Table, Value, parse, parse_with_files};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

// ───────────── 小工具 ─────────────

fn table(body: &str) -> Table {
    let text = format!("format = 1\nname = \"t\"\ntitle = \"示範\"\n{body}");
    parse(&text).unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}\n{text}"))
}
/// 格式 4 的表（審查格子要寫 `gives`，那是格式 4 才有的欄位）。
fn table4(body: &str) -> Table {
    let text = format!("format = 4\nname = \"t\"\ntitle = \"示範\"\n{body}");
    parse(&text).unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}\n{text}"))
}
fn ai(id: &str) -> String {
    format!("[[step]]\nid = \"{id}\"\nkind = \"ai\"\nprompt = \"{id}.md\"\n")
}
fn ai_back(id: &str, to: &str, max: u32) -> String {
    format!(
        "{}on_fail = {{ back_to = \"{to}\", max = {max} }}\n",
        ai(id)
    )
}
fn prog(id: &str, sets: &[&str]) -> String {
    let sets: Vec<String> = sets.iter().map(|s| format!("\"{s}\"")).collect();
    format!(
        "[[step]]\nid = \"{id}\"\nkind = \"program\"\naction = \"fake-facts\"\nsets = [{}]\n",
        sets.join(", ")
    )
}
fn gate(id: &str, reject_to: Option<&str>) -> String {
    let back = reject_to.map_or(String::new(), |t| format!("reject_to = \"{t}\"\n"));
    format!("[[step]]\nid = \"{id}\"\nkind = \"gate\"\ntitle = \"核准\"\n{back}")
}
fn kids(id: &str, from: &str) -> String {
    format!("[[step]]\nid = \"{id}\"\nkind = \"children\"\nfrom = \"{from}\"\n")
}
/// 在一格後面加條件，`conds` 是 `{ fact = …, op = …, value = … }` 用逗號接起來。
fn when(step: String, conds: &str) -> String {
    format!("{step}when = [{conds}]\n")
}
fn int(n: i64) -> Value {
    Value::Int(n)
}
fn facts(pairs: &[(&str, Value)]) -> BTreeMap<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}
fn kid(title: &str) -> ChildSpec {
    ChildSpec {
        table: "code-change".to_string(),
        title: title.to_string(),
        facts: BTreeMap::new(),
    }
}

// ───────────── 每種原因對到一個名字（不帶 `_`：新增一種時這裡先編譯不過） ─────────────

/// 從同一份清單產生「每一種對到一個名字」的 match 與全部名字的清單，兩邊不會對不上。
macro_rules! names {
    ($f:ident, $all:ident, $ty:ty, { $($pat:pat => $name:literal,)+ }) => {
        fn $f(x: &$ty) -> &'static str {
            match x {
                $($pat => $name,)+
            }
        }
        const $all: &[&str] = &[$($name,)+];
    };
}
names!(why_name, WHY_NAMES, Why, {
    Why::Gate => "停下:關卡",
    Why::WrapUp => "停下:收尾",
    Why::Failed { .. } => "停下:不過",
    Why::Broken { .. } => "停下:沒做完",
    Why::MissingFact { .. } => "停下:缺資料",
    Why::ChildCancelled { .. } => "停下:子工作被取消",
    Why::AfterCancelled { .. } => "停下:要等的被取消",
});
names!(refusal_name, REFUSAL_NAMES, Refusal, {
    Refusal::Finished => "拒絕:已經結束",
    Refusal::NotNow => "拒絕:現在不收",
    Refusal::StaleRun { .. } => "拒絕:編號不對",
    Refusal::WrongFact { .. } => "拒絕:補錯資料",
    Refusal::BadGiven { .. } => "拒絕:開工作的資料不對",
    Refusal::TableBroken { .. } => "拒絕:表跟工作對不上",
    Refusal::BadCriteria { .. } => "拒絕:完成條件不收",
});
names!(skip_name, SKIP_NAMES, Skip, {
    Skip::CondFalse { .. } => "跳過:條件不成立",
    Skip::NoChildren => "跳過:沒有子工作",
    Skip::ApprovedBefore => "跳過:核准過了",
    Skip::ByYou => "跳過:你按的",
    Skip::CiFiles { .. } => "跳過:.github 不用看",
});

thread_local! {
    /// 這個執行緒上的劇本走過哪些原因。劇本表在同一支測試裡依序跑，所以收得齊。
    static SEEN: RefCell<BTreeSet<&'static str>> = const { RefCell::new(BTreeSet::new()) };
}
fn seen(name: &'static str) {
    SEEN.with(|s| s.borrow_mut().insert(name));
}

/// 狀態的種類，給轉移與「收／不收」表用。
fn kind(s: &Status) -> &'static str {
    match s {
        Status::Pending => "等開始",
        Status::Ready { .. } => "該走下一格",
        Status::Running { .. } => "在跑",
        Status::WaitingYou { .. } => "等你",
        Status::WaitingChildren { .. } => "等子工作",
        Status::Halted { .. } => "被停掉",
        Status::Done => "做完",
        Status::Cancelled => "取消",
    }
}

// ───────────── 一件工作的駕駛座 ─────────────

struct W {
    t: Table,
    job: Job,
    /// 從開工作到現在記進歷史的每一筆。
    notes: Vec<Note>,
    /// 最近一次收下時要做的事。
    effects: Vec<Effect>,
}

impl W {
    fn new(t: Table, given: &[(&str, Value)]) -> W {
        let job = new_job(&t, facts(given)).unwrap();
        W {
            t,
            job,
            notes: Vec::new(),
            effects: Vec::new(),
        }
    }
    fn of(body: &str) -> W {
        W::new(table(body), &[])
    }
    fn send(&mut self, ev: &Event) -> Result<Decision, Refusal> {
        let got = decide(&self.t, &self.job, ev);
        match &got {
            Ok(d) => {
                for n in &d.notes {
                    match n {
                        Note::Stopped { why, .. } => seen(why_name(why)),
                        Note::Skipped { why, .. } => seen(skip_name(why)),
                        _ => {}
                    }
                }
                self.job = d.job.clone();
                self.notes.extend(d.notes.iter().cloned());
                self.effects = d.effects.clone();
            }
            Err(r) => seen(refusal_name(r)),
        }
        got
    }
    fn ok(&mut self, ev: Event) -> Decision {
        let status = self.job.status.clone();
        self.send(&ev)
            .unwrap_or_else(|r| panic!("{ev:?} 被拒絕：{r:?}，當時狀態 {status:?}"))
    }
    /// 送一件該被拒絕的事。
    fn no(&mut self, ev: Event) -> Refusal {
        match self.send(&ev) {
            Err(r) => r,
            Ok(d) => panic!("{ev:?} 應該被拒絕，卻收下了：{:?}", d.job.status),
        }
    }
    fn run(&self) -> u64 {
        self.job
            .status
            .run()
            .unwrap_or_else(|| panic!("{:?} 沒有編號", self.job.status))
    }
    /// 現在停在哪一格（id）。
    fn at(&self) -> &str {
        let s = match &self.job.status {
            Status::Ready { step }
            | Status::Running { step, .. }
            | Status::WaitingYou { step, .. }
            | Status::WaitingChildren { step, .. } => *step,
            other => panic!("{other:?} 不在任何一格"),
        };
        &self.t.steps[s].id
    }
    fn idx(&self, id: &str) -> usize {
        self.t.steps.iter().position(|s| s.id == id).unwrap()
    }
    fn why(&self) -> &Why {
        match &self.job.status {
            Status::WaitingYou { why, .. } => why,
            other => panic!("沒在等你：{other:?}"),
        }
    }
    fn start(&mut self) {
        self.ok(Event::Start);
    }
    fn next(&mut self) {
        self.ok(Event::Next);
    }
    fn pass(&mut self) {
        self.pass_with(&[], None);
    }
    fn pass_with(&mut self, f: &[(&str, Value)], children: Option<Vec<ChildSpec>>) {
        let run = self.run();
        self.ok(Event::Passed {
            run,
            facts: facts(f),
            children,
            report: Report::default(),
        });
    }
    fn fail(&mut self, reason: &str) {
        let run = self.run();
        self.ok(Event::Failed {
            run,
            reason: reason.to_string(),
        });
    }
    fn broke(&mut self, reason: &str) {
        let run = self.run();
        self.ok(Event::Broken {
            run,
            reason: reason.to_string(),
        });
    }
    fn approve(&mut self) {
        let run = self.run();
        self.ok(Event::Approve { run });
    }
    fn reject(&mut self, note: &str) {
        let run = self.run();
        self.ok(Event::Reject {
            run,
            note: note.to_string(),
        });
    }
    fn retry(&mut self) {
        let run = self.run();
        self.ok(Event::Retry { run });
    }
    fn lose(&mut self) {
        let run = self.run();
        self.ok(Event::Lost { run });
    }
    fn quota(&mut self) {
        let run = self.run();
        self.ok(Event::QuotaHit { run });
    }
    fn kids_done(&mut self, cancelled: u32) {
        let run = self.run();
        self.ok(Event::ChildrenDone { run, cancelled });
    }
    /// 依序走到每一格並讓它過。
    fn through(&mut self, ids: &[&str]) {
        for id in ids {
            self.go(id);
            self.pass();
        }
    }
    /// 一直送「走下一格」，直到停在 `id` 那一格在跑或等你。
    fn go(&mut self, id: &str) {
        for _ in 0..50 {
            if let Status::Ready { .. } = self.job.status {
                self.next();
            }
            if !matches!(self.job.status, Status::Ready { .. }) {
                assert_eq!(self.at(), id, "停在別格：{:?}", self.job.status);
                return;
            }
        }
        panic!("走不到 {id}");
    }
}

// ───────────── 「收／不收」表 ─────────────

/// 二十二種事的名字，順序同下面每列的 0/1。
const EVENTS: [&str; 22] = [
    "Start",
    "Next",
    "Passed",
    "Failed",
    "Broken",
    "ChildrenDone",
    "Approve",
    "Reject",
    "Retry",
    "GiveFact",
    "Cancel",
    "Halt",
    "Lost",
    "AfterCancelled",
    "SetCriteria",
    "QuotaHit",
    "Asked",
    "Answered",
    "SkipAfterMerge",
    "HandBack",
    "Stalled",
    "Redo",
];

/// 帶著現在的編號（沒有就用 1）造一件事。`Passed` 交回的東西剛好對得上在跑的那一格；`GiveFact` 補的是缺的那個。
fn event(name: &str, w: &W) -> Event {
    let run = w.job.status.run().unwrap_or(1);
    match name {
        "Start" => Event::Start,
        "Next" => Event::Next,
        "Passed" => Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report: Report::default(),
        },
        "Failed" => Event::Failed {
            run,
            reason: "x".into(),
        },
        "Broken" => Event::Broken {
            run,
            reason: "x".into(),
        },
        "ChildrenDone" => Event::ChildrenDone { run, cancelled: 0 },
        "Approve" => Event::Approve { run },
        "Reject" => Event::Reject {
            run,
            note: "x".into(),
        },
        "Retry" => Event::Retry { run },
        "SkipAfterMerge" => Event::SkipAfterMerge { run },
        "GiveFact" => Event::GiveFact {
            run,
            fact: "m".into(),
            value: int(1),
        },
        "Cancel" => Event::Cancel,
        "Halt" => Event::Halt,
        "Lost" => Event::Lost { run },
        "QuotaHit" => Event::QuotaHit { run },
        "Asked" => Event::Asked { run, count: 1 },
        "Answered" => Event::Answered { run },
        "AfterCancelled" => Event::AfterCancelled { count: 1 },
        "HandBack" => Event::HandBack { collected: true },
        "Stalled" => Event::Stalled {
            run,
            found: "x".into(),
        },
        "Redo" => Event::Redo {
            to: 0,
            note: "x".into(),
        },
        "SetCriteria" => Event::SetCriteria {
            items: vec!["x".into()],
            why: "x".into(),
        },
        other => panic!("{other}"),
    }
}

/// 把一件新工作帶到指定的狀態（等你的那幾種另外指定原因）。
fn reach(state: &str) -> W {
    let line = || W::of(&format!("{}{}", ai("a"), ai("b")));
    let with_kids = || {
        let mut w = W::of(&format!("{}{}{}", ai("l"), kids("k", "l"), ai("z")));
        w.start();
        w.next();
        w.pass_with(&[], Some(vec![kid("一")]));
        w.next();
        w
    };
    match state {
        "等開始" => line(),
        "該走下一格" => {
            let mut w = line();
            w.start();
            w
        }
        "在跑" => {
            let mut w = line();
            w.start();
            w.next();
            w
        }
        "等子工作" => with_kids(),
        "被停掉" => {
            let mut w = reach("在跑");
            w.ok(Event::Halt);
            w
        }
        "做完" => {
            let mut w = W::of(&ai("a"));
            w.start();
            w.next();
            w.pass();
            w
        }
        "取消" => {
            let mut w = line();
            w.ok(Event::Cancel);
            w
        }
        "等你:關卡" => {
            let mut w = W::of(&format!("{}{}", ai("a"), gate("g", Some("a"))));
            w.start();
            w.go("a");
            w.pass();
            w.go("g");
            w
        }
        "等你:收尾" => wrap_up(),
        "等你:不過" => {
            let mut w = reach("在跑");
            w.fail("x");
            w
        }
        "等你:沒做完" => {
            let mut w = reach("在跑");
            w.broke("x");
            w
        }
        "等你:缺資料" => {
            let body = format!(
                "[facts.flag]\ntype = \"bool\"\ngiven = true\n[facts.m]\ntype = \"int\"\nset_by = \"q\"\n{}{}",
                when(
                    prog("q", &["m"]),
                    "{ fact = \"flag\", op = \"eq\", value = true }"
                ),
                when(ai("x"), "{ fact = \"m\", op = \"gt\", value = 0 }"),
            );
            let mut w = W::new(table(&body), &[("flag", Value::Bool(false))]);
            w.start();
            w.go("x");
            w
        }
        "等你:子工作被取消" => {
            let mut w = with_kids();
            w.kids_done(1);
            w
        }
        "等你:要等的被取消" => {
            let mut w = line();
            w.ok(Event::AfterCancelled { count: 1 });
            w
        }
        other => panic!("{other}"),
    }
}

/// 每一列：狀態、二十種事各收（1）不收（0），順序同 `EVENTS`。照計畫上半兩張表手寫。
/// 「停下」「工人不見」只有在跑的收：等子工作、等你、等開始的都沒有 AI 在這件工作上跑。
/// 「要等的被取消」（倒數第二欄、最後一列）是後來加的：等開始、做到一半放著的（該走下一格、被停掉）收；停下後只收核准與取消。
/// 「撞額度」（倒數第三欄）跟「工人不見」一樣只有在跑的收。
/// 「問了題」「題答完」（最後兩欄）也只有在跑的收：問題那次結束後工作照樣算在跑，答完才換編號。
/// 「改完成條件」（倒數第二欄）也是後來加的：這裡的表都沒有鎖住的條件，所以哪種狀態都不收；
/// 鎖住之後每種沒結束的狀態都收，在 `criteria_rules.rs`。
/// 「跳過合併後的格子」（倒數第二欄）這裡全是 0：這些表都沒有合併那格；收的那幾種在 `s_skip_after_merge`。
/// 「看到卡住」（倒數第二欄）只有在跑的 AI 格子收；程式格子、紅隊表不收在 `s_stalled`。
/// 「改選」（最後一欄，回到第一格）：該走下一格、在跑、停在關卡、不過、沒做完收；其他狀態不收（`s_redo`）。
/// 「交還」（倒數第三欄）這裡全是 0：這些表都沒有寫程式那格（標 `keeps_changes`、下一格是取回）；收的那幾種在 `s_hand_back`。
#[rustfmt::skip]
const ACCEPTS: [(&str, [u8; 22]); 14] = [
    //                    Start Next Pass Fail Brok Kids Appr Rej Retry Give Cancel Halt Lost AftC SetC Quota Ask Ans Skip Hand Stall Redo
    ("等開始",             [1,   0,   0,   0,   0,   0,   0,   0,  0,    0,   1,     0,   0,   1,   0,   0,   0,   0,   0,   0,   0, 0]),
    ("該走下一格",         [0,   1,   0,   0,   0,   0,   0,   0,  0,    0,   1,     0,   0,   1,   0,   0,   0,   0,   0,   0,   0, 1]),
    ("在跑",               [0,   0,   1,   1,   1,   0,   0,   0,  0,    0,   1,     1,   1,   0,   0,   1,   1,   1,   0,   0,   1, 1]),
    ("等子工作",           [0,   0,   0,   0,   1,   1,   0,   0,  0,    0,   1,     0,   0,   0,   0,   0,   0,   0,   0,   0,   0, 0]),
    ("被停掉",             [1,   0,   0,   0,   0,   0,   0,   0,  0,    0,   1,     0,   0,   1,   0,   0,   0,   0,   0,   0,   0, 0]),
    ("做完",               [0,   0,   0,   0,   0,   0,   0,   0,  0,    0,   0,     0,   0,   0,   0,   0,   0,   0,   0,   0,   0, 0]),
    ("取消",               [0,   0,   0,   0,   0,   0,   0,   0,  0,    0,   0,     0,   0,   0,   0,   0,   0,   0,   0,   0,   0, 0]),
    ("等你:關卡",          [0,   0,   0,   0,   0,   0,   1,   1,  0,    0,   1,     0,   0,   0,   0,   0,   0,   0,   0,   0,   0, 1]),
    // 收尾不收退回：沒寫退回到哪的退回等於取消，程式卻已經合併了。
    ("等你:收尾",          [0,   0,   0,   0,   0,   0,   1,   0,  0,    0,   1,     0,   0,   0,   0,   0,   0,   0,   0,   0,   0, 0]),
    ("等你:不過",          [0,   0,   0,   0,   0,   0,   0,   0,  1,    0,   1,     0,   0,   0,   0,   0,   0,   0,   0,   0,   0, 1]),
    ("等你:沒做完",        [0,   0,   0,   0,   0,   0,   0,   0,  1,    0,   1,     0,   0,   0,   0,   0,   0,   0,   0,   0,   0, 1]),
    ("等你:缺資料",        [0,   0,   0,   0,   0,   0,   0,   0,  0,    1,   1,     0,   0,   0,   0,   0,   0,   0,   0,   0,   0, 0]),
    ("等你:子工作被取消",  [0,   0,   0,   0,   0,   0,   1,   0,  0,    0,   1,     0,   0,   0,   0,   0,   0,   0,   0,   0,   0, 0]),
    ("等你:要等的被取消",  [0,   0,   0,   0,   0,   0,   1,   0,  0,    0,   1,     0,   0,   0,   0,   0,   0,   0,   0,   0,   0, 0]),
];

#[test]
fn each_state_accepts_exactly_its_events() {
    let mut checked = 0;
    for (state, row) in ACCEPTS {
        let probe = reach(state);
        // 確認真的帶到了想要的狀態，免得整列在比錯的東西。
        let got = match &probe.job.status {
            Status::WaitingYou { why, .. } => format!("等你:{}", &why_name(why)["停下:".len()..]),
            s => kind(s).to_string(),
        };
        assert_eq!(got, state, "reach 帶錯了");
        for (name, want) in EVENTS.iter().zip(row) {
            let mut w = reach(state);
            let ev = event(name, &w);
            let got = w.send(&ev);
            match (want, &got) {
                (1, Ok(_)) => {}
                (0, Err(Refusal::NotNow | Refusal::Finished)) => {}
                _ => panic!(
                    "{state} 收到 {name}：預期{}，得到 {got:?}",
                    if want == 1 { "收下" } else { "拒絕" }
                ),
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 14 * 22);
}

/// 不吃表的 `cancel` 跟照表算的 `decide(Cancel)` 對每種狀態結果一樣（收的新狀態、歷史、要做的事；不收的原因）。
/// 資料檔那層放棄讀不回表的工作走 `cancel`，兩邊分岔的話放棄跟取消會變成兩種結果。
#[test]
fn cancel_without_table_matches_decide_cancel_in_every_state() {
    let mut accepted = 0;
    for (state, _) in ACCEPTS {
        let w = reach(state);
        let by_table = decide(&w.t, &w.job, &Event::Cancel);
        let alone = cancel(&w.job);
        assert_eq!(alone, by_table, "{state}：cancel 跟 decide(Cancel) 不一樣");
        if alone.is_ok() {
            accepted += 1;
        }
    }
    // 做完、取消兩列不收，其他十二列都收；少了代表 reach 帶錯或表少列，比的東西不夠。
    assert_eq!(accepted, 12);
}

#[test]
fn finished_jobs_refuse_with_finished_and_others_with_not_now() {
    for state in ["做完", "取消"] {
        for name in EVENTS {
            let mut w = reach(state);
            let ev = event(name, &w);
            assert_eq!(w.no(ev), Refusal::Finished, "{state} {name}");
        }
    }
}

// ───────────── 劇本表 ─────────────

fn s_straight_line() {
    let mut w = W::of(&format!("{}{}", ai("a"), ai("b")));
    w.start();
    w.next();
    assert_eq!(w.job.status, Status::Running { step: 0, run: 1 });
    assert_eq!(
        w.effects,
        vec![Effect::Run {
            step: 0,
            run: 1,
            entry: 1
        }]
    );
    w.pass();
    assert_eq!(w.job.status, Status::Ready { step: 1 });
    w.next();
    w.pass();
    assert_eq!(w.job.status, Status::Done);
    assert_eq!(w.notes.last(), Some(&Note::Finished));
    assert_eq!(w.job.last_run, 2);
}

fn s_skip_until_done() {
    let cond = "{ fact = \"flag\", op = \"eq\", value = true }";
    let body = format!(
        "[facts.flag]\ntype = \"bool\"\ngiven = true\n{}{}{}",
        ai("a"),
        when(ai("b"), cond),
        when(ai("c"), cond)
    );
    let mut w = W::new(table(&body), &[("flag", Value::Bool(false))]);
    w.start();
    w.next();
    w.pass();
    w.next();
    let skipped = Note::Skipped {
        step: 1,
        why: Skip::CondFalse {
            fact: "flag".into(),
        },
    };
    assert!(w.notes.contains(&skipped));
    w.next();
    assert_eq!(w.job.status, Status::Done, "最後一格被跳過也要到做完");
    assert_eq!(w.job.entries.get(&1), None, "跳過的格子不算進過");
}

/// q 算 m（只有 flag 為真才做）；y 要 m 而且 flag；x 只要 m。
fn missing_table() -> W {
    let body = format!(
        "[facts.flag]\ntype = \"bool\"\ngiven = true\n[facts.m]\ntype = \"int\"\nset_by = \"q\"\n{}{}{}",
        when(
            prog("q", &["m"]),
            "{ fact = \"flag\", op = \"eq\", value = true }"
        ),
        when(
            ai("y"),
            "{ fact = \"m\", op = \"gt\", value = 0 }, { fact = \"flag\", op = \"eq\", value = true }"
        ),
        when(ai("x"), "{ fact = \"m\", op = \"gt\", value = 0 }"),
    );
    W::new(table(&body), &[("flag", Value::Bool(false))])
}

fn s_missing_fact_stops_unless_another_cond_is_false() {
    let mut w = missing_table();
    w.start();
    w.next(); // q 跳過
    w.next(); // y：m 缺值，但 flag 確定不成立 → 跳過
    let y_skipped = Note::Skipped {
        step: 1,
        why: Skip::CondFalse {
            fact: "flag".into(),
        },
    };
    assert!(w.notes.contains(&y_skipped), "{:?}", w.notes);
    w.next(); // x：只缺 m → 停下
    assert_eq!(w.at(), "x");
    assert_eq!(w.why(), &Why::MissingFact { fact: "m".into() });
}

fn s_give_fact() {
    let mut w = missing_table();
    w.start();
    w.go("x");
    let run = w.run();
    let before = w.job.facts.clone();
    let give = |fact: &str, value: Value| Event::GiveFact {
        run,
        fact: fact.into(),
        value,
    };
    assert!(matches!(
        w.no(give("flag", Value::Bool(true))),
        Refusal::WrongFact { .. }
    ));
    // 開工作時給的（風險就是這種）補不了、值不變。
    assert_eq!(w.job.facts, before);
    assert!(matches!(
        w.no(give("m", Value::Str("3".into()))),
        Refusal::WrongFact { .. }
    ));
    w.ok(give("m", int(3)));
    assert_eq!(w.job.status, Status::Ready { step: 2 });
    assert_eq!(w.job.facts.get("m"), Some(&int(3)));
    w.next();
    assert_eq!(w.job.status, Status::Running { step: 2, run: 2 });
}

fn s_back_to_earlier_and_to_self() {
    let mut w = W::of(&format!(
        "{}{}{}",
        ai("a"),
        ai_back("r", "a", 2),
        ai_back("s", "s", 1)
    ));
    w.start();
    w.go("a");
    w.pass();
    w.go("r");
    w.fail("缺測試");
    assert_eq!(w.job.status, Status::Ready { step: 0 });
    assert_eq!(
        w.notes.last(),
        Some(&Note::WentBack {
            step: 1,
            to: 0,
            nth: 1,
            max: 2,
            reason: "缺測試".into()
        })
    );
    w.go("a");
    w.pass();
    w.go("r");
    w.pass();
    w.go("s");
    w.fail("再來");
    assert_eq!(w.job.status, Status::Ready { step: 2 }, "退回自己");
    w.go("s");
    w.pass();
    assert_eq!(w.job.status, Status::Done);
}

/// a，r 不過退回 a 最多 3 次；把 r 走到不過 `times` 次。
fn max_table(times: u32) -> W {
    let mut w = W::of(&format!("{}{}", ai("a"), ai_back("r", "a", 3)));
    w.start();
    for _ in 0..times {
        w.go("a");
        w.pass();
        w.go("r");
        w.fail("不過");
    }
    w
}

fn s_max_both_sides() {
    let w = max_table(3);
    assert_eq!(w.job.status, Status::Ready { step: 0 }, "第 3 次不過仍退回");
    assert_eq!(w.job.backs.get(&1), Some(&3));
    let w = max_table(4);
    assert_eq!(w.at(), "r");
    assert!(matches!(w.why(), Why::Failed { .. }), "第 4 次停下等你");
    assert_eq!(w.job.backs.get(&1), Some(&3), "次數不超過 max");
}

fn s_fail_without_on_fail() {
    let mut w = W::of(&ai("a"));
    w.start();
    w.next();
    w.fail("壞了");
    assert_eq!(
        w.why(),
        &Why::Failed {
            reason: "壞了".into()
        }
    );
    let first = w.job.status.run();
    w.retry();
    assert_eq!(
        w.job.status,
        Status::Ready { step: 0 },
        "沒寫退回就重做這一格"
    );
    assert_eq!(w.notes.last(), Some(&Note::Retried { step: 0, to: 0 }));
    w.next();
    assert_eq!(
        w.effects,
        vec![Effect::Run {
            step: 0,
            run: 3,
            entry: 2
        }],
        "同一格第二次進來 entry 是 2"
    );
    assert_ne!(w.job.status.run(), first);
    assert_eq!(w.job.feedback.len(), 1, "不過的原因帶給重做的這一格");
}

fn s_retry_after_max_counts_again() {
    let mut w = max_table(4);
    w.retry();
    assert_eq!(w.job.status, Status::Ready { step: 0 }, "照表再退回一次");
    assert_eq!(w.job.backs.get(&1), None, "你按再試，次數重新算");
    w.go("a");
    w.pass();
    w.go("r");
    w.fail("又不過");
    assert_eq!(w.job.status, Status::Ready { step: 0 }, "重新算後又能退回");
    assert_eq!(w.job.backs.get(&1), Some(&1));
}

fn s_you_reject() {
    // z 自己能退回自己；a、r（不過退回 a）；g 關卡退回 a；h 關卡沒寫退回。
    let mut w = W::of(&format!(
        "{}{}{}{}{}",
        ai_back("z", "z", 2),
        ai("a"),
        ai_back("r", "a", 3),
        gate("g", Some("a")),
        gate("h", None)
    ));
    w.start();
    w.go("z");
    w.fail("z 不過");
    w.go("z");
    w.pass();
    w.go("a");
    w.pass();
    w.go("r");
    w.fail("r 不過");
    w.go("a");
    w.pass();
    w.go("r");
    w.pass();
    w.go("g");
    assert_eq!(w.job.backs.get(&2), Some(&1));
    w.reject("計畫太大");
    assert_eq!(w.job.status, Status::Ready { step: 1 });
    assert_eq!(w.job.backs.get(&2), None, "退回路上的格子次數歸零");
    assert_eq!(w.job.backs.get(&0), Some(&1), "退回範圍外的格子不動");
    assert!(w.job.feedback.contains(&Feedback {
        from: 3,
        reason: "計畫太大".into(),
        by_you: true
    }));
    w.go("a");
    w.pass();
    w.go("r");
    w.pass();
    w.go("g");
    assert_eq!(
        w.job.entries.get(&3),
        Some(&2),
        "關卡第二次停下，進格次數是 2"
    );
    w.approve();
    w.go("h");
    w.reject("不做了");
    assert_eq!(
        w.job.status,
        Status::Cancelled,
        "沒寫 reject_to，退回就是取消"
    );
    let tail = &w.notes[w.notes.len() - 2..];
    assert_eq!(
        tail,
        [
            Note::Rejected {
                step: 4,
                to: None,
                note: "不做了".into()
            },
            Note::Cancelled
        ]
    );
}

fn s_broken_stops_and_retry_keeps_entry() {
    let mut w = W::of(&format!("{}{}", ai("a"), ai("b")));
    w.start();
    w.next();
    w.broke("逾時");
    assert_eq!(
        w.effects,
        vec![Effect::Stop { step: 0, run: 1 }],
        "沒做完時叫停原本那個"
    );
    assert_eq!(w.job.status.run(), Some(2));
    w.retry();
    assert_eq!(w.job.status, Status::Running { step: 0, run: 3 });
    assert_eq!(
        w.effects,
        vec![Effect::Run {
            step: 0,
            run: 3,
            entry: 1
        }],
        "再試換新編號、entry 不變"
    );
    assert_eq!(w.job.entries.get(&0), Some(&1));
    assert!(
        w.job
            .feedback
            .iter()
            .any(|f| f.reason == "逾時" && f.from == 0)
    );
    let tail = &w.notes[w.notes.len() - 2..];
    assert_eq!(
        tail,
        [
            Note::Retried { step: 0, to: 0 },
            Note::Entered {
                step: 0,
                run: 3,
                entry: 1
            }
        ]
    );
}

/// 程式照查到的答案重跑（`Recover`）：沒做完的同一次進格換編號重做；程式格子不過從原格重新判；
/// 都不清退回次數、記成程式做的（`Recovered`），工人不見次數清掉、停下的原因帶給下一次。
fn s_recover_reruns_the_same_step() {
    let mut w = W::of(&format!("{}{}", ai("a"), ai("b")));
    w.start();
    w.next();
    w.lose();
    w.broke("逾時");
    let run = w.run();
    w.ok(Event::Recover {
        run,
        how: Recover::Again,
    });
    assert_eq!(w.job.status, Status::Running { step: 0, run: 4 });
    assert_eq!(
        w.effects,
        vec![Effect::Run {
            step: 0,
            run: 4,
            entry: 1
        }],
        "沒做完：換新編號、entry 不變"
    );
    assert_eq!(w.job.lost.get(&0), None, "工人不見次數清掉");
    assert!(
        w.job
            .feedback
            .iter()
            .any(|f| f.reason == "逾時" && !f.by_you)
    );
    let recovered = Note::Recovered {
        step: 0,
        to: 0,
        how: RecoverHow::Again,
    };
    assert_eq!(w.notes[w.notes.len() - 2], recovered, "先記程式重跑");

    // 程式格子不過、退回次數用完：從原格重新判，不退回 `back_to`，次數不清。
    let p = format!(
        "{}{}on_fail = {{ back_to = \"a\", max = 1 }}\n",
        ai("a"),
        prog("p", &[])
    );
    let mut w = W::of(&p);
    w.start();
    w.go("a");
    w.pass();
    w.go("p");
    w.fail("紅了");
    w.go("a");
    w.pass();
    w.go("p");
    w.fail("又紅了");
    assert!(matches!(w.why(), Why::Failed { .. }));
    let run = w.run();
    w.ok(Event::Recover {
        run,
        how: Recover::Again,
    });
    assert_eq!(
        w.job.status,
        Status::Ready { step: 1 },
        "原格，不是 back_to"
    );
    assert_eq!(w.job.backs.get(&1), Some(&1), "退回次數不清");
    assert!(matches!(
        w.notes.last(),
        Some(Note::Recovered { step: 1, to: 1, .. })
    ));
    w.go("p");
    w.fail("第三次");
    assert!(matches!(w.why(), Why::Failed { .. }), "再不過照原規矩停下");
}

/// AI 格子判不過時不收 `Recover`：狀態機自己擋，從哪個入口送都一樣。拿掉 `decide.rs` 的 `recover` 開頭那道會紅。
fn recover_refuses_ai_failed() {
    let mut w = W::of(&ai("a"));
    w.start();
    w.next();
    w.fail("審程式的 AI 說不行");
    let run = w.run();
    let got = w.no(Event::Recover {
        run,
        how: Recover::Again,
    });
    assert_eq!(got, Refusal::NotNow);
    // 編號不對、停在關卡也不收。
    let mut w = reach("等你:沒做完");
    let run = w.run();
    assert!(matches!(
        w.no(Event::Recover {
            run: run + 1,
            how: Recover::Again
        }),
        Refusal::StaleRun { .. }
    ));
    let mut w = reach("等你:關卡");
    let run = w.run();
    let got = w.no(Event::Recover {
        run,
        how: Recover::Again,
    });
    assert_eq!(got, Refusal::NotNow);
}

/// 程式帶著查到的原因退回去修（`Recover::Fix`）：退到哪一格狀態機自己算（`recover::fix_to`）；給 AI 的那段話先接原本的
/// 停下原因再接查到的、記成不是你給的；退回次數不清；做事的 AI 沒做完在原格換編號重做。
fn s_recover_fix_goes_back() {
    let note = "查原因的 AI 看了這次停下。查到：漏處理空清單。".to_string();
    let p = format!(
        "{}{}on_fail = {{ back_to = \"a\", max = 1 }}\n",
        ai("a"),
        prog("p", &[])
    );
    let mut w = W::of(&p);
    w.start();
    w.go("a");
    w.pass();
    w.go("p");
    w.fail("紅了");
    w.go("a");
    w.pass();
    w.go("p");
    w.fail("又紅了");
    let run = w.run();
    w.ok(Event::Recover {
        run,
        how: Recover::Fix { note: note.clone() },
    });
    assert_eq!(w.job.status, Status::Ready { step: 0 }, "照表退到 a");
    assert_eq!(w.job.backs.get(&1), Some(&1), "退回次數不加也不清");
    assert_eq!(
        w.notes.last(),
        Some(&Note::Recovered {
            step: 1,
            to: 0,
            how: RecoverHow::Fix
        })
    );
    let f = w.job.feedback.iter().find(|f| f.from == 1).unwrap();
    assert_eq!(
        f.reason,
        format!("又紅了\n  {note}"),
        "先接停下原因再接查到的"
    );
    assert!(!f.by_you, "不算你給的");
    w.go("a");
    assert!(
        w.job.feedback.iter().any(|f| f.from == 1),
        "退到前面那格時那段話還在，a 的 AI 讀得到"
    );

    // 做事的 AI 沒做完：原格、同一次進格換編號。
    let mut w = W::of(&ai("a"));
    w.start();
    w.next();
    w.broke("逾時");
    let run = w.run();
    w.ok(Event::Recover {
        run,
        how: Recover::Fix { note: note.clone() },
    });
    assert!(matches!(w.job.status, Status::Running { step: 0, run: r } if r > run));
    assert!(matches!(
        w.effects.as_slice(),
        [Effect::Run {
            step: 0,
            entry: 1,
            ..
        }]
    ));

    // 審查的 AI 不過、有寫退回處：退回做事那格。
    let review = format!(
        "{}gives = [\"review\"]\non_fail = {{ back_to = \"a\", max = 1 }}\n",
        ai("r")
    );
    let mut w = W::new(table4(&format!("{}{review}", ai("a"))), &[]);
    w.start();
    w.through(&["a"]);
    w.go("r");
    w.fail("審查說不行");
    w.go("a");
    w.pass();
    w.go("r");
    w.fail("審查又說不行");
    let run = w.run();
    w.ok(Event::Recover {
        run,
        how: Recover::Fix { note },
    });
    assert_eq!(w.job.status, Status::Ready { step: 0 });
}

/// `Recover::Fix` 不收的幾種：狀態機自己叫 `fix_to` 擋，從哪個入口送都一樣。
/// 審查的 AI 沒寫退回處（原格重做等於換人重判）、程式格子沒寫退回處、停在缺資料與關卡、退回處之間沒有做事的 AI。
fn recover_fix_refusals() {
    let fix = |run| Event::Recover {
        run,
        how: Recover::Fix {
            note: "查到".into(),
        },
    };
    let review = format!("{}gives = [\"review\"]\n", ai("r"));
    let mut w = W::new(table4(&format!("{}{review}", ai("a"))), &[]);
    w.start();
    w.through(&["a"]);
    w.go("r");
    w.fail("審查說不行");
    let run = w.run();
    assert_eq!(w.no(fix(run)), Refusal::NotNow, "審查沒寫退回處");
    w.retry();
    w.go("r");
    w.broke("逾時");
    let run = w.run();
    assert_eq!(w.no(fix(run)), Refusal::NotNow, "審查沒做完也一樣");

    let prog_back = "[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"fake-external\"\n";
    let mut w = W::of(&format!("{}{prog_back}", ai("a")));
    w.start();
    w.through(&["a"]);
    w.go("p");
    w.broke("逾時");
    let run = w.run();
    assert_eq!(w.no(fix(run)), Refusal::NotNow, "程式格子沒寫退回處");

    // 程式格子退回另一個程式格子，中間沒有做事的 AI。
    let two = format!(
        "{}{}{}on_fail = {{ back_to = \"p\", max = 1 }}\n",
        ai("a"),
        prog("p", &[]),
        prog("q", &[])
    );
    let mut w = W::of(&two);
    w.start();
    w.through(&["a", "p"]);
    w.go("q");
    w.broke("逾時");
    let run = w.run();
    assert_eq!(w.no(fix(run)), Refusal::NotNow, "沒人讀得到建議");

    let mut w = reach("等你:關卡");
    let run = w.run();
    assert_eq!(w.no(fix(run)), Refusal::NotNow, "停在關卡");
    let mut w = reach("等你:缺資料");
    let run = w.run();
    assert_eq!(w.no(fix(run)), Refusal::NotNow, "停在缺資料");
}

/// 停在程式格子沒做完時「送回去修」：退回那格表裡寫的退回那格、帶那句話、不加退回次數，歷史記成一般的退回。
/// 那格沒寫退回到哪、AI 格子沒做完、停在不過，都不收。
fn s_send_back() {
    let prog_back = "[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"fake-external\"\non_fail = { back_to = \"a\", max = 2 }\n";
    let mut w = W::of(&format!("{}{prog_back}", ai("a")));
    w.start();
    w.through(&["a"]);
    w.go("p");
    w.broke("同一個測試第二次不穩");
    let run = w.run();
    w.ok(Event::SendBack {
        run,
        note: "把去背_同時十張修穩".into(),
    });
    assert_eq!(w.job.status, Status::Ready { step: 0 });
    assert_eq!(
        w.notes.last(),
        Some(&Note::Rejected {
            step: 1,
            to: Some(0),
            note: "把去背_同時十張修穩".into()
        })
    );
    assert!(
        w.job
            .feedback
            .iter()
            .any(|f| f.from == 1 && f.by_you && f.reason == "把去背_同時十張修穩"),
        "那句話帶給 AI"
    );
    assert_eq!(w.job.backs.get(&1), None, "送回去修不算退回次數");

    // 那格沒寫退回到哪：不收。
    let mut w = W::of(&format!("{}{}", ai("a"), prog("p", &[])));
    w.start();
    w.through(&["a"]);
    w.go("p");
    w.broke("x");
    let run = w.run();
    assert_eq!(
        w.no(Event::SendBack {
            run,
            note: "x".into()
        }),
        Refusal::NotNow
    );

    // AI 格子沒做完：不收。
    let mut w = reach("等你:沒做完");
    let run = w.run();
    assert_eq!(
        w.no(Event::SendBack {
            run,
            note: "x".into()
        }),
        Refusal::NotNow
    );

    // 停在不過（退回次數用完）：不收，那種按再試。
    let mut w = reach("等你:不過");
    let run = w.run();
    assert_eq!(
        w.no(Event::SendBack {
            run,
            note: "x".into()
        }),
        Refusal::NotNow
    );
}

/// 改選（`Event::Redo`）：回到問那題的那一格、給那一格一句（不算你退回的）；在跑的叫停，停在關卡的不叫停。
/// 往後跳不收；合併那格走過之後，回到它（含）之前不收，回到它之後的照收。
fn s_redo() {
    let mut w = W::of(&format!(
        "{}{}{}",
        ai("a"),
        ai_back("b", "a", 2),
        gate("g", Some("a"))
    ));
    w.start();
    w.through(&["a"]);
    w.go("b");
    let run = w.run();
    let redo = |to: usize, note: &str| Event::Redo {
        to,
        note: note.to_string(),
    };
    assert_eq!(w.no(redo(2, "x")), Refusal::NotNow, "不往後跳");
    w.ok(redo(0, "改成 B"));
    assert!(w.effects.contains(&Effect::Stop { step: 1, run }));
    assert_eq!(w.notes.last(), Some(&Note::Redone { step: 1, to: 0 }));
    assert_eq!(w.at(), "a");
    let back = Feedback {
        from: 0,
        reason: "改成 B".to_string(),
        by_you: false,
    };
    assert!(w.job.feedback.contains(&back));

    w.go("a");
    w.through(&["a", "b"]);
    w.go("g");
    // 回到的那格到現在這格（1..=2）的退回次數、衝突次數重新算，現在這格的工人不見次數清掉；範圍外的照留。
    // 不清的話，審程式那格退回次數用完後改選回去，再不過就直接停下、不再退回。
    for k in [0, 1, 2] {
        w.job.backs.insert(k, 1);
        w.job.conflicts.insert(k, 1);
        w.job.lost.insert(k, 1);
    }
    w.ok(redo(1, "y"));
    assert!(!w.effects.iter().any(|e| matches!(e, Effect::Stop { .. })));
    assert_eq!(w.at(), "b");
    assert_eq!(w.job.backs, BTreeMap::from([(0, 1)]));
    assert_eq!(w.job.conflicts, BTreeMap::from([(0, 1)]));
    assert_eq!(w.job.lost, BTreeMap::from([(0, 1), (1, 1)]));

    // 合併走過、停在交接那格不過：回到合併或更前面不收，回到交接自己收。
    let mut w = merged("");
    w.through(&["m"]);
    w.go("h");
    w.fail("AI 說不過");
    let (h, m) = (w.idx("h"), w.idx("m"));
    assert_eq!(w.no(redo(m, "x")), Refusal::NotNow);
    assert_eq!(w.no(redo(0, "x")), Refusal::NotNow);
    w.ok(redo(h, "z"));
    assert_eq!(w.at(), "h");
}

/// 合併（有進過）→ 交接 → 清資料夾 → 收尾；`tail` 換掉收尾那段。
fn merged(tail: &str) -> W {
    let t = parse(&format!(
        "format = 7\nname = \"t\"\ntitle = \"合併後\"\n{}{}\
         [[step]]\nid = \"h\"\nkind = \"ai\"\nprompt = \"h.md\"\n{}\n{}{tail}",
        ai("a"),
        "[[step]]\nid = \"m\"\nkind = \"program\"\naction = \"merge\"\n",
        // 交剩事的表一定要有收尾那關（查表擋），舊表沒有就不交。
        if tail.is_empty() {
            ""
        } else {
            "gives = [\"leftovers\"]"
        },
        "[[step]]\nid = \"c\"\nkind = \"program\"\naction = \"cleanup\"\n",
    ))
    .unwrap();
    let mut w = W::new(t, &[]);
    w.start();
    w.through(&["a"]);
    w
}

/// 合併後的格子做不完，按跳過：記一筆、往下一格走，那格的不見次數歸零。三個條件缺一個都不收：
/// 停的是 AI 或程式格子、程式已經合併（停在合併那格不算）、後面有收尾那關。
fn s_skip_after_merge() {
    let end = "[[step]]\nid = \"w\"\nkind = \"gate\"\ntitle = \"收尾\"\nask = \"wrap_up\"\n";
    // 交接沒做完、AI 自己說不過，都收；停在下一格等走。
    for broke in [true, false] {
        let mut w = merged(end);
        w.through(&["m"]);
        w.go("h");
        if broke {
            w.broke("逾時");
        } else {
            w.fail("AI 說不過");
        }
        let (step, run) = (w.idx("h"), w.run());
        assert!(can_skip(&w.t, &w.job));
        w.job.lost.insert(step, 2);
        w.ok(Event::SkipAfterMerge { run });
        assert_eq!(w.job.status, Status::Ready { step: step + 1 });
        assert_eq!(w.job.lost.get(&step), None, "跳過的那格不見次數歸零");
        assert!(w.effects.is_empty(), "跳過不叫任何東西重做");
        assert_eq!(
            w.notes.last(),
            Some(&Note::Skipped {
                step,
                why: Skip::ByYou
            })
        );
        // 程式格子（清資料夾）也收，下一格就是收尾。
        w.go("c");
        w.broke("刪不掉");
        let run = w.run();
        w.ok(Event::SkipAfterMerge { run });
        w.go("w");
        assert_eq!(w.why(), &Why::WrapUp);
        // 停在收尾不收：不是做不完的格子。
        let run = w.run();
        assert_eq!(w.no(Event::SkipAfterMerge { run }), Refusal::NotNow);
    }
    // 合併前停下：不收（實作那格）。
    let mut w = reach("等你:沒做完");
    let run = w.run();
    assert_eq!(w.no(Event::SkipAfterMerge { run }), Refusal::NotNow);
    // 停在合併那格：還不知道合了沒，不收。
    let mut w = merged(end);
    w.go("m");
    w.broke("PR 被關掉");
    let run = w.run();
    assert!(!can_skip(&w.t, &w.job));
    assert_eq!(w.no(Event::SkipAfterMerge { run }), Refusal::NotNow);
    // 收尾問過 GitHub：說還沒合併就不收（跳過會把沒合併的收成做完）；問不到、分支刪不掉照收。
    for (reason, doubt) in [
        (
            format!("{NOT_MERGED}：PR 還開著"),
            Some(MergeDoubt::NotMerged),
        ),
        (format!("{MERGE_UNSEEN}：沒登入"), Some(MergeDoubt::Unseen)),
        ("GitHub 上的分支刪不掉".to_string(), None),
    ] {
        let mut w = merged(end);
        w.through(&["m", "h"]);
        w.go("c");
        w.broke(&reason);
        let run = w.run();
        assert_eq!(merge_doubt(&w.job.status), doubt);
        if doubt == Some(MergeDoubt::NotMerged) {
            assert!(!can_skip(&w.t, &w.job));
            assert_eq!(w.no(Event::SkipAfterMerge { run }), Refusal::NotNow);
        } else {
            assert!(can_skip(&w.t, &w.job), "{reason}");
            w.ok(Event::SkipAfterMerge { run });
        }
    }
    // 帶種類的一樣，看種類不看字：說還沒合併就不收，問不到照收。
    for doubt in [MergeDoubt::NotMerged, MergeDoubt::Unseen] {
        let mut w = merged(end);
        w.through(&["m", "h"]);
        w.go("c");
        let run = w.run();
        w.ok(Event::Unmerged {
            run,
            reason: "字換過了".to_string(),
            doubt,
        });
        let run = w.run();
        assert_eq!(merge_doubt(&w.job.status), Some(doubt));
        if doubt == MergeDoubt::NotMerged {
            assert_eq!(w.no(Event::SkipAfterMerge { run }), Refusal::NotNow);
        } else {
            w.ok(Event::SkipAfterMerge { run });
        }
    }
    // 後面沒有收尾那關（舊版步驟表）：留下的剩事沒有地方處理，不收。
    let mut w = merged("");
    w.through(&["m"]);
    w.go("h");
    w.broke("逾時");
    let run = w.run();
    assert!(!can_skip(&w.t, &w.job));
    assert_eq!(w.no(Event::SkipAfterMerge { run }), Refusal::NotNow);
    // 後面有看結論那一關：交結論那格跳過了就沒有東西可看，不收；同一張表拿掉那一關就收。
    for see in [true, false] {
        let gate = "[[step]]\nid = \"s\"\nkind = \"gate\"\ntitle = \"看結論\"\nask = \"conclusion\"\nreject_to = \"h\"\n";
        let t = parse(&format!(
            "format = 17\nname = \"t\"\ntitle = \"合併後寫結論\"\n{}{}{}{end}",
            "[[step]]\nid = \"m\"\nkind = \"program\"\naction = \"merge\"\n",
            "[[step]]\nid = \"h\"\nkind = \"ai\"\nprompt = \"h.md\"\ngives = [\"handoff\", \"leftovers\"]\n",
            if see { gate } else { "" },
        ))
        .unwrap();
        let mut w = W::new(t, &[]);
        w.start();
        w.through(&["m"]);
        w.go("h");
        w.broke("逾時");
        let run = w.run();
        assert_eq!(can_skip(&w.t, &w.job), !see);
        if see {
            assert_eq!(w.no(Event::SkipAfterMerge { run }), Refusal::NotNow);
        } else {
            w.ok(Event::SkipAfterMerge { run });
        }
    }
    // 停在開子工作那格（子工作開不成）：不是 AI 或程式格子，不收。
    let t = parse(&format!(
        "format = 7\nname = \"t\"\ntitle = \"合併後開子工作\"\n{}{}{}{end}",
        "[[step]]\nid = \"m\"\nkind = \"program\"\naction = \"merge\"\n",
        "[[step]]\nid = \"h\"\nkind = \"ai\"\nprompt = \"h.md\"\ngives = [\"leftovers\"]\n",
        "[[step]]\nid = \"k\"\nkind = \"children\"\nfrom = \"h\"\n",
    ))
    .unwrap();
    let mut w = W::new(t, &[]);
    w.start();
    w.through(&["m"]);
    w.go("h");
    w.pass_with(&[], Some(vec![kid("一")]));
    w.go("k");
    w.broke("開不成");
    let run = w.run();
    assert!(!can_skip(&w.t, &w.job));
    assert_eq!(w.no(Event::SkipAfterMerge { run }), Refusal::NotNow);
    // 清資料夾退回交接、交接這次沒做完：跳過之後不照上一輪的清單再開一次子工作。
    let t = parse(&format!(
        "format = 7\nname = \"t\"\ntitle = \"合併後開子工作\"\n{}{}{}{}{end}",
        "[[step]]\nid = \"m\"\nkind = \"program\"\naction = \"merge\"\n",
        "[[step]]\nid = \"h\"\nkind = \"ai\"\nprompt = \"h.md\"\ngives = [\"leftovers\"]\n",
        "[[step]]\nid = \"k\"\nkind = \"children\"\nfrom = \"h\"\n",
        "[[step]]\nid = \"c\"\nkind = \"program\"\naction = \"cleanup\"\non_fail = { back_to = \"h\", max = 1 }\n",
    ))
    .unwrap();
    let mut w = W::new(t, &[]);
    w.start();
    w.through(&["m"]);
    w.go("h");
    w.pass_with(&[], Some(vec![kid("一")]));
    w.go("k");
    w.kids_done(0);
    w.go("c");
    w.fail("還有沒推的");
    w.go("h");
    w.broke("逾時");
    let run = w.run();
    w.ok(Event::SkipAfterMerge { run });
    w.go("c");
}

/// 畫面寫的「〔重試〕從哪一格重來」（`retry_to`）跟按下去真的去的那格一樣：不過、沒做完、有寫沒寫退回各一次。
fn s_retry_goes_where_it_says() {
    let back = "[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"fake-external\"\non_fail = { back_to = \"a\", max = 1 }\n";
    for (body, broke, want) in [
        (back.to_string(), false, "a"),
        (back.to_string(), true, "p"),
        (prog("p", &[]), false, "p"),
        (prog("p", &[]), true, "p"),
    ] {
        let mut w = W::of(&format!("{}{body}", ai("a")));
        w.start();
        for _ in 0..3 {
            w.through(&["a"]);
            w.go("p");
            if broke {
                w.broke("x");
            } else {
                w.fail("x");
            }
            if matches!(w.job.status, Status::WaitingYou { .. }) {
                break;
            }
        }
        let (step, why) = (w.idx("p"), w.why().clone());
        let to = retry_to(&w.t, step, &why).unwrap();
        assert_eq!(w.t.steps[to].id, want, "{why:?}");
        w.retry();
        assert_eq!(w.at(), want, "按下去真的去的那格：{why:?}");
    }
}

/// 計畫 → 寫程式（留改動）→ 取回 → 審查（不過退回寫程式，一次）→ 核准 → 合併 → 交接。
fn hand_back_table() -> W {
    let t = parse(&format!(
        "format = 4\nname = \"t\"\ntitle = \"交還\"\n{}{}keeps_changes = true\n{}{}{}{}{}",
        ai("p"),
        ai("code"),
        "[[step]]\nid = \"collect\"\nkind = \"program\"\naction = \"collect-changes\"\n",
        ai_back("review", "code", 1),
        gate("g", Some("code")),
        "[[step]]\nid = \"m\"\nkind = \"program\"\naction = \"merge\"\n",
        ai("after"),
    ))
    .unwrap();
    let mut w = W::new(t, &[]);
    w.start();
    w
}

/// 交還（使用者在編輯器改完程式）：停在寫程式那格、第一次寫還沒取回過，同一次進格換編號接著做；
/// 其他停的位置（審查不過、關卡、退回後再寫）一律從取回那格走，路上的退回次數重新算。
/// 還沒開始寫（停在計畫）、正在跑、合併過的不收。
fn s_hand_back() {
    let hand = |collected: bool| Event::HandBack { collected };
    // 停在計畫：寫程式那格在後面，不收。
    let mut w = hand_back_table();
    w.go("p");
    assert_eq!(w.no(hand(false)), Refusal::NotNow, "在跑的不收");
    w.ok(Event::Halt);
    assert_eq!(w.no(hand(false)), Refusal::NotNow, "還沒開始寫");

    // 第一次寫到一半被停掉、還沒取回過：同一次進格、換編號。
    let mut w = hand_back_table();
    w.through(&["p"]);
    w.go("code");
    let (code, run) = (w.idx("code"), w.run());
    w.ok(Event::Halt);
    w.ok(hand(false));
    assert!(
        matches!(w.job.status, Status::Running { step, run: r, .. } if step == code && r > run),
        "{:?}",
        w.job.status
    );
    assert_eq!(w.job.entries.get(&code), Some(&1), "同一次進格");
    // 取回過了再交還（同一格停著）：從取回那格走。
    w.ok(Event::Halt);
    w.ok(hand(true));
    assert_eq!(w.job.status, Status::Ready { step: code + 1 });

    // 審查不過、退回次數用完停下：交還從取回走，退回次數歸零，下一次不過照樣退回寫程式。
    let mut w = hand_back_table();
    w.through(&["p", "code", "collect"]);
    w.go("review");
    w.fail("x");
    w.through(&["code", "collect"]);
    w.go("review");
    w.fail("x");
    assert!(matches!(w.why(), Why::Failed { .. }), "{:?}", w.job.status);
    let review = w.idx("review");
    w.ok(hand(true));
    assert_eq!(w.job.status, Status::Ready { step: code + 1 });
    assert_eq!(w.job.backs.get(&review), None, "退回次數重新算");
    w.through(&["collect"]);
    w.go("review");
    w.fail("x");
    assert_eq!(w.at(), "code", "退回次數歸零後照樣退回");
    // 退回後第二次寫到一半交還（取回過）：從取回走，不再同一次進格。
    w.go("code");
    w.ok(Event::Halt);
    w.ok(hand(true));
    assert_eq!(w.job.status, Status::Ready { step: code + 1 });

    // 停在核准關卡：從取回走。
    let mut w = hand_back_table();
    w.through(&["p", "code", "collect", "review"]);
    w.go("g");
    w.ok(hand(true));
    assert_eq!(w.job.status, Status::Ready { step: code + 1 });

    // 合併過了：不收。
    let mut w = hand_back_table();
    w.through(&["p", "code", "collect", "review"]);
    w.go("g");
    w.approve();
    w.through(&["m"]);
    w.go("after");
    w.ok(Event::Halt);
    assert_eq!(w.no(hand(true)), Refusal::NotNow, "合併過的不收");
}

fn s_halt_then_start_reruns_same_entry() {
    let mut w = W::of(&format!("{}{}", ai("a"), ai("b")));
    w.start();
    w.next();
    let old = w.run();
    w.ok(Event::Halt);
    assert_eq!(w.job.status, Status::Halted { step: 0 });
    assert_eq!(
        w.effects,
        vec![Effect::Stop { step: 0, run: old }],
        "停下時叫停在跑的那個"
    );
    assert_eq!(w.notes.last(), Some(&Note::Halted { step: 0, run: old }));
    // 被停掉時沒有編號：停下之前那個編號的「過」，進不來。
    let late = Event::Passed {
        run: old,
        facts: BTreeMap::new(),
        children: None,
        report: Report::default(),
    };
    assert_eq!(w.no(late.clone()), Refusal::NotNow);
    w.start();
    let new = w.run();
    assert_ne!(new, old, "重做換新編號");
    assert_eq!(w.job.status, Status::Running { step: 0, run: new });
    assert_eq!(
        w.effects,
        vec![Effect::Run {
            step: 0,
            run: new,
            entry: 1
        }],
        "從被停掉那一格重做，entry 不變"
    );
    assert_eq!(w.job.entries.get(&0), Some(&1));
    let tail = &w.notes[w.notes.len() - 2..];
    assert_eq!(
        tail,
        [
            Note::Started,
            Note::Entered {
                step: 0,
                run: new,
                entry: 1
            }
        ]
    );
    // 重做開始之後，停下前那個編號的「過」照樣被拒絕（編號不對）。
    assert!(matches!(w.no(late), Refusal::StaleRun { .. }));
    w.pass();
    w.go("b");
}

fn s_halted_cancel_sends_no_stop() {
    let mut w = reach("被停掉");
    w.ok(Event::Cancel);
    assert_eq!(w.job.status, Status::Cancelled);
    assert_eq!(w.effects, vec![], "已經停了，取消不再叫停");
}

/// 在跑的第 `s` 格：連三次工人不見都重派（換編號、`entry` 不變、只發 Run），第四次停下等你、不發 Stop。
fn lose_until_stop(w: &mut W, s: usize) {
    let entry = w.job.entries[&s];
    for nth in 1..=MAX_LOST {
        let old = w.run();
        w.lose();
        let run = w.run();
        assert_eq!(
            w.job.status,
            Status::Running { step: s, run },
            "第 {nth} 次不見要重派"
        );
        assert_eq!(run, old + 1, "重派換新編號");
        assert_eq!(
            w.effects,
            vec![Effect::Run {
                step: s,
                run,
                entry
            }],
            "重派只發 Run、entry 不變，不叫停（工人已經確認停了）"
        );
        let tail = &w.notes[w.notes.len() - 2..];
        assert_eq!(
            tail,
            [
                Note::WorkerLost {
                    step: s,
                    run: old,
                    nth,
                    max: MAX_LOST
                },
                Note::Entered {
                    step: s,
                    run,
                    entry
                }
            ]
        );
        assert_eq!(w.job.lost.get(&s), Some(&nth));
    }
    let old = w.run();
    w.lose();
    assert!(
        matches!(w.why(), Why::Broken { .. }),
        "第 {} 次不見要停下等你（沒做完）：{:?}",
        MAX_LOST + 1,
        w.job.status
    );
    assert_eq!(w.effects, vec![], "停下時不叫停：工人已經確認停了");
    assert_eq!(w.job.entries[&s], entry, "從頭到尾第幾次進這一格沒變");
    assert!(matches!(
        &w.notes[w.notes.len() - 2..],
        [
            Note::WorkerLost { step, run, nth, .. },
            Note::Stopped { why: Why::Broken { .. }, .. }
        ] if *step == s && *run == old && *nth == MAX_LOST + 1
    ));
}

fn stall(w: &mut W) -> Decision {
    let run = w.run();
    w.ok(Event::Stalled {
        run,
        found: "查到它在等小幫手。".into(),
    })
}

fn s_stalled() {
    let mut w = W::of(&format!("{}{}", ai("a"), ai_back("b", "a", 5)));
    w.start();
    w.next();
    w.lose();
    let (old, entry) = (w.run(), w.job.entries[&0]);
    let d = stall(&mut w);
    let run = w.run();
    assert_eq!(run, old + 1, "換新編號");
    assert_eq!(
        d.effects,
        [
            Effect::Stop { step: 0, run: old },
            Effect::Run {
                step: 0,
                run,
                entry
            }
        ],
        "工人還活著，先叫停再重做；entry 不變"
    );
    assert_eq!(d.notes[0], Note::Stalled { step: 0, run: old });
    let said = &w.job.feedback.iter().find(|f| f.from == 0).unwrap().reason;
    assert_eq!(said, "上一次做這一步卡住了，被停掉重做。查到它在等小幫手。");
    assert_eq!(w.job.lost.get(&0), Some(&1), "不碰連續不見的次數");
    assert!(w.job.backs.is_empty(), "不算退回");
    // 同一次進格第二次：停下等你、叫停。
    let old = w.run();
    let d = stall(&mut w);
    let Why::Broken { reason, .. } = w.why() else {
        panic!("{:?}", w.job.status)
    };
    assert_eq!(
        reason,
        "這次進這一格已經因為卡住重做過一次，又被判卡住。查到它在等小幫手。"
    );
    assert!(d.effects.contains(&Effect::Stop { step: 0, run: old }));
    // 你按再試：又可以自動重做一次。
    w.retry();
    stall(&mut w);
    assert!(matches!(w.job.status, Status::Running { step: 0, .. }));
    // 被停掉再按開始不重新算。
    w.ok(Event::Halt);
    w.start();
    stall(&mut w);
    assert!(
        matches!(w.why(), Why::Broken { .. }),
        "移出本週再拉回不能一直自動重做"
    );
    // 退回再走進來是新的一次進格，從頭算。
    w.retry();
    w.pass();
    w.go("b");
    w.fail("x");
    w.go("a");
    stall(&mut w);
    assert!(matches!(w.job.status, Status::Running { step: 0, .. }));
    // 編號不對不收。
    let stale = w.run() - 1;
    let got = w.no(Event::Stalled {
        run: stale,
        found: String::new(),
    });
    assert!(matches!(got, Refusal::StaleRun { .. }));
    // 程式格子、紅隊表的 AI 格子沒人看，不收。
    let mut p = W::of(&format!("{}{}", prog("p", &[]), ai("a")));
    p.start();
    p.next();
    let run = p.run();
    let got = p.no(Event::Stalled {
        run,
        found: String::new(),
    });
    assert_eq!(got, Refusal::NotNow);
    let red = parse(&format!(
        "format = 6\nname = \"t\"\ntitle = \"示範\"\nredteam = true\n{}",
        ai("a")
    ))
    .unwrap();
    let mut r = W::new(red, &[]);
    r.start();
    r.next();
    let run = r.run();
    let got = r.no(Event::Stalled {
        run,
        found: String::new(),
    });
    assert_eq!(got, Refusal::NotNow);
}

fn s_quota_hit() {
    // 撞額度：換編號、entry 不變、只發 Run；連撞十次也不停下，不碰連續不見的次數與退回次數。
    let mut w = W::of(&format!("{}{}", ai("a"), ai_back("b", "a", 5)));
    w.start();
    w.next();
    w.lose();
    let entry = w.job.entries[&0];
    for _ in 0..10 {
        let old = w.run();
        w.quota();
        let run = w.run();
        assert_eq!(w.job.status, Status::Running { step: 0, run });
        assert_eq!(run, old + 1, "換新編號");
        assert_eq!(
            w.effects,
            vec![Effect::Run {
                step: 0,
                run,
                entry
            }],
            "只發 Run、entry 不變，不叫停（AI 已經收掉了）"
        );
        assert_eq!(
            &w.notes[w.notes.len() - 2..],
            [
                Note::QuotaHit { step: 0, run: old },
                Note::Entered {
                    step: 0,
                    run,
                    entry
                }
            ]
        );
    }
    assert_eq!(
        w.job.lost.get(&0),
        Some(&1),
        "撞額度不加也不歸零連續不見的次數"
    );
    assert!(w.job.backs.is_empty(), "撞額度不算退回");
    // 撞額度之後照樣能交結果往下走。
    w.pass();
    assert!(w.job.lost.is_empty());
    w.go("b");
    w.quota();
    assert_eq!(w.at(), "b");
    assert!(w.job.backs.is_empty());
}

fn s_asked_then_answered() {
    // 問了題：狀態不變、不發要做的事；全答完：同一次進格換編號、只發 Run，不見次數歸零、不算退回。
    let mut w = W::of(&format!("{}{}", ai("a"), ai_back("b", "a", 5)));
    w.start();
    w.next();
    w.lose();
    let entry = w.job.entries[&0];
    let asked = w.run();
    let d = w.ok(Event::Asked {
        run: asked,
        count: 2,
    });
    assert_eq!(
        w.job.status,
        Status::Running {
            step: 0,
            run: asked
        },
        "問了題照樣算在跑"
    );
    assert!(d.effects.is_empty(), "問了題不發要做的事");
    assert_eq!(
        d.notes,
        vec![Note::Asked {
            step: 0,
            run: asked,
            count: 2
        }]
    );
    // 舊編號的「答完」、還沒發過的編號都不收。
    assert!(matches!(
        w.no(Event::Answered { run: asked + 1 }),
        Refusal::StaleRun { .. }
    ));
    let d = w.ok(Event::Answered { run: asked });
    let run = w.run();
    assert_eq!(run, asked + 1, "換新編號");
    assert_eq!(w.job.status, Status::Running { step: 0, run });
    assert_eq!(
        d.effects,
        vec![Effect::Run {
            step: 0,
            run,
            entry
        }],
        "只發 Run、entry 不變，不叫停（問題那次已經結束了）"
    );
    assert_eq!(
        d.notes,
        vec![
            Note::Answered {
                step: 0,
                run: asked
            },
            Note::Entered {
                step: 0,
                run,
                entry
            }
        ]
    );
    assert!(w.job.lost.is_empty(), "答完接著做，不見次數歸零");
    assert!(w.job.backs.is_empty(), "答完不算退回");
    // 答完那次照樣能交結果往下走。
    w.pass();
    assert_eq!(w.job.status, Status::Ready { step: 1 });
}

fn s_worker_lost() {
    // 連三次重派、第四次停下；停下後按再試，次數從 0 重算。
    let mut w = W::of(&format!("{}{}", ai("a"), ai("b")));
    w.start();
    w.next();
    lose_until_stop(&mut w, 0);
    let entry = w.job.entries[&0];
    w.retry();
    assert!(w.job.lost.is_empty(), "按再試歸零");
    assert_eq!(w.job.entries[&0], entry);
    lose_until_stop(&mut w, 0);
    println!("工人不見了四次的那件工作，歷史：");
    for n in &w.notes {
        println!("  {n:?}");
    }

    // 不見 2 次 → 過 → 後面一格不過、退回這一格 → 再不見 3 次都重派、第 4 次才停。
    let mut w = W::of(&format!("{}{}", ai("a"), ai_back("b", "a", 5)));
    w.start();
    w.next();
    w.lose();
    w.lose();
    w.pass();
    assert!(w.job.lost.is_empty(), "過了歸零");
    w.go("b");
    w.fail("漏了風險");
    w.go("a");
    lose_until_stop(&mut w, 0);

    // 不見 2 次 → 不過（退回自己）→ 同上。
    let mut w = W::of(&ai_back("a", "a", 5));
    w.start();
    w.next();
    w.lose();
    w.lose();
    w.fail("再寫");
    assert!(w.job.lost.is_empty(), "不過歸零");
    w.go("a");
    lose_until_stop(&mut w, 0);

    // 不見 2 次 → 沒做完 → 按再試 → 同上。
    let mut w = W::of(&ai("a"));
    w.start();
    w.next();
    w.lose();
    w.lose();
    w.broke("逾時");
    assert!(w.job.lost.is_empty(), "沒做完歸零");
    w.retry();
    lose_until_stop(&mut w, 0);

    // 被停掉後按開始不歸零：一直移出本週再拉回不能無限重派。
    let mut w = W::of(&ai("a"));
    w.start();
    w.next();
    w.lose();
    w.ok(Event::Halt);
    w.start();
    assert_eq!(w.job.lost.get(&0), Some(&1), "被停掉再開始不歸零");
    w.lose();
    w.lose();
    w.lose();
    assert!(matches!(w.why(), Why::Broken { .. }), "加起來第 4 次停下");
}

fn s_list_step_skipped_second_round() {
    // p 算 k；l 只在 k = 1 時做、交清單；c 開子工作；check 不過退回 p。
    let body = format!(
        "[facts.k]\ntype = \"int\"\nset_by = \"p\"\n{}{}{}{}",
        prog("p", &["k"]),
        when(ai("l"), "{ fact = \"k\", op = \"eq\", value = 1 }"),
        kids("c", "l"),
        ai_back("check", "p", 2)
    );
    let mut w = W::new(table(&body), &[]);
    w.start();
    w.go("p");
    w.pass_with(&[("k", int(1))], None);
    w.go("l");
    w.pass_with(&[], Some(vec![kid("一")]));
    w.go("c");
    w.kids_done(0);
    w.go("check");
    w.fail("再來");
    w.go("p");
    w.pass_with(&[("k", int(0))], None);
    assert_eq!(w.job.facts.get("k"), Some(&int(0)), "第二次進來蓋掉舊值");
    w.next(); // l：k = 0，跳過
    assert_eq!(w.job.lists.get(&1), None, "交清單的格子被跳過，舊清單拿掉");
    w.next(); // c：沒有清單 → 跳過
    assert_eq!(
        w.notes.last(),
        Some(&Note::Skipped {
            step: 2,
            why: Skip::NoChildren
        })
    );
    assert_eq!(w.at(), "check");
}

/// 交回的東西對不上的表：p 算 n；l 交清單給 c；a 是普通 AI 格子。
fn output_table() -> W {
    let body = format!(
        "[facts.n]\ntype = \"int\"\nset_by = \"p\"\n{}{}{}{}",
        prog("p", &["n"]),
        ai("l"),
        kids("c", "l"),
        ai("a")
    );
    let mut w = W::new(table(&body), &[]);
    w.start();
    w.next();
    w
}

fn s_output_mismatch() {
    type Out = (Vec<(&'static str, Value)>, Option<Vec<ChildSpec>>);
    // 每一列：走到哪一格、交回什麼。
    let rows: Vec<(&str, Out)> = vec![
        ("p", (vec![], None)),                             // 該交的沒交
        ("p", (vec![("n", int(1)), ("x", int(1))], None)), // 交了沒列的
        ("p", (vec![("n", Value::Bool(true))], None)),     // 型別不對
        ("a", (vec![("n", int(1))], None)),                // AI 格子交資料
        ("l", (vec![], None)),                             // 該交清單沒交
        ("p", (vec![("n", int(5))], Some(vec![]))),        // 程式格子不該交清單卻交
    ];
    for (at, (f, children)) in rows {
        let mut w = output_table();
        if at != "p" {
            w.pass_with(&[("n", int(5))], None);
            w.go("l");
        }
        if at == "a" {
            w.pass_with(&[], Some(vec![])); // 空清單：c 會被跳過
            w.go("a");
        }
        assert_eq!(w.at(), at);
        let (before, run) = (w.job.facts.clone(), w.run());
        w.pass_with(&f, children);
        assert!(matches!(w.why(), Why::Broken { .. }), "{at} {f:?}");
        assert_eq!(w.job.facts, before, "對不上時交回的資料一樣都不收");
        assert_eq!(
            w.effects,
            vec![Effect::Stop {
                step: w.idx(at),
                run
            }]
        );
    }

    // AI 格子順手多填的清單（空的、一件）不看：照常往下走、不存、不開子工作。
    for extra in [vec![], vec![kid("多的")]] {
        let mut w = output_table();
        w.pass_with(&[("n", int(5))], None);
        w.go("l");
        w.pass_with(&[], Some(vec![]));
        w.go("a");
        let before = w.job.lists.clone();
        w.pass_with(&[], Some(extra));
        assert_eq!(w.job.status, Status::Done);
        assert_eq!(w.job.lists, before, "用不到的清單不存");
        assert!(
            !w.effects
                .iter()
                .any(|e| matches!(e, Effect::OpenChildren { .. })),
            "{:?}",
            w.effects
        );
    }
}

fn kids_table() -> W {
    let mut w = W::of(&format!("{}{}{}", ai("l"), kids("c", "l"), ai("z")));
    w.start();
    w.go("l");
    w
}

fn s_children() {
    // 兩件：一次開好，都結束才往下。
    let mut w = kids_table();
    w.pass_with(&[], Some(vec![kid("一"), kid("二")]));
    w.go("c");
    let run = w.run();
    assert_eq!(
        w.effects,
        vec![Effect::OpenChildren {
            step: 1,
            run,
            entry: 1,
            children: vec![kid("一"), kid("二")]
        }]
    );
    w.kids_done(0);
    assert_eq!(w.job.status, Status::Ready { step: 2 });

    // 有一件被取消：停下等你，核准後照樣往下。
    let mut w = kids_table();
    w.pass_with(&[], Some(vec![kid("一"), kid("二")]));
    w.go("c");
    w.kids_done(1);
    assert_eq!(w.why(), &Why::ChildCancelled { count: 1 });
    w.approve();
    assert_eq!(w.job.status, Status::Ready { step: 2 });

    // 開不成：算沒做完，叫停；再試用同一個 entry、同一份清單。
    let mut w = kids_table();
    w.pass_with(&[], Some(vec![kid("一")]));
    w.go("c");
    let run = w.run();
    w.broke("開不成");
    assert_eq!(w.effects, vec![Effect::Stop { step: 1, run }]);
    w.retry();
    assert_eq!(
        w.effects,
        vec![Effect::OpenChildren {
            step: 1,
            run: run + 2,
            entry: 1,
            children: vec![kid("一")]
        }]
    );

    // 空清單：跳過。
    let mut w = kids_table();
    w.pass_with(&[], Some(vec![]));
    w.next();
    assert_eq!(w.job.status, Status::Ready { step: 2 });
    assert!(w.notes.contains(&Note::Skipped {
        step: 1,
        why: Skip::NoChildren
    }));
}

/// 格式 7：交剩下的事的那格過了，停在收尾關卡。
fn wrap_up() -> W {
    let t = parse(
        "format = 7\nname = \"t\"\ntitle = \"收尾\"\n\
         [[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"a.md\"\ngives = [\"leftovers\"]\n\
         [[step]]\nid = \"w\"\nkind = \"gate\"\ntitle = \"收尾\"\nask = \"wrap_up\"\n",
    )
    .unwrap();
    let mut w = W::new(t, &[]);
    w.start();
    w.go("a");
    w.pass();
    w.go("w");
    w
}

fn s_wrap_up() {
    // 停在收尾的原因是自己一種，不是一般關卡；核准就做完（還有沒處理的由資料檔那層擋）。
    let mut w = wrap_up();
    assert_eq!(w.why(), &Why::WrapUp);
    assert_eq!(w.job.entries.get(&1), Some(&1), "進格次數照算");
    w.approve();
    assert_eq!(w.job.status, Status::Done);
    assert_eq!(
        &w.notes[w.notes.len() - 2..],
        &[Note::Approved { step: 1 }, Note::Finished]
    );
}

/// 格式 8：a 做完停在 `ask` 那一關，過了做 b，b 不過退回 a。
fn scope_gate(ask: &str) -> W {
    let t = parse(&format!(
        "format = 8\nname = \"t\"\ntitle = \"超出範圍\"\n{}\
         [[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"停\"\nask = \"{ask}\"\n\
         [[step]]\nid = \"b\"\nkind = \"ai\"\nprompt = \"b.md\"\n\
         on_fail = {{ back_to = \"a\", max = 3 }}\n",
        ai("a")
    ))
    .unwrap();
    let mut w = W::new(t, &[]);
    w.start();
    w.go("a");
    w.pass();
    w.go("g");
    w
}

fn s_over_size_asks_once() {
    // 停下時不算進過（停著時換版、換回才不會被當成核准過），核准時才加；退回不收（等於取消整件）。
    let mut w = scope_gate("over_size");
    assert_eq!(w.why(), &Why::Gate);
    assert_eq!(w.job.entries.get(&1), None, "停下時就加的話會被當成核准過");
    let run = w.run();
    let note = "x".to_string();
    assert_eq!(w.no(Event::Reject { run, note }), Refusal::NotNow);
    w.approve();
    assert_eq!(w.job.entries.get(&1), Some(&1));
    // 後面不過退回來再做一次：不再停第二次。
    w.go("b");
    w.fail("再改");
    w.go("a");
    w.pass();
    w.go("b");
    assert!(w.notes.contains(&Note::Skipped {
        step: 1,
        why: Skip::ApprovedBefore
    }));
}

fn s_ci_files_asks_when_not_seen() {
    // 推上去前看一眼：看的是取回算的指紋。空的不停、沒看過就停、看過沒再變不停、變了再停。
    let t = parse(&format!(
        "format = 10\nname = \"t\"\ntitle = \"看一眼\"\n\
         [facts.ci_files]\ntype = \"string\"\nset_by = \"c\"\n{}\
         [[step]]\nid = \"c\"\nkind = \"program\"\naction = \"fake-facts\"\nsets = [\"ci_files\"]\n\
         [[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"看\"\nask = \"ci_files\"\nreject_to = \"a\"\n\
         [[step]]\nid = \"b\"\nkind = \"ai\"\nprompt = \"b.md\"\n\
         on_fail = {{ back_to = \"a\", max = 9 }}\n",
        ai("a")
    ))
    .unwrap();
    let mut w = W::new(t, &[]);
    w.start();
    let round = |w: &mut W, print: &str| {
        w.go("a");
        w.pass();
        w.go("c");
        let run = w.run();
        w.ok(Event::Passed {
            run,
            facts: BTreeMap::from([("ci_files".to_string(), Value::Str(print.to_string()))]),
            children: None,
            report: Report::default(),
        });
    };
    let skipped = |w: &W, seen: bool| {
        let why = Skip::CiFiles { seen };
        w.notes
            .iter()
            .filter(|n| {
                **n == Note::Skipped {
                    step: 2,
                    why: why.clone(),
                }
            })
            .count()
    };
    round(&mut w, "");
    w.go("b");
    assert_eq!((skipped(&w, false), w.job.looked.as_str()), (1, ""));
    w.fail("再改");
    // 改到了：停；退回帶得到那句話，沒記成看過。
    round(&mut w, "p1");
    w.go("g");
    assert_eq!(w.why(), &Why::Gate);
    let run = w.run();
    w.ok(Event::Reject {
        run,
        note: "拿掉".to_string(),
    });
    assert_eq!(w.job.looked, "", "退回不算看過");
    assert_eq!(w.job.feedback.last().unwrap().reason, "拿掉");
    round(&mut w, "p1");
    w.go("g");
    w.approve();
    assert_eq!(w.job.looked, "p1");
    // 看過的沒再變：不問。
    w.go("b");
    w.fail("再改");
    round(&mut w, "p1");
    w.go("b");
    assert_eq!(skipped(&w, true), 1);
    // 又變了：再停一次。
    w.fail("再改");
    round(&mut w, "p2");
    w.go("g");
    w.approve();
    assert_eq!(w.job.looked, "p2");
}

fn s_outside_never_goes_on() {
    // 改到不能改的地方：核准、退回都不收、什麼都沒變，只剩放棄或移出本週。
    let mut w = scope_gate("outside");
    let before = w.job.clone();
    let run = w.run();
    let note = "x".to_string();
    assert_eq!(w.no(Event::Approve { run }), Refusal::NotNow);
    assert_eq!(w.no(Event::Reject { run, note }), Refusal::NotNow);
    assert_eq!(w.job, before);
    w.ok(Event::Cancel);
    assert_eq!(w.job.status, Status::Cancelled);
}

fn s_after_cancelled() {
    // 要等的被取消：停在第 0 格等你、發新編號、還沒進過任何一格；不叫停任何東西。
    let mut w = W::of(&format!("{}{}", ai("a"), ai("b")));
    w.ok(Event::AfterCancelled { count: 2 });
    assert_eq!(
        w.why(),
        &Why::AfterCancelled {
            count: 2,
            was: None
        }
    );
    assert_eq!(w.at(), "a");
    assert_eq!(w.run(), 1);
    assert!(w.effects.is_empty(), "還沒開始，沒有東西要叫停");
    assert!(w.job.entries.is_empty(), "停下時還沒進過任何一格");
    // 核准＝現在開始：從第 0 格走（不跳到下一格），記核准與開始。
    w.approve();
    assert_eq!(w.job.status, Status::Ready { step: 0 });
    assert_eq!(
        &w.notes[w.notes.len() - 2..],
        &[Note::Approved { step: 0 }, Note::Started]
    );
    w.next();
    assert_eq!(w.at(), "a");
    assert_eq!(w.job.entries.get(&0), Some(&1));

    // 件數是 0 不收；停下後不收開始、再一次停下、退回。
    let mut w = W::of(&ai("a"));
    assert_eq!(w.no(Event::AfterCancelled { count: 0 }), Refusal::NotNow);
    w.ok(Event::AfterCancelled { count: 1 });
    assert_eq!(w.no(Event::Start), Refusal::NotNow);
    assert_eq!(w.no(Event::AfterCancelled { count: 1 }), Refusal::NotNow);
    let run = w.run();
    let r = w.no(Event::Reject {
        run,
        note: "x".into(),
    });
    assert_eq!(r, Refusal::NotNow);
    // 取消照收。
    w.ok(Event::Cancel);
    assert_eq!(w.job.status, Status::Cancelled);
}

/// 做到一半放著等別件、那件被取消：停在原本那一格。核准後，被停掉的重做那一格、該走下一格的接著那一格，前面做好的都不重做。
fn s_after_cancelled_halfway() {
    let line = || {
        let mut w = W::of(&format!("{}{}", ai("a"), ai("b")));
        w.start();
        w.next();
        w.pass();
        w
    };
    let stopped = |w: &mut W, was| {
        w.ok(Event::AfterCancelled { count: 1 });
        let want = Why::AfterCancelled {
            count: 1,
            was: Some(was),
        };
        assert_eq!(w.why(), &want);
        assert_eq!(w.at(), "b");
        w.approve();
        assert_eq!(w.job.entries.get(&0), Some(&1), "第 0 格重做了");
    };
    let mut w = line();
    stopped(&mut w, Was::Ready);
    assert_eq!(w.job.status, Status::Ready { step: 1 });

    let mut w = line();
    w.next();
    let run = w.run();
    w.ok(Event::Halt);
    assert_eq!(w.job.status, Status::Halted { step: 1 });
    stopped(&mut w, Was::Halted);
    assert!(matches!(w.job.status, Status::Running { step: 1, run: r } if r > run));
}

fn s_cancel_everywhere() {
    for state in [
        "等開始",
        "該走下一格",
        "在跑",
        "等子工作",
        "被停掉",
        "等你:關卡",
    ] {
        let mut w = reach(state);
        let old = w.job.status.clone();
        w.ok(Event::Cancel);
        assert_eq!(w.job.status, Status::Cancelled, "{state}");
        let stop: Vec<Effect> = match old {
            Status::Running { step, run } | Status::WaitingChildren { step, run, .. } => {
                vec![Effect::Stop { step, run }]
            }
            _ => vec![],
        };
        assert_eq!(w.effects, stop, "{state}：在跑與等子工作才要叫停");
        assert_eq!(w.no(Event::Cancel), Refusal::Finished, "取消過的不能再取消");
    }
}

fn s_feedback_follows_the_way_back() {
    let mut w = W::of(&format!(
        "{}{}{}{}",
        ai("a"),
        ai("b"),
        ai_back("r", "a", 3),
        ai("c")
    ));
    w.start();
    w.through(&["a", "b"]);
    w.go("r");
    w.fail("第一次");
    w.through(&["a", "b"]);
    w.go("r");
    w.fail("第二次");
    let only = |w: &W| w.job.feedback.clone();
    assert_eq!(
        only(&w),
        vec![Feedback {
            from: 2,
            reason: "第二次".into(),
            by_you: false
        }],
        "同一格只留最新一筆"
    );
    for id in ["a", "b", "r"] {
        w.go(id);
        assert_eq!(only(&w).len(), 1, "{id} 看得到退回原因");
        w.pass();
    }
    w.go("c");
    assert!(only(&w).is_empty(), "走過提出原因的那一格就丟掉");
}

fn s_new_job_checks_given() {
    let t = table(&format!(
        "[facts.flag]\ntype = \"bool\"\ngiven = true\n[facts.m]\ntype = \"int\"\nset_by = \"q\"\n{}",
        prog("q", &["m"])
    ));
    let cases = [
        facts(&[]),
        facts(&[("flag", Value::Bool(true)), ("x", int(1))]),
        facts(&[("flag", Value::Bool(true)), ("m", int(1))]),
        facts(&[("flag", int(1))]),
    ];
    for given in cases {
        let got = new_job(&t, given.clone());
        let r = got.expect_err(&format!("{given:?} 應該被拒絕"));
        seen(refusal_name(&r));
        assert!(matches!(r, Refusal::BadGiven { .. }), "{given:?}");
    }
    assert!(new_job(&t, facts(&[("flag", Value::Bool(true))])).is_ok());
}

fn s_table_broken() {
    let t = table(&format!("{}{}", ai("a"), gate("g", None)));
    let mut job = new_job(&t, BTreeMap::new()).unwrap();
    job.status = Status::Ready { step: 99 };
    let mut w = W {
        t,
        job,
        notes: vec![],
        effects: vec![],
    };
    assert!(matches!(w.no(Event::Next), Refusal::TableBroken { .. }));
    // 在跑的格子其實是關卡：形狀對不上的工作。
    w.job.status = Status::Running { step: 1, run: 1 };
    w.job.last_run = 1;
    let r = w.no(Event::Passed {
        run: 1,
        facts: BTreeMap::new(),
        children: None,
        report: Report::default(),
    });
    assert!(matches!(r, Refusal::TableBroken { .. }));
    // 編號用完（只有手改過的工作會這樣）：拒絕，不 panic、不繞回去重用舊號。
    w.job.status = Status::Ready { step: 0 };
    w.job.last_run = u64::MAX;
    assert!(matches!(w.no(Event::Next), Refusal::TableBroken { .. }));
    // 進格次數用完：一樣拒絕。
    w.job.last_run = 1;
    w.job.entries.insert(0, u32::MAX);
    assert!(matches!(w.no(Event::Next), Refusal::TableBroken { .. }));
}

/// 改完成條件不收的那種拒絕（理由空白）；完成條件的其他規則在 `criteria_rules.rs`。
fn s_bad_criteria() {
    let text = "format = 3\nname = \"t\"\ntitle = \"示範\"\n\
        [[step]]\nid = \"plan\"\nkind = \"ai\"\nprompt = \"plan.md\"\ngives_criteria = true\n\
        [[step]]\nid = \"ok\"\nkind = \"gate\"\ntitle = \"核准\"\nlocks_criteria = true\n\
        [[step]]\nid = \"do\"\nkind = \"ai\"\nprompt = \"do.md\"\n";
    let mut w = W::new(parse(text).unwrap(), &[]);
    w.start();
    w.next();
    let run = w.run();
    w.ok(Event::Passed {
        run,
        facts: BTreeMap::new(),
        children: None,
        report: Report {
            criteria: Some(vec!["做完".into()]),
            judged: None,
        },
    });
    w.go("ok");
    w.approve();
    let r = w.no(Event::SetCriteria {
        items: vec!["改過".into()],
        why: " ".into(),
    });
    assert!(matches!(r, Refusal::BadCriteria { .. }), "{r:?}");
}

fn s_not_now_and_finished() {
    let mut w = reach("在跑");
    assert_eq!(w.no(Event::Next), Refusal::NotNow);
    assert_eq!(w.no(Event::Start), Refusal::NotNow);
    let mut w = reach("做完");
    assert_eq!(w.no(Event::Next), Refusal::Finished);
}

// ───── 編號那一組：每一列先帶到「不比編號就會收下這件事」的狀態再送 ─────

fn r_duplicate_report() {
    let mut w = W::of(&format!("{}{}", ai("a"), ai("b")));
    w.start();
    w.go("a");
    let first = Event::Passed {
        run: w.run(),
        facts: BTreeMap::new(),
        children: None,
        report: Report::default(),
    };
    w.ok(first.clone());
    w.go("b"); // 下一格已經在跑，不比編號的話這筆會被當成 b 過了
    assert_eq!(w.no(first), Refusal::StaleRun { current: 2, got: 1 });
}

fn r_old_run_after_back() {
    let mut w = W::of(&format!("{}{}", ai("a"), ai_back("r", "a", 3)));
    w.start();
    w.go("a");
    w.pass();
    w.go("r");
    let old = w.run();
    w.fail("x");
    w.go("a"); // a 又在跑：舊的 r 回報不比編號就會被當成 a 的
    let r = w.no(Event::Failed {
        run: old,
        reason: "遲到".into(),
    });
    assert!(matches!(r, Refusal::StaleRun { .. }));
}

fn r_future_run() {
    let mut w = reach("在跑");
    let run = w.run() + 1;
    let r = w.no(Event::Passed {
        run,
        facts: BTreeMap::new(),
        children: None,
        report: Report::default(),
    });
    assert!(matches!(r, Refusal::StaleRun { .. }), "還沒發過的編號");
}

fn r_late_report_after_stop() {
    let mut w = reach("在跑");
    let old = w.run();
    w.broke("逾時");
    w.retry(); // 同一格又在跑：逾時那個工人遲到的「過」不比編號就會被收下
    let r = w.no(Event::Passed {
        run: old,
        facts: BTreeMap::new(),
        children: None,
        report: Report::default(),
    });
    assert!(matches!(r, Refusal::StaleRun { .. }));
}

fn r_old_approve() {
    let mut w = W::of(&format!("{}{}", gate("g1", None), gate("g2", None)));
    w.start();
    w.go("g1");
    let old = w.run();
    w.approve();
    w.go("g2"); // 新的關卡停著：舊編號的核准不比編號就會核准它
    assert!(matches!(
        w.no(Event::Approve { run: old }),
        Refusal::StaleRun { .. }
    ));
}

/// 劇本表：一列一個名字、一段劇本。
#[allow(clippy::type_complexity)]
const SCENARIOS: &[(&str, fn())] = &[
    ("直線走到做完", s_straight_line),
    ("交完剩下的事停在收尾", s_wrap_up),
    ("改太多行只問一次", s_over_size_asks_once),
    ("沒看過的 .github 改動才停", s_ci_files_asks_when_not_seen),
    ("改到不能改的地方不往下走", s_outside_never_goes_on),
    ("條件不成立跳過、最後一格被跳過也到做完", s_skip_until_done),
    (
        "條件缺值停下，另一條確定不成立時跳過",
        s_missing_fact_stops_unless_another_cond_is_false,
    ),
    ("補值的名字或型別不對被拒絕", s_give_fact),
    ("退回到前一格、退回到自己", s_back_to_earlier_and_to_self),
    ("退回次數上限的兩側", s_max_both_sides),
    (
        "沒寫 on_fail 的不過、同一格第二次進來",
        s_fail_without_on_fail,
    ),
    ("次數用完後再試會重新算", s_retry_after_max_counts_again),
    ("你退回：路上次數歸零、沒寫退回就取消", s_you_reject),
    (
        "沒做完：叫停、再試換編號不換 entry",
        s_broken_stops_and_retry_keeps_entry,
    ),
    ("送回去修：退回表裡寫的那格、不算次數", s_send_back),
    (
        "程式照查到的答案重跑：原格、不清退回次數、記成程式做的",
        s_recover_reruns_the_same_step,
    ),
    ("AI 格子不過時程式不重跑", recover_refuses_ai_failed),
    (
        "程式帶原因退回去修：照表退、先接停下原因、不清次數",
        s_recover_fix_goes_back,
    ),
    ("程式帶原因退回去修不收的幾種", recover_fix_refusals),
    (
        "合併後做不完：按跳過往下走，缺一個條件都不收",
        s_skip_after_merge,
    ),
    ("〔重試〕去的那格跟畫面寫的一樣", s_retry_goes_where_it_says),
    (
        "交還：第一次寫接著做、其他從取回走，還沒寫與合併過的不收",
        s_hand_back,
    ),
    (
        "被停掉：叫停、開始從同一格重做不換 entry",
        s_halt_then_start_reruns_same_entry,
    ),
    ("被停掉的取消不再叫停", s_halted_cancel_sends_no_stop),
    (
        "改選：回到問那題的那一格，在跑的叫停，不往後跳、不退回合併之前",
        s_redo,
    ),
    (
        "工人不見：三次重派、第四次停下，交回結果或再試歸零",
        s_worker_lost,
    ),
    ("撞額度：換編號重做、不計不見次數也不算退回", s_quota_hit),
    (
        "看到卡住：叫停重做一次、再卡停下，按再試或退回再進來重新算",
        s_stalled,
    ),
    ("問了題停著，答完換編號接著做", s_asked_then_answered),
    ("交清單的格子第二輪被跳過", s_list_step_skipped_second_round),
    ("交回的東西對不上", s_output_mismatch),
    ("子工作", s_children),
    (
        "要等的被取消：停在第 0 格，核准從第 0 格開始",
        s_after_cancelled,
    ),
    (
        "做到一半放著等的那件被取消：停在那一格，核准從那一格接",
        s_after_cancelled_halfway,
    ),
    ("每種非終點狀態取消", s_cancel_everywhere),
    ("退回原因跟著退回路上走", s_feedback_follows_the_way_back),
    ("開工作時給的資料", s_new_job_checks_given),
    ("表跟工作對不上", s_table_broken),
    ("現在不收與已經結束", s_not_now_and_finished),
    ("編號：同一筆送兩次", r_duplicate_report),
    ("編號：退回後舊的回報", r_old_run_after_back),
    ("編號：還沒發過的", r_future_run),
    ("編號：停下後才到的回報", r_late_report_after_stop),
    ("編號：舊編號的核准", r_old_approve),
    ("改完成條件不收", s_bad_criteria),
];

#[test]
fn every_scenario_passes_and_every_reason_is_walked() {
    for (name, f) in SCENARIOS {
        println!("劇本：{name}");
        f();
    }
    let got = SEEN.with(|s| s.borrow().clone());
    let all = [WHY_NAMES, REFUSAL_NAMES, SKIP_NAMES].concat();
    for list in [WHY_NAMES, REFUSAL_NAMES, SKIP_NAMES] {
        assert!(!list.is_empty(), "名字清單有一份是空的，這支等於沒查");
    }
    let missing: Vec<&&str> = all.iter().filter(|n| !got.contains(**n)).collect();
    let extra: Vec<&&str> = got.iter().filter(|n| !all.contains(n)).collect();
    assert!(missing.is_empty(), "這些原因沒有劇本走到：{missing:?}");
    assert!(extra.is_empty(), "這些名字不在清單裡：{extra:?}");
}

// ───────────── 條件比大小的邊界 ─────────────

#[test]
fn each_comparison_is_right_on_both_sides_of_the_edge() {
    // 每一列：比法、n 取 49／50／51 時條件成不成立（跟 50 比）。照比法的意思手寫，不呼叫程式算。
    #[rustfmt::skip]
    let rows = [
        ("eq", [false, true, false]),
        ("ne", [true, false, true]),
        ("gt", [false, false, true]),
        ("ge", [false, true, true]),
        ("lt", [true, false, false]),
        ("le", [true, true, false]),
    ];
    let mut checked = 0;
    for (op, want) in rows {
        let body = format!(
            "[facts.n]\ntype = \"int\"\ngiven = true\n{}",
            when(
                ai("a"),
                &format!("{{ fact = \"n\", op = \"{op}\", value = 50 }}")
            )
        );
        for (n, holds) in [49, 50, 51].into_iter().zip(want) {
            let mut w = W::new(table(&body), &[("n", int(n))]);
            w.start();
            w.next();
            let got = matches!(w.job.status, Status::Running { .. });
            assert_eq!(got, holds, "n = {n} {op} 50");
            if !holds {
                assert_eq!(w.job.status, Status::Done, "不成立就跳過");
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 18);
}

// ───────────── 兩份範例表 ─────────────

fn example(name: &str) -> Table {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables");
    let text = std::fs::read_to_string(dir.join(name)).unwrap();
    parse_with_files(&text, &|rel| {
        std::fs::read_to_string(dir.join(rel)).map_err(|_| FileError::Missing)
    })
    .unwrap()
}

/// 測試自己算的條件（不呼叫 `decide`）。
fn cond_holds(op: Op, have: &Value, want: &Value) -> bool {
    match (op, have, want) {
        (Op::Eq, a, b) => a == b,
        (Op::Ne, a, b) => a != b,
        (Op::Gt, Value::Int(a), Value::Int(b)) => a > b,
        (Op::Ge, Value::Int(a), Value::Int(b)) => a >= b,
        (Op::Lt, Value::Int(a), Value::Int(b)) => a < b,
        (Op::Le, Value::Int(a), Value::Int(b)) => a <= b,
        _ => panic!("範例的條件型別不對"),
    }
}

/// 照表算預期會走過哪些格：條件全部成立的才走；`fail_once` 那一格不過一次時，從它退回的那一格到它再走一遍。
fn expected(t: &Table, all: &BTreeMap<String, Value>, fail_once: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = t
        .steps
        .iter()
        .filter(|s| {
            s.when
                .iter()
                .all(|c| cond_holds(c.op, &all[&c.fact], &c.value))
        })
        .map(|s| s.id.clone())
        .collect();
    if let Some(f) = fail_once {
        let step = t.steps.iter().find(|s| s.id == f).unwrap();
        let back = match &step.body {
            Body::Ai { on_fail, .. } | Body::Program { on_fail, .. } => {
                on_fail.as_ref().unwrap().back_to.clone()
            }
            _ => panic!("{f} 不會不過"),
        };
        let (from, to) = (
            out.iter().position(|s| *s == back).unwrap(),
            out.iter().position(|s| s == f).unwrap(),
        );
        let again: Vec<String> = out[from..=to].to_vec();
        out.splice(to + 1..to + 1, again);
    }
    out
}

/// 每一格都過、關卡都核准（`fail_once` 那一格第一次不過），走到做完；回走過的格子。
fn walk(
    t: &Table,
    given: &[(&str, Value)],
    sets: &[(&str, Value)],
    fail_once: Option<&str>,
) -> Vec<String> {
    let mut w = W::new(t.clone(), given);
    let mut failed = false;
    w.start();
    for _ in 0..500 {
        match w.job.status.clone() {
            Status::Ready { .. } => w.next(),
            Status::Running { step, .. } => {
                let s = &t.steps[step];
                if Some(s.id.as_str()) == fail_once && !failed {
                    failed = true;
                    w.fail("示範不過");
                    continue;
                }
                let out: Vec<(&str, Value)> = match &s.body {
                    Body::Program { sets: names, .. } => names
                        .iter()
                        .map(|n| sets.iter().find(|(k, _)| k == n).unwrap().clone())
                        .collect(),
                    _ => vec![],
                };
                let feeds = t.steps.iter().any(
                    |o| matches!(&o.body, Body::Children { from: Some(from), .. } if *from == s.id),
                );
                w.pass_with(&out, feeds.then(|| vec![kid("一"), kid("二")]));
            }
            Status::WaitingYou { why: Why::Gate, .. } => w.approve(),
            Status::WaitingChildren { open: true, .. } => w.approve(),
            Status::WaitingChildren { .. } => w.kids_done(0),
            Status::Done => {
                return w
                    .notes
                    .iter()
                    .filter_map(|n| match n {
                        Note::Entered { step, .. }
                        | Note::Stopped {
                            step,
                            why: Why::Gate,
                            ..
                        } => Some(t.steps[*step].id.clone()),
                        _ => None,
                    })
                    .collect();
            }
            other => panic!("走到一半停在 {other:?}"),
        }
    }
    panic!("走了 500 步還沒做完");
}

fn all_facts(given: &[(&str, Value)], sets: &[(&str, Value)]) -> BTreeMap<String, Value> {
    facts(&[given, sets].concat())
}

#[test]
fn code_change_walks_to_done() {
    let t = example("code-change.toml");
    let given = [
        ("touches_ui", Value::Bool(true)),
        ("risk", Value::Str("high".into())),
    ];
    for (lines, fail_once) in [
        (100, None),
        (100, Some("plan-review")),
        (30, None),
        (50, None),
        (51, None),
    ] {
        let sets = [("changed_lines", int(lines))];
        let got = walk(&t, &given, &sets, fail_once);
        let want = expected(&t, &all_facts(&given, &sets), fail_once);
        assert_eq!(got, want, "改 {lines} 行、{fail_once:?} 不過一次");
        let reviewed = got.iter().any(|s| s == "code-review");
        assert_eq!(reviewed, lines > 50, "改 50 行以內免審");
        if fail_once.is_some() {
            assert_eq!(got.iter().filter(|s| *s == "plan").count(), 2);
        }
    }
}

/// 開著的子工作格（後面接一格 AI）；工作已經開始、停在那一格。
fn open_children() -> W {
    let text = format!(
        "format = 12\nname = \"t\"\ntitle = \"示範\"\n[[step]]\nid = \"k\"\nkind = \"children\"\nopen = true\n{}",
        ai("z")
    );
    let mut w = W::new(parse(&text).unwrap(), &[]);
    w.ok(Event::Start);
    w.ok(Event::Next);
    w
}

#[test]
fn open_children_stops_there_without_opening_any() {
    let w = open_children();
    let run = w.run();
    assert_eq!(
        w.job.status,
        Status::WaitingChildren {
            step: 0,
            run,
            open: true
        }
    );
    assert!(
        w.effects.is_empty(),
        "開著的格子不照清單開：{:?}",
        w.effects
    );
    let entered = Note::Entered {
        step: 0,
        run,
        entry: 1,
    };
    assert_eq!(w.notes.last(), Some(&entered));
    assert_eq!(w.job.entries, BTreeMap::from([(0, 1)]));
}

#[test]
fn open_children_moves_on_only_when_approved() {
    let mut w = open_children();
    let run = w.run();
    let before = w.job.clone();
    // 都結束了、有幾件被取消、沒做完、退回、再試：都不收，工作不動。
    for ev in [
        Event::ChildrenDone { run, cancelled: 0 },
        Event::ChildrenDone { run, cancelled: 1 },
        Event::Broken {
            run,
            reason: "x".into(),
        },
        Event::Reject {
            run,
            note: "x".into(),
        },
        Event::Retry { run },
    ] {
        assert_eq!(w.no(ev.clone()), Refusal::NotNow, "{ev:?}");
        assert_eq!(w.job, before, "{ev:?}");
    }
    let old = w.no(Event::Approve { run: run + 1 });
    assert!(matches!(old, Refusal::StaleRun { .. }), "{old:?}");
    let d = w.ok(Event::Approve { run });
    assert_eq!(d.notes, vec![Note::Approved { step: 0 }]);
    assert_eq!(w.job.status, Status::Ready { step: 1 });
}

#[test]
fn open_children_cancelled_stops_what_is_under_it() {
    let mut w = open_children();
    let run = w.run();
    w.ok(Event::Cancel);
    assert_eq!(w.job.status, Status::Cancelled);
    assert_eq!(w.effects, vec![Effect::Stop { step: 0, run }]);
}

#[test]
fn a_listed_children_step_still_refuses_approval() {
    let mut w = reach("等子工作");
    let run = w.run();
    assert_eq!(w.no(Event::Approve { run }), Refusal::NotNow);
}

#[test]
fn open_children_example_walks_to_done() {
    let t = example("open-children.toml");
    let got = walk(&t, &[], &[], None);
    assert_eq!(got, expected(&t, &BTreeMap::new(), None));
    assert_eq!(got.len(), t.steps.len());
}

#[test]
fn umbrella_walks_to_done() {
    let t = example("umbrella.toml");
    let got = walk(&t, &[], &[], None);
    assert_eq!(got, expected(&t, &BTreeMap::new(), None));
    assert_eq!(got.len(), t.steps.len());
}

// ───────────── 統籌工作叫 AI 起來看（`Job.wake`） ─────────────

/// 停在開著的格子、寫了叫醒用的提示詞（格式 15），後面接一格 AI。
fn lead() -> W {
    let text = format!(
        "format = 15\nname = \"t\"\ntitle = \"示範\"\n[[step]]\nid = \"k\"\nkind = \"children\"\nopen = true\nprompt = \"p.md\"\n{}",
        ai("z")
    );
    let mut w = W::new(parse(&text).unwrap(), &[]);
    w.ok(Event::Start);
    w.ok(Event::Next);
    w
}

fn stuck(job: i64, run: u64) -> WakeWhy {
    WakeWhy::Stuck { job, run }
}

fn ended(job: i64) -> WakeWhy {
    WakeWhy::Ended { job }
}

/// 正在看的那次執行的編號。
fn looking(w: &W) -> u64 {
    w.job.wake.run.expect("沒有在看")
}

fn woke(w: &mut W, why: &[WakeWhy]) -> u64 {
    w.ok(Event::Wake { why: why.to_vec() });
    looking(w)
}

fn done(run: u64, ended: &[i64]) -> Event {
    Event::WakeDone {
        run,
        seen: WakeSeen {
            ended: ended.iter().copied().collect(),
            said: 7,
            ..WakeSeen::default()
        },
        judged: "照排的走".into(),
        memo: "等 22".into(),
        cut: false,
        next_at: None,
        next_bad: None,
        add: Vec::new(),
        may_add: false,
    }
}

/// 看完、排了 `at` 再看。
fn done_next(run: u64, at: i64) -> Event {
    let Event::WakeDone {
        run,
        seen,
        judged,
        memo,
        cut,
        ..
    } = done(run, &[21])
    else {
        unreachable!()
    };
    Event::WakeDone {
        run,
        seen,
        judged,
        memo,
        cut,
        next_at: Some(at),
        next_bad: None,
        add: Vec::new(),
        may_add: false,
    }
}

#[test]
fn wake_starts_a_run_of_its_own_and_keeps_the_status() {
    let mut w = lead();
    let status = w.job.status.clone();
    let d = w.ok(Event::Wake {
        why: vec![ended(21)],
    });
    let run = looking(&w);
    assert_eq!(w.job.status, status);
    assert_ne!(Some(run), status.run());
    // 進這一格是第 1 次，第一次叫醒是第 2 次。
    let (step, entry) = (0, 2);
    assert_eq!(d.effects, [Effect::Run { step, run, entry }]);
    let why = vec![ended(21)];
    let started = Note::WakeStarted {
        step,
        run,
        entry,
        why,
    };
    assert_eq!(d.notes, [started]);
    assert!(w.job.is_running(0, run), "正在看的那次算在跑");
    assert!(
        !w.job.is_running(0, status.run().unwrap()),
        "等子工作那次沒有工人，不算在跑"
    );
}

#[test]
fn wake_only_one_at_a_time() {
    let mut w = lead();
    let first = woke(&mut w, &[ended(21)]);
    let before = w.job.clone();
    let again = Event::Wake {
        why: vec![ended(21), ended(22)],
    };
    assert_eq!(w.no(again.clone()), Refusal::NotNow);
    assert_eq!(w.job, before);
    w.ok(done(first, &[21]));
    w.ok(again);
    assert_eq!(w.job.wake.entry, 3, "每次叫醒都是新的一次進格");
}

#[test]
fn wake_needs_a_prompt_and_a_reason() {
    let why = || vec![ended(21)];
    assert_eq!(
        lead().no(Event::Wake { why: Vec::new() }),
        Refusal::NotNow,
        "沒有事"
    );
    let mut old = open_children();
    assert_eq!(old.no(Event::Wake { why: why() }), Refusal::NotNow);
    let mut listed = reach("等子工作");
    assert_eq!(listed.no(Event::Wake { why: why() }), Refusal::NotNow);
}

#[test]
fn wake_done_records_only_what_it_was_shown() {
    let mut w = lead();
    let run = woke(&mut w, &[ended(21), ended(22)]);
    let d = w.ok(done(run, &[21]));
    assert!(d.effects.is_empty(), "{:?}", d.effects);
    let note = Note::WakeDone {
        step: 0,
        run,
        judged: "照排的走".into(),
        memo: "等 22".into(),
        cut: false,
        next_at: None,
        next_bad: None,
    };
    assert_eq!(d.notes, [note]);
    let seen = &w.job.wake.seen;
    assert_eq!((seen.ended.len(), seen.said), (1, 7), "記的是印給它的那些");
    assert_eq!((w.job.wake.run, w.job.wake.fails), (None, 0));
    // 同一次再交一次：編號已經清掉，不收。
    assert!(matches!(w.no(done(run, &[21])), Refusal::StaleRun { .. }));
}

/// 沒看成的四種：狀態不動、同一件事還沒看過、次數加一、叫停。
#[test]
fn wake_that_fails_leaves_everything_else_alone() {
    let reason = || "x".to_string();
    let kinds: [fn(u64, String) -> Event; 4] = [
        |run, reason| Event::Failed { run, reason },
        |run, reason| Event::Broken { run, reason },
        |run, reason| Event::Conflicted { run, reason },
        |run, _| Event::Asked { run, count: 1 },
    ];
    let mut w = lead();
    let status = w.job.status.clone();
    for (n, kind) in (1..).zip(kinds) {
        let run = woke(&mut w, &[ended(21)]);
        let d = w.ok(kind(run, reason()));
        assert_eq!(w.job.status, status);
        assert_eq!(d.effects, [Effect::Stop { step: 0, run }]);
        let wake = &w.job.wake;
        assert_eq!((wake.run, wake.fails), (None, n));
        assert!(wake.seen.ended.is_empty(), "沒看成卻記成看過");
        assert!(
            matches!(&d.notes[..], [Note::WakeFailed { nth, .. }] if *nth == n),
            "{:?}",
            d.notes
        );
    }
    // 有新的事：次數從頭數。
    let run = woke(&mut w, &[ended(21), WakeWhy::Said { upto: 3 }]);
    w.ok(Event::Failed {
        run,
        reason: reason(),
    });
    assert_eq!(w.job.wake.fails, 1);
    // 同一句話再試，不算新的。
    let run = woke(&mut w, &[ended(21), WakeWhy::Said { upto: 3 }]);
    w.ok(Event::Failed {
        run,
        reason: reason(),
    });
    assert_eq!(w.job.wake.fails, 2);
}

#[test]
fn wake_tries_again_later_and_later_then_waits_for_news() {
    let gaps: Vec<_> = (0..7).map(wake_again_after).collect();
    let min = |n| Some(n);
    assert_eq!(
        gaps,
        [min(0), min(10), min(30), min(60), min(60), None, None]
    );
}

/// 停太久認停下那次的編號：同一次停、編號變小都不是新的事，編號變大才是。
#[test]
fn wake_stuck_is_news_only_for_a_later_stop() {
    let mut w = lead();
    assert!(w.job.wake.has_news(&[stuck(21, 5)]));
    let run = woke(&mut w, &[stuck(21, 5)]);
    let reason = "x".to_string();
    w.ok(Event::Broken { run, reason });
    let wake = &w.job.wake;
    assert_eq!(wake.fails, 1);
    assert!(wake.seen.stuck.is_empty(), "沒看成卻記成看過");
    for (why, news) in [
        (stuck(21, 5), false),
        (stuck(21, 4), false),
        (stuck(21, 6), true),
        (stuck(22, 1), true),
    ] {
        assert_eq!(wake.has_news(std::slice::from_ref(&why)), news, "{why:?}");
    }
}

/// 沒看成後：同一次停再試，次數接著數；又停一次就從頭數。
#[test]
fn wake_stuck_that_failed_counts_on_until_it_stops_again() {
    let mut w = lead();
    let mut fail = |why: &[WakeWhy]| {
        let run = woke(&mut w, why);
        let reason = "x".to_string();
        w.ok(Event::Broken { run, reason });
        w.job.wake.fails
    };
    assert_eq!(fail(&[stuck(21, 5)]), 1);
    assert_eq!(fail(&[stuck(21, 5)]), 2);
    assert_eq!(fail(&[stuck(21, 7)]), 1);
}

/// 排的時間只在看成時換：沒重寫就清掉；沒看成、撞額度、工人不見、移出本週都留著。
#[test]
fn wake_next_look_changes_only_when_it_was_seen() {
    let mut w = lead();
    let run = woke(&mut w, &[ended(21)]);
    let d = w.ok(done_next(run, 900));
    assert!(matches!(
        d.notes[..],
        [Note::WakeDone {
            next_at: Some(900),
            ..
        }]
    ));
    assert_eq!(w.job.wake.next_at, Some(900));
    let kinds: [fn(u64) -> Event; 4] = [
        |run| Event::QuotaHit { run },
        |run| Event::Lost { run },
        |run| Event::Failed {
            run,
            reason: "x".to_string(),
        },
        |_| Event::Halt,
    ];
    for kind in kinds {
        if w.job.wake.run.is_none() {
            woke(&mut w, &[WakeWhy::Due { at: 900 }]);
        }
        let ev = kind(looking(&w));
        w.ok(ev.clone());
        assert_eq!(w.job.wake.next_at, Some(900), "{ev:?}");
    }
    let run = woke(&mut w, &[WakeWhy::Due { at: 900 }]);
    w.ok(done_next(run, 950));
    assert_eq!(w.job.wake.next_at, Some(950));
    let run = woke(&mut w, &[ended(22)]);
    w.ok(done(run, &[21, 22]));
    assert_eq!(w.job.wake.next_at, None, "沒重寫就取消");
}

/// 為了同一個排的時間再試，次數接著數；換了時間才是新的事。
#[test]
fn wake_next_time_is_news_only_once() {
    let mut w = lead();
    let due = |at| [WakeWhy::Due { at }];
    for n in 1..=2 {
        let run = woke(&mut w, &due(900));
        let reason = "x".to_string();
        w.ok(Event::Failed { run, reason });
        assert_eq!(w.job.wake.fails, n);
    }
    assert!(!w.job.wake.has_news(&due(900)));
    assert!(w.job.wake.has_news(&due(901)));
}

/// 撞額度、工人不見：同一次叫醒換編號接著看。
#[test]
fn wake_goes_on_as_the_same_one_after_quota_or_a_lost_worker() {
    let mut w = lead();
    let first = woke(&mut w, &[ended(21)]);
    let why = w.job.wake.why.clone();
    let d = w.ok(Event::QuotaHit { run: first });
    let second = looking(&w);
    assert_ne!(second, first);
    let (step, entry) = (0, 2);
    assert_eq!(
        d.effects,
        [Effect::Run {
            step,
            run: second,
            entry
        }]
    );
    assert_eq!((w.job.wake.fails, &w.job.wake.why), (0, &why));
    assert!(matches!(
        w.no(Event::Lost { run: first }),
        Refusal::StaleRun { .. }
    ));
    for nth in 1..=MAX_LOST {
        let run = looking(&w);
        let d = w.ok(Event::Lost { run });
        assert_eq!(w.job.lost.get(&0), Some(&nth));
        assert!(matches!(&d.effects[..], [Effect::Run { entry: 2, .. }]));
    }
    let run = looking(&w);
    let d = w.ok(Event::Lost { run });
    assert!(d.effects.is_empty(), "工人已經停了，不叫停");
    assert_eq!((w.job.wake.run, w.job.wake.fails), (None, 1));
    assert!(w.job.lost.is_empty(), "算沒看成之後不見次數歸零");
}

/// 移出本週、放棄、核准：正在看的那個被叫停，晚到的結果不收。
#[test]
fn wake_is_stopped_when_the_lead_moves_on() {
    let own = lead().run();
    let cases = [
        (Event::Halt, vec![]),
        (Event::Cancel, vec![Effect::Stop { step: 0, run: own }]),
        (Event::Approve { run: own }, vec![]),
    ];
    for (ev, mut stops) in cases {
        let mut w = lead();
        let status = w.job.status.clone();
        let run = woke(&mut w, &[ended(21)]);
        let d = w.ok(ev.clone());
        stops.push(Effect::Stop { step: 0, run });
        assert_eq!(d.effects, stops, "{ev:?}");
        assert_eq!(w.job.wake.run, None);
        if ev == Event::Halt {
            assert_eq!(w.job.status, status, "移出本週不動狀態");
            assert_eq!(w.no(Event::Halt), Refusal::NotNow, "沒有在看就沒有要停的");
        }
        w.no(done(run, &[21]));
    }
}

/// 亂序、重複、過期的一大串：正在看的最多一次；換掉或清掉編號時，要做的事剛好對得上；帶那個編號的事不動狀態。
#[test]
fn wake_rules_hold_over_shuffled_events() {
    let mut x = 1u64;
    let mut below = |n: u64| {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (x >> 33) % n
    };
    let (mut woken, mut stale) = (0, 0);
    for _ in 0..2_000 {
        let mut w = lead();
        for _ in 0..40 {
            let old = w.job.clone();
            let run = match below(4) {
                0 => old.last_run.saturating_sub(below(3)),
                _ => old.wake.run.unwrap_or(old.last_run),
            };
            let reason = "x".to_string();
            let ev = match below(20) {
                0..=6 => Event::Wake {
                    why: vec![match below(3) {
                        0 => ended(below(4) as i64),
                        1 => WakeWhy::Due {
                            at: below(3) as i64,
                        },
                        _ => stuck(below(4) as i64, below(3)),
                    }],
                },
                7 => done_next(run, below(3) as i64),
                8 | 9 => done(run, &[below(4) as i64]),
                10 | 11 => Event::Failed { run, reason },
                12 => Event::Broken { run, reason },
                13 | 14 => Event::QuotaHit { run },
                15 | 16 => Event::Lost { run },
                17 => Event::Asked { run, count: 1 },
                18 => Event::Halt,
                _ if below(8) == 0 => Event::Cancel,
                _ => Event::Approve { run },
            };
            let Ok(d) = w.send(&ev) else {
                stale += 1;
                assert_eq!(w.job, old);
                continue;
            };
            if !matches!(old.status, Status::WaitingChildren { .. }) {
                break;
            }
            if !matches!(ev, Event::WakeDone { .. }) {
                assert_eq!(w.job.wake.next_at, old.wake.next_at, "{ev:?} 動了排的時間");
            }
            let was = old.wake.run;
            let now = w.job.wake.run;
            let (mut runs, mut stops) = (vec![], vec![]);
            for e in &d.effects {
                match e {
                    Effect::Run { run, .. } => runs.push(*run),
                    Effect::Stop { run, .. } if Some(*run) != old.status.run() => stops.push(*run),
                    _ => {}
                }
            }
            let fresh: Vec<u64> = now.filter(|_| now != was).into_iter().collect();
            assert_eq!(runs, fresh, "{ev:?}");
            woken += runs.len();
            let ended_itself = matches!(
                ev,
                Event::WakeDone { .. } | Event::Lost { .. } | Event::QuotaHit { .. }
            );
            let gone: Vec<u64> =
                (was.filter(|_| now != was && !ended_itself).into_iter()).collect();
            assert_eq!(stops, gone, "{ev:?}");
            if was.is_some() && ev.run() == was {
                assert_eq!(w.job.status, old.status, "{ev:?} 動了狀態");
            }
        }
    }
    assert!(woken > 2_000 && stale > 2_000, "{woken} {stale}");
}

/// 停下的原因帶種類時只看種類，字換掉、字寫成另一種都不影響；舊紀錄沒有種類，照原本那兩句開頭認。
#[test]
fn merge_doubt_reads_the_kind_and_old_records_by_their_words() {
    use MergeDoubt::{NotMerged, Unseen};
    let not_merged = "GitHub 上還沒合併：PR 還開著";
    let unseen = "問不到 GitHub 合併了沒：沒登入";
    for (reason, doubt, want) in [
        ("字換過了", Some(NotMerged), Some(NotMerged)),
        ("字換過了", Some(Unseen), Some(Unseen)),
        (unseen, Some(NotMerged), Some(NotMerged)),
        (not_merged, Some(Unseen), Some(Unseen)),
        (not_merged, None, Some(NotMerged)),
        (unseen, None, Some(Unseen)),
        ("逾時", None, None),
        // 舊紀錄只認開頭：別的原因裡剛好提到這句的不算。
        ("先查過：GitHub 上還沒合併", None, None),
    ] {
        let why = Why::Broken {
            reason: reason.to_string(),
            doubt,
        };
        let status = Status::WaitingYou {
            step: 0,
            run: 1,
            why,
        };
        assert_eq!(merge_doubt(&status), want, "{reason} {doubt:?}");
    }
    // 不是停在沒做完的，字一樣也不算。
    let failed = Status::WaitingYou {
        step: 0,
        run: 1,
        why: Why::Failed {
            reason: not_merged.to_string(),
        },
    };
    assert_eq!(merge_doubt(&failed), None);
}
