//! 總驗收：步驟表 `flow` 發布第 2 版時，100 件停在不同地方的舊工作由一件改版工作（加它開的一件補判）
//! 逐件判斷、換，全部走到做完；每件最後的版本、按過的關卡、被換的次數都等於下面事先寫好的答案表。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒、起真的巡查（同一個行程；程式格子由巡查自己做，
//! 對外動作寫暫存的流水帳）；改版用的表用 repo 裡真的那份。AI 是假的：一般工作的 AI 格子下一輪直接交過
//! （`hold` 裡的先不交，一直「AI 正在跑」）；改版工作的 judge 照答案表寫答案檔。關卡由測試按。
//!
//! 第 1 版（格式 1）：list（程式，交子工作清單）→ look（關卡）→ draft（AI）→ check（關卡）→ ext（假對外動作，
//! 只能做一次）→ kids（開子工作）→ end。
//! 第 2 版（格式 2，多宣告一個事實 `size`，由 prep 交）：look 前面插 prep（程式）、check 改標題、最後加 final（關卡）。
//!
//! 100 件停在 look、check、等子工作、draft 被停掉（移出本週）、draft 正在跑；判法：
//! - 四種判斷各至少 5 件：照新版接著走（含停在 check 的「改動橫跨它停的位置前後」）、退回 prep 補做
//!   （含停在 check 的「走過了但要回頭補」）、照舊做完、拿不準（選退回、選照舊、沒選）。
//! - AI 第一次故意交做不到的判斷（退到後面的格子、等子工作時退回、新版沒有的格子）：check 整批退回、原因寫到那件，
//!   第二次改好；兩次都做不到的改成拿不準。
//! - 你在看 AI 怎麼判時按過 look 的 3 件（判斷後動過）、列出時 draft 正在跑的 5 件：原本那件換完時開一件補判，
//!   等它們停下再判一輪、照判斷換；補判換過去的其中 1 件用 `upgrade undo` 換回，照舊版走完。
//!
//! 查：每件最後的版本、按過的關卡（照順序）、被換幾次、在原本那件與補判裡的結果都等於答案表；
//! 全部（含子工作）做完；流水帳裡每件的 ext 剛好一行；補判剛好一件、它不再開補判。印一行摘要與跑了多久。
//!
//! 造資料、答案表、假 AI、對答案在 `upgrade_common`（經網頁按鈕走同一份的是 `web_upgrade.rs`）。
//!
//! 保護不到：每條換法規則（`foreman-core/tests/switch_rules.rs`）；改版每一格的細節、報告字句、被砍重開
//! （`job_upgrade.rs`）；手動換版（`switch_forty.rs`、`job_switch.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;
mod upgrade_common;

use foreman::store::{By, PickAct};
use upgrade_common::{ANSWERS, How, Hundred, Want};

#[test]
fn a_hundred_old_jobs_go_through_one_upgrade_as_written() {
    let mut x = Hundred::to_look("upgrade-hundred");
    let up = x.up;

    // ── 你在看的時候：選拿不準的做法、按過 Moved 那幾件的 look ──
    let seen = x.r.read(up).row.version;
    for (how, key) in [(How::UnsureA, "a"), (How::UnsureB, "b")] {
        for j in x.with(how) {
            x.r.h
                .pick_upgrade(PickAct {
                    upgrade: up,
                    job: j,
                    choice: key.to_string(),
                    seen,
                    by: By::Cli,
                    editor: false,
                })
                .unwrap();
        }
    }
    x.move_some();
    x.r.approve(up);
    let up2 = x.finish();

    // ── 對答案 ──
    x.check(up2, &|_, w| w);
    let count = |pick: &dyn Fn(&Want) -> bool| -> usize {
        ANSWERS.iter().filter(|w| pick(w)).map(|w| w.2).sum()
    };
    let on_v2 = count(&|w| w.3 == 2);
    println!(
        "100 件：換到第 2 版 {on_v2}、留在第 1 版 {}（其中換回 1）；改版工作 {up} 與補判 {up2} 走完，AI 判了 3 次；\
         巡了 {} 輪，{:.1} 秒",
        100 - on_v2,
        x.r.round,
        x.started.elapsed().as_secs_f64()
    );
}
