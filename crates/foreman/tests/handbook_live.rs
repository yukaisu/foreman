//! 派工那一刻從手冊讀「怎樣算做好」：題目裡是手冊現在的全文；手冊改了，下一次派工就是新的；讀不到不起 AI、寫得出原因，
//! 修好自己接著做。
//!
//! 邊界：資料檔、凍結、巡查、派工單、題目都是正式的（`flow_common`）；手冊是寫在暫存資料夾的假手冊，AI 是測試的函式。
//! 保護不到：真的手冊有沒有題目要的那幾段（GitHub 上沒有手冊）；正式開場時讀的是不是那個資料夾（`cli_run_claude.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;

use flow_common::{Answer, Flow, brief, flow_with};
use foreman::store::{JobId, MarkAct};
use foreman::worker::message::{Order, read_order, run_dir};
use foreman::worker::run::prompt_text;
use serde_json::json;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use store_common::{NOW, temp_dir};

/// 兩格 AI 用同一份題目。
const TWO: &str = "format = 18\nname = \"t\"\ntitle = \"t\"\n\
    [[step]]\nid = \"one\"\nkind = \"ai\"\nprompt = \"p.md\"\n\
    [[step]]\nid = \"two\"\nkind = \"ai\"\nprompt = \"p.md\"\n";
/// 統籌：底下有事就叫 AI 起來看。
const LEAD: &str = "format = 18\nname = \"lead-demo\"\ntitle = \"統籌\"\n\
    [[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\nprompt = \"p.md\"\n";
const PROMPT: &str = "# 題目\n<!-- 手冊 review/code -->\n## 交什麼\n";

type Orders = Rc<RefCell<Vec<Order>>>;

/// 手冊裡圈起來的一段。
fn fenced(id: &str, body: &str) -> String {
    format!("<!-- 標準開始 {id}｜給人看的名字 -->\n{body}\n<!-- 標準結束 {id} -->\n")
}

fn write(at: &Path, text: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

/// 一份好的假手冊。放的檔跟真的一樣：有的在 `SKILL.md`，有的在 `references/`。
fn good(skills: &Path) {
    let asking = fenced("clarify/unsure", "不確定的訊號") + &fenced("clarify/ask", "問之前先查");
    write(&skills.join("clarify/SKILL.md"), &asking);
    write(
        &skills.join("review/references/code.md"),
        &fenced("review/code", "舊的標準"),
    );
}

/// 起一份流程，`skills` 是手冊資料夾；每次起 AI 的派工單都留著，`then` 在 AI 做完那一刻跑。
fn rig(name: &str, skills: Option<PathBuf>, then: impl Fn() + 'static) -> (Flow, Orders) {
    let orders = Orders::default();
    let keep = orders.clone();
    let ai = move |o: &Order| {
        keep.borrow_mut().push(o.clone());
        then();
        let texts = json!([{"kind": "handoff", "body": "看過了"}]);
        Answer::passed(if o.lead.is_some() {
            json!({ "texts": texts })
        } else {
            json!({})
        })
    };
    let f = flow_with(name, ai, |c| c.handbook = skills);
    (f, orders)
}

fn open(f: &Flow, table: &str) -> JobId {
    f.open(table, &|_| Ok(PROMPT.to_string()), &[], brief("", "", ""))
}

#[test]
fn each_order_carries_the_handbook_as_it_is_at_that_moment() {
    let skills = temp_dir("handbook-live").join("skills");
    good(&skills);
    let file = skills.join("review/references/code.md");
    // 第一格一做完，手冊就改了。
    let change = move || write(&file, &fenced("review/code", "新的標準"));
    let (mut f, orders) = rig("handbook-live", Some(skills), change);
    let job = open(&f, TWO);
    f.until_it_stops(job);
    let orders = orders.borrow();
    let prompts: Vec<&str> = orders.iter().map(|o| o.prompt.as_str()).collect();
    assert_eq!(
        prompts,
        [
            "# 題目\n舊的標準\n## 交什麼\n",
            "# 題目\n新的標準\n## 交什麼\n"
        ]
    );
    // AI 看到的整份題目：「什麼時候該問」那兩段也在、一個記號都沒有。
    for o in orders.iter() {
        let text = prompt_text(o);
        for want in ["不確定的訊號", "問之前先查", "### 在這裡怎麼交題目"] {
            assert!(text.contains(want), "少了「{want}」：\n{text}");
        }
        assert!(!text.contains("<!--"), "{text}");
    }
    // 事後查得到那次照的是哪一版：第一次的派工單還是舊的。
    let first = read_order(&run_dir(&f.root.join("runs"), job, orders[0].run));
    let first = first.unwrap().unwrap();
    assert_eq!(first.prompt, prompts[0]);
    assert_eq!(first.asking, orders[0].asking);
}

/// 讀不到的每一種：不起 AI、原因寫得出資料夾與哪一段；修好後下一輪自己起，不用按。
/// 拿掉 `watch.rs` 的 `handbook_check`，這支會紅。
#[test]
fn an_unreadable_section_holds_the_ai_until_it_is_fixed() {
    let one = |id: &str| fenced(id, "字");
    type Break = Box<dyn Fn(&Path)>;
    // （檔, 那段的代號, 其他要留著的）：題目自己的那段、每個准問的格子都要的那段。
    for (file, id, other, code, halts) in [
        (
            "review/references/code.md",
            "review/code",
            String::new(),
            "bad_handbook_part",
            false,
        ),
        (
            "clarify/SKILL.md",
            "clarify/ask",
            one("clarify/unsure"),
            "bad_handbook",
            true,
        ),
    ] {
        let put = |text: String| -> Break {
            let text = other.clone() + &text;
            Box::new(move |skills| write(&skills.join(file), &text))
        };
        let start = format!("<!-- 標準開始 {id} -->\n");
        let folder = id.split('/').next().unwrap();
        let breaks: [(&str, Break); 6] = [
            (
                "讀不到",
                Box::new(move |skills| {
                    std::fs::remove_dir_all(skills.join(folder)).unwrap();
                }),
            ),
            ("找不到", put(String::new())),
            ("出現 2 次", put(one(id) + &one(id))),
            ("後面沒有「標準結束", put(format!("{start}寫到一半"))),
            ("是空的", put(fenced(id, "\n"))),
            (
                "不是 UTF-8",
                Box::new(move |skills| std::fs::write(skills.join(file), [0xff, 0xfe]).unwrap()),
            ),
        ];
        for (n, (said, broken)) in breaks.iter().enumerate() {
            let name = format!("handbook-bad-{folder}-{n}");
            let skills = temp_dir(&name).join("skills");
            good(&skills);
            broken(&skills);
            let (mut f, orders) = rig(&name, Some(skills.clone()), || {});
            let job = open(&f, TWO);
            let gate = f.gate();
            for _ in 0..2 {
                assert_eq!(f.tick_errors(1_000), Vec::<String>::new(), "{said}");
            }
            assert!(orders.borrow().is_empty(), "{said}：讀不到還起了 AI");
            let b = gate.blocked(job).expect("要寫得出為什麼沒起");
            assert_eq!(b.why.code(), code, "{said}");
            let at = skills.join(folder).display().to_string();
            // 整個資料夾、整個檔都讀不到時，寫的是裡面第一段要用的。
            let section = if n == 0 || n == 5 {
                format!("「{folder}/")
            } else {
                format!("「{id}」")
            };
            for want in [*said, section.as_str(), at.as_str(), "修好就自己接著做"] {
                assert!(b.raw.contains(want), "少了「{want}」：{}", b.raw);
            }
            assert_eq!(gate.ai_halted(), Some(halts), "{said}");
            good(&skills);
            f.tick_after(1_000);
            assert_eq!(orders.borrow().len(), 1, "{said}：修好了沒有自己起");
            assert!(gate.blocked(job).is_none());
        }
    }
}

/// 兩邊都壞時報影響大的那一個：只報題目自己那段的話，不會有人收到「AI 停著」的通知。
#[test]
fn when_both_are_broken_the_one_that_stops_every_ai_is_reported() {
    let skills = temp_dir("handbook-both").join("skills");
    let (mut f, _) = rig("handbook-both", Some(skills), || {});
    let job = open(&f, TWO);
    f.tick_after(1_000);
    let b = f.gate().blocked(job).unwrap();
    assert_eq!(b.why.code(), "bad_handbook");
}

/// 叫醒統籌 AI 那格走同一關、題目一樣換好；它固定不准問，所以「什麼時候該問」那兩段壞了照跑。
#[test]
fn waking_the_lead_uses_the_handbook_but_not_the_asking_part() {
    let skills = temp_dir("handbook-lead").join("skills");
    good(&skills);
    std::fs::remove_dir_all(skills.join("clarify")).unwrap();
    let file = skills.join("review/references/code.md");
    std::fs::write(&file, "").unwrap();
    let (mut f, orders) = rig("handbook-lead", Some(skills), || {});
    let lead = open(&f, LEAD);
    let gate = f.gate();
    // 有人跟它說話才會叫它起來看。
    let text = "先做匯出".to_string();
    let say = MarkAct::Say {
        job: lead,
        text,
        now: NOW,
    };
    f.h.mark(say).unwrap();
    f.tick_after(1_000);
    f.tick_after(1_000);
    assert!(orders.borrow().is_empty());
    assert_eq!(gate.blocked(lead).unwrap().why.code(), "bad_handbook_part");
    write(&file, &fenced("review/code", "看底下的標準"));
    f.tick_after(1_000);
    let orders = orders.borrow();
    let [order] = &orders[..] else {
        panic!("修好後要自己起一次：{}", orders.len());
    };
    assert!(order.lead.is_some());
    assert_eq!(order.prompt, "# 題目\n看底下的標準\n## 交什麼\n");
    assert_eq!(order.asking, None);
}

/// 沒給手冊的（假 AI、升版檢查）：不讀、照常起，記號原樣留在派工單。
#[test]
fn without_a_handbook_nothing_is_read_and_the_ai_starts() {
    let (mut f, orders) = rig("handbook-none", None, || {});
    let job = open(&f, TWO);
    f.tick_after(1_000);
    assert!(f.gate().blocked(job).is_none());
    assert_eq!(orders.borrow()[0].prompt, PROMPT);
}
