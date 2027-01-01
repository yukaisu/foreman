//! 完成條件的走法：交、鎖、逐條判、人改，每條規則一列劇本。
//!
//! 邊界：表是寫在這裡的格式 3 假表（用 `table::parse` 讀，不查提示詞檔）；「發生的事」全由測試手送，
//! AI 交的條件與逐條結果直接放進 `Event::Passed.report`（工人怎麼從 AI 的結果檔讀出來、抄錯怎麼補正在
//! `crates/foreman/tests/worker_criteria.rs`）。比對歷史的種類與狀態，原因只比關鍵字。
//! 保護不到：誰能送「改條件」（只准人，資料檔那層擋，`crates/foreman/tests/job_criteria.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::criteria::{ByChecks, Check, Judged, Report, Verdict};
use foreman_core::decide::{
    Event, Job, Note, Refusal, Status, Why, decide, new_job, shown_criteria,
};
use foreman_core::table::{Table, Value, parse};
use std::collections::BTreeMap;

const PLAN: &str =
    "[[step]]\nid = \"plan\"\nkind = \"ai\"\nprompt = \"plan.md\"\ngives_criteria = true\n";
const LOCK: &str = "[[step]]\nid = \"ok\"\nkind = \"gate\"\ntitle = \"核准計畫\"\nreject_to = \"plan\"\nlocks_criteria = true\n";
const CODE: &str = "[[step]]\nid = \"code\"\nkind = \"ai\"\nprompt = \"code.md\"\n";
const REVIEW: &str = "[[step]]\nid = \"review\"\nkind = \"ai\"\nprompt = \"review.md\"\nchecks_criteria = true\non_fail = { back_to = \"code\", max = 2 }\n";
const DONE: &str = "[[step]]\nid = \"done\"\nkind = \"gate\"\ntitle = \"合併\"\n";

fn table(body: &str) -> Table {
    let text = format!(
        "format = 3\nname = \"t\"\ntitle = \"示範\"\n[facts.low]\ntype = \"bool\"\ngiven = true\n{body}"
    );
    parse(&text).unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}\n{text}"))
}

/// 計畫 → 核准鎖 → 寫程式 → 審查逐條判 → 合併。
fn full() -> Table {
    table(&format!("{PLAN}{LOCK}{CODE}{REVIEW}{DONE}"))
}

fn two() -> Vec<String> {
    vec!["甲做到了".to_string(), "乙也做到了".to_string()]
}

struct W {
    t: Table,
    job: Job,
    /// 最近一次收下時記的歷史。
    notes: Vec<Note>,
    /// 從開工作到現在記的每一筆。
    all: Vec<Note>,
}

impl W {
    fn new(t: Table) -> W {
        W::given(t, false)
    }
    fn given(t: Table, low: bool) -> W {
        let job = new_job(&t, BTreeMap::from([("low".to_string(), Value::Bool(low))])).unwrap();
        W {
            t,
            job,
            notes: Vec::new(),
            all: Vec::new(),
        }
    }
    fn send(&mut self, ev: Event) -> Result<(), Refusal> {
        let d = decide(&self.t, &self.job, &ev)?;
        self.job = d.job;
        self.all.extend(d.notes.iter().cloned());
        self.notes = d.notes;
        Ok(())
    }
    fn ok(&mut self, ev: Event) {
        let status = self.job.status.clone();
        self.send(ev.clone())
            .unwrap_or_else(|r| panic!("{ev:?} 被拒絕：{r:?}，當時 {status:?}"));
    }
    fn run(&self) -> u64 {
        self.job.status.run().expect("沒有編號")
    }
    fn at(&self) -> &str {
        let s = match &self.job.status {
            Status::Ready { step }
            | Status::Running { step, .. }
            | Status::WaitingYou { step, .. } => *step,
            other => panic!("{other:?} 不在任何一格"),
        };
        &self.t.steps[s].id
    }
    /// 一直走下一格，直到停在 `id`（在跑或等你）。
    fn go(&mut self, id: &str) {
        for _ in 0..20 {
            if let Status::Ready { .. } = self.job.status {
                self.ok(Event::Next);
            }
            if !matches!(self.job.status, Status::Ready { .. }) {
                assert_eq!(self.at(), id, "停在別格：{:?}", self.job.status);
                return;
            }
        }
        panic!("走不到 {id}");
    }
    fn pass(&mut self, report: Report) {
        let run = self.run();
        self.ok(Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report,
        });
    }
    fn give(&mut self, items: Vec<String>) {
        self.pass(Report {
            criteria: Some(items),
            judged: None,
        });
    }
    fn judge(&mut self, version: u32, verdicts: &[Verdict]) {
        self.pass(judged(version, verdicts));
    }
    fn approve(&mut self) {
        let run = self.run();
        self.ok(Event::Approve { run });
    }
    fn reject(&mut self, note: &str) {
        let run = self.run();
        let note = note.to_string();
        self.ok(Event::Reject { run, note });
    }
    fn set(&mut self, items: Vec<String>, why: &str) -> Result<(), Refusal> {
        self.send(Event::SetCriteria {
            items,
            why: why.to_string(),
        })
    }
    /// 走到審查那格在跑，條件鎖成 `two()` 第 1 版。
    fn to_review() -> W {
        let mut w = W::new(full());
        w.ok(Event::Start);
        w.go("plan");
        w.give(two());
        w.go("ok");
        w.approve();
        w.go("code");
        w.pass(Report::default());
        w.go("review");
        w
    }
    fn why(&self) -> &Why {
        match &self.job.status {
            Status::WaitingYou { why, .. } => why,
            other => panic!("沒在等你：{other:?}"),
        }
    }
    fn broken_reason(&self) -> String {
        match self.why() {
            Why::Broken { reason, .. } => reason.clone(),
            other => panic!("不是沒做完：{other:?}"),
        }
    }
}

fn judged(version: u32, verdicts: &[Verdict]) -> Report {
    let checks = verdicts
        .iter()
        .enumerate()
        .map(|(k, v)| Check {
            verdict: *v,
            evidence: format!("證據{}", k + 1),
            by_checks: None,
        })
        .collect();
    Report {
        criteria: None,
        judged: Some(Judged { version, checks }),
    }
}

fn locked(w: &W) -> Option<(u32, Vec<String>)> {
    w.job
        .criteria
        .locked
        .as_ref()
        .map(|l| (l.version, l.items.clone()))
}

// ───────────── 規則 1：交條件的格子交的東西 ─────────────

#[test]
fn giving_step_must_give_a_proper_list() {
    let long = "字".repeat(501);
    let cases: Vec<(&str, Report, &str)> = vec![
        ("沒交", Report::default(), "該交完成條件卻沒交"),
        (
            "空的",
            Report {
                criteria: Some(vec![]),
                judged: None,
            },
            "請至少輸入一項",
        ),
        (
            "只有空白",
            Report {
                criteria: Some(vec!["好".into(), " \u{3000}".into()]),
                judged: None,
            },
            "第 2 項完成條件為空白",
        ),
        (
            "超過 20 條",
            Report {
                criteria: Some((0..21).map(|n| n.to_string()).collect()),
                judged: None,
            },
            "最多 20 項",
        ),
        (
            "一條超過 500 字",
            Report {
                criteria: Some(vec![long]),
                judged: None,
            },
            "最多 500 個字",
        ),
    ];
    for (what, report, words) in cases {
        let mut w = W::new(full());
        w.ok(Event::Start);
        w.go("plan");
        w.pass(report);
        let reason = w.broken_reason();
        assert!(reason.contains(words), "{what}：{reason}");
        assert!(w.job.criteria.draft.is_none(), "{what}：沒做完還記了草稿");
    }
    let newline = Report {
        criteria: Some(vec!["第一行\n第二行".into()]),
        judged: None,
    };
    let mut w = W::new(full());
    w.ok(Event::Start);
    w.go("plan");
    w.pass(newline);
    assert!(w.broken_reason().contains("第 1 項完成條件含有換行"));
    // 剛好 20 條、每條 500 字（頭尾空白不算進字數）：收。
    let mut w = W::new(full());
    w.ok(Event::Start);
    w.go("plan");
    w.give(
        (0..20)
            .map(|_| format!("  {}  \n", "字".repeat(500)))
            .collect(),
    );
    assert_eq!(w.job.status, Status::Ready { step: 1 });
}

/// 完成條件裡像提交編號的字：真的工作交過的寫法抓得到；日期、短色碼、檔名、工作編號不誤抓。
#[test]
fn commit_ids_are_spotted_in_a_criterion() {
    let long = "0123456789abcdef0123456789abcdef01234567";
    let cases: &[(&str, &[&str])] = &[
        ("跑 `git diff --stat db023ab`，只列出三個檔。", &["db023ab"]),
        ("跟開工前的版本442b2a8比", &["442b2a8"]),
        (
            "`git show 442b2a8:scripts/check.sh`、`4cc6d57..HEAD`",
            &["442b2a8", "4cc6d57"],
        ),
        (long, &[long]),
        (
            "這件工作的改動只有 `README.md` 一個檔，加 1 行、刪 0 行。",
            &[],
        ),
        ("2026-12-25 的紀錄檔 20261225 有 1234567 筆", &[]),
        ("按鈕底色是 #1a2b3c，標題是 feedback、deadbeef", &[]),
        ("`docs/through-1225u.md` 內容是「做到好驗收丙 1225u」", &[]),
        ("sha256 是 0123456789abcdef0123456789abcdef012345678", &[]),
    ];
    for (item, want) in cases {
        assert_eq!(foreman_core::criteria::commit_ids(item), *want, "{item}");
    }
}

#[test]
fn other_steps_giving_or_judging_is_a_mismatch() {
    // 走法這一層：不是交條件的格子交了條件、不是判的格子交了逐條結果，都算沒做完
    // （工人只轉派工單要求的欄位，多交的不會走到這裡）。
    let mut w = W::new(full());
    w.ok(Event::Start);
    w.go("plan");
    w.give(two());
    w.go("ok");
    w.approve();
    w.go("code");
    w.give(two());
    assert!(w.broken_reason().contains("不是交條件的格子"));
    let mut w = W::new(full());
    w.ok(Event::Start);
    w.go("plan");
    w.give(two());
    w.go("ok");
    w.approve();
    w.go("code");
    w.judge(1, &[Verdict::Met, Verdict::Met]);
    assert!(w.broken_reason().contains("不是逐條判的格子"));
}

// ───────────── 規則 2、3：草稿與鎖 ─────────────

#[test]
fn approving_the_lock_gate_locks_version_one() {
    let mut w = W::new(full());
    w.ok(Event::Start);
    w.go("plan");
    w.give(vec!["  甲做到了\n".into(), "乙也做到了".into()]);
    assert!(w.notes.iter().any(|n| matches!(
        n,
        Note::CriteriaGiven {
            count: 2,
            after_lock: false,
            ..
        }
    )));
    // 存的是拿掉頭尾空白的。
    assert_eq!(w.job.criteria.draft, Some(two()));
    assert_eq!(locked(&w), None, "還沒核准就鎖了");
    w.go("ok");
    w.approve();
    assert_eq!(locked(&w), Some((1, two())));
    assert_eq!(w.job.criteria.draft, None, "鎖了草稿還留著");
    assert!(w.notes.iter().any(|n| matches!(
        n,
        Note::CriteriaLocked {
            version: 1,
            approved: true,
            ..
        }
    )));
}

#[test]
fn skipping_the_lock_gate_still_locks() {
    let lock_when = format!("{LOCK}when = [{{ fact = \"low\", op = \"eq\", value = false }}]\n");
    let mut w = W::given(table(&format!("{PLAN}{lock_when}{CODE}")), true);
    w.ok(Event::Start);
    w.go("plan");
    w.give(two());
    w.go("code");
    assert_eq!(locked(&w), Some((1, two())));
    let all = &w.all;
    assert!(
        all.iter().any(|n| matches!(
            n,
            Note::CriteriaLocked {
                approved: false,
                ..
            }
        )),
        "{all:?}"
    );
}

#[test]
fn lock_gate_without_a_draft_moves_on() {
    // 交條件的格子被跳過：沒有草稿可鎖，記一筆、照常往下。
    let plan_when = format!("{PLAN}when = [{{ fact = \"low\", op = \"eq\", value = false }}]\n");
    let mut w = W::given(table(&format!("{plan_when}{LOCK}{CODE}")), true);
    w.ok(Event::Start);
    w.go("ok");
    w.approve();
    assert!(
        w.notes
            .iter()
            .any(|n| matches!(n, Note::NoCriteria { step: 1 }))
    );
    assert_eq!(locked(&w), None);
    assert_eq!(w.at(), "code");
}

/// 計畫（交條件）→ 核准鎖 → 寫程式 → 最後看（退回計畫）。核准過第 1 版（`two()`）後退回重寫，交 `new`；
/// `low` 是真時核准那關平常會跳過。
fn written_again(low: bool, new: Vec<String>) -> W {
    let last =
        "[[step]]\nid = \"last\"\nkind = \"gate\"\ntitle = \"最後看\"\nreject_to = \"plan\"\n";
    let when = "when = [{ fact = \"low\", op = \"eq\", value = false }]\n";
    let mut w = W::given(table(&format!("{PLAN}{LOCK}{when}{CODE}{last}")), low);
    w.ok(Event::Start);
    w.go("plan");
    w.give(two());
    if !low {
        w.go("ok");
        w.approve();
    }
    w.go("code");
    w.pass(Report::default());
    w.go("last");
    w.reject("整個重想");
    w.go("plan");
    w.give(new);
    w
}

fn one(s: &str) -> Vec<String> {
    vec![s.to_string()]
}

/// 鎖住之後計畫重寫、交了不同的條件：走回那一關一定停（平常會跳過的也停），核准才換成下一版，退回就照舊。
#[test]
fn different_criteria_after_the_lock_need_you_and_make_a_new_version() {
    for low in [false, true] {
        let mut w = written_again(low, one("放寬了"));
        assert!(w.notes.iter().any(|n| matches!(
            n,
            Note::CriteriaGiven {
                after_lock: true,
                ..
            }
        )));
        w.go("ok");
        assert_eq!(*w.why(), Why::Gate, "low={low}");
        assert_eq!(locked(&w), Some((1, two())), "還沒核准就換了");
        let mut back = W {
            t: w.t.clone(),
            job: w.job.clone(),
            notes: Vec::new(),
            all: Vec::new(),
        };
        back.reject("不要放寬");
        assert_eq!(locked(&back), Some((1, two())), "退回也換了");
        w.approve();
        assert_eq!(locked(&w), Some((2, one("放寬了"))));
        assert_eq!(w.job.criteria.draft, None);
        assert!(w.notes.iter().any(|n| matches!(
            n,
            Note::CriteriaLocked { version: 2, approved: true, items, .. } if *items == one("放寬了")
        )));
        w.go("code");
    }
}

/// 重寫後條件一樣、只換順序、同一條寫兩次：都不算變，平常會跳過的照跳過、版號不動、草稿不留。
#[test]
fn the_same_criteria_after_the_lock_change_nothing() {
    let turned: Vec<String> = two().into_iter().rev().collect();
    let twice: Vec<String> = two().into_iter().chain(two()).collect();
    for new in [two(), turned, twice] {
        let mut w = written_again(true, new.clone());
        w.go("code");
        assert_eq!(locked(&w), Some((1, two())), "{new:?}");
        assert_eq!(w.job.criteria.draft, None);
        let mut w = written_again(false, new);
        w.go("ok");
        w.approve();
        assert_eq!(locked(&w), Some((1, two())));
    }
}

/// 使用者在卡片上改的，核准後就是他改的那份：重寫後條件沒變時改的是鎖住的那版；
/// 變了的先改回原樣、再改一次也一樣（`keep_draft` 不留舊草稿，拿掉它這支會紅）。
#[test]
fn what_you_edit_on_the_card_is_what_gets_locked() {
    let mut w = written_again(false, two());
    w.go("ok");
    w.set(one("我的"), "改").unwrap();
    w.approve();
    assert_eq!(locked(&w), Some((2, one("我的"))));

    let mut w = written_again(false, one("放寬了"));
    w.go("ok");
    w.set(two(), "改回").unwrap();
    assert_eq!(locked(&w), Some((1, two())));
    w.set(one("我的"), "再改").unwrap();
    w.approve();
    assert_eq!(locked(&w), Some((2, one("我的"))));
}

/// 這條規則之前留下的草稿跟鎖住的一樣：核准時只清掉，不多一版。
#[test]
fn an_old_draft_equal_to_the_lock_is_only_cleared() {
    let mut w = written_again(false, two());
    w.go("ok");
    w.job.criteria.draft = Some(two());
    w.approve();
    assert_eq!(locked(&w), Some((1, two())));
    assert_eq!(w.job.criteria.draft, None);
}

/// 給人看哪一份：只有停在會換掉條件的那一關才給新的那份，並說得出哪條新、哪條拿掉。
#[test]
fn the_card_shows_the_new_ones_only_where_approving_replaces() {
    let mixed = vec![two().remove(0), "新的".to_string()];
    let mut w = written_again(false, mixed.clone());
    // 草稿交了、還沒走到那一關：看的還是核准過的。
    let c = shown_criteria(Some(&w.t), &w.job).unwrap();
    assert_eq!((c.version, c.items, c.replaces), (1, &two()[..], None));
    assert!(c.gone().is_empty() && c.added().is_empty());
    w.go("ok");
    let c = shown_criteria(Some(&w.t), &w.job).unwrap();
    assert_eq!((c.version, c.items), (0, &mixed[..]));
    assert_eq!(c.replaces.map(|l| l.version), Some(1));
    assert_eq!((c.gone(), c.added()), (vec!["乙也做到了"], vec![1]));
    // 表讀不回來：不猜，照舊給鎖住的。
    assert_eq!(shown_criteria(None, &w.job).unwrap().version, 1);
    w.approve();
    let c = shown_criteria(Some(&w.t), &w.job).unwrap();
    assert_eq!((c.version, c.items, c.replaces), (2, &mixed[..], None));
}

/// 草稿只在停在會鎖條件的關卡時能改：停在前面一個不鎖的關卡（例如看示意圖）改草稿不收，
/// 走到鎖的那一關就收（拿掉 `edit_draft` 那個判斷，第一句會變成收下）。
#[test]
fn the_draft_is_only_edited_at_the_gate_that_locks_it() {
    const LOOK: &str =
        "[[step]]\nid = \"look\"\nkind = \"gate\"\ntitle = \"看示意圖\"\nreject_to = \"plan\"\n";
    let mut w = W::new(table(&format!("{PLAN}{LOOK}{LOCK}{CODE}")));
    w.ok(Event::Start);
    w.go("plan");
    w.give(two());
    w.go("look");
    assert_eq!(w.set(vec!["丙".into()], "改一條"), Err(Refusal::NotNow));
    assert_eq!(w.job.criteria.draft, Some(two()), "不收的時候草稿不能動");
    w.approve();
    w.go("ok");
    w.set(vec!["丙".into()], "改一條").unwrap();
    assert_eq!(w.job.criteria.draft, Some(vec!["丙".to_string()]));
}

#[test]
fn reject_at_the_lock_gate_then_approve_locks_the_rewrite() {
    // 還沒鎖時關卡退回、計畫重寫：鎖的是最後交的那份。
    let mut w = W::new(full());
    w.ok(Event::Start);
    w.go("plan");
    w.give(vec!["第一次".into()]);
    w.go("ok");
    let run = w.run();
    w.ok(Event::Reject {
        run,
        note: "再想想".into(),
    });
    w.go("plan");
    w.give(two());
    w.go("ok");
    w.approve();
    assert_eq!(locked(&w), Some((1, two())));
}

// ───────────── 規則 4、5、9：逐條判 ─────────────

#[test]
fn all_met_passes() {
    let mut w = W::to_review();
    w.judge(1, &[Verdict::Met, Verdict::Met]);
    assert_eq!(w.at(), "done");
    assert!(w.notes.iter().any(|n| matches!(
        n,
        Note::Judged {
            met: 2,
            not_met: 0,
            cant_tell: 0,
            ..
        }
    )));
}

#[test]
fn one_not_met_goes_back_like_a_fail() {
    let mut w = W::to_review();
    w.judge(1, &[Verdict::Met, Verdict::NotMet]);
    assert_eq!(
        w.job.status,
        Status::Ready { step: 2 },
        "沒照 on_fail 退回寫程式"
    );
    let reason = w
        .notes
        .iter()
        .find_map(|n| match n {
            Note::WentBack { reason, .. } => Some(reason.clone()),
            _ => None,
        })
        .expect("沒記退回");
    assert!(
        reason.contains("沒達到 1 條（完成條件第 1 版）"),
        "{reason}"
    );
    assert!(reason.contains("第 2 條「乙也做到了」：證據2"), "{reason}");
}

#[test]
fn not_met_with_cant_tell_still_goes_back() {
    let mut w = W::to_review();
    w.judge(1, &[Verdict::CantTell, Verdict::NotMet]);
    assert_eq!(w.job.status, Status::Ready { step: 2 });
}

#[test]
fn only_cant_tell_stops_for_you_and_retry_goes_back() {
    let mut w = W::to_review();
    w.judge(1, &[Verdict::Met, Verdict::CantTell]);
    let Why::Failed { reason } = w.why().clone() else {
        panic!("不是停在不過：{:?}", w.job.status);
    };
    assert!(
        reason.contains("看不出來 1 條（完成條件第 1 版）"),
        "{reason}"
    );
    assert!(reason.contains("第 2 條「乙也做到了」"), "{reason}");
    assert_eq!(w.at(), "review");
    assert!(w.job.backs.is_empty(), "看不出來不該用掉自動退回的次數");
    // 按再試：照表退回寫程式那格，整輪重跑。
    let run = w.run();
    w.ok(Event::Retry { run });
    assert_eq!(w.job.status, Status::Ready { step: 2 });
}

/// 同一格也交剩下的事（合併後的交接）：沒達到、看不出來都照樣過，判定照記；拿掉那一段的，停在原地沒有出口。
#[test]
fn a_step_that_hands_over_leftovers_passes_whatever_the_verdict() {
    let hand = REVIEW.replace(
        "on_fail = { back_to = \"code\", max = 2 }\n",
        "gives = [\"leftovers\"]\n",
    );
    let wrap = DONE.replace("title", "ask = \"wrap_up\"\ntitle");
    let text = format!(
        "format = 7\nname = \"t\"\ntitle = \"示範\"\n[facts.low]\ntype = \"bool\"\ngiven = true\n{PLAN}{LOCK}{hand}{wrap}"
    );
    for verdict in [Verdict::NotMet, Verdict::CantTell] {
        let mut w = W::new(parse(&text).unwrap());
        w.ok(Event::Start);
        w.go("plan");
        w.give(two());
        w.go("ok");
        w.approve();
        w.go("review");
        w.judge(1, &[Verdict::Met, verdict]);
        assert_eq!(w.at(), "done");
        assert!(
            w.notes
                .iter()
                .any(|n| matches!(n, Note::Judged { met: 1, .. }))
        );
    }
}

#[test]
fn judged_that_does_not_fit_the_lock_is_broken() {
    let cases: Vec<(&str, Report, &str)> = vec![
        ("沒交逐條結果", Report::default(), "卻沒交逐條結果"),
        (
            "版本對不上",
            judged(2, &[Verdict::Met, Verdict::Met]),
            "照完成條件第 2 版判的，現在是第 1 版",
        ),
        (
            "條數對不上",
            judged(1, &[Verdict::Met]),
            "逐條結果有 1 條，完成條件第 1 版有 2 條",
        ),
    ];
    for (what, report, words) in cases {
        let mut w = W::to_review();
        w.pass(report);
        let reason = w.broken_reason();
        assert!(reason.contains(words), "{what}：{reason}");
    }
}

#[test]
fn ai_failing_on_its_own_ignores_judged() {
    // AI 自己說不過：照不過走（這裡退回寫程式），沒有逐條結果可看。
    let mut w = W::to_review();
    let run = w.run();
    w.ok(Event::Failed {
        run,
        reason: "測試紅了".into(),
    });
    assert_eq!(w.job.status, Status::Ready { step: 2 });
    assert!(!w.notes.iter().any(|n| matches!(n, Note::Judged { .. })));
}

#[test]
fn check_step_without_a_lock_passes_as_before() {
    // 計畫格被跳過、沒鎖到東西：審查不用判，交不交逐條結果都照常過。
    let plan_when = format!("{PLAN}when = [{{ fact = \"low\", op = \"eq\", value = false }}]\n");
    for report in [Report::default(), judged(1, &[Verdict::NotMet])] {
        let mut w = W::given(
            table(&format!("{plan_when}{LOCK}{CODE}{REVIEW}{DONE}")),
            true,
        );
        w.ok(Event::Start);
        w.go("ok");
        w.approve();
        w.go("code");
        w.pass(Report::default());
        w.go("review");
        w.pass(report);
        assert_eq!(w.at(), "done");
    }
}

#[test]
fn criteria_changed_while_the_check_runs_makes_it_broken_and_retry_rejudges() {
    let mut w = W::to_review();
    w.set(vec!["甲做到了".into()], "乙不用了").unwrap();
    // 審查那格在條件改之前就開始了，交回的是照第 1 版判的。
    w.judge(1, &[Verdict::Met, Verdict::Met]);
    assert!(w.broken_reason().contains("現在是第 2 版"));
    let run = w.run();
    w.ok(Event::Retry { run });
    assert_eq!(w.at(), "review");
    w.judge(2, &[Verdict::Met]);
    assert_eq!(w.at(), "done");
}

// ───────────── 規則 6：人改條件 ─────────────

#[test]
fn people_change_criteria_with_a_reason_and_both_versions_stay() {
    let mut w = W::to_review();
    let before = w.job.status.clone();
    w.set(
        vec!["甲做到了".into(), " 乙做到了，空白不算 ".into()],
        "乙原本漏寫空白怎麼算",
    )
    .unwrap();
    assert_eq!(w.job.status, before, "改條件動到了狀態");
    assert_eq!(
        locked(&w),
        Some((
            2,
            vec!["甲做到了".to_string(), "乙做到了，空白不算".to_string()]
        ))
    );
    assert_eq!(
        w.notes,
        vec![Note::CriteriaChanged {
            version: 2,
            items: vec!["甲做到了".into(), "乙做到了，空白不算".into()],
            why: "乙原本漏寫空白怎麼算".into(),
        }]
    );
}

#[test]
fn changing_criteria_is_refused_when_it_makes_no_sense() {
    let mut w = W::to_review();
    let bad = |r: Result<(), Refusal>, words: &str| match r {
        Err(Refusal::BadCriteria { detail }) => assert!(detail.contains(words), "{detail}"),
        other => panic!("該不收（{words}）：{other:?}"),
    };
    bad(w.set(vec!["新的".into()], " \u{3000}"), "要附理由");
    bad(w.set(two(), "沒改"), "內容相同");
    bad(
        w.set(vec![" 甲做到了 ".into(), "乙也做到了".into()], "只多空白"),
        "內容相同",
    );
    bad(w.set(vec![], "清空"), "請至少輸入一項");
    bad(
        w.set((0..21).map(|n| n.to_string()).collect(), "太多"),
        "最多 20 項",
    );
    assert_eq!(locked(&w), Some((1, two())), "不收還改了");
    // 還沒鎖：不收，要退回計畫那格改。
    let mut early = W::new(full());
    early.ok(Event::Start);
    early.go("plan");
    early.give(two());
    assert_eq!(early.set(vec!["x".into()], "y"), Err(Refusal::NotNow));
    // 工作結束了：不收。
    let mut end = W::to_review();
    end.judge(1, &[Verdict::Met, Verdict::Met]);
    end.go("done");
    end.approve();
    assert_eq!(end.job.status, Status::Done);
    assert_eq!(end.set(vec!["x".into()], "y"), Err(Refusal::Finished));
}

#[test]
fn locked_criteria_can_be_changed_in_every_unfinished_state() {
    // 等你、在跑、該走下一格都收；狀態不動。
    let mut w = W::new(full());
    w.ok(Event::Start);
    w.go("plan");
    w.give(two());
    w.go("ok");
    w.approve();
    fn probe(w: &mut W, n: &mut u32) {
        *n += 1;
        let before = w.job.status.clone();
        w.set(vec![format!("第 {n} 版")], "換").unwrap();
        assert_eq!(w.job.status, before);
        assert_eq!(locked(w).map(|l| l.0), Some(*n));
    }
    let mut n = 1;
    probe(&mut w, &mut n); // 該走下一格
    w.go("code");
    probe(&mut w, &mut n); // 在跑
    w.ok(Event::Halt);
    probe(&mut w, &mut n); // 被停掉
    w.ok(Event::Start);
    w.pass(Report::default());
    w.go("review");
    w.judge(n, &[Verdict::Met]);
    w.go("done");
    probe(&mut w, &mut n); // 等你：關卡
}

// ───────────── 只差「檢查有沒有過」：由等檢查那格回答 ─────────────

const CI: &str = "[[step]]\nid = \"ci\"\nkind = \"program\"\naction = \"wait-ci\"\non_fail = { back_to = \"code\", max = 2 }\n";

/// 走到審查那格在跑，審查後面接 `after`；條件鎖成 `two()` 第 1 版。
fn review_then(after: &str) -> W {
    let mut w = W::new(table(&format!("{PLAN}{LOCK}{CODE}{REVIEW}{after}")));
    w.ok(Event::Start);
    w.go("plan");
    w.give(two());
    w.go("ok");
    w.approve();
    w.go("code");
    w.pass(Report::default());
    w.go("review");
    w
}

/// 第 `marked` 條（從 0 算）標了只差檢查結果的逐條結果。
fn with_marks(verdicts: &[Verdict], marked: &[usize]) -> Report {
    let mut report = judged(1, verdicts);
    for at in marked {
        report.judged.as_mut().unwrap().checks[*at].by_checks = Some(ByChecks {
            rest: "看了 a.rs:3".to_string(),
            runs: Vec::new(),
        });
    }
    report
}

/// 最近一筆 `Judged` 的（達到, 沒達到, 看不出來, 由程式查的）。
fn counts(w: &W) -> Option<(u32, u32, u32, u32)> {
    w.notes.iter().rev().find_map(|n| match n {
        Note::Judged {
            met,
            not_met,
            cant_tell,
            by_checks,
            ..
        } => Some((*met, *not_met, *cant_tell, *by_checks)),
        _ => None,
    })
}

#[test]
fn only_checks_missing_goes_on_to_the_ci_step() {
    use Verdict::{CantTell, Met};
    for (verdicts, marked, want) in [
        ([Met, CantTell], &[1][..], (1, 0, 1, 1)),
        ([CantTell, CantTell], &[0, 1][..], (0, 0, 2, 2)),
    ] {
        let mut w = review_then(&format!("{CI}{DONE}"));
        w.pass(with_marks(&verdicts, marked));
        assert_eq!(counts(&w), Some(want));
        assert_eq!(w.job.status, Status::Ready { step: 4 }, "沒有往下走");
        w.go("ci");
        assert!(w.job.backs.is_empty());
    }
}

#[test]
fn anything_else_unsure_still_stops() {
    use Verdict::{CantTell, Met, NotMet};
    let ci = format!("{CI}{DONE}");
    let maybe = format!("{CI}when = [{{ fact = \"low\", op = \"eq\", value = false }}]\n{DONE}");
    // 說明、審查後面接的、兩條的判定、標了哪幾條、停下（不然是退回）。
    type Row<'a> = (&'a str, &'a str, [Verdict; 2], &'a [usize], bool);
    let rows: [Row; 5] = [
        (
            "還有別條看不出來又沒標",
            &ci,
            [CantTell, CantTell],
            &[1],
            true,
        ),
        ("一條都沒標", &ci, [Met, CantTell], &[], true),
        ("有一條沒達到", &ci, [NotMet, CantTell], &[1], false),
        ("後面沒有等檢查那格", DONE, [Met, CantTell], &[1], true),
        (
            "那格寫了條件、可能被跳過",
            &maybe,
            [Met, CantTell],
            &[1],
            true,
        ),
    ];
    for (what, after, verdicts, marked, stops) in rows {
        let mut w = review_then(after);
        w.pass(with_marks(&verdicts, marked));
        assert_eq!(counts(&w).unwrap().3, 0, "{what}：記成由程式查");
        if stops {
            assert_eq!(w.at(), "review", "{what}");
            let Why::Failed { reason } = w.why() else {
                panic!("{what}：{:?}", w.why());
            };
            assert!(reason.contains("看不出來"), "{what}：{reason}");
        } else {
            assert_eq!(w.job.status, Status::Ready { step: 2 }, "{what}：沒退回");
        }
    }
}

/// 等檢查那格交回的逐條結果收、記得到歷史；條件在等的時候改過的不記、照過；別的程式格子交了照舊算沒做完。
#[test]
fn the_ci_step_hands_in_the_answer() {
    use Verdict::{CantTell, Met};
    let to_ci = || {
        let mut w = review_then(&format!("{CI}{DONE}"));
        w.pass(with_marks(&[Met, CantTell], &[1]));
        w.go("ci");
        w
    };
    let mut w = to_ci();
    w.pass(with_marks(&[Met, Met], &[1]));
    assert_eq!(counts(&w), Some((2, 0, 0, 0)));
    assert_eq!(w.at(), "done");

    let mut w = to_ci();
    w.pass(Report::default());
    assert_eq!((counts(&w), w.at()), (None, "done"), "沒有要回答的照過");

    let mut w = to_ci();
    w.set(vec!["換過的".to_string(), "乙".to_string()], "改了")
        .unwrap();
    w.pass(with_marks(&[Met, Met], &[1]));
    assert_eq!((counts(&w), w.at()), (None, "done"), "拿新條件配舊的判定");

    let push = CI.replace("wait-ci", "push-branch");
    let mut w = review_then(&format!("{push}{DONE}"));
    w.judge(1, &[Met, Met]);
    w.go("ci");
    w.judge(1, &[Met, Met]);
    assert!(w.broken_reason().contains("不是逐條判的格子"));
}
