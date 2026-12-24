//! 電腦擠不擠怎麼判、擠的時間怎麼累計（`src/load.rs`）。
//!
//! 邊界：判那半用暫存資料夾裡的假檔，另有一支讀這台真的 `/proc/pressure`；累計那半直接叫函式。
//! 時限真的多給在 `engine_start.rs`，控制程式有在量、紀錄印得出來在 `cli_run.rs`。
//! 保護不到：門檻本身抓得準不準（上線後看控制程式的紀錄）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::load::{CPU_BUSY, DIR, IO_BUSY, Load, Slack, look};
use std::path::{Path, PathBuf};
use store_common::temp_dir;

fn pressure(name: &str, io: &str, cpu: &str) -> PathBuf {
    let dir = temp_dir(&format!("load-{name}"));
    for (file, n) in [("io", io), ("cpu", cpu)] {
        // 其他格都寫 99：讀錯格會被當成擠。
        let text = format!(
            "some avg10=99.00 avg60={n} avg300=99.00 total=1\nfull avg10=99.00 avg60=99.00 avg300=99.00 total=1\n"
        );
        std::fs::write(dir.join(file), text).unwrap();
    }
    dir
}

#[test]
fn crowded_from_exactly_the_threshold() {
    let crowded = |what: &str| Load::Crowded(what.to_string());
    for (name, io, cpu, want) in [
        ("free", "0.00", "0.00", Load::Free),
        ("below", "19.99", "39.99", Load::Free),
        ("io", "20.00", "0.00", crowded("等硬碟 20%")),
        ("cpu", "0.00", "40.00", crowded("等處理器 40%")),
        ("full", "0.00", "100.00", crowded("等處理器 100%")),
    ] {
        assert_eq!(look(&pressure(name, io, cpu)), want, "{name}");
    }
}

/// 壞數字、讀不到：說量不到，不當成不擠；另一個讀得到而且擠，還是擠。
#[test]
fn what_cannot_be_read_is_unknown() {
    for bad in ["", "abc", "NaN", "inf", "-1", "100.01"] {
        for (io, cpu, file) in [(bad, "0.00", "io"), ("0.00", bad, "cpu")] {
            match look(&pressure("bad", io, cpu)) {
                Load::Unknown(why) => assert!(why.contains(&format!("/{file} ")), "{bad}：{why}"),
                other => panic!("{file} 是 {bad:?} 卻回 {other:?}"),
            }
        }
        let still = look(&pressure("bad", bad, "50.00"));
        assert_eq!(still, Load::Crowded("等處理器 50%".to_string()));
    }
    let dir = pressure("empty", "0.00", "0.00");
    std::fs::write(dir.join("cpu"), "").unwrap();
    assert!(matches!(look(&dir), Load::Unknown(_)), "檔是空的");
    std::fs::remove_file(dir.join("cpu")).unwrap();
    assert!(matches!(look(&dir), Load::Unknown(_)), "檔不在");
}

/// 正式讀的那個位置在這台讀得到：位置或格式寫錯的話，時限永遠不會放寬，別的測試都看不出來。
#[test]
fn the_real_one_can_be_read() {
    let got = look(Path::new(DIR));
    assert!(!matches!(got, Load::Unknown(_)), "{got:?}");
}

/// 門檻跟本機大檢查同一套。
#[test]
fn thresholds_match_the_local_batch() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/batch-local.mjs");
    let script = std::fs::read_to_string(script).unwrap();
    for line in [
        format!("if (!(io < {IO_BUSY})) return"),
        format!("if (!(cpu < {CPU_BUSY})) return"),
    ] {
        assert!(
            script.contains(&line),
            "batch-local.mjs 的 busy 沒有「{line}」：兩邊要一起改"
        );
    }
}

#[test]
fn slack_only_grows_and_stops_at_the_limit() {
    let mut slack = Slack::default();
    let (a, b) = ((1, 1), (2, 1));
    slack.see(1_000, true);
    assert_eq!(slack.of(a, 10_000), 0, "第一輪之前不知道擠了多久");
    slack.see(2_000, true);
    assert_eq!(slack.of(a, 10_000), 1_000);
    assert_eq!(slack.of(b, 10_000), 0, "後來才開始的不算之前擠的");
    slack.see(5_000, false);
    assert_eq!(slack.of(a, 10_000), 1_000, "不擠的那段不加，也不收回");
    slack.see(4_000, true);
    assert_eq!(slack.of(a, 10_000), 1_000, "時鐘往回調當 0");
    slack.see(7_000, true);
    assert_eq!((slack.of(a, 10_000), slack.of(b, 10_000)), (4_000, 3_000));
    assert_eq!(slack.of(a, 3_500), 3_500, "最多跟時限一樣長");

    slack.keep(|run| run == a);
    assert_eq!((slack.of(a, 10_000), slack.of(b, 10_000)), (4_000, 0));

    slack.forget_all();
    slack.see(90_000, true);
    assert_eq!(slack.of(a, 10_000), 0, "停著的那一段不算");
}
