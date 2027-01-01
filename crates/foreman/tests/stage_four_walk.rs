//! 整關驗收（第 4 關）的自動那支：正式步驟表 `tables/code-change.toml` 從開單走到合併，一邊走一邊搗亂。
//! 起真的 `foreman run`（假 AI、假 GitHub），每顆按鈕都經網頁後端 HTTP `/api/press` 按，跟瀏覽器送的一樣。
//!
//! - 工作甲：黑話計畫自動退回、你退回重寫一次、插一句、砍工人、砍控制程式、三次殘留鎖檔、開 PR 時 GitHub 回錯 3 次、
//!   按〔合併〕前主分支往前走、按完〔合併〕立刻砍控制程式。走到收尾，PR 開 1 次、合併 1 次、資料夾收乾淨。
//! - 工作乙（另一支控制程式、另一份資料檔、同時跑）：按〔合併〕後 GitHub 一直回錯，網頁資料寫得出第幾次、原文、下次幾點；
//!   時限到停成「沒做完」，原因帶同一段原文、有〔再試〕；清掉錯誤按〔再試〕合併 1 次。
//! - 工作丙：方向卡上按〔做到好〕、確認方向，之後一顆都不按：示意圖、計畫、合併自己過，合併 1 次、走到收尾。
//!   `press/table.rs` 沒列這顆、`grant.rs` 的 `pass_by_grant` 少過一關、劇本裡審的人說要先給你看，都會停在半路而紅。
//!
//! 劇本只有一份：`fixtures/stage-four/`，每個 AI 格子一個檔（檔名＝格子名），接在正式表那格的提示詞後面；
//! `web-check.mjs --foreman` 的真瀏覽器那支也讀這一份。正式表多一格或少一格 AI，`copy_table` 當場紅。
//!
//! 每種搗亂守的程式、拿掉會紅的斷言（2026-12-18 逐列拿掉那段程式實跑過，除了註明的那列都紅；一列對到兩處的要一起拿掉）：
//!
//! | 搗亂 | 守的程式 | 拿掉會紅的斷言 |
//! |---|---|---|
//! | 寫計畫交黑話 | `engine/program/check_words.rs` 命中就不過、退回寫計畫 | 「寫計畫起了兩次」（之後「黑話計畫在網頁資料看不到」也守同一件） |
//! | 你按〔退回重寫〕帶一句 | `worker/run.rs` 的 `prompt_text` 接上次被退回的原因 | 「你退回的那句出現在下一次寫計畫的題目裡、剛好一次」「過了核准計畫，你退回計畫那句還跟著別格的題目送」 |
//! | 寫程式時插一句 | `store/chat.rs` 的 `unsent` 只挑還沒送到的（送到的記了時間） | 「讀過的那句不再跟著重派的派工單送一次」 |
//! | 寫程式時砍工人 | `worker/watch.rs` 發現工人不見、重派 | 「寫程式那格起 2 次」「同時兩個 AI 0 次」 |
//! | 寫程式時砍控制程式 | `worker/watch.rs` 重開後核對、接回還在跑的工人（`adopted`） | 「寫程式那格起 2 次」（拿掉變 3 次） |
//! | 寫程式那格重派後放鎖檔 | `clear_locks` 在 `worker/collect.rs` 工人收改動、`engine/program/workspace/collect.rs` 取回改動兩處 | 取回改動停成沒做完（兩處一起拿掉才紅） |
//! | 停在核准計畫時放鎖檔 | `clear_locks` 在 `engine/program/workspace/branch.rs` 那處 | 開分支停成沒做完 |
//! | 停在合併關卡時放鎖檔 | `clear_locks` 在 `engine/program/github/merge.rs` 那處（擋 `reset --hard`） | 合併停成沒做完 |
//! | 開 PR 時 GitHub 回錯 3 次 | `engine/program/github/mod.rs` 的 `retrying` 回錯照間隔再試 | 開 PR 停成沒做完 |
//! | 按〔合併〕前主分支往前走 | `engine/program/github/merge.rs` 先併進最新（`catch_up`） | 「合進去的那一版先併進了別人那顆」 |
//! | 按完〔合併〕砍控制程式 | 同上一段接回程式（程式格子的工人也走它） | 沒單獨拿掉驗：拿掉接回那段時寫程式那列先紅 |
//! | 乙：合併一直回錯到時限 | `engine/program/github/mod.rs` 寫 `retry.json`、時限前停下 | 「網頁寫得出第幾次、原文、下次幾點」「停成沒做完、原因帶原文」 |
//!
//! 「做到一半被砍掉留下鎖檔」那種當下時機，`workspace_crash.rs` 在同一個行程裡驗過；這支補的是真的程式在格子之間遇到鎖檔。
//! 保護不到：黑話那份計畫從寫完到被退回之間（幾百毫秒）網頁看不看得到——只在停到核准計畫後取樣一次，守的是「退回後不留在網頁資料裡」；
//! 真的瀏覽器畫面（`scripts/web-check.mjs --foreman`）；真的 AI 與真的 GitHub（整關驗收的真的一輪，手動跑、附紀錄）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod exec_file;
#[path = "fake_gitleaks/mod.rs"]
mod fake_gitleaks;
mod http_common;
mod kill_common;
mod store_common;
mod walk_common;
mod worker_common;

use foreman::worker::fake_ai::{RecordEvent, read_record};
use foreman::worker::message::Order;
use foreman::worker::run::prompt_text;
use kill_common::{Tally, kill_run, kill_worker};
use serde_json::{Value, json};
use std::process::Command;
use std::time::{Duration, Instant};
use walk_common::{KEY, Walk, git};
use worker_common::Rng;

/// 你按〔退回重寫〕帶的那句。
const NOTE: &str = "測試也要涵蓋沒有出版年的書";
/// 寫程式時插的那句。
const LINE: &str = "排序按鈕的字改成「依出版年」";

/// 工作甲：正式表從開單走到合併，途中每種搗亂各一次，結果只開 1 張 PR、合併 1 次。
#[test]
fn job_a_walks_the_real_table_to_merge_while_being_poked() {
    let began = Instant::now();
    let mut w = Walk::new("stage-four-a", true, "high", 6_000);
    let mut tally = Tally::default();
    let mut rng = Rng(0x5eed_c680);

    // 方向、示意圖：網頁按。
    w.wait_kind("confirm_direction");
    w.press("B57", "direction_ok", Value::Null);
    w.wait_kind("mockup");
    w.press("B17", "mockup_accept", Value::Null);

    // 寫計畫第一份交黑話：程式查到、自動退回，你看到的是第二份。
    let plan = w.wait_kind("approve_plan");
    let turns = std::fs::read_to_string(w.stage.dir.join("plan.turns.n")).unwrap();
    assert_eq!(turns.trim(), "2", "寫計畫起了兩次（黑話那份被退回一次）");
    // 你看得到的（網頁那份資料：總表與這件的面板）沒有黑話那份。
    let seen = format!("{}{}", http_common::home(w.at, Some(KEY)), w.panel());
    for word in ["閉環", "解耦"] {
        assert!(!seen.contains(word), "網頁資料裡看得到黑話計畫的「{word}」");
    }
    assert!(
        seen.contains("補一支排序的測試"),
        "第二份計畫要看得到：{seen}"
    );
    // 你退回重寫一次，帶一句。
    w.press("B70", "plan_return", json!({"reason": NOTE}));
    w.wait("重寫完再停在核准計畫", |w| {
        w.up() && {
            let j = w.row();
            j["you"]["kind"] == "approve_plan" && j["version"] != plan["version"]
        }
    });
    let back = w
        .orders()
        .into_iter()
        .filter(|o| o.step_name == "plan")
        .map(|o| prompt_text(&o))
        .filter(|p| p.contains(NOTE))
        .count();
    assert_eq!(
        back, 1,
        "你退回的那句出現在下一次寫計畫的題目裡、剛好一次（第三次）"
    );
    // 停在核准計畫時放鎖檔：到開分支之前不會再起任何 AI 格，只有開分支那處清。
    w.lock();
    w.press("B14", "plan_approve", Value::Null);

    // 寫程式：插一句、砍工人、重派起來後放鎖檔、砍控制程式。
    w.wait("寫程式的 AI 起來", |w| w.ai_starts("implement") >= 1);
    w.wait("網頁接得上", Walk::up);
    w.press("B37", "chat_send", json!({"text": LINE}));
    w.wait("AI 讀到插的那句", |w| {
        read_record(&w.stage.record)
            .unwrap()
            .iter()
            .any(|e| e.event == RecordEvent::Heard)
    });
    kill_worker(&mut w.stage, &[w.job], &mut tally, &mut rng);
    w.wait("寫程式那格重派起來", |w| {
        w.ai_starts("implement") >= 2
    });
    w.lock();
    kill_run(
        &mut w.stage,
        &mut tally,
        Duration::from_millis(300),
        Duration::from_millis(500),
    );
    // 開 PR 時 GitHub 回錯 3 次（推分支、開 PR 那幾格吃掉，第 4 次起照常）。
    w.wait_step("checks");
    w.hub_set(|s| s.faults.fail_next = 3);

    // 合併：放鎖檔、主分支往前走一顆，按〔合併〕後立刻砍控制程式。
    w.wait_kind("merge");
    w.lock();
    let other = other_on_main(&w);
    w.press("B24", "pr_merge", Value::Null);
    kill_run(
        &mut w.stage,
        &mut tally,
        Duration::ZERO,
        Duration::from_millis(500),
    );
    w.wait("走完收尾", |w| w.at_step() == "done");

    // 結果。
    let hub = foreman::github::fake::read(&w.hub()).unwrap();
    assert_eq!(
        hub.faults.fail_next, 0,
        "GitHub 回錯的 3 次都被吃掉了（有真的重試過）"
    );
    assert_eq!(w.calls("opened"), 1, "開 PR 剛好 1 次");
    assert_eq!(w.calls("merged"), 1, "合併剛好 1 次");
    let record = read_record(&w.stage.record).unwrap();
    let clashes = record
        .iter()
        .filter(|e| e.event == RecordEvent::Clash)
        .count();
    assert_eq!(clashes, 0, "同時兩個 AI");
    assert_eq!(
        w.ai_starts("implement"),
        2,
        "寫程式那格只起第一次與被砍後接回那次（鎖檔沒交給 AI 處理）"
    );
    // 起落紀錄的 `heard` 只記題目以外讀到的話（題目那行不記），所以整件只該有插的那一句、一次。
    let heard: Vec<_> = record
        .iter()
        .filter(|e| e.event == RecordEvent::Heard)
        .collect();
    assert_eq!(heard.len(), 1, "插的那句 AI 讀到剛好一次：{heard:?}");
    // 讀過的那句不再跟著重派的派工單送一次（重派接回同一段對話，那句已經在裡面）。
    let carried: Vec<u64> = w
        .orders()
        .into_iter()
        .filter(|o| o.chat.iter().any(|c| c.text == LINE))
        .map(|o| o.run)
        .collect();
    assert!(
        carried.is_empty(),
        "讀過的那句又跟著第 {carried:?} 次執行的派工單送了一次"
    );
    // 你退回計畫那句帶給退回點到那一關之間的格子（寫計畫、審計畫：審的人要對照新計畫照改了沒，
    // foreman-core 的 decide.rs 過了那一關才丟）；過了核准計畫，寫程式、審程式、交接的題目都不帶它。
    // 交接問「以後怎麼防」時會把它列成途中出過的事、要 AI 交代，那一段另外看。
    let listed: Vec<String> = (w.orders().into_iter())
        .filter(|o| {
            o.prevent
                .iter()
                .any(|p| p.setbacks.iter().any(|s| s.text.contains(NOTE)))
        })
        .map(|o| o.step_name)
        .collect();
    assert_eq!(listed, ["handoff"], "只有交接那格要交代你退回計畫那句");
    let leaked: Vec<String> = w
        .orders()
        .into_iter()
        .filter(|o| !["plan", "plan-review"].contains(&o.step_name.as_str()))
        .map(|o| Order { prevent: None, ..o })
        .filter(|o| prompt_text(o).contains(NOTE))
        .map(|o| format!("{}（第 {} 次）", o.step_name, o.run))
        .collect();
    assert!(
        leaked.is_empty(),
        "過了核准計畫，你退回計畫那句還跟著別格的題目送：{leaked:?}"
    );
    // 合進去的那一版（PR 最後那一版）要先併進了別人那顆：合併那格發現主分支往前走，先併、重跑 CI 才合。
    let merged = hub.prs[0].merged_head.clone().expect("PR 沒記合併的那一版");
    let has = Command::new("git")
        .args(["merge-base", "--is-ancestor", &other, &merged])
        .current_dir(&w.remote)
        .status()
        .unwrap();
    assert!(has.success(), "合進去的那一版沒先併進主分支上別人那顆");
    assert!(!w.control().exists(), "控制程式那份沒收");
    assert!(!w.ai_dir().exists(), "AI 那份沒收");
    assert_eq!(tally.run_kills, 2, "砍了兩次控制程式");
    assert_eq!(tally.worker_kills, 1, "砍了一次工人");
    println!("  工作甲走完，跑了 {:?}", began.elapsed());
}

/// 在假遠端的主分支上多一顆不衝突的提交（學別件先合進去），回那一顆。
fn other_on_main(w: &Walk) -> String {
    let tmp = w.stage.dir.join("other");
    git(
        &w.stage.dir,
        &[
            "clone",
            "-q",
            "-b",
            "main",
            w.remote.to_str().unwrap(),
            tmp.to_str().unwrap(),
        ],
    );
    std::fs::write(tmp.join("NEWS.md"), "別件先合進來\n").unwrap();
    git(&tmp, &["add", "-A"]);
    git(&tmp, &["commit", "-q", "-m", "別件先合進主分支"]);
    git(&tmp, &["push", "-q", "origin", "main"]);
    git(&tmp, &["rev-parse", "HEAD"]).trim().to_string()
}

/// 工作乙：按〔合併〕後 GitHub 一直回錯。網頁一直寫得出卡在哪；時限到停成沒做完、帶原文、有〔再試〕；按〔再試〕合併 1 次。
#[test]
fn job_b_merge_keeps_failing_until_the_deadline_then_retry_merges() {
    let began = Instant::now();
    let mut w = Walk::new("stage-four-b", false, "low", 100);
    w.wait_kind("confirm_direction");
    w.press("B57", "direction_ok", Value::Null);
    w.wait_kind("merge");
    w.hub_set(|s| s.faults.fail_next = 1_000_000);
    w.press("B24", "pr_merge", Value::Null);

    // 一直回錯期間：網頁資料寫得出第幾次、原文、下次幾點，而且寫是你按的〔合併〕。
    let mut seen: Option<Value> = None;
    w.wait("網頁寫出重試第 2 次以上", |w| {
        let r = w.row()["ai"]["retry"].clone();
        let ok = r["attempt"].as_u64().is_some_and(|n| n >= 2);
        if ok {
            seen = Some(r);
        }
        ok
    });
    let retry = seen.unwrap();
    assert_eq!(retry["action"], "merge", "{retry}");
    assert_eq!(retry["after_you"], "pr_merge", "{retry}");
    assert!(retry["next_at"].as_i64().is_some(), "下次幾點：{retry}");
    let raw = retry["raw"].as_str().unwrap().to_string();
    assert!(!raw.trim().is_empty(), "原文：{retry}");

    // 時限到停成「沒做完」：原因帶同一段原文（前後的說明字不比），按鈕有〔再試〕。
    let until = Instant::now() + Duration::from_secs(150);
    let stopped = loop {
        let j = w.row();
        if j["you"]["kind"] == "failed" {
            break j;
        }
        assert!(Instant::now() < until, "時限到了沒停下：{}", w.explain());
        std::thread::sleep(Duration::from_millis(200));
    };
    let you = stopped["you"].to_string();
    let first_line = raw.lines().next().unwrap();
    assert!(
        you.contains(first_line),
        "停下的原因沒帶 GitHub 原文「{first_line}」：{you}"
    );
    assert_eq!(stopped["buttons"]["B21"]["can"], true, "{stopped}");
    assert_eq!(w.calls("merged"), 0);

    w.hub_set(|s| s.faults.fail_next = 0);
    w.press("B21", "job_retry", Value::Null);
    w.wait("走完收尾", |w| w.at_step() == "done");
    assert_eq!(w.calls("merged"), 1, "按了〔再試〕合併 1 次");
    assert_eq!(w.calls("opened"), 1);
    println!("  工作乙走完，跑了 {:?}", began.elapsed());
}

/// 工作丙：改畫面、風險高的一般工作，方向卡上按〔做到好〕、確認方向，之後不再按：一路合進去，合併剛好 1 次。
#[test]
fn through_from_start_to_merged() {
    let began = Instant::now();
    let mut w = Walk::new("stage-four-c", true, "high", 100);
    let card = w.wait_kind("confirm_direction");
    assert_eq!(card["through"], Value::Null, "{card}");
    assert_eq!(
        card["buttons"]["B83"]["ahead"],
        json!(["confirm_direction", "mockup", "approve_plan"]),
        "後面還會問的關卡：{card}"
    );
    w.press("B83", "job_through", json!({"on": true}));
    let card = w.row();
    assert_eq!(
        card["you"]["kind"], "confirm_direction",
        "方向照樣等你按一次"
    );
    assert!(card["through"]["at"].as_i64().is_some(), "{card}");
    w.press("B57", "direction_ok", Value::Null);

    w.wait("走完收尾", |w| w.at_step() == "done");
    assert_eq!(w.calls("opened"), 1, "開 PR 剛好 1 次");
    assert_eq!(w.calls("merged"), 1, "合併剛好 1 次");
    // 不是漏掉那幾格才走得完：示意圖做過、計畫與程式都有另一個 AI 審過、改完的畫面拍過。
    for step in ["mockup", "plan-review", "shots", "code-review"] {
        assert!(w.ai_starts(step) >= 1, "{step} 沒跑過");
    }
    println!("  工作丙走完，跑了 {:?}", began.elapsed());
}
