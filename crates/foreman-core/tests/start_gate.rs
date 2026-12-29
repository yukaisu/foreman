//! 按過開始的工作能不能真的開始（`start::gate`）：要等的各自怎樣、最早時間、現在幾點，逐條比答案。
//!
//! 邊界：只給輸入、比回答，不碰資料檔與巡查（那兩層在 `crates/foreman/tests/store_start.rs`、
//! `engine_start.rs`）。答案照規則手寫，不呼叫程式算。
//! 保護不到：要等的那件狀態怎麼從資料檔讀成 `Waited`（只驗 `from_kind` 的轉法）。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::start::{Gate, Waited, gate};

const NOW: i64 = 1_796_774_400_000;

#[test]
fn each_rule_gives_its_answer() {
    use Waited::{Cancelled as C, Done as D, NotYet as N};
    // （要等的, 最早時間, 答案, 說明）
    #[rustfmt::skip]
    let rows: [(&[Waited], Option<i64>, Gate, &str); 14] = [
        (&[],        None,          Gate::Go,   "什麼都不等"),
        (&[D],       None,          Gate::Go,   "等的做完了"),
        (&[D, D],    None,          Gate::Go,   "兩件都做完了"),
        (&[N],       None,          Gate::Wait, "等的還沒做完"),
        (&[D, N],    None,          Gate::Wait, "有一件還沒做完"),
        (&[],        Some(NOW),     Gate::Go,   "最早時間剛好是現在"),
        (&[],        Some(NOW - 1), Gate::Go,   "最早時間過了一毫秒"),
        (&[],        Some(NOW + 1), Gate::Wait, "最早時間差一毫秒"),
        (&[D],       Some(NOW + 1), Gate::Wait, "做完了但時間沒到"),
        (&[N],       Some(NOW - 1), Gate::Wait, "時間到了但還沒做完"),
        (&[C],       None,          Gate::Cancelled { count: 1 }, "等的被取消"),
        (&[C, N],    Some(NOW + 1), Gate::Cancelled { count: 1 }, "被取消優先於還在等的與時間"),
        (&[C, D, C], None,          Gate::Cancelled { count: 2 }, "兩件被取消"),
        (&[D, C],    Some(NOW - 1), Gate::Cancelled { count: 1 }, "其他都好了也照樣停下"),
    ];
    for (waits, not_before, want, why) in rows {
        assert_eq!(gate(waits, not_before, NOW), want, "{why}");
    }
}

#[test]
fn from_kind_reads_the_status_code() {
    assert_eq!(Waited::from_kind(Some("done")), Waited::Done);
    assert_eq!(Waited::from_kind(Some("cancelled")), Waited::Cancelled);
    for other in ["pending", "running", "waiting_you", "halted", "ready", "怪"] {
        assert_eq!(Waited::from_kind(Some(other)), Waited::NotYet, "{other}");
    }
    assert_eq!(
        Waited::from_kind(None),
        Waited::NotYet,
        "讀不出來算還沒結束"
    );
}
