//! 照一份小表整條走到合併：開資料夾 → 開分支 → 實作 → 取回 → 推分支 → 開 PR → 等 CI → 等你按合併 → 合併 → 合併後看一下。
//! 用本機的假遠端加假 GitHub（`github/fake.rs`），一件工作 PR 剛好一張、合併剛好一次，主分支上有 AI 的改動，
//! 資料檔 `prs` 那列跟著走（檢查中 → 可以合併 → 已合併），`job show` 印得出那一行。
//! 另幾列：你按合併之後 PR 又多一顆（退回等 CI、重新停下等你、重按才合）；查完到合併之間多一顆（GitHub 拒合、重查後退回）；
//! CI 紅三次第 4 次停下、每次實作在工作分支上各一顆提交；用指令核准合併馬上停下、不吃退回次數；
//! 合併過的工作換回、換到新版退回合併前都不收，換回後仍在合併後面的照收；停在合併那格、GitHub 上沒合的照收，
//! `prs` 記著已合併的不收（拿掉 `apply.rs` 的 `one_way_back`，「停在合併那格」那支紅）。
//! 主分支往前走那幾列：兩件改同一檔不同段都合進去、第二件不再停下；自己併的那一版 CI 紅 → 實作 → 取回接得上 → 停下等你；
//! 兩件改同一段 → 退回實作、留著記號交取回不過、解好後取回的提交兩個上一個、停下等你按；表上沒寫 on_conflict 停在合併那格、
//! 按重試重跑那格；別人推的那一版跟主分支衝突、AI 全選這件的寫法也照樣記下主分支併進來了；取消〔先同意合併〕後自己併的不算、
//! 再按一次〔合併〕又算。別人直接推上 PR 的提交：有金鑰就停、照印的指令拿掉後走得回合併卡；退回去修不蓋掉它；
//! 衝突解完清單還在（直接叫動作的在 `github_others.rs`）。
//! 同意過（按過〔合併〕、勾著〔檢查過了就自己合〕）之後碰到衝突：AI 解完、審過就自己合一次，歷史看得出照哪次同意；過關之後還沒合掉時
//! 暫停再開始、說過話再〔放行重跑〕、取消勾都不合，只按〔放行重跑〕的照合。
//! 等檢查時主分支就改了同一行：不停下來問，退回實作、解完重走一遍才停在關卡，按一次就合；先勾的〔檢查過了就自己合〕、
//! 解之前那次本機檢查的「過」都不算數，開著〔做到好〕的重新審過才自己合；最多退兩次，第三次停下、按重試再退。
//! 〔做到好〕自己走進合併那格、在等檢查時按〔停〕：GitHub 沒收到合併，之後檢查綠了、主分支往前走也不合，按〔合併〕才合一次。
//! 開著〔做到好〕時：PR 被倒回這件更早推的一版停在合併（拿掉 `through_stop` 的 `NotLatest` 會紅），停下後的幾條路走得出去；
//! 自己過關的舊版換了新版就不算同意過（拿掉 `approved_heads` 的篩選會紅）；改到 `.github/` 停在合併、帶得出檔名。
//! 專案登記了「改到就一定要本人按」的檔：三種自動過關都停在「可以合併」那關，按了才合、只合一次；停下之後才登記的由合併那格擋；
//! 按過之後主分支往前走、併好的那一版紅了又綠都不用再按，
//! 按過又退回或按〔停〕的要再按（拿掉 `merge.rs` 那道、`waits_for_your_press`、`pressed_head` 的退回那段會紅）。
//! 面板〔工具自己合〕開著、專案標成自己的工具、用問「有沒有放鬆」的題目審過：沒按〔做到好〕也自己合一次，改到指定的檔也一樣；
//! 開關關著照停在「可以合併」；過關後、合併那格等檢查時關掉開關：那次執行收掉，檢查綠了也不合，按〔合併〕才合一次。
//! 審程式時只差檢查結果的完成條件：等檢查那格由程式回答、不停下來問，開著〔做到好〕的自己合，沒開的停在合併。
//! 檢查沒過退回實作時，題目有沒過那一版的紀錄；之後推了新的一版，寫明那是舊的（各種搭配印什麼在 `ci_in_prompt.rs`）。
//! GitHub 沒開機器時，「跑檢查」那格的結果經資料檔、派工單帶到等檢查與合併（各種不成立的在 `github_local_pass.rs`）。
//! 「跑檢查」那格的腳本留給 GitHub 的關名經資料檔帶進等檢查與合併兩格的派工單，別格不帶。
//!
//! 邊界：正式的巡查（`Engine` 裡的 `Watcher`）、資料檔、派工單與收結果都是真的；四個 GitHub 動作與碰程式碼的動作
//! 照正式的程式在測試行程裡當場跑完寫結果（不起 systemd、不起 `foreman program`）；AI 格子由測試當場改 AI 那份的檔、寫結果。
//! 按〔停〕那支例外：合併那格在另一條執行緒跑，叫停就停在下一個小步驟前、不寫結果。開 PR 時按〔暫停〕那支也是：
//! PR 開好了才等著被收掉。
//! 按〔合併〕照網頁送的寫法：核准關卡時帶「看到的是 PR 現在那一版」，收下的同一筆記成你同意的那一版（`prs.approved_head`）。
//! 保護不到：背景程式在另一個行程被砍（tests/github_crash.rs 砍在每個小步驟）；真的 GitHub（練習 repo 那條線）；
//! `upgrade undo` 走同一個寫入函式（`put_back`），這裡只走 `job switch-back` 那條入口。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;
mod workspace_common;

use foreman::cmd_job;
use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::engine::program::message as program_message;
use foreman::engine::program::run_background;
use foreman::github::fake;
use foreman::store::read::Reader;
use foreman::store::sorted::{SortDone, SortLine, SortWrite};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Act, Actor, Applied, By, Check, GrantAct, GrantWhat, JobId, NewJob, Opening, Publish, Read,
    StoreError, SwitchAct, SwitchBack, SwitchHow, ThroughStop, Words, through_stop,
};
use foreman::typed::{Message, Talk};
use foreman::web::data;
use foreman::web::press::{self, table};
use foreman::web::source::Ask;
use foreman::worker::message::{
    FORMAT, FilesSaid, Finish, FormSaid, Order, Outcome, SaidCheck, read_order, run_dir,
    write_finish,
};
use foreman::worker::service::{ServiceError, Services, Started, WorkerCommand};
use foreman::worker::watch::{Config, GithubMode, Watcher};
use foreman_core::criteria::{ByChecks, Verdict};
use foreman_core::decide::{Event, MergeDoubt, Status, Why};
use foreman_core::said::{SETTLED, TALKING};
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::FileError;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use store_common::send;
use workspace_common::no_machine::Scene;
use workspace_common::{Site, sh_git, site};

const BRANCH: &str = "foreman/";

/// 小表；`after_title` 換掉最後那關的標題就是下一版（換版那幾支用）。
fn flow_table(after_title: &str) -> String {
    format!(
        r#"title = "到合併的小表"
name = "gh-flow"
format = 5

[facts.changed_lines]
type = "int"
set_by = "collect"

[[step]]
id = "open-workspace"
kind = "program"
action = "open-workspace"

[[step]]
id = "open-branch"
kind = "program"
action = "open-branch"

[[step]]
id = "implement"
kind = "ai"
prompt = "p/a.md"
gives = ["pr"]
keeps_changes = true

[[step]]
id = "collect"
kind = "program"
action = "collect-changes"
sets = ["changed_lines"]
on_fail = {{ back_to = "implement", max = 2 }}

[[step]]
id = "push"
kind = "program"
action = "push-branch"

[[step]]
id = "open-pr"
kind = "program"
action = "open-pr"

[[step]]
id = "wait-ci"
kind = "program"
action = "wait-ci"
on_fail = {{ back_to = "implement", max = 3 }}
on_conflict = {{ back_to = "implement", max = 2 }}

[[step]]
id = "approve-merge"
kind = "gate"
title = "合併"

[[step]]
id = "merge"
kind = "program"
action = "merge"
on_fail = {{ back_to = "wait-ci", max = 3 }}
on_conflict = {{ back_to = "implement", max = 2 }}

[[step]]
id = "after"
kind = "gate"
title = "{after_title}"
"#
    )
}

fn snap(after_title: &str) -> Snapshot {
    snap_of(&flow_table(after_title))
}

fn snap_of(text: &str) -> Snapshot {
    let read = |path: &str| match path {
        "p/a.md" => Ok("照下面做。\n".to_string()),
        // 題目問了「要不要先給你看」，那句才存得進去（`watch.rs` 的 `said_of`）。
        "p/review.md" => Ok("審一次，交 `look_first`。\n".to_string()),
        // 問的是「有沒有把檢查或權限放鬆」（`said::LOOSENED`）：開著〔做到好〕的不再因為改到哪個檔停。
        "p/review-loosened.md" => {
            Ok("審一次，交 `look_first`：有沒有把檢查或權限放鬆。\n".to_string())
        }
        _ => Err(FileError::Missing),
    };
    freeze(text, &read).unwrap().0
}

/// 正式表那樣、關卡標了「這一關是合併」的表：指令核准不收，〔檢查過了就自己合〕也只認這種關卡。
fn asks_merge() -> Snapshot {
    let text = flow_table("合併後看一下");
    let marked = text.replace("title = \"合併\"\n", "title = \"合併\"\nask = \"merge\"\n");
    assert_ne!(marked, text);
    snap_of(&marked)
}

/// 正式表那樣、關卡標了合併而且寫了退回哪裡的表（〔退回去修〕帶著意見回實作）。
fn returns_to_implement() -> Snapshot {
    let text = flow_table("合併後看一下").replace(
        "title = \"合併\"\n",
        "title = \"合併\"\nask = \"merge\"\nreject_to = \"implement\"\n",
    );
    assert!(text.contains("reject_to"));
    snap_of(&text)
}

/// 等檢查、合併兩格都沒寫 on_conflict 的表。
fn without_on_conflict() -> Snapshot {
    let text = flow_table("合併後看一下")
        .replace("on_conflict = { back_to = \"implement\", max = 2 }\n", "");
    assert!(!text.contains("on_conflict"));
    snap_of(&text)
}

/// 交條件的格子交的兩條；第 2 條審的時候只差檢查結果。
const CONDITIONS: [&str; 2] = ["按鈕看得到", "fmt 與 clippy 結束碼 0，檢查全部過"];

/// 審的 AI 交的逐條結果：第 1 條達到、第 2 條標好「只差檢查結果」。
fn only_the_checks_missing() -> Vec<SaidCheck> {
    let said = |at: usize, verdict, only_checks| SaidCheck {
        quote: CONDITIONS[at].to_string(),
        verdict,
        evidence: "看了 a.rs:3".to_string(),
        only_checks,
    };
    let mark = ByChecks {
        rest: "fmt 與 clippy 都跑過，結束碼 0".to_string(),
        runs: Vec::new(),
    };
    vec![
        said(0, Verdict::Met, None),
        said(1, Verdict::CantTell, Some(mark)),
    ]
}

/// 起工人＝當場做完寫結果。AI 格子：在 AI 那份把 `src/lib.rs` 改成第幾次進格的內容、交 PR 說明；
/// 程式格子：照正式的背景程式跑完（`run_background`）；`behind` 有給假 GitHub 時合併那格在另一條執行緒跑。
#[derive(Clone, Default)]
struct InPlace {
    behind: Rc<RefCell<Behind>>,
}

/// 在背景跑的合併那格：單位名、叫停了沒、哪條執行緒。起它之前把 `hub` 那份假 GitHub 的檢查改成重跑中，它就會等。
#[derive(Default)]
struct Behind {
    hub: Option<PathBuf>,
    /// 開 PR 那格下一次做完不交結果、等到被收掉：GitHub 上開好了，資料檔不知道。
    lose_pr: bool,
    running: Option<(String, Arc<AtomicBool>, JoinHandle<()>)>,
}

/// 做一格程式動作、寫結果；叫停了就停在下一個小步驟前，跟被系統收掉一樣不寫結果。
fn program_does(dir: &Path, order: &program_message::ProgramOrder, stop: &AtomicBool) {
    let done = run_background(order, &mut |_| match stop.load(Ordering::SeqCst) {
        true => Err("被叫停".to_string()),
        false => Ok(()),
    });
    if stop.load(Ordering::SeqCst) {
        return;
    }
    let finish = program_message::ProgramFinish {
        format: program_message::FORMAT,
        run: order.run,
        outcome: done.outcome,
        report: done.report,
        checks: done.checks,
        probe: None,
        ci: done.ci,
        changed: None,
        compared: false,
        judged: done.judged,
    };
    if order.action == "wait-ci"
        && !matches!(
            finish.outcome,
            program_message::ProgramOutcome::Failed { .. }
        )
    {
        // 上次抄完、還沒交結果就被砍留下的：這次過了就不能存。
        let left = r#"{"format":1,"number":1,"head":"abc"}"#;
        std::fs::write(dir.join("ci-log.json"), left).unwrap();
    }
    program_message::write_finish(dir, &finish).unwrap();
}

impl Services for InPlace {
    fn start(&self, unit: &str, cmd: &WorkerCommand) -> Result<Started, ServiceError> {
        let dir = PathBuf::from(cmd.argv.last().unwrap());
        if let Ok(Some(mut order)) = program_message::read_order(&dir) {
            // 正式的 `foreman program` 也是讀完才補上（派工單裡不寫）。
            order.dir = Some(dir.clone());
            no_machines(&order);
            red_with_log(&order);
            main_moves(&order);
            let stop = Arc::new(AtomicBool::new(false));
            let mut behind = self.behind.borrow_mut();
            if order.action == "merge"
                && let Some(hub) = behind.hub.take()
            {
                fake::with_state(&hub, |st| st.faults.ci_default = fake::Ci::Running).unwrap();
                let told = stop.clone();
                let thread = std::thread::spawn(move || program_does(&dir, &order, &told));
                behind.running = Some((unit.to_string(), stop, thread));
            } else if order.action == "open-pr" && std::mem::take(&mut behind.lose_pr) {
                let told = stop.clone();
                let thread = std::thread::spawn(move || {
                    let _ = run_background(&order, &mut |_| Ok(()));
                    while !told.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                });
                behind.running = Some((unit.to_string(), stop, thread));
            } else {
                program_does(&dir, &order, &stop);
            }
            return Ok(Started::Started);
        }
        let order = read_order(&dir).unwrap().unwrap();
        ai_does(&order);
        let mut full = flow_common::full(&order);
        if order.step_name == "review"
            && let Ok(said) = std::fs::read_to_string(flag(&order, "look-first"))
        {
            full["summary"]["look_first"] = said.into();
        }
        if order.step_name == "implement" && order.entry == 2 && flag(&order, "key-in-pr").exists()
        {
            full["texts"][0]["body"] =
                format!("說明 {}abc123", workspace_common::fake_gitleaks::MARK).into();
        }
        let (form, bad) = FormSaid::read(Some(&full));
        assert!(bad.is_empty(), "測試給的表格不合格：{bad:?}");
        let finish = Finish {
            no_model_rules: false,
            model: None,
            model_asked: None,
            format: FORMAT,
            run: Some(order.run),
            outcome: match order.step_name == "review" && flag(&order, "review-says-no").exists() {
                true => Outcome::Failed {
                    reason: "少一支測試".to_string(),
                },
                false => Outcome::Passed { children: None },
            },
            conversation_id: None,
            ai_error: None,
            api_key_source: None,
            result_line_at: None,
            files_said: Some(FilesSaid {
                did: "照題目做完了".to_string(),
                files: Vec::new(),
                bulk_dirs: Vec::new(),
            }),
            files_check: None,
            criteria_said: order
                .gives_criteria
                .then(|| CONDITIONS.map(String::from).to_vec()),
            criteria_check: order.checks_criteria.then(only_the_checks_missing),
            criteria_version: order.criteria.as_ref().map(|c| c.version),
            quote_first_gaps: Vec::new(),
            account: None,
            form: Some(form),
            mockup_files: Vec::new(),
            to_user: Vec::new(),
            prevent: None,
            compactions: 0,
            quota: None,
            changed: None,
            compared: false,
            again: Vec::new(),
            unreadable: false,
        };
        write_finish(&dir, &finish).unwrap();
        Ok(Started::Started)
    }
    fn stop(&self, unit: &str) -> Result<(), ServiceError> {
        let mut behind = self.behind.borrow_mut();
        if let Some((_, stop, thread)) = behind.running.take_if(|(name, ..)| name == unit) {
            stop.store(true, Ordering::SeqCst);
            thread.join().unwrap();
        }
        Ok(())
    }
    fn kill(&self, unit: &str) -> Result<(), ServiceError> {
        self.stop(unit)
    }
    fn alive(&self, _: &str) -> Result<Vec<String>, ServiceError> {
        let behind = self.behind.borrow();
        let running = behind.running.iter().filter(|(.., t)| !t.is_finished());
        Ok(running.map(|(name, ..)| name.clone()).collect())
    }
    fn procs(&self, _: &str) -> Result<BTreeMap<String, foreman::store::ProcId>, ServiceError> {
        Ok(BTreeMap::new())
    }
}

/// 場地資料夾有 `no-machines` 時，等檢查那格開始前讓 GitHub 說這一版沒開機器：版本要推上去才知道，一輪巡查又可能連走好幾格。
/// 合併那格自己併主分支、推上去的新版本也一樣：先說在跑，盯著遠端換了版本才說沒開機器（最多盯 60 秒）。
fn no_machines(order: &program_message::ProgramOrder) {
    let github = order.workspace.as_ref().and_then(|w| w.github.as_ref());
    let Some((hub, pr)) = github.and_then(|g| Some((g.fake.as_ref()?, g.pr.as_ref()?))) else {
        return;
    };
    if !hub.with_file_name("no-machines").exists() {
        return;
    }
    let off = |hub: &Path, head: &str| {
        let scene = Scene::whole(head);
        fake::with_state(hub, |st| {
            st.faults.rows.insert(head.to_string(), scene.rows.into());
            st.faults.api = scene.api;
        })
    };
    // 遠端上工作分支現在那一版：合併那格推過的，資料檔記的還是舊的一版。
    let remote = hub.with_file_name("remote.git");
    let now = move || {
        let o = std::process::Command::new("git")
            .args(["for-each-ref", "--format=%(objectname) %(refname)"])
            .current_dir(&remote)
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&o.stdout).into_owned();
        let line = text.lines().find(|l| !l.ends_with("/main"))?;
        Some(line.split_once(' ')?.0.to_string())
    };
    if order.action == "wait-ci" {
        off(hub, &now().unwrap_or_else(|| pr.head.clone())).unwrap();
    }
    if order.action == "merge" {
        fake::with_state(hub, |st| st.faults.ci_default = fake::Ci::Running).unwrap();
        let (hub, old) = (hub.clone(), now());
        std::thread::spawn(move || {
            for _ in 0..6000 {
                // 場地刪掉了（測試結束）就不盯。
                let Some(head) = now() else {
                    return;
                };
                if Some(&head) != old.as_ref() {
                    let _ = off(&hub, &head);
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
    }
}

/// 場地資料夾的 `red-with-log` 寫幾次，等檢查那格就有幾次看到真的沒過、抓得到紀錄的一關，每次的紀錄不一樣（種子那個數字）；
/// 最後一次之後審程式都說不過。
fn red_with_log(order: &program_message::ProgramOrder) {
    let github = order.workspace.as_ref().and_then(|w| w.github.as_ref());
    let Some((hub, pr)) = github.and_then(|g| Some((g.fake.as_ref()?, g.pr.as_ref()?))) else {
        return;
    };
    let times = hub.with_file_name("red-with-log");
    let left = std::fs::read_to_string(&times).map_or(0, |t| t.parse::<u32>().unwrap());
    if order.action != "wait-ci" || left == 0 {
        return;
    }
    std::fs::write(&times, (left - 1).to_string()).unwrap();
    let job = 900 + left;
    let row = serde_json::json!([{"__typename": "CheckRun", "name": "test", "workflowName": "CI",
        "status": "COMPLETED", "conclusion": "FAILURE",
        "detailsUrl": format!("https://github.com/fake/demo/actions/runs/7001/job/{job}")}]);
    let log = workspace_common::no_machine::fixture("ci-log-rust.txt");
    assert!(log.contains("1798473069"), "樣本換過");
    let log = log.replace("1798473069", &format!("還剩{}次", left - 1));
    let none = serde_json::json!({"total_count": 0, "jobs": []});
    fake::with_state(hub, |st| {
        st.faults.rows.insert(pr.head.clone(), row);
        st.faults.api = [
            (workspace_common::no_machine::RUN.to_string(), vec![none]),
            (format!("actions/jobs/{job}/logs"), vec![log.into()]),
        ]
        .into();
    })
    .unwrap();
    if left == 1 {
        std::fs::write(hub.with_file_name("review-says-no"), "").unwrap();
    }
}

/// 場地資料夾的 `main-moves` 寫幾次，就有幾次在推分支那格開始前往主分支多推一個改同一行的：工人在這裡是當場做完，
/// 等走到等檢查才動主分支就來不及了。
fn main_moves(order: &program_message::ProgramOrder) {
    let ws = order.workspace.as_ref();
    let Some(hub) = ws.and_then(|w| w.github.as_ref()?.fake.as_ref()) else {
        return;
    };
    let dir = hub.parent().unwrap().to_path_buf();
    let flag = dir.join("main-moves");
    let left: u32 = std::fs::read_to_string(&flag).map_or(0, |t| t.parse().unwrap());
    if order.action != "push-branch" || left == 0 {
        return;
    }
    std::fs::write(&flag, (left - 1).to_string()).unwrap();
    let s = Site {
        user: dir.join("user"),
        remote: dir.join("remote.git"),
        places: foreman::workspace::Places::beside_work(&dir.join("db-work")),
        dir,
    };
    let text = format!("pub fn a() {{ 主分支 {left}; }}\n");
    on_main(&s, &format!("moves-{left}"), "src/lib.rs", &text);
}

/// 實作那格：每次進格把 `src/lib.rs` 改成不同的內容（取回才有改動可存）。單數號的工作改第一行
/// （`pub fn a() { 第幾次; }`），雙數號的改最後一行（`pub fn b() { 第幾次; }`）：兩件改同一個檔的不同段。
/// 檔裡有衝突記號時（等檢查或合併那格交回衝突、退回實作）：場地資料夾有 `keep-markers` 就一次照原樣交（記號留著），
/// 有 `take-mine` 就全選這件的寫法（`<<<<<<<` 到 `=======` 那段），都沒有就寫成解好的內容。
/// 有 `leave-it` 就什麼都不改。有 `touch-ci` 就多寫一個 `.github/` 底下的檔。審程式那格答「要不要先給使用者看」照 `look-first` 寫的，沒有就「不用」。
fn ai_does(order: &Order) {
    if order.step_name != "implement" {
        return;
    }
    let ai = order.ai.cwd.as_ref().expect("實作那格該在 AI 那份裡做");
    let path = ai.join("src/lib.rs");
    let text = std::fs::read_to_string(&path).unwrap();
    let flag = |name: &str| flag(order, name);
    if flag("leave-it").exists() {
        return;
    }
    if flag("touch-ci").exists() {
        std::fs::create_dir_all(ai.join(".github/workflows")).unwrap();
        std::fs::write(ai.join(".github/workflows/ci.yml"), "on: push\n").unwrap();
    }
    if text.contains("<<<<<<< ") {
        if std::fs::remove_file(flag("keep-markers")).is_ok() {
            return;
        }
        if std::fs::remove_file(flag("take-mine")).is_ok() {
            let mine: String = text
                .lines()
                .skip_while(|l| !l.starts_with("<<<<<<< "))
                .skip(1)
                .take_while(|l| !l.starts_with("======="))
                .map(|l| format!("{l}\n"))
                .collect();
            std::fs::write(&path, mine).unwrap();
            return;
        }
        std::fs::write(&path, "pub fn a() { 解好; }\n").unwrap();
        return;
    }
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    if order.job % 2 == 0 {
        let last = lines.len() - 1;
        lines[last] = format!("pub fn b() {{ {}; }}", order.entry);
    } else {
        lines[0] = format!("pub fn a() {{ {}; }}", order.entry);
    }
    if flag("one-more-line").exists() {
        lines.push("// 多一行".to_string());
    }
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
}

/// 場地資料夾裡叫 AI 怎麼做的檔。
fn flag(order: &Order, name: &str) -> PathBuf {
    let ai = order.ai.cwd.as_ref().expect("AI 那格該在 AI 那份裡做");
    ai.parent().unwrap().parent().unwrap().join(name)
}

/// 在主分支上直接多一個提交（學別件工作先合進去）：`path` 寫成 `text`。回那一個提交。
fn on_main(s: &Site, tag: &str, path: &str, text: &str) -> String {
    s.on_main(tag, &[(path, Some(text.as_bytes()))])
}

/// 一個提交的上一個提交們（在控制程式那份看）。
fn parents_of(r: &Rig, job: JobId, commit: &str) -> Vec<String> {
    sh_git(
        &r.site.control(job),
        &["rev-list", "--parents", "-n", "1", commit],
    )
    .split_whitespace()
    .skip(1)
    .map(str::to_string)
    .collect()
}

struct Rig {
    site: Site,
    db: PathBuf,
    h: Handle,
    sys: InPlace,
    engine: Engine<Handle, Watcher<InPlace>, AppendLog>,
    _writer: Writer,
}

impl Rig {
    fn new(name: &str) -> Rig {
        let site = site(name);
        let db = site.dir.join("db");
        std::fs::create_dir_all(foreman::cmd_run::runs_dir(&db)).unwrap();
        std::fs::create_dir_all(site.dir.join("tables")).unwrap();
        let writer = Writer::open(&db, cmd_job::clock()).unwrap();
        let h = writer.handle();
        h.set_project(site.project(), By::Program).unwrap();
        store_common::mark_checked(&db, "demo");
        let sys = InPlace::default();
        let github = GithubMode::Fake { state: site.hub() };
        let engine = Rig::engine(&site, &db, &h, &sys, github);
        Rig {
            site,
            db,
            h,
            sys,
            engine,
            _writer: writer,
        }
    }

    /// 巡查；`github` 是叫真的還是假的 GitHub。
    fn engine(
        site: &Site,
        db: &Path,
        h: &Handle,
        sys: &InPlace,
        github: GithubMode,
    ) -> Engine<Handle, Watcher<InPlace>, AppendLog> {
        let mut config = Config::new(
            foreman::cmd_run::runs_dir(db),
            site.places.work.clone(),
            vec!["/opt/foreman".into(), "worker".into()],
            vec!["/opt/foreman".to_string(), "fake-ai".to_string()],
        );
        config.github = github;
        config.github_poll_ms = Some(10);
        config.github_no_checks_ms = Some(2_000);
        config.outbound = Some(workspace_common::fake_gitleaks::spec(&site.gitleaks()));
        // 放棄的資料夾不留一天：存好之後下一輪就比過、刪掉，等「收尾做完」的測試才等得到。留一天那段在 `drop_tidy_flow.rs` 測。
        config.tidy_keep = Duration::ZERO;
        let watcher =
            Watcher::new(h.clone(), Reader::open(db).unwrap(), sys.clone(), config).unwrap();
        Engine::new(
            h.clone(),
            Reader::open(db).unwrap(),
            watcher,
            AppendLog::new(site.dir.join("outside.log")),
            site.dir.join("tables"),
        )
    }

    /// 發布第一版、開一件直接開始。
    fn open(&self) -> JobId {
        self.publish("合併後看一下");
        self.open_with(snap("合併後看一下"))
    }

    /// 照指定的表開一件直接開始（表要先發布過同名的一版）。
    fn open_with(&self, snapshot: Snapshot) -> JobId {
        self.h
            .open_job(NewJob {
                stream: None,
                project: "demo".to_string(),
                title: "示範工作".to_string(),
                snapshot,
                given: BTreeMap::new(),
                after: Vec::new(),
                not_before: None,
                moved_from: None,
                by: By::Program,
                opening: Opening::StartNow,
                brief: Default::default(),
            })
            .unwrap()
    }

    fn publish(&self, after_title: &str) -> i64 {
        self.publish_snap(snap(after_title))
    }

    fn publish_snap(&self, snapshot: Snapshot) -> i64 {
        self.h
            .publish_table(
                Publish {
                    snapshot,
                    trial: false,
                    why: Words::new("測試").unwrap(),
                },
                By::Cli,
            )
            .unwrap()
            .version
    }

    fn status(&self, job: JobId) -> Status {
        match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => r.row.job.status,
            other => panic!("工作 {job} 讀不出來：{other:?}"),
        }
    }

    fn version(&self, job: JobId) -> i64 {
        match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => r.row.version,
            other => panic!("{other:?}"),
        }
    }

    fn step_name(&self, job: JobId, step: usize) -> String {
        match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => r.table.unwrap().steps[step].id.clone(),
            other => panic!("{other:?}"),
        }
    }

    /// 一輪一輪巡到停下等你或做完。
    fn until_it_stops(&mut self, job: JobId) -> Status {
        let began = Instant::now();
        loop {
            let s = self.status(job);
            if !matches!(s, Status::Running { .. }) {
                return s;
            }
            assert!(
                began.elapsed() < Duration::from_secs(60),
                "60 秒還沒停：{s:?}"
            );
            let report = self.engine.tick(cmd_job::now()).unwrap();
            assert!(report.errors.is_empty(), "{:?}", report.errors);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// 走到停在關卡 `gate`。
    fn until_gate(&mut self, job: JobId, gate: &str) {
        let s = self.until_it_stops(job);
        let Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        } = s
        else {
            panic!("該停在關卡 {gate}：{s:?}");
        };
        assert_eq!(self.step_name(job, step), gate);
    }

    /// 停在不過或沒做完：回（格子名, 原因）。
    fn stopped(&mut self, job: JobId) -> (String, String) {
        match self.until_it_stops(job) {
            Status::WaitingYou {
                step,
                why: Why::Failed { reason } | Why::Broken { reason, .. },
                ..
            } => (self.step_name(job, step), reason),
            other => panic!("該停在不過或沒做完：{other:?}"),
        }
    }

    /// 用指令核准停著的關卡。
    fn approve(&self, job: JobId) {
        let Status::WaitingYou { run, .. } = self.status(job) else {
            panic!("沒在等你：{:?}", self.status(job));
        };
        let seen = self.version(job);
        send(&self.h, job, Event::Approve { run }, Actor::Cli { seen }).unwrap();
    }

    /// 他在編輯器說一句，AI 分成 `kind`。
    fn sort(&self, job: JobId, kind: &str, on: Option<i64>) -> SortDone {
        let before = cmd_job::now();
        while cmd_job::now() == before {
            std::hint::spin_loop();
        }
        let at = cmd_job::now();
        let quote = format!("排序那件事第 {at} 次說");
        let mut talk = Talk::default();
        let (id, text) = (at.to_string(), quote.clone());
        talk.typed.push(Message { id, at, text });
        let line = SortLine {
            line: 1,
            quote,
            kind: kind.to_string(),
            on,
            gist: Some("排序".to_string()),
        };
        let lines = vec![line];
        self.h.sort_said(SortWrite { job, lines, talk }).unwrap()
    }

    /// 你在網頁按〔合併〕：照網頁送的寫法核准關卡，帶「看到的是 PR 現在那一版」，收下的同一筆記成你同意的那一版。
    /// 回那一版。
    fn press_merge(&self, job: JobId) -> String {
        let (number, _, head, _) = self.pr(job);
        let Status::WaitingYou { run, .. } = self.status(job) else {
            panic!("沒在等你：{:?}", self.status(job));
        };
        let act = Act {
            check: Some(Check::Pr {
                number,
                head: Some(head.clone()),
                approve: true,
            }),
            ..Act::new(
                job,
                Event::Approve { run },
                Actor::Web {
                    seen: self.version(job),
                },
            )
        };
        self.h.apply(act).unwrap();
        head
    }

    /// 這件在網頁整包裡的樣子。
    fn on_web(&self, job: JobId) -> serde_json::Value {
        let home = data::home(&Reader::open(&self.db).unwrap(), cmd_job::now()).unwrap();
        let jobs = home["jobs"].as_array().unwrap();
        jobs.iter().find(|j| j["id"] == job).unwrap().clone()
    }

    /// 真的照網頁送一次按鈕（整包給的比對值原樣帶回），回回應。
    fn press(&self, job: JobId, button: &str, input: serde_json::Value) -> serde_json::Value {
        let seen = self.on_web(job);
        let row = table::ROWS.iter().find(|r| r.button == button).unwrap();
        let all = serde_json::json!({
            "format": 4, "button": button, "action": row.action, "job": job, "version": seen["version"],
            "check": seen["buttons"][button]["check"], "input": input,
        });
        press::once(&self.db, &self.h, &all, cmd_job::now()).0
    }

    /// `prs` 那一列：（號、網址、head、狀態）。
    fn pr(&self, job: JobId) -> (i64, String, String, String) {
        rusqlite::Connection::open(&self.db)
            .unwrap()
            .query_row(
                "SELECT number, url, head, state FROM prs WHERE job_id = ?1",
                [job],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap()
    }

    /// 資料檔記著的、不是控制程式推的提交。
    fn others(&self, job: JobId) -> Vec<String> {
        let pr = Reader::open(&self.db).unwrap().pr_row(job).unwrap();
        let list = pr.unwrap().others.unwrap();
        list.into_iter().map(|c| c.sha).collect()
    }

    /// 接下來 `times` 次推分支前，主分支都先多一個改同一行的。
    fn main_moves(&self, times: u32) {
        std::fs::write(self.site.dir.join("main-moves"), times.to_string()).unwrap();
    }

    /// 停下時按〔重試〕。
    fn retry(&self, job: JobId) {
        let Status::WaitingYou { run, .. } = self.status(job) else {
            panic!("沒在等你：{:?}", self.status(job));
        };
        let seen = self.version(job);
        send(&self.h, job, Event::Retry { run }, Actor::Cli { seen }).unwrap();
    }

    fn branch(&self, job: JobId) -> String {
        let b = sh_git(&self.site.control(job), &["branch", "--show-current"]);
        b.trim().to_string()
    }

    fn sql(&self, sql: &str) {
        rusqlite::Connection::open(&self.db)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }

    /// 某一格每次執行不過或沒做完的原因。
    fn reasons(&self, job: JobId, step: &str) -> Vec<String> {
        let at = (0..20).find(|i| self.step_name(job, *i) == step).unwrap();
        flow_common::query(
            &self.db,
            &format!(
                "SELECT reason FROM runs WHERE job_id = {job} AND step = {at} AND reason IS NOT NULL ORDER BY run"
            ),
        )
    }

    /// 等檢查那格每次抄來的紀錄。
    fn ci_logs(&self, job: JobId) -> Vec<String> {
        flow_common::query(
            &self.db,
            &format!(
                "SELECT body FROM texts WHERE job_id = {job} AND kind = 'ci_log' ORDER BY run"
            ),
        )
    }

    fn main_file(&self, path: &str) -> Option<String> {
        let main = self.site.remote_branch("main").unwrap();
        let o = std::process::Command::new("git")
            .args(["show", &format!("{main}:{path}")])
            .current_dir(&self.site.remote)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        o.status
            .success()
            .then(|| String::from_utf8(o.stdout).unwrap())
    }

    fn calls(&self, what: &str) -> usize {
        let st = self.site.hub_state();
        st.calls.iter().filter(|c| c.starts_with(what)).count()
    }

    fn switch(&self, job: JobId, to: i64, how: SwitchHow) -> Result<Applied, StoreError> {
        self.h.switch_table(SwitchAct {
            job,
            to,
            how,
            why: Words::new("換版的原因").unwrap(),
            seen: self.version(job),
            by: By::Cli,
        })
    }

    fn back(&self, job: JobId) -> Result<Applied, StoreError> {
        self.h.switch_back(SwitchBack {
            job,
            why: Words::new("換錯了").unwrap(),
            seen: self.version(job),
            by: By::Cli,
        })
    }

    /// 這件工作那一列與它每次執行，比「資料檔沒動」用。
    fn job_rows(&self, job: JobId) -> Vec<String> {
        let mut rows = flow_common::query(
            &self.db,
            &format!("SELECT version, fingerprint, state FROM jobs WHERE id = {job}"),
        );
        rows.extend(flow_common::query(
            &self.db,
            &format!("SELECT run, step, entry, result FROM runs WHERE job_id = {job} ORDER BY run"),
        ));
        rows.extend(flow_common::query(
            &self.db,
            &format!("SELECT * FROM job_switches WHERE job_id = {job} ORDER BY id"),
        ));
        rows
    }
}

fn job_show(db: &Path, job: JobId) -> String {
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["job", "show", &job.to_string(), "--db"])
        .arg(db)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

#[test]
fn a_job_walks_to_merge_with_one_pr_and_one_merge() {
    let mut r = Rig::new("ghf-walk");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    assert!(r.ci_logs(job).is_empty(), "過了的不存紀錄");
    let (number, url, head, state) = r.pr(job);
    assert_eq!(
        (number, url.as_str(), state.as_str()),
        (1, "https://github.com/fake/demo/pull/1", "mergeable"),
        "停在等你按合併時 PR 是可以合併"
    );
    let control = r.site.control(job);
    let now = sh_git(&control, &["rev-parse", "HEAD"]);
    assert_eq!(head, now.trim(), "prs.head 記控制程式那份推的那一顆");
    // PR 內文：程式量的在前（改了幾行），AI 寫的在分隔線後。
    let body = r.site.hub_state().prs[0].body.clone();
    assert!(body.starts_with("以下由 foreman 量的："), "{body}");
    assert!(body.contains("改了 2 行"), "{body}");
    assert!(body.contains("implement第 1 次寫的pr"), "{body}");
    assert!(
        job_show(&r.db, job).contains(&format!("PR #1 可以合併 {url}")),
        "{}",
        job_show(&r.db, job)
    );

    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(r.pr(job).3, "merged");
    assert_eq!(
        r.main_file("src/lib.rs").as_deref(),
        Some("pub fn a() { 1; }\n")
    );
    assert_eq!((r.calls("opened "), r.calls("merged ")), (1, 1));
    let shown = job_show(&r.db, job);
    assert!(shown.contains(&format!("PR #1 已合併 {url}")), "{shown}");
    // 使用者的 repo 沒被動：還在第一顆。
    assert_eq!(
        sh_git(&r.site.user, &["rev-list", "--count", "HEAD"]).trim(),
        "1"
    );
}

/// 審程式、交接那兩格的派工單帶「這次的改動」，PR 號碼、網址、狀態照資料檔 `prs` 那列：審程式時還沒合併、
/// 交接時已經合併（`watch.rs` 的 `changes_for`；改壞狀態的對應這支會紅）。
#[test]
fn review_and_handoff_orders_carry_the_pr_from_the_store() {
    let mut r = Rig::new("ghf-looks");
    let ai_step =
        |id: &str| format!("[[step]]\nid = \"{id}\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n\n");
    let text = flow_table("合併後看一下")
        .replace(
            "[[step]]\nid = \"approve-merge\"",
            &format!("{}[[step]]\nid = \"approve-merge\"", ai_step("review")),
        )
        .replace(
            "[[step]]\nid = \"after\"",
            &format!("{}[[step]]\nid = \"after\"", ai_step("handoff")),
        );
    let job = r.open_with(snap_of(&text));
    r.until_gate(job, "approve-merge");
    r.press_merge(job);
    r.until_gate(job, "after");
    let (number, url, _, state) = r.pr(job);
    assert_eq!(state, "merged");
    let reader = Reader::open(&r.db).unwrap();
    let mut seen = Vec::new();
    for row in reader.runs(job).unwrap() {
        let Ok(Some(order)) =
            read_order(&run_dir(&foreman::cmd_run::runs_dir(&r.db), job, row.run))
        else {
            continue;
        };
        let pr = order
            .brief
            .as_ref()
            .and_then(|b| b.changes.as_ref())
            .and_then(|c| c.pr.clone());
        seen.push((order.step_name, pr.map(|p| (p.number, p.url, p.state))));
    }
    let want = |s: &str| Some((number, url.clone(), s.to_string()));
    assert_eq!(
        seen,
        [
            ("implement".to_string(), None),
            ("review".to_string(), want("mergeable")),
            ("handoff".to_string(), want("merged")),
        ]
    );
}

#[test]
fn a_commit_after_you_pressed_merge_sends_it_back_until_you_press_again() {
    let mut r = Rig::new("ghf-sneak");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    let seen = r.press_merge(job);
    let agreed = flow_common::query(
        &r.db,
        &format!("SELECT approved_head, approved_at, carried_head FROM prs WHERE job_id = {job}"),
    );
    assert!(
        agreed[0].starts_with(&format!("{seen}|")),
        "按下那一筆記下你同意的那一版：{agreed:?}"
    );
    // 你按完、合併那格還沒跑之前，有人往 PR 推了一顆。
    let b = sh_git(&r.site.control(job), &["branch", "--show-current"]);
    let b = b.trim();
    assert!(b.starts_with(BRANCH), "{b}");
    let other = r.site.push_other(b, "other.txt");
    r.until_gate(job, "approve-merge");
    let why = r.reasons(job, "merge");
    assert_eq!(why.len(), 1, "{why:?}");
    assert!(
        why[0].contains(&format!("同意的是 {}，現在是 {}", &seen[..7], &other[..7])),
        "{why:?}"
    );
    assert_eq!(
        (r.pr(job).2.as_str(), r.pr(job).3.as_str()),
        (other.as_str(), "mergeable"),
        "等過新那一版的 CI，重新停下等你"
    );
    assert_eq!(
        r.others(job),
        std::slice::from_ref(&other),
        "合併卡要列出這一個"
    );
    assert_eq!(r.calls("merged "), 0, "沒合");
    // 合併那格退回、等 CI 那格又各寫了一次 PR 那列，你同意的那一版（與時間）、程式併主分支後推的那版都沒被動。
    assert_eq!(
        flow_common::query(
            &r.db,
            &format!(
                "SELECT approved_head, approved_at, carried_head FROM prs WHERE job_id = {job}"
            )
        ),
        agreed
    );
    assert_eq!(r.main_file("other.txt"), None);

    // 重按（看到的是新那一版），但查完到合併之間又多一顆：GitHub 拒合，重查後退回等 CI。
    r.site.hub_set(|st| st.faults.sneak_on_merge = true);
    r.press_merge(job);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.reasons(job, "merge").len(), 2);
    assert_eq!(r.calls("merged "), 0, "GitHub 那一側拒合");
    let third = r.pr(job).2;
    assert_ne!(third, other);
    assert_eq!(r.others(job), [other, third]);

    // 再按：合，主分支上有 AI 的改動與別人推的兩顆。
    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
    assert_eq!(r.pr(job).3, "merged");
    assert_eq!(
        r.main_file("src/lib.rs").as_deref(),
        Some("pub fn a() { 1; }\n")
    );
    assert!(r.main_file("other.txt").is_some());
}

/// 假的檢查沒有網址，紀錄抓不到時寫的原因。
const NO_LOG: &str = "不是這個專案的 GitHub Actions 檢查";

#[test]
fn red_ci_goes_back_three_times_then_stops_and_every_try_stays_on_the_branch() {
    let mut r = Rig::new("ghf-red");
    let job = r.open();
    r.site.hub_set(|st| st.faults.ci_default = fake::Ci::Red);
    let (step, why) = r.stopped(job);
    assert_eq!(step, "wait-ci");
    let last = format!("PR #1 版本 {} 的檢查沒過", &r.pr(job).2[..7]);
    assert!(why.contains(&last), "{why}");
    assert_eq!(r.reasons(job, "wait-ci").len(), 4, "退 3 次、第 4 次停下");
    // 每次抄來的紀錄都存下來，網頁與 `job show` 拿不到。
    let logs = r.ci_logs(job);
    assert_eq!(logs.len(), 4, "{logs:?}");
    for log in &logs {
        assert!(log.contains(NO_LOG), "{log}");
    }
    let seen = format!("{}{}", r.on_web(job), job_show(&r.db, job));
    assert!(seen.contains(&last), "沒看到退回的原因：{seen}");
    assert!(!seen.contains(NO_LOG) && !seen.contains("ci_log"), "{seen}");
    let reader = Reader::open(&r.db).unwrap();
    let shown = reader.texts_shown(&[job]).unwrap();
    assert!(shown[&job].iter().all(|t| t.kind != "ci_log"), "{shown:?}");
    let Some(Read::Ok(read)) = reader.job(job).unwrap() else {
        panic!("工作 {job} 讀不出來");
    };
    let handed = (reader.handed(&read.row, &["wait-ci".to_string()])).unwrap();
    assert!(handed[0].texts.is_empty(), "{handed:?}");
    // 每次實作取回後在工作分支上各一顆提交（訊息第二段「collect 第 N 次」）：換回或退回時不還原檔案，改過的都看得到也拿得回來。
    let log = sh_git(
        &r.site.control(job),
        &["log", "--format=%B", "origin/main..HEAD"],
    );
    for n in 1..=4 {
        assert!(log.contains(&format!("collect 第 {n} 次")), "{log}");
    }
    assert_eq!(r.calls("opened "), 1, "同一張 PR 一直用");
    assert_eq!(r.calls("merged "), 0);
}

#[test]
fn approving_merge_by_command_stops_at_merge_and_switching_back_there_follows_github() {
    let mut r = Rig::new("ghf-command");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    // 用指令核准（沒有網頁記下的版本）：合併那格馬上停下請你到網頁按，不退回、不吃次數。
    r.approve(job);
    let (step, why) = r.stopped(job);
    assert_eq!(step, "merge");
    assert!(why.contains("沒有你在網頁按〔合併〕的紀錄"), "{why}");
    assert!(matches!(
        r.status(job),
        Status::WaitingYou {
            why: Why::Broken { .. },
            ..
        }
    ));
    assert_eq!(r.calls("merged "), 0);

    // 停在合併那格、GitHub 上沒合：換過去再換回照收。
    r.publish("第二版");
    r.switch(job, 2, SwitchHow::MoveOn).unwrap();
    r.back(job).unwrap();

    // 同樣停在合併那格，但資料檔記著 GitHub 上已經合了：換回不收，資料檔不變。
    r.switch(job, 2, SwitchHow::MoveOn).unwrap();
    r.sql(&format!(
        "UPDATE prs SET state = 'merged' WHERE job_id = {job}"
    ));
    let before = r.job_rows(job);
    let e = r.back(job).unwrap_err();
    assert!(
        matches!(&e, StoreError::SwitchRefused { problems, .. }
            if problems.iter().any(|p| p.contains("已經走到 merge"))),
        "{e}"
    );
    assert!(e.to_string().contains("不能換回舊版"), "{e}");
    assert_eq!(r.job_rows(job), before);
}

/// 關卡沒標種類的表用指令核准，停在合併那格、缺的只是你按：網頁給〔合併〕、不給〔重試〕，按了記下那一版、接著合進去。
#[test]
fn a_job_stuck_only_for_your_press_merges_from_the_web() {
    let mut r = Rig::new("ghf-unpressed");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    r.approve(job);
    assert_eq!(r.stopped(job).0, "merge");
    let b = r.on_web(job)["buttons"].clone();
    assert_eq!(b["B24"]["can"], true, "{b}");
    assert!(b.get("B21").is_none(), "重跑只會再停一次：{b}");
    let reply = r.press(job, "B24", serde_json::Value::Null);
    assert_eq!(reply["ok"], true, "{reply}");
    r.until_gate(job, "after");
    assert_eq!(r.pr(job).3, "merged");
    assert_eq!(r.calls("merged "), 1);
}

/// 步驟表沒標哪一關是合併：核准照收，走到合併那格派工之前才看得到還有沒談定的，停在那格。談定後按〔合併〕才合。
/// 拿掉 `worker/watch.rs` 組派工單時問的那一句，這支會合進去。
#[test]
fn a_table_without_a_merge_gate_still_waits_for_what_is_being_talked_about() {
    let mut r = Rig::new("ghf-talking");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    r.sort(job, TALKING, None);
    r.approve(job);
    let (step, why) = r.stopped(job);
    assert_eq!(step, "merge");
    assert!(
        why.contains("那時還有 1 件沒談定（排序），所以停下；談定後再按"),
        "{why}"
    );
    let seen = r.on_web(job);
    assert_eq!(seen["buttons"]["B24"]["can"], true, "{seen}");
    assert_eq!(seen["talking"][0]["gist"], "排序");
    let reply = r.press(job, "B24", serde_json::Value::Null);
    assert_eq!(reply["reason"], "told", "{reply}");
    r.sort(job, SETTLED, Some(1));
    assert_eq!(r.calls("merged "), 0);
    assert_eq!(r.press(job, "B24", serde_json::Value::Null)["ok"], true);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
}

/// 他說過的話沒有人分過談定了沒：步驟表沒標哪一關是合併的，停在合併那格；沒有審查那一格、審查被條件跳過的，停在合併那關。
/// 卡上列得出那句，看過按一次就合，不會卡死，也不用按兩次。
#[test]
fn words_nobody_sorted_stop_every_table_once_and_one_press_merges() {
    let skipped = snap_of(&reviewed_first(
        "when = [{ fact = \"changed_lines\", op = \"gt\", value = 50 }]\n",
    ));
    for (name, table, gate, step) in [
        ("no-gate", None, "approve-merge", "merge"),
        (
            "no-review",
            Some(asks_merge()),
            "approve-merge",
            "approve-merge",
        ),
        ("skipped", Some(skipped), "approve-merge", "approve-merge"),
    ] {
        let mut r = Rig::new(&format!("ghf-unsorted-{name}"));
        let job = match table {
            None => r.open(),
            Some(t) => {
                r.publish_snap(t.clone());
                r.open_with(t)
            }
        };
        r.heard_only(job);
        r.until_gate(job, gate);
        if name == "no-gate" {
            r.approve(job);
            let (at, why) = r.stopped(job);
            assert_eq!(at, step);
            assert!(why.contains("沒有人看過談定了沒"), "{why}");
        }
        let seen = r.on_web(job);
        assert_eq!(seen["words"][0]["read"], true, "{name}：{seen}");
        assert_eq!(seen["words"][0]["text"], "先不要合");
        assert_eq!(r.calls("merged "), 0, "{name}");
        let reply = r.press(job, "B24", serde_json::Value::Null);
        assert_eq!(reply["ok"], true, "{name}：{reply}");
        r.until_gate(job, "after");
        assert_eq!(r.calls("merged "), 1, "{name}");
    }
}

/// 正式表那樣的關卡：指令當場不收、停在原地；網頁按〔合併〕照樣合。
#[test]
fn a_marked_merge_gate_refuses_the_command_and_takes_the_web_press() {
    let mut r = Rig::new("ghf-marked");
    r.publish_snap(asks_merge());
    let job = r.open_with(asks_merge());
    r.until_gate(job, "approve-merge");
    let Status::WaitingYou { run, .. } = r.status(job) else {
        panic!()
    };
    let before = r.job_rows(job);
    let cli = Actor::Cli {
        seen: r.version(job),
    };
    let e = send(&r.h, job, Event::Approve { run }, cli).unwrap_err();
    assert!(matches!(e, StoreError::MergeOnWeb { pr: 1, .. }), "{e}");
    assert_eq!(r.job_rows(job), before);
    let reply = r.press(job, "B24", serde_json::Value::Null);
    assert_eq!(reply["ok"], true, "{reply}");
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
}

impl Rig {
    /// 走到等檢查那格剛開始、結果還沒讀進來（資料檔已經有 PR），在網頁勾〔檢查過了就自己合〕。
    fn agree_while_checks_run(&mut self, table: Snapshot) -> JobId {
        self.publish_snap(table.clone());
        let job = self.open_with(table);
        self.until_running(job, "wait-ci");
        let reply = self.press(job, "B25", serde_json::json!({"on": true}));
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(self.on_web(job)["grants"]["merge"], true);
        job
    }

    /// 走到在跑 `name` 那格。
    fn until_running(&mut self, job: JobId, name: &str) {
        self.tick_until(name, |r| {
            matches!(r.status(job), Status::Running { step, .. } if r.step_name(job, step) == name)
        });
    }

    fn tick_until(&mut self, what: &str, done: impl Fn(&Rig) -> bool) {
        let began = Instant::now();
        while !done(self) {
            assert!(began.elapsed() < Duration::from_secs(60), "沒等到：{what}");
            self.engine.tick(cmd_job::now()).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// 在網頁按〔做到好〕（`on`）或〔停〕：那顆要按得動、要收下。
    fn through(&self, job: JobId, on: bool) {
        let seen = self.on_web(job);
        assert_eq!(seen["buttons"]["B83"]["can"], true, "{seen}");
        let reply = self.press(job, "B83", serde_json::json!({"on": on}));
        assert_eq!(reply["ok"], true, "{reply}");
    }

    /// 照 `table` 開一件、按〔做到好〕；合併那格起來時假 GitHub 的檢查改成重跑中，停在那裡等。
    fn open_through(&mut self, table: &str) -> JobId {
        self.sys.behind.borrow_mut().hub = Some(self.site.hub());
        let table = snap_of(table);
        self.publish_snap(table.clone());
        let job = self.open_with(table);
        self.through(job, true);
        job
    }

    fn until_merging(&mut self) {
        self.tick_until("合併那格起來", |r| {
            r.sys.behind.borrow().running.is_some()
        });
    }

    /// 有人把 PR 的分支強制改回 `to`，那一版的檢查是綠的；其他版的檢查也恢復成綠的。
    /// 先倒回再變綠：合併那格同時在另一條執行緒跑，反過來它會趁空把倒回之前那一版合掉。
    fn put_back(&self, job: JobId, to: &str) {
        self.site.reset_remote(&self.branch(job), to);
        self.site.hub_set(|st| {
            st.faults.ci.insert(to.to_string(), fake::Ci::Green);
            st.faults.ci_default = fake::Ci::Green;
        });
    }

    /// 〔做到好〕為什麼停在合併。
    fn why_through_stops(&self, job: JobId) -> Option<ThroughStop> {
        let sql = rusqlite::Connection::open(&self.db).unwrap();
        match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => through_stop(&sql, job, &r.table.unwrap(), &r.row.job).unwrap(),
            other => panic!("{other:?}"),
        }
    }

    fn hub_ci(&self, ci: fake::Ci) {
        self.site.hub_set(|st| st.faults.ci_default = ci);
    }
}

/// 推上去之前有審程式那格、〔做到好〕判得了的表；`when` 接在審程式那格後面（條件，空的是每次都審）。
fn reviewed_first(when: &str) -> String {
    let review = format!(
        "[[step]]\nid = \"review\"\nkind = \"ai\"\nprompt = \"p/review.md\"\ngives = [\"review\"]\n{when}\n"
    );
    let push = "[[step]]\nid = \"push\"";
    flow_table("合併後看一下")
        .replace("title = \"合併\"\n", "title = \"合併\"\nask = \"merge\"\nreject_to = \"implement\"\n")
        .replace(push, &format!("{review}{push}"))
        .replace("[[step]]\nid = \"open-workspace\"", "[facts.guarded]\ntype = \"string\"\nset_by = \"collect\"\n\n[[step]]\nid = \"open-workspace\"")
        .replace("sets = [\"changed_lines\"]", "sets = [\"changed_lines\", \"guarded\"]")
}

/// 開 PR 那格在 GitHub 上開好了、還沒交結果時按〔暫停〕，再拉回本週按〔開始〕：沿用開好的那張，不開第二張，照樣走到合併。
#[test]
fn pausing_while_the_pr_is_being_opened_never_opens_a_second_one() {
    let mut r = Rig::new("ghf-pause-pr");
    r.sys.behind.borrow_mut().lose_pr = true;
    let job = r.open();
    r.tick_until("PR 在 GitHub 上開好", |r| r.calls("opened ") == 1);
    r.until_running(job, "open-pr");
    let press = |r: &Rig, button: &str| {
        let said = r.press(job, button, serde_json::Value::Null);
        assert_eq!(said["ok"], true, "{button}：{said}");
    };
    press(&r, "B22");
    r.tick_until("開 PR 那格被收掉", |r| {
        r.sys.behind.borrow().running.is_none()
    });
    assert!(matches!(r.status(job), Status::Halted { .. }));
    press(&r, "B38");
    press(&r, "B33");
    r.until_gate(job, "approve-merge");
    assert_eq!(r.calls("opened "), 1, "沿用開好的那張");
    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!((r.pr(job).3.as_str(), r.calls("merged ")), ("merged", 1));
}

/// 同一個時間點按〔放棄〕，或先〔暫停〕再〔放棄〕：資料檔沒記到那張 PR，收尾照樣把它關掉。
#[test]
fn dropping_while_the_pr_is_being_opened_still_closes_it() {
    for pause_first in [false, true] {
        let mut r = Rig::new(&format!("ghf-drop-pr-{pause_first}"));
        r.sys.behind.borrow_mut().lose_pr = true;
        let job = r.open();
        r.tick_until("PR 在 GitHub 上開好", |r| r.calls("opened ") == 1);
        r.until_running(job, "open-pr");
        if pause_first {
            let said = r.press(job, "B22", serde_json::Value::Null);
            assert_eq!(said["ok"], true, "{said}");
        }
        let said = r.press(job, "B23", serde_json::json!({"reason": "不做了"}));
        assert_eq!(said["ok"], true, "{said}");
        r.tick_until("收尾做完", |r| {
            let t = Reader::open(&r.db).unwrap().tidy(job).unwrap();
            t.is_some_and(|t| t.state == foreman::store::TidyState::Done)
        });
        assert_eq!(r.calls("closed "), 1, "先暫停：{pause_first}");
    }
}

/// 開著〔做到好〕自己過了合併那關，合併那格在背景等重跑的檢查時按〔停〕：那次執行被收掉，檢查綠了、主分支往前走
/// GitHub 都沒收到合併；按〔合併〕才合一次。停之前就已經合掉的（來不及收），按〔合併〕接著收尾，不合第二次。
#[test]
fn stop_while_the_merge_waits_for_checks_keeps_it_from_merging() {
    let text = reviewed_first("");
    for too_late in [false, true] {
        let mut r = Rig::new(&format!("ghf-stop-{too_late}"));
        let job = r.open_through(&text);
        r.until_merging();
        assert_eq!(r.calls("merged "), 0);
        if too_late {
            r.hub_ci(fake::Ci::Green);
            let began = Instant::now();
            while r.calls("merged ") == 0 {
                assert!(began.elapsed() < Duration::from_secs(60), "沒合");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        r.through(job, false);
        r.tick_until("合併那格被收掉", |r| {
            r.sys.behind.borrow().running.is_none()
        });
        r.hub_ci(fake::Ci::Green);
        if !too_late {
            on_main(&r.site, "news", "news.txt", "x\n");
        }
        for _ in 0..30 {
            r.engine.tick(cmd_job::now()).unwrap();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(r.calls("merged "), usize::from(too_late));
        let (step, why) = r.stopped(job);
        assert_eq!(step, "merge");
        assert!(why.contains("你按了〔停〕"), "{why}");
        let b = r.on_web(job)["buttons"].clone();
        assert_eq!(b["B24"]["can"], true, "{b}");
        assert_eq!(r.press(job, "B24", serde_json::Value::Null)["ok"], true);
        r.until_gate(job, "after");
        assert_eq!((r.pr(job).3.as_str(), r.calls("merged ")), ("merged", 1));
    }
}

/// 合併那格在等檢查時他說「我再想想」：那次執行真的被收掉，檢查綠了也不合；談定後按〔合併〕才合一次。
#[test]
fn thinking_again_while_the_merge_waits_for_checks_keeps_it_from_merging() {
    let mut r = Rig::new("ghf-talking-stop");
    let job = r.open_through(&reviewed_first(""));
    r.until_merging();
    assert!(r.sort(job, TALKING, None).taken.halted);
    r.tick_until("合併那格被收掉", |r| {
        r.sys.behind.borrow().running.is_none()
    });
    r.hub_ci(fake::Ci::Green);
    for _ in 0..30 {
        r.engine.tick(cmd_job::now()).unwrap();
        // 秒數證明沒發生：檢查變綠之後，收掉的那次不會再去合。
        std::thread::sleep(Duration::from_millis(10));
    }
    let (step, why) = r.stopped(job);
    assert_eq!((step.as_str(), r.calls("merged ")), ("merge", 0));
    assert!(why.contains("那時還有 1 件沒談定（排序）"), "{why}");
    r.sort(job, SETTLED, Some(1));
    assert_eq!(r.press(job, "B24", serde_json::Value::Null)["ok"], true);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
}

/// 正式表那樣、取回之後先在這台電腦跑檢查的表。
fn checks_first() -> Snapshot {
    let step = "[[step]]\nid = \"checks\"\nkind = \"program\"\naction = \"run-checks\"\n\
                on_fail = { back_to = \"implement\", max = 1 }\n\n";
    let push = "[[step]]\nid = \"push\"";
    let text = flow_table("合併後看一下")
        .replace("title = \"合併\"\n", "title = \"合併\"\nask = \"merge\"\n")
        .replace(push, &format!("{step}{push}"));
    assert!(text.contains("run-checks"));
    snap_of(&text)
}

/// 登記一支會過的檢查腳本，開一件，GitHub 沒開機器替它跑檢查。`ahead` 先勾〔檢查過了就自己合〕。
fn without_machines(r: &mut Rig, ahead: bool) -> JobId {
    let script = "#!/bin/sh\nprintf '{\"format\":1,\"total\":5,\"red\":[],\"skipped\":[\"x\"]}' > \"$FOREMAN_REPORT\"\n";
    r.site
        .on_main("checks", &[("check.sh", Some(script.as_bytes()))]);
    let mut project = r.site.project();
    project.checks = Some("check.sh".to_string());
    r.h.set_project(project, By::Program).unwrap();
    store_common::mark_checked(&r.db, "demo");
    std::fs::write(r.site.dir.join("no-machines"), "").unwrap();
    if ahead {
        return r.agree_while_checks_run(checks_first());
    }
    r.publish_snap(checks_first());
    r.open_with(checks_first())
}

/// GitHub 沒開機器：「跑檢查」那格整套跑過的結果從資料檔帶到等檢查與合併，照常停下等你按、按了就合，留言一則。
/// 先勾〔檢查過了就自己合〕的不停下來問，一樣留了言才合。
#[test]
fn a_job_github_never_checked_merges_on_the_local_result() {
    for ahead in [false, true] {
        let mut r = Rig::new(&format!("ghf-local-{ahead}"));
        let job = without_machines(&mut r, ahead);
        let local_only = |r: &Rig| {
            let sql = format!("SELECT local_only FROM prs WHERE job_id = {job}");
            flow_common::query(&r.db, &sql)
        };
        if !ahead {
            r.until_gate(job, "approve-merge");
            assert_eq!((r.pr(job).3.as_str(), r.calls("merged ")), ("mergeable", 0));
            assert_eq!(local_only(&r), ["1"], "停在合併時要說得出是靠這台電腦判的");
            r.press_merge(job);
        }
        r.until_gate(job, "after");
        assert_eq!(local_only(&r), ["0"], "合完交回的要蓋掉，不沿用舊值");
        let calls = r.site.hub_state().calls;
        assert_eq!(calls, ["opened 1", "commented 1", "merged 1"], "{ahead}");
        let said = &r.site.hub_state().prs[0].comments[0];
        assert!(said.contains("共 5 個，過 4 個，跳過 1 個；"), "{said}");
    }
}

/// 專案在 GitHub 上沒有自動檢查：從派工走到合併，等檢查那格等過一次，合併那張派工單帶得到，不再等。
#[test]
fn a_project_without_checks_goes_all_the_way() {
    let mut r = Rig::new("ghf-no-checks");
    let job = without_machines(&mut r, false);
    std::fs::remove_file(r.site.dir.join("no-machines")).unwrap();
    r.hub_ci(fake::Ci::None);
    r.until_gate(job, "approve-merge");
    r.press_merge(job);
    r.until_gate(job, "after");
    let calls = r.site.hub_state().calls;
    assert_eq!(calls, ["opened 1", "commented 1", "merged 1"]);
    let said = &r.site.hub_state().prs[0].comments[0];
    assert!(
        said.starts_with("這個專案在 GitHub 上沒有自動檢查"),
        "{said}"
    );
    let runs = std::fs::read_dir(foreman::cmd_run::runs_dir(&r.db)).unwrap();
    let orders = runs.filter_map(|d| {
        program_message::read_order(&d.unwrap().path())
            .ok()
            .flatten()
    });
    let mut told: Vec<(String, bool)> = orders
        .filter(|o| ["wait-ci", "merge"].contains(&o.action.as_str()))
        .map(|o| (o.action, o.workspace.unwrap().github.unwrap().local_only))
        .collect();
    told.sort();
    assert_eq!(
        told,
        [("merge".to_string(), true), ("wait-ci".to_string(), false)]
    );
}

/// 「跑檢查」那格的腳本留了關給 GitHub：名單經資料檔帶進等檢查與合併兩格的派工單（`left`），別格不帶。
/// GitHub 上那一關綠了照常停在合併、按了就合。名單帶丟了，兩格就不核對（`github/left.rs`），沒人測過的也會合進去。
#[test]
fn the_names_left_to_github_reach_the_two_checking_steps() {
    let mut r = Rig::new("ghf-left");
    let script = "#!/bin/sh\nprintf '{\"format\":1,\"total\":5,\"red\":[],\"skipped\":[],\"left\":[\"test\"]}' > \"$FOREMAN_REPORT\"\n";
    r.site
        .on_main("checks", &[("check.sh", Some(script.as_bytes()))]);
    let mut project = r.site.project();
    project.checks = Some("check.sh".to_string());
    r.h.set_project(project, By::Program).unwrap();
    store_common::mark_checked(&r.db, "demo");
    r.publish_snap(checks_first());
    let job = r.open_with(checks_first());
    r.until_gate(job, "approve-merge");
    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(r.site.hub_state().calls, ["opened 1", "merged 1"]);
    let runs = std::fs::read_dir(foreman::cmd_run::runs_dir(&r.db)).unwrap();
    let orders = runs.filter_map(|d| {
        program_message::read_order(&d.unwrap().path())
            .ok()
            .flatten()
    });
    let mut told: Vec<(String, Vec<String>)> = orders
        .filter_map(|o| {
            let github = o.workspace?.github?;
            Some((o.action, github.left))
        })
        .collect();
    told.sort();
    told.dedup();
    let test = vec!["test".to_string()];
    for (action, left) in &told {
        let want = if ["wait-ci", "merge"].contains(&action.as_str()) {
            test.clone()
        } else {
            Vec::new()
        };
        assert_eq!(left, &want, "{action}：{told:?}");
    }
    let seen: Vec<&str> = told.iter().map(|(a, _)| a.as_str()).collect();
    assert!(
        seen.contains(&"wait-ci") && seen.contains(&"merge"),
        "{told:?}"
    );
}

/// 按了〔合併〕、主分支又往前走、GitHub 沒開機器：在這台電腦整套再檢查一次，過了自己合完。沒過、腳本沒交出結果不停，
/// 不按任何鈕就到 AI，題目裡看得到沒過的是什麼；AI 改好停在合併，再按一次合一次。
/// 主分支自己壞了、AI 改不好的停在跑檢查，一次都不合；主分支修好後按〔重試〕走得完。
/// 腳本跑的是主分支那一版，所以讓主分支那次改動把它換成會紅的：AI 第 2 版的 `src/lib.rs` 才過，`always` 的一直不過。
#[test]
fn a_moved_main_goes_all_the_way() {
    let script = |bad: &str| {
        format!(
            "#!/bin/sh\n{bad}printf '{{\"format\":1,\"total\":5,\"red\":[],\"skipped\":[]}}' > \"$FOREMAN_REPORT\"\n"
        )
    };
    let red = "{ printf '{\"format\":1,\"total\":5,\"red\":[\"a::b\"],\"skipped\":[]}' > \"$FOREMAN_REPORT\"; echo 哪裡錯了; exit 1; }";
    let first = "grep -q '{ 1; }' src/lib.rs &&";
    for (name, bad, part) in [
        ("good", None, ""),
        (
            "red",
            Some(format!("{first} {red}\n")),
            "檢查沒過：1 個紅（單獨重跑還是紅）：a::b。",
        ),
        (
            "silent",
            Some(format!("{first} exit 1\n")),
            "檢查腳本沒寫出看得懂的回報",
        ),
        (
            "always",
            Some(format!("{red}\n")),
            "檢查沒過：1 個紅（單獨重跑還是紅）：a::b。",
        ),
    ] {
        let mut r = Rig::new(&format!("ghf-again-{name}"));
        let job = without_machines(&mut r, false);
        r.until_gate(job, "approve-merge");
        let text = bad.as_deref().map(script);
        let (path, text) = text
            .as_deref()
            .map_or(("news.txt", "別件的\n"), |s| ("check.sh", s));
        on_main(&r.site, "news", path, text);
        r.press_merge(job);
        let full =
            format!("SELECT outcome FROM checks WHERE job_id = {job} AND full = 1 ORDER BY run");
        if name == "good" {
            r.until_gate(job, "after");
            assert_eq!(r.calls("merged "), 1);
            assert_eq!(flow_common::query(&r.db, &full), ["passed", "passed"]);
            let said = r.site.hub_state().prs[0].comments.clone();
            assert!(said.last().unwrap().contains(&r.pr(job).2), "{said:?}");
            continue;
        }
        if name == "always" {
            let (step, why) = r.stopped(job);
            assert_eq!((step.as_str(), r.calls("merged ")), ("checks", 0), "{why}");
            on_main(&r.site, "fixed", "check.sh", &script(""));
            r.retry(job);
            r.until_gate(job, "approve-merge");
        } else {
            r.until_gate(job, "approve-merge");
            let rows = flow_common::query(&r.db, &full);
            assert_eq!(rows, ["passed", "failed", "passed"], "{name}");
        }
        assert_eq!(r.calls("merged "), 0, "{name}");
        // 只退一次：合併那格的原因帶輸出，等檢查那格的一句說得出是哪個。
        let why = r.reasons(job, "merge");
        assert_eq!(why.len(), 1, "{name}：{why:?}");
        assert!(why[0].contains(part), "{name}：{why:?}");
        let waited = r.reasons(job, "wait-ci");
        let short = match name {
            "silent" => "同樣的內容剛才在這台電腦檢查，腳本沒交出結果。",
            _ => "同樣的內容剛才在這台電腦檢查，沒過的是 a::b。",
        };
        assert_eq!(waited.len(), 1, "{name}：{waited:?}");
        assert!(waited[0].contains(short), "{name}：{waited:?}");
        let runs = foreman::cmd_run::runs_dir(&r.db);
        let told = std::fs::read_dir(runs).unwrap().any(|d| {
            let order = read_order(&d.unwrap().path()).ok().flatten();
            order.is_some_and(|o| {
                let text = format!("{o:?}");
                o.step_name == "implement"
                    && o.entry == 2
                    && [part, short, "不要改檢查腳本與 .github/", "主分支自己壞的"]
                        .iter()
                        .all(|p| text.contains(p))
            })
        });
        assert!(told, "{name}：AI 的題目裡沒有沒過的是什麼");
        r.press_merge(job);
        r.until_gate(job, "after");
        assert_eq!(r.calls("merged "), 1, "{name}");
    }
}

/// 帶給等檢查與合併的看最近一次：整套過的放過的那欄，沒過的放沒過的那欄、帶測試名，停下的兩欄都空；
/// 只挑一部分過了的放過的那欄、標成只挑一部分（不能代替 GitHub），沒過、停下兩欄都空，不帶更早那次整套的；
/// 開跑之後重新登記過要看得出來。
#[test]
fn only_the_latest_full_pass_is_carried() {
    let mut r = Rig::new("ghf-last-full");
    let job = without_machines(&mut r, false);
    r.until_gate(job, "approve-merge");
    let read = || {
        let (pass, red) = Reader::open(&r.db).unwrap().last_full_local(job).unwrap();
        let red = red.map(|l| (l.head, l.names, l.re_registered));
        let pass = pass.map(|p| {
            (
                p.total,
                p.skipped,
                p.flaky,
                p.script_changed,
                p.re_registered,
                p.picked,
            )
        });
        (pass, red)
    };
    let good = (Some((5, 1, 0, false, false, false)), None);
    assert_eq!(read(), good);

    // 開跑那一刻、跑到一半、跑完之後重新登記都算；開跑之前的不算。
    let run = format!("(SELECT run FROM checks WHERE job_id = {job})");
    let began = format!("(SELECT started_at FROM runs WHERE job_id = {job} AND run = {run})");
    for (plus, changed) in [(-1, false), (0, true), (1, true)] {
        r.sql(&format!(
            "UPDATE projects SET updated_at = {began} + {plus}"
        ));
        assert_eq!(read().0.unwrap().4, changed, "開跑時間加 {plus}");
    }
    r.sql(&format!("UPDATE projects SET updated_at = {began} - 1"));

    // 之後又跑了一次：看最新那次，紅了、停下就不帶前一次的，對不到那次執行當成重新登記過。
    // 只挑一部分過了的帶成只挑一部分；只挑一部分沒過的不放進沒過那欄（那欄只放整套的）。
    let red = ("x".to_string(), vec!["r".to_string()], true);
    for (full, outcome, want) in [
        (0, "passed", (Some((9, 0, 1, false, true, true)), None)),
        (0, "failed", (None, None)),
        (0, "stopped", (None, None)),
        (1, "failed", (None, Some(red))),
        (1, "stopped", (None, None)),
        (1, "passed", (Some((9, 0, 1, false, true, false)), None)),
    ] {
        r.sql(&format!(
            "INSERT OR REPLACE INTO checks (job_id, run, place, total, red, skipped, flaky, at, head, full, script_changed, outcome) \
             VALUES ({job}, 900, 'local', 9, '[\"r\"]', '[]', '[\"a\",\"a\"]', 1, 'x', {full}, 0, '{outcome}')"
        ));
        assert_eq!(read(), want, "full {full}、{outcome}");
    }
    // 看不出改沒改到腳本，當成改了；GitHub 上跑的不算這台電腦的。
    r.sql("UPDATE checks SET script_changed = NULL WHERE run = 900");
    assert_eq!(read(), (Some((9, 0, 1, true, true, false)), None));
    r.sql("UPDATE checks SET place = 'ci' WHERE run = 900");
    assert_eq!(read(), good);
}

/// 〔檢查過了就自己合〕：勾了之後沒有新改動，檢查一過就自己合，不停下等你。
#[test]
fn agreeing_ahead_merges_by_itself_when_nothing_new_was_pushed() {
    let mut r = Rig::new("ghf-ahead");
    let job = r.agree_while_checks_run(asks_merge());
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
}

/// 勾了之後檢查紅、AI 重做推了第二版：檢查綠了也不合，停下重新等你按。
#[test]
fn agreeing_ahead_does_not_cover_what_the_ai_redid() {
    let mut r = Rig::new("ghf-ahead-redo");
    r.site
        .hub_set(|st| st.faults.ci_default = foreman::github::fake::Ci::Red);
    let job = r.agree_while_checks_run(asks_merge());
    let agreed = r.pr(job).2;
    // 等檢查紅的結果真的讀進來、退回實作了，才讓之後的檢查變綠：太早改綠，紅的那一輪根本不會發生。
    let began = Instant::now();
    while r.reasons(job, "wait-ci").is_empty() {
        assert!(began.elapsed() < Duration::from_secs(60), "檢查沒有紅");
        r.engine.tick(cmd_job::now()).unwrap();
    }
    assert_eq!(r.pr(job).2, agreed);
    r.site.hub_set(|st| st.faults.ci_default = fake::Ci::Green);
    r.until_gate(job, "approve-merge");
    assert_ne!(r.pr(job).2, agreed, "AI 重做推了新的一版");
    assert_eq!(r.calls("merged "), 0, "你沒看過的那一版不能合");
    assert_eq!(r.on_web(job)["grants"]["merge"], false);
    assert_eq!(r.press(job, "B24", serde_json::Value::Null)["ok"], true);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
}

/// 勾了之後有人（或 AI 自己）直接往 PR 分支推一顆：不合，停下重新等你按。
#[test]
fn agreeing_ahead_does_not_cover_a_commit_pushed_to_the_branch() {
    let mut r = Rig::new("ghf-ahead-push");
    let job = r.agree_while_checks_run(asks_merge());
    let b = sh_git(&r.site.control(job), &["branch", "--show-current"]);
    let other = r.site.push_other(b.trim(), "other.txt");
    r.until_gate(job, "approve-merge");
    assert_eq!(r.pr(job).2, other);
    assert_eq!(r.calls("merged "), 0);
    assert_eq!(r.main_file("other.txt"), None);
    assert_eq!(r.press(job, "B24", serde_json::Value::Null)["ok"], true);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
}

#[test]
fn a_merged_job_cannot_go_back_before_the_merge() {
    let mut r = Rig::new("ghf-merged");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(r.pr(job).3, "merged");

    // 換到新版、退回合併前：不收，資料檔不變。
    r.publish("第二版");
    let before = r.job_rows(job);
    let e = r
        .switch(
            job,
            2,
            SwitchHow::MoveBack {
                to: "implement".to_string(),
            },
        )
        .unwrap_err();
    assert!(e.to_string().contains("已經走到 merge"), "{e}");
    assert_eq!(r.job_rows(job), before);

    // 換到新版、位置仍在合併後面：收；換回後也仍在合併後面：收。
    r.switch(job, 2, SwitchHow::MoveOn).unwrap();
    r.back(job).unwrap();
    r.until_gate(job, "after");
    assert_eq!((r.calls("opened "), r.calls("merged ")), (1, 1));
}

#[test]
fn two_jobs_changing_different_parts_of_one_file_both_merge_without_a_second_press() {
    let mut r = Rig::new("ghf-two");
    // 主分支上的檔有好幾行：第一件改第一行、第二件改最後一行。
    on_main(
        &r.site,
        "lines",
        "src/lib.rs",
        "pub fn a() {}\n\n// 中間\n// 中間\n\npub fn b() {}\n",
    );
    let one = r.open();
    let two = r.open_with(snap("合併後看一下"));
    r.until_gate(one, "approve-merge");
    r.until_gate(two, "approve-merge");
    r.press_merge(one);
    r.until_gate(one, "after");
    let pressed = r.press_merge(two);
    r.until_gate(two, "after");
    assert_eq!(r.calls("merged "), 2);
    let main = r.main_file("src/lib.rs").unwrap();
    assert!(
        main.contains("pub fn a() { 1; }") && main.contains("pub fn b() { 1; }"),
        "{main}"
    );
    let (_, _, head, state) = r.pr(two);
    assert_eq!(state, "merged");
    assert_eq!(
        parents_of(&r, two, &head)[0],
        pressed,
        "從你按的那一版併主分支"
    );
    let carried = flow_common::query(
        &r.db,
        &format!("SELECT carried_head FROM prs WHERE job_id = {two}"),
    );
    assert_eq!(carried, [head], "自己併的那一版寫進 carried_head");
    assert!(r.reasons(two, "merge").is_empty(), "第二件沒有停下");
}

#[test]
fn red_ci_on_the_merged_in_version_goes_back_to_implement_and_stops_for_your_press() {
    let mut r = Rig::new("ghf-carried-red");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    let h = r.pr(job).2;
    on_main(&r.site, "news", "news.txt", "別件的\n");
    r.site.hub_set(|st| {
        st.faults.ci.insert(h.clone(), fake::Ci::Green);
        st.faults.red_next_new = 1;
    });
    r.press_merge(job);
    r.until_gate(job, "approve-merge");
    let why = r.reasons(job, "merge");
    assert!(
        why.iter()
            .any(|w| w.contains("把主分支併進來的那一版") && w.contains("檢查沒過")),
        "{why:?}"
    );
    assert_eq!(r.calls("merged "), 0);
    // 等 CI 那格看到紅、退回實作；取回接在自己併的那一版後面（AI 那份跟上了，沒停在「沒跟上」）。
    assert_eq!(r.reasons(job, "wait-ci").len(), 1);
    let head = r.pr(job).2;
    let carried = parents_of(&r, job, &head)[0].clone();
    assert_eq!(
        parents_of(&r, job, &carried).len(),
        2,
        "新的一版接在自己併的那一版後面"
    );
    // 你按了才合，主分支上兩邊的改動都在。
    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
    assert_eq!(r.main_file("news.txt").as_deref(), Some("別件的\n"));
    assert_eq!(
        r.main_file("src/lib.rs").as_deref(),
        Some("pub fn a() { 2; }\n")
    );
}

#[test]
fn a_text_conflict_goes_to_the_ai_and_the_resolved_commit_has_two_parents() {
    let mut r = Rig::new("ghf-conflict");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    let m = on_main(&r.site, "same", "src/lib.rs", "pub fn a() { 9; }\n");
    std::fs::write(r.site.dir.join("keep-markers"), "").unwrap();
    r.press_merge(job);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.calls("merged "), 0, "解完要你重新按");
    let merge_why = r.reasons(job, "merge");
    assert!(
        merge_why.len() == 1 && merge_why[0].contains("src/lib.rs"),
        "{merge_why:?}"
    );
    let collect_why = r.reasons(job, "collect");
    assert!(
        collect_why.len() == 1
            && collect_why[0].contains("還留著衝突記號")
            && collect_why[0].contains("src/lib.rs 第 1 行"),
        "留著記號交，取回不過：{collect_why:?}"
    );
    let head = r.pr(job).2;
    let p = parents_of(&r, job, &head);
    assert_eq!(p.len(), 2, "取回的提交有兩個上一個");
    assert_eq!(p[1], m);
    assert!(
        sh_git(&r.site.control(job), &["show", "-s", "--format=%B", &head])
            .contains("衝突由 AI 解"),
    );
    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
    assert_eq!(
        r.main_file("src/lib.rs").as_deref(),
        Some("pub fn a() { 解好; }\n")
    );
}

#[test]
fn without_on_conflict_a_conflict_stops_at_merge_and_retry_runs_merge_again() {
    let mut r = Rig::new("ghf-no-on-conflict");
    r.publish_snap(without_on_conflict());
    let job = r.open_with(without_on_conflict());
    r.until_gate(job, "approve-merge");
    on_main(&r.site, "same", "src/lib.rs", "pub fn a() { 9; }\n");
    r.press_merge(job);
    let (step, why) = r.stopped(job);
    assert_eq!(step, "merge");
    assert!(
        why.contains("步驟表沒寫衝突時退回哪裡") && why.contains("src/lib.rs"),
        "{why}"
    );
    assert!(matches!(
        r.status(job),
        Status::WaitingYou {
            why: Why::Broken { .. },
            ..
        }
    ));
    let Status::WaitingYou { run, .. } = r.status(job) else {
        unreachable!()
    };
    send(
        &r.h,
        job,
        Event::Retry { run },
        Actor::Cli {
            seen: r.version(job),
        },
    )
    .unwrap();
    let (step, _) = r.stopped(job);
    assert_eq!(step, "merge", "按重試重跑合併那格，不是去等 CI");
    assert_eq!(r.reasons(job, "merge").len(), 2);
    assert_eq!(r.reasons(job, "wait-ci").len(), 0);
    assert_eq!(r.calls("merged "), 0);
}

#[test]
fn someone_elses_version_conflicting_with_main_is_resolved_on_top_of_it() {
    let mut r = Rig::new("ghf-other-conflict");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    let b = sh_git(&r.site.control(job), &["branch", "--show-current"]);
    let other = r.site.push_other(b.trim(), "other.txt");
    // 你按了合併，合併那格看到多了別人推的那一版：退回等 CI，重新停下等你（資料檔記下那一版）。
    r.press_merge(job);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.pr(job).2, other);
    let m = on_main(&r.site, "same", "src/lib.rs", "pub fn a() { 9; }\n");
    // AI 全選這件的寫法：內容跟這件一樣，取回照樣存兩個上一個的提交。
    std::fs::write(r.site.dir.join("take-mine"), "").unwrap();
    assert_eq!(r.press_merge(job), other);
    r.until_gate(job, "approve-merge");
    let head = r.pr(job).2;
    assert_eq!(parents_of(&r, job, &head), [other.clone(), m]);
    // 控制程式那份已經接在別人那一版後面了，清單照樣記著它；AI 解出來的那個不算。
    assert_eq!(
        r.others(job),
        std::slice::from_ref(&other),
        "衝突解完提醒不能自己消失"
    );
    let tree = |c: &str| {
        sh_git(
            &r.site.control(job),
            &["rev-parse", &format!("{c}^{{tree}}")],
        )
    };
    assert_eq!(tree(&head), tree(&other), "內容跟這件一樣");
    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
    assert_eq!(
        r.main_file("src/lib.rs").as_deref(),
        Some("pub fn a() { 1; }\n")
    );
    assert!(r.main_file("other.txt").is_some());
}

#[test]
fn taking_back_merge_ahead_makes_the_merged_in_version_need_your_press_until_you_press_again() {
    let mut r = Rig::new("ghf-grant");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    r.press_merge(job);
    // 你取消勾〔先同意合併〕（按鈕之後的線做，這裡直接寫資料檔），晚於按〔合併〕。
    std::thread::sleep(Duration::from_millis(5));
    r.sql(&format!(
        "INSERT INTO grants (job_id, what, given, head, actor, at) VALUES ({job}, 'merge', 0, NULL, 'web', {})",
        cmd_job::now()
    ));
    on_main(&r.site, "news", "news.txt", "x\n");
    r.until_gate(job, "approve-merge");
    let why = r.reasons(job, "merge");
    assert!(
        why.iter().any(|w| w.contains("在同意合併之後換了一版")),
        "{why:?}"
    );
    assert_eq!(r.calls("merged "), 0, "自己併的那一版不算你同意的");
    // 再按一次〔合併〕：之後主分支再動，自己併的又算。
    std::thread::sleep(Duration::from_millis(5));
    r.press_merge(job);
    on_main(&r.site, "more", "more.txt", "y\n");
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
    assert!(r.main_file("more.txt").is_some() && r.main_file("news.txt").is_some());
}

/// 別人推的提交裡有金鑰、主分支又往前走：停在合併那格。照原因裡那行指令從 PR 拿掉、按〔放行重跑〕：走回合併卡、清單空，
/// 再按就合，金鑰沒進主分支。先併主分支再查的話，拿掉之後會停在「對不上」，這支會紅。
#[test]
fn taking_the_key_out_with_the_printed_command_gets_back_to_the_merge_card() {
    let mut r = Rig::new("ghf-key");
    r.publish_snap(asks_merge());
    let job = r.open_with(asks_merge());
    r.until_gate(job, "approve-merge");
    let b = r.branch(job);
    let ours = r.pr(job).2;
    let key = format!("{}abc123", workspace_common::fake_gitleaks::MARK);
    r.site
        .push_other_with(&b, "key.txt", &format!("{key}\n"), "加設定");
    r.press_merge(job);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.others(job).len(), 1);
    on_main(&r.site, "news", "news.txt", "別件的\n");
    r.press_merge(job);
    let (step, why) = r.stopped(job);
    assert_eq!(step, "merge");
    assert!(why.contains("查到金鑰") && !why.contains(&key), "{why}");
    assert_eq!(r.calls("merged "), 0);
    // 網頁拿得到畫面要的兩樣：哪幾個提交、停在合併那格。
    let web = r.on_web(job);
    assert_eq!(web["pr"]["others"][0]["title"], "加設定", "{web}");
    assert_eq!(web["you"]["detail"]["at_merge"], true, "{web}");

    let line = why.lines().find(|l| l.starts_with("git fetch ")).unwrap();
    let o = std::process::Command::new("sh")
        .args(["-c", line])
        .current_dir(&r.site.user)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(r.site.remote_branch(&b), Some(ours));

    let reply = r.press(job, "B21", serde_json::Value::Null);
    assert_eq!(reply["ok"], true, "{reply}");
    r.until_gate(job, "approve-merge");
    assert!(r.others(job).is_empty(), "拿掉的不再列");
    assert_eq!(r.calls("merged "), 0, "拿掉之後那一版要你再按");
    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
    assert_eq!(r.main_file("key.txt"), None);
    assert!(r.main_file("news.txt").is_some());
}

/// 〔退回去修〕：AI 改完要推時，PR 上有別人的提交，停在推分支、不蓋掉它；把它拿掉後重跑，走回合併卡。
#[test]
fn sending_back_never_overwrites_someone_elses_commit() {
    let mut r = Rig::new("ghf-return");
    r.publish_snap(returns_to_implement());
    let job = r.open_with(returns_to_implement());
    r.until_gate(job, "approve-merge");
    let b = r.branch(job);
    let ours = r.pr(job).2;
    let other = r.site.push_other(&b, "other.txt");
    r.press_merge(job);
    r.until_gate(job, "approve-merge");
    let reply = r.press(job, "B26", serde_json::json!({"reason": "名字改短"}));
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(r.stopped(job).0, "push");
    assert_eq!(r.on_web(job)["you"]["detail"]["at_merge"], false);
    assert_eq!(r.site.remote_branch(&b), Some(other), "別人那個還在");
    r.site.reset_remote(&b, &ours);
    let reply = r.press(job, "B21", serde_json::Value::Null);
    assert_eq!(reply["ok"], true, "{reply}");
    r.until_gate(job, "approve-merge");
    assert!(r.others(job).is_empty());
    assert_eq!(r.calls("merged "), 0);
}

/// 含別人提交的那一版檢查變紅而停下，按〔送回去修〕：退回等檢查、看到同一個紅、交給 AI、停在推分支，別人那個還在。
/// 失敗卡上那句「AI 改不到別人推的提交」講的就是這個。
#[test]
fn sending_back_a_red_version_with_someone_elses_commit_stops_at_push() {
    let mut r = Rig::new("ghf-other-red");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    let b = r.branch(job);
    let other = r.site.push_other(&b, "other.txt");
    r.press_merge(job);
    r.until_gate(job, "approve-merge");
    r.site.hub_set(|st| {
        st.faults.ci.insert(other.clone(), fake::Ci::Red);
    });
    r.press_merge(job);
    let (step, why) = r.stopped(job);
    assert_eq!(step, "merge", "{why}");
    assert!(why.contains("程式不會自己改"), "{why}");
    let reply = r.press(job, "B77", serde_json::json!({"text": "看一下"}));
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(r.stopped(job).0, "push");
    assert_eq!(r.reasons(job, "wait-ci").len(), 1);
    assert_eq!(r.site.remote_branch(&b), Some(other));
    assert_eq!(r.calls("merged "), 0);
}

/// 衝突解完、別人的提交已經收進控制程式那份：同意後檢查變紅就退回給 AI（它改得到、推得上去），不停在失敗卡。
#[test]
fn a_red_check_after_the_conflict_is_resolved_goes_back_to_the_ai() {
    let mut r = Rig::new("ghf-resolved-red");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    let b = r.branch(job);
    let other = r.site.push_other(&b, "other.txt");
    r.press_merge(job);
    r.until_gate(job, "approve-merge");
    on_main(&r.site, "same", "src/lib.rs", "pub fn a() { 9; }\n");
    r.press_merge(job);
    r.until_gate(job, "approve-merge");
    let resolved = r.pr(job).2;
    r.site.hub_set(|st| {
        st.faults.ci.insert(resolved.clone(), fake::Ci::Red);
    });
    r.press_merge(job);
    r.until_gate(job, "approve-merge");
    let why = r.reasons(job, "merge").pop().unwrap();
    assert!(
        why.contains("現在這一版") && why.contains("檢查沒過"),
        "{why}"
    );
    let fixed = r.pr(job).2;
    assert_eq!(parents_of(&r, job, &fixed), [resolved], "AI 接著改、推上去");
    assert_eq!(r.others(job), [other]);
    let carried = flow_common::query(
        &r.db,
        &format!("SELECT coalesce(carried_head, '') FROM prs WHERE job_id = {job}"),
    );
    assert_eq!(carried, [""], "那一版不是程式自己併主分支做的");
    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
}

/// 你先勾〔檢查過了就自己合〕同意了 H，之後別人推了帶金鑰的 F、H 那輪檢查沒過（常因此被取消）。照指令拿掉 F 退回到 H、
/// 按〔放行重跑〕：H 是你同意過的，但檢查沒過就不能合。
#[test]
fn going_back_to_a_version_you_agreed_to_still_needs_its_checks() {
    let mut r = Rig::new("ghf-back-red");
    let job = r.agree_while_checks_run(asks_merge());
    let agreed = r.pr(job).2;
    let b = r.branch(job);
    let key = format!("{}abc123\n", workspace_common::fake_gitleaks::MARK);
    let other = r.site.push_other_with(&b, "key.txt", &key, "加設定");
    r.until_gate(job, "approve-merge");
    assert_eq!(r.pr(job).2, other);
    r.press_merge(job);
    assert_eq!(r.stopped(job).0, "merge");
    r.site.reset_remote(&b, &agreed);
    // 這一版的檢查紅一次：退回、AI 重做，之後的新版要你重按。
    r.site.hub_set(|st| {
        st.faults.ci.insert(agreed.clone(), fake::Ci::Red);
    });
    let reply = r.press(job, "B21", serde_json::Value::Null);
    assert_eq!(reply["ok"], true, "{reply}");
    r.until_gate(job, "approve-merge");
    assert_eq!(r.calls("merged "), 0, "檢查沒過的那一版不能合");
    assert_ne!(r.pr(job).2, agreed);
}

/// 等檢查時主分支改了同一行：不用按，工作自己回實作、解完停在合併；按一次就合，合併只有一次。
#[test]
fn a_conflict_found_while_waiting_for_checks_needs_only_one_press() {
    let mut r = Rig::new("ghf-wait-conflict");
    r.main_moves(1);
    let job = r.open();
    r.until_gate(job, "approve-merge");
    let why = r.reasons(job, "wait-ci");
    assert!(why.len() == 1 && why[0].contains("src/lib.rs"), "{why:?}");
    assert_eq!((r.calls("opened "), r.calls("merged ")), (1, 0));
    let head = r.pr(job).2;
    let main = r.site.remote_branch("main").unwrap();
    assert_eq!(parents_of(&r, job, &head)[1], main, "主分支那個併進來了");
    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
    let text = r.main_file("src/lib.rs").unwrap();
    assert_eq!(text, "pub fn a() { 解好; }\n");
}

/// 先勾〔檢查過了就自己合〕、等檢查時碰到衝突、AI 解完是新的一版，而這份表沒有審程式那格：沒有人審過，停下等你按。
#[test]
fn agreeing_ahead_does_not_cover_a_conflict_the_ai_resolved() {
    let mut r = Rig::new("ghf-wait-conflict-ahead");
    r.main_moves(1);
    let job = r.agree_while_checks_run(asks_merge());
    let agreed = r.pr(job).2;
    r.until_gate(job, "approve-merge");
    assert_eq!(r.reasons(job, "wait-ci").len(), 1);
    assert_ne!(r.pr(job).2, agreed);
    assert_eq!(r.calls("merged "), 0, "AI 解過的那一版你還沒看過");
    assert_eq!(r.press(job, "B24", serde_json::Value::Null)["ok"], true);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
}

/// 開著〔做到好〕，等檢查時碰到衝突、AI 解完：重新審過才自己合；行數變少、審程式那格被跳過的，停在合併等你按。
#[test]
fn going_all_the_way_merges_a_resolved_conflict_only_after_a_new_review() {
    for again in [true, false] {
        let mut r = Rig::new(&format!("ghf-wait-conflict-through-{again}"));
        // 第一次改 3 行、解完衝突剩 2 行：有條件的那張表第二次就不審了。
        let when = "when = [{ fact = \"changed_lines\", op = \"gt\", value = 2 }]\n";
        let table = snap_of(&reviewed_first(if again { "" } else { when }));
        std::fs::write(r.site.dir.join("one-more-line"), "").unwrap();
        r.main_moves(1);
        r.publish_snap(table.clone());
        let job = r.open_with(table);
        r.through(job, true);
        r.until_gate(job, if again { "after" } else { "approve-merge" });
        assert_eq!(r.reasons(job, "wait-ci").len(), 1, "碰到一次衝突");
        let review = (0..20).find(|i| r.step_name(job, *i) == "review").unwrap();
        let sql = format!("SELECT run FROM runs WHERE job_id = {job} AND step = {review}");
        assert_eq!(
            flow_common::query(&r.db, &sql).len(),
            1 + usize::from(again)
        );
        assert_eq!(r.calls("merged "), usize::from(again));
    }
}

/// 開著〔做到好〕自己過了合併那關，合併那格在等檢查時主分支改了同一行：AI 解完、重新審過，自己再走一次，
/// 合一次、合的是解好的那一版。沒按的同一種工作走到合併就停，GitHub 收到 0 次合併。
#[test]
fn through_solves_a_conflict_and_merges_once() {
    let mut r = Rig::new("ghf-merge-conflict-through");
    let job = r.open_through(&reviewed_first(""));
    r.until_merging();
    let before = r.pr(job).2;
    on_main(&r.site, "same", "src/lib.rs", "pub fn a() { 9; }\n");
    r.hub_ci(fake::Ci::Green);
    r.until_gate(job, "after");
    let why = r.reasons(job, "merge");
    assert!(why.len() == 1 && why[0].contains("src/lib.rs"), "{why:?}");
    let review = (0..20).find(|i| r.step_name(job, *i) == "review").unwrap();
    let sql = format!("SELECT run FROM runs WHERE job_id = {job} AND step = {review}");
    assert_eq!(flow_common::query(&r.db, &sql).len(), 2, "解完重新審過");
    assert_ne!(r.pr(job).2, before);
    assert_eq!(r.calls("merged "), 1);
    let text = r.main_file("src/lib.rs").unwrap();
    assert_eq!(text, "pub fn a() { 解好; }\n");

    let mut r = Rig::new("ghf-merge-no-through");
    let table = snap_of(&reviewed_first(""));
    r.publish_snap(table.clone());
    let job = r.open_with(table);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.calls("merged "), 0, "沒按就不自己合");
}

/// GitHub 沒開機器、靠這台電腦跑過的結果：衝突解完內容變了，要整套再跑一次，留言寫的是解完那一版；
/// 那一次是紅的就不認，合併那格自己再跑一次、過了才合。
#[test]
fn the_local_result_from_before_the_conflict_does_not_count() {
    for red in [false, true] {
        let mut r = Rig::new(&format!("ghf-wait-conflict-local-{red}"));
        r.main_moves(1);
        let job = without_machines(&mut r, false);
        r.until_gate(job, "approve-merge");
        assert_eq!(r.reasons(job, "wait-ci").len(), 1);
        let head = r.pr(job).2;
        let sql = format!("SELECT head FROM checks WHERE job_id = {job} AND full = 1 ORDER BY run");
        let ran = flow_common::query(&r.db, &sql);
        assert!(ran.len() == 2 && ran[0] != ran[1], "{ran:?}");
        assert_eq!(ran[1], head);
        let said = r.site.hub_state().prs[0].comments.clone();
        assert!(said.len() == 1 && said[0].contains(&head), "{said:?}");
        if red {
            r.sql(&format!(
                "UPDATE checks SET outcome = 'failed' WHERE job_id = {job} AND head = '{head}'"
            ));
        }
        r.press_merge(job);
        r.until_gate(job, "after");
        assert_eq!(r.calls("merged "), 1);
        let ran = flow_common::query(&r.db, &sql).len();
        assert_eq!(ran, if red { 3 } else { 2 }, "合併那格有沒有重跑");
    }
}

/// 主分支每次都再改同一行：等檢查那格退給 AI 兩次、第三次停下；按〔重試〕接得下去。沒寫 on_conflict 的表第一次就停。
#[test]
fn conflicts_while_waiting_stop_at_the_limit_and_retry_goes_on() {
    let mut r = Rig::new("ghf-wait-conflict-max");
    r.main_moves(3);
    let job = r.open();
    let (step, why) = r.stopped(job);
    assert_eq!(step, "wait-ci");
    assert!(why.contains("已經把衝突退回給 AI 2 次"), "{why}");
    let web = r.on_web(job)["buttons"].clone();
    assert!(
        !web["B77"].is_null() && why.contains("按〔放行重跑〕"),
        "有〔送回去修〕時，再試那顆按鈕叫〔放行重跑〕：{why}"
    );
    assert_eq!(r.reasons(job, "wait-ci").len(), 3);
    r.retry(job);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.reasons(job, "wait-ci").len(), 4);

    let mut r = Rig::new("ghf-wait-conflict-unset");
    r.publish_snap(without_on_conflict());
    r.main_moves(1);
    let job = r.open_with(without_on_conflict());
    let (step, why) = r.stopped(job);
    assert_eq!(step, "wait-ci");
    assert!(why.contains("步驟表沒寫衝突時退回哪裡"), "{why}");
}

/// 合併那格併過主分支、推上去後停下，按〔送回去修〕退到等檢查：控制程式自己併的不算別人推的；之後別人推一個，只列那一個。
#[test]
fn our_own_merge_in_is_not_listed_after_going_back_to_waiting() {
    let mut r = Rig::new("ghf-back-carried");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    let (pressed, b) = (r.pr(job).2, r.branch(job));
    on_main(&r.site, "news", "news.txt", "別件的\n");
    r.site.hub_set(|st| {
        let green = foreman::github::fake::Ci::Green;
        st.faults.ci.insert(pressed.clone(), green);
        st.faults.ci_default = foreman::github::fake::Ci::Skipped;
    });
    r.press_merge(job);
    assert_eq!(r.stopped(job).0, "merge");
    assert_ne!(r.site.remote_branch(&b), Some(pressed), "併好的推上去了");
    r.site
        .hub_set(|st| st.faults.ci_default = foreman::github::fake::Ci::Green);
    let reply = r.press(job, "B77", serde_json::json!({"text": "再看一次"}));
    assert_eq!(reply["ok"], true, "{reply}");
    r.until_gate(job, "approve-merge");
    assert!(r.others(job).is_empty(), "{:?}", r.others(job));
    let other = r.site.push_other(&b, "other.txt");
    r.press_merge(job);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.others(job), [other]);
}

/// 合併那格自己把主分支併進來、推上去之後停下：面板看得出審過、之後 AI 沒有再改（卡上那句就只說 AI，不說程式沒變）。
/// 併進來的那一版不算別人推的，也不算 AI 改過；算成 AI 改過的話，卡上會叫他等一次不會來的審查。
#[test]
fn our_own_merge_in_is_not_a_change_by_the_ai() {
    let mut r = Rig::new("ghf-carried-facts");
    let table = snap_of(&reviewed_first(""));
    r.publish_snap(table.clone());
    let job = r.open_with(table);
    r.until_gate(job, "approve-merge");
    let (pressed, b) = (r.pr(job).2, r.branch(job));
    on_main(&r.site, "news", "news.txt", "別件的\n");
    r.site.hub_set(|st| {
        st.faults.ci.insert(pressed.clone(), fake::Ci::Green);
        st.faults.ci_default = fake::Ci::Skipped;
    });
    r.press_merge(job);
    assert_eq!(r.stopped(job).0, "merge");
    assert_ne!(r.site.remote_branch(&b), Some(pressed), "併好的推上去了");
    assert_eq!(r.on_web(job)["you"]["detail"]["at_merge"], true);
    let reader = Reader::open(&r.db).unwrap();
    let got = data::panel(&reader, foreman::web::source::Ask::Job(job), cmd_job::now());
    let panel = got.unwrap_or_else(|_| panic!("面板讀不出來"));
    let want = serde_json::json!({"times": 1, "last": "passed", "stale": false, "latest": true});
    assert_eq!(panel["panel"]["facts"]["review"], want);
}

/// 開著〔做到好〕，第一版檢查紅、AI 改出第二版、自己過了合併那關，合併那格在等檢查時 PR 被倒回第一版。
/// `main` 是倒回時主分支多的那個檔（倒回之後才推：先推的話，合併那格可能搶先把它併進第二版）。回（工作, 第一版, 第二版）。
fn put_back_while_merging(r: &mut Rig, main: Option<(&str, &str)>) -> (JobId, String, String) {
    r.hub_ci(fake::Ci::Red);
    let job = r.open_through(&reviewed_first(""));
    r.tick_until("第一版紅", |r| r.reasons(job, "wait-ci").len() == 1);
    let first = r.pr(job).2;
    r.hub_ci(fake::Ci::Green);
    r.until_merging();
    let second = r.pr(job).2;
    assert_ne!(first, second);
    assert_eq!(r.calls("merged "), 0);
    r.put_back(job, &first);
    if let Some((path, text)) = main {
        on_main(&r.site, "news", path, text);
    }
    (job, first, second)
}

/// 開著〔做到好〕、正在等合併時 PR 被倒回更早推的一版：檢查是綠的、也沒有別人的提交，照樣停在合併；你看過按〔合併〕才合。
#[test]
fn through_stops_when_the_pr_is_put_back() {
    let mut r = Rig::new("ghf-put-back");
    let (job, first, _) = put_back_while_merging(&mut r, None);
    r.until_gate(job, "approve-merge");
    assert_eq!((r.pr(job).2, r.calls("merged ")), (first.clone(), 0));
    assert_eq!(r.why_through_stops(job), Some(ThroughStop::NotLatest));
    assert_eq!(r.press_merge(job), first);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
    let text = r.main_file("src/lib.rs").unwrap();
    assert!(text.starts_with("pub fn a() { 1; }"), "{text}");
}

/// 倒回舊版時主分支又往前走過。改的是別的檔：按〔合併〕合不成舊版、停下，〔送回去修〕回到合併那關、〔退回去修〕重推新版，
/// 再按一次合的是新版。改到同一行：停在等檢查，〔送回去修〕後 AI 解完、重新審過，自己合一次，合的是新版。
#[test]
fn through_gets_out_after_main_moved() {
    let mut r = Rig::new("ghf-put-back-moved");
    let (job, first, _) = put_back_while_merging(&mut r, Some(("news.txt", "x\n")));
    r.until_gate(job, "approve-merge");
    assert_eq!(r.press_merge(job), first);
    let (step, why) = r.stopped(job);
    assert!(step == "merge" && why.contains("對不上"), "{step}：{why}");
    let reply = r.press(job, "B77", serde_json::json!({"text": "再看一次"}));
    assert_eq!(reply["ok"], true, "{reply}");
    r.until_gate(job, "approve-merge");
    assert_eq!(r.why_through_stops(job), Some(ThroughStop::NotLatest));
    let reply = r.press(job, "B26", serde_json::json!({"reason": "要最新的那一版"}));
    assert_eq!(reply["ok"], true, "{reply}");
    r.until_gate(job, "approve-merge");
    assert_eq!(r.calls("merged "), 0, "退回去修關掉了〔做到好〕");
    let head = r.pr(job).2;
    assert_ne!(head, first);
    assert_eq!(r.site.remote_branch(&r.branch(job)), Some(head));
    assert_ne!(r.why_through_stops(job), Some(ThroughStop::NotLatest));
    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
    let text = r.main_file("src/lib.rs").unwrap();
    assert!(text.starts_with("pub fn a() { 3; }"), "{text}");

    let mut r = Rig::new("ghf-put-back-conflict");
    let news = ("src/lib.rs", "pub fn a() { 主分支改的; }\n");
    let (job, first, _) = put_back_while_merging(&mut r, Some(news));
    let (step, why) = r.stopped(job);
    let want = "退回較早的一版，又跟主分支衝突。按〔送回去修〕";
    assert!(step == "wait-ci" && why.contains(want), "{step}：{why}");
    let reply = r.press(job, "B77", serde_json::json!({"text": "要最新的那一版"}));
    assert_eq!(reply["ok"], true, "{reply}");
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
    assert_ne!(r.pr(job).2, first);
    let text = r.main_file("src/lib.rs").unwrap();
    assert_eq!(text, "pub fn a() { 解好; }\n");
}

/// 第一版自己過了合併那關、沒合成（檢查變紅），AI 改出第二版、審的人說要先給你看；你看過第二版按〔合併〕，
/// PR 這時被倒回第一版：不合，重新等檢查、停在合併。先替第一版勾過〔檢查過了就自己合〕的也一樣（那個勾這時畫面上看不到）。
#[test]
fn through_never_merges_an_old_version_you_did_not_see() {
    for ticked in [false, true] {
        let mut r = Rig::new(&format!("ghf-old-version-{ticked}"));
        let job = r.open_through(&reviewed_first(""));
        if ticked {
            r.until_running(job, "wait-ci");
            let seen = r.version(job);
            let act = GrantAct {
                job,
                what: GrantWhat::Merge,
                on: true,
                head: Some(r.pr(job).2),
                actor: Actor::Web { seen },
                check: None,
            };
            r.h.grant(act).unwrap();
        }
        r.until_merging();
        let first = r.pr(job).2;
        let said = "改到登入檢查：密碼錯三次改成鎖 10 分鐘";
        std::fs::write(r.site.dir.join("look-first"), said).unwrap();
        r.site.hub_set(|st| {
            st.faults.ci.insert(first.clone(), fake::Ci::Red);
            st.faults.ci_default = fake::Ci::Green;
        });
        r.until_gate(job, "approve-merge");
        let stop = ThroughStop::LookFirst(said.to_string());
        assert_eq!(r.why_through_stops(job), Some(stop));
        let second = r.press_merge(job);
        assert_ne!(first, second);
        r.put_back(job, &first);
        r.until_gate(job, "approve-merge");
        assert_eq!((r.pr(job).2, r.calls("merged ")), (first, 0), "{ticked}");
        assert_eq!(r.why_through_stops(job), Some(ThroughStop::NotLatest));
    }
}

/// 步驟表沒有「推上去前看一眼」那關時 AI 改到 `.github/` 的檔：開著〔做到好〕也停在推上去那格，遠端沒有分支、沒有 PR。
#[test]
fn a_table_without_the_look_never_pushes_a_changed_check_file() {
    let mut r = Rig::new("ghf-check-file");
    std::fs::write(r.site.dir.join("touch-ci"), "").unwrap();
    let job = r.open_through(&reviewed_first(""));
    let (step, reason) = r.stopped(job);
    assert_eq!(step, "push");
    assert!(reason.contains(".github/workflows/ci.yml"), "{reason}");
    let refs = sh_git(&r.site.remote, &["for-each-ref", "refs/heads/foreman"]);
    assert_eq!(refs, "");
    assert_eq!(r.calls("merged ") + r.calls("opened "), 0);
}

/// 合併之後接收尾的表；`merge` 是假的就把合併那格拿掉。
fn with_cleanup(merge: bool) -> Snapshot {
    let mut text = flow_table("合併後看一下");
    if !merge {
        let (from, to) = (
            text.find("[[step]]\nid = \"merge\"").unwrap(),
            text.find("[[step]]\nid = \"after\"").unwrap(),
        );
        text.replace_range(from..to, "");
    }
    text.push_str("\n[[step]]\nid = \"cleanup\"\nkind = \"program\"\naction = \"cleanup\"\n");
    snap_of(&text)
}

/// 收尾刪東西之前自己問 GitHub，經過真的巡查：真的合併才刪、工作做完；紀錄說合併過、GitHub 上還開著就停下，什麼都不刪。
/// 三種都要問：紀錄寫已合併、走過合併那格而紀錄沒寫、表裡沒有合併那格而紀錄寫已合併。
#[test]
fn cleanup_deletes_only_what_github_says_is_merged() {
    for (name, merge, real, record) in [
        ("real", true, true, "merged"),
        ("claimed", true, false, "merged"),
        ("passed-merge", true, false, "mergeable"),
        ("no-merge-step", false, false, "merged"),
    ] {
        let mut r = Rig::new(&format!("ghf-clean-{name}"));
        let job = r.open_with(with_cleanup(merge));
        r.until_gate(job, "approve-merge");
        if merge {
            r.press_merge(job);
        } else {
            r.approve(job);
        }
        r.until_gate(job, "after");
        let b = r.site.hub_state().prs[0].head_ref.clone();
        if !real {
            r.site.hub_set(|st| {
                st.prs[0].state = "OPEN".to_string();
                st.prs[0].merged_head = None;
            });
        }
        rusqlite::Connection::open(&r.db)
            .unwrap()
            .execute(
                "UPDATE prs SET state = ?1 WHERE job_id = ?2",
                rusqlite::params![record, job],
            )
            .unwrap();
        r.approve(job);
        let status = r.until_it_stops(job);
        let there = r.site.ai(job).exists() && r.site.control(job).exists();
        // 問不到 GitHub 時 2 分鐘就停，不照那四格等半小時。
        let limits: Vec<Option<u64>> = std::fs::read_dir(foreman::cmd_run::runs_dir(&r.db))
            .unwrap()
            .filter_map(|d| {
                program_message::read_order(&d.unwrap().path())
                    .ok()
                    .flatten()
            })
            .filter(|o| o.action == "cleanup")
            .map(|o| o.workspace.unwrap().github.unwrap().errors_ms)
            .collect();
        assert_eq!(limits, [Some(120_000)], "{name}");
        if real {
            assert_eq!(status, Status::Done, "{name}");
            assert!(!there && r.site.remote_branch(&b).is_none(), "{name}");
            continue;
        }
        let Status::WaitingYou {
            why: Why::Broken { reason, doubt },
            ..
        } = &status
        else {
            panic!("{name}：該停在收尾：{status:?}");
        };
        // 種類要真的存進去：只看字的話，舊紀錄那條路（`old_merge_doubt`）會補上，漏帶了也看不出來。
        assert_eq!(*doubt, Some(MergeDoubt::NotMerged), "{name}：{status:?}");
        assert!(
            reason.starts_with("GitHub 上還沒合併："),
            "{name}：{reason}"
        );
        assert!(
            there && r.site.remote_branch(&b).is_some(),
            "{name}：不能刪"
        );
    }
}

/// 紀錄寫已合併、登記的遠端卻不是 GitHub 的網址：問不了，收尾的派工單組不出來就停下，什麼都不刪，照「問不到」寫。
#[test]
fn cleanup_stops_when_the_remote_is_not_on_github() {
    let mut r = Rig::new("ghf-clean-not-github");
    let job = r.open_with(with_cleanup(true));
    r.until_gate(job, "approve-merge");
    r.press_merge(job);
    r.until_gate(job, "after");
    let b = r.site.hub_state().prs[0].head_ref.clone();
    r.engine = Rig::engine(&r.site, &r.db, &r.h, &r.sys, GithubMode::Gh);
    r.approve(job);
    let status = r.until_it_stops(job);
    let Status::WaitingYou {
        why: Why::Broken { reason, doubt },
        ..
    } = &status
    else {
        panic!("該停在收尾：{status:?}");
    };
    assert_eq!(*doubt, Some(MergeDoubt::Unseen), "{status:?}");
    assert!(
        reason.starts_with("問不到 GitHub 合併了沒：") && reason.contains("不是 GitHub 的網址"),
        "{reason}"
    );
    assert!(r.site.ai(job).exists() && r.site.control(job).exists());
    assert!(r.site.remote_branch(&b).is_some());
}

/// 沒有遠端的專案沒有 GitHub 可問：紀錄寫什麼都不問，照推上去了沒收尾；GitHub 上的分支不是這裡管的，不刪。
#[test]
fn cleanup_of_a_project_without_a_remote_never_asks_github() {
    let mut r = Rig::new("ghf-clean-local");
    let job = r.open_with(with_cleanup(true));
    r.until_gate(job, "approve-merge");
    r.press_merge(job);
    r.until_gate(job, "after");
    let b = r.site.hub_state().prs[0].head_ref.clone();
    r.site.hub_set(|st| {
        st.prs[0].state = "OPEN".to_string();
        st.prs[0].merged_head = None;
    });
    // 推上去了的意思是在你的 repo 裡：改登記之後，收尾照新的登記去那裡看。
    let user = r.site.user.to_str().unwrap();
    let to = format!("HEAD:refs/heads/{b}");
    sh_git(&r.site.control(job), &["push", "-q", user, &to]);
    let mut project = r.site.project();
    project.remote = None;
    r.h.set_project(project, By::Program).unwrap();
    r.approve(job);
    assert_eq!(r.until_it_stops(job), Status::Done);
    assert!(r.site.remote_branch(&b).is_some());
}

impl Rig {
    /// 專案登記過哪些檔算畫面（沒登記時，解完衝突一律停下等你按）。
    fn screens_known(&self) {
        let project = foreman::store::Project {
            ui_paths: Some(vec!["web/".to_string()]),
            ..self.site.project()
        };
        self.h.set_project(project, By::Program).unwrap();
        store_common::mark_checked(&self.db, "demo");
    }

    /// 歷史裡「照先前同意的那一版由程式過了」那幾行。
    fn passed_as_agreed(&self, job: JobId) -> Vec<String> {
        (job_show(&self.db, job).lines())
            .filter(|l| l.contains("照你先前同意的那一版"))
            .map(str::to_string)
            .collect()
    }

    /// 表收得了的一件：勾著〔檢查過了就自己合〕、等檢查時碰到衝突、AI 解完審過、自己走進合併那格，停在那裡等檢查。
    /// 回（工作, 勾的那一版）。
    fn merging_as_agreed(&mut self) -> (JobId, String) {
        self.screens_known();
        self.sys.behind.borrow_mut().hub = Some(self.site.hub());
        self.main_moves(1);
        let job = self.agree_while_checks_run(snap_of(&reviewed_first("")));
        let agreed = self.pr(job).2;
        self.until_merging();
        assert_ne!(self.pr(job).2, agreed);
        assert_eq!(self.passed_as_agreed(job).len(), 1);
        (job, agreed)
    }

    /// 叫停、說話、重跑這幾種在合併那格做完之後怎麼收場：等它停下或走到合併後面，回 GitHub 收到幾次合併。
    fn merged_in_the_end(&mut self, job: JobId) -> usize {
        self.hub_ci(fake::Ci::Green);
        self.until_it_stops(job);
        self.calls("merged ")
    }

    /// 暫停、等那次執行被收掉、拉回本週再開始。照指令送的寫法：合併那格在跑時網頁沒有〔暫停〕那顆。
    fn pause_and_start(&mut self, job: JobId) {
        use foreman::store::{Move, MoveAct, Shelf};
        let send = |r: &Rig, mv: Move| {
            let actor = Actor::Cli {
                seen: r.version(job),
            };
            let act = MoveAct {
                job,
                mv,
                actor,
                grasp: None,
            };
            r.h.move_job(act).unwrap();
        };
        send(self, Move::To(Shelf::Paused));
        self.tick_until("合併那格被收掉", |r| {
            r.sys.behind.borrow().running.is_none()
        });
        send(self, Move::To(Shelf::ThisWeek));
        send(self, Move::Start);
    }

    /// 說一句，AI 讀到了、也有人分過類了。
    fn said_and_heard(&self, job: JobId) {
        self.heard_only(job);
        let (sql, reader) = (rusqlite::Connection::open(&self.db), Reader::open(&self.db));
        store_common::sort_the_rest(&sql.unwrap(), &reader.unwrap(), job);
    }

    /// 說一句，AI 讀到了，沒有人分過類。
    fn heard_only(&self, job: JobId) {
        let act = foreman::store::MarkAct::Say {
            job,
            text: "先不要合".to_string(),
            now: cmd_job::now(),
        };
        self.h.mark(act).unwrap();
        self.sql("UPDATE chat SET run = 1, delivered_at = 1 WHERE who = 'you'");
    }
}

/// 同意過之後主分支動了撞到同一行：AI 解完、檢查過、審過就自己合，GitHub 只收到一次，歷史看得出照的是哪一版。
/// 一種是先勾〔檢查過了就自己合〕、等檢查時碰到；一種是按了〔合併〕、合併那格才碰到。
#[test]
fn a_conflict_after_you_agreed_merges_without_another_press() {
    let mut r = Rig::new("ghf-agreed-tick");
    r.screens_known();
    r.main_moves(1);
    let ticked = r.agree_while_checks_run(snap_of(&reviewed_first("")));
    let agreed = r.pr(ticked).2;
    r.until_gate(ticked, "after");
    let done = |r: &Rig, job: JobId, agreed: &str| {
        assert_eq!(r.calls("merged "), 1);
        let text = r.main_file("src/lib.rs").unwrap();
        assert_eq!(text, "pub fn a() { 解好; }\n");
        let said = r.passed_as_agreed(job);
        assert!(
            said.len() == 1
                && said[0].contains(&agreed[..7])
                && said[0].contains("src/lib.rs 1 處（共 1 行）"),
            "{said:?}"
        );
    };
    done(&r, ticked, &agreed);

    let mut r = Rig::new("ghf-agreed-press");
    r.screens_known();
    r.sys.behind.borrow_mut().hub = Some(r.site.hub());
    let table = snap_of(&reviewed_first(""));
    r.publish_snap(table.clone());
    let job = r.open_with(table);
    r.until_gate(job, "approve-merge");
    let agreed = r.press_merge(job);
    r.until_merging();
    on_main(&r.site, "same", "src/lib.rs", "pub fn a() { 9; }\n");
    r.hub_ci(fake::Ci::Green);
    r.until_gate(job, "after");
    assert_eq!(r.reasons(job, "merge").len(), 1, "合併那格碰到一次衝突");
    done(&r, job, &agreed);
}

/// 解完衝突推上新版後，首頁那一格還勾著；從首頁取消勾，就停下不合。
#[test]
fn unticking_after_the_conflict_was_solved_keeps_it_from_merging() {
    let mut r = Rig::new("ghf-agreed-untick");
    r.screens_known();
    r.main_moves(1);
    let job = r.agree_while_checks_run(snap_of(&reviewed_first("")));
    let agreed = r.pr(job).2;
    r.tick_until("推上解好的那一版", |r| r.pr(job).2 != agreed);
    assert_eq!(r.on_web(job)["grants"]["merge"], true);
    let reply = r.press(job, "B25", serde_json::json!({"on": false}));
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(r.on_web(job)["grants"]["merge"], false);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.calls("merged "), 0);
}

/// 照先前的同意過了關、合併那格還在等檢查：暫停再開始就不算了、停下等你；〔放行重跑〕是叫它接著合。
#[test]
fn after_passing_a_pause_stops_it_and_a_retry_goes_on() {
    let mut r = Rig::new("ghf-agreed-pause");
    let (job, _) = r.merging_as_agreed();
    r.pause_and_start(job);
    assert_eq!(r.merged_in_the_end(job), 0);
    r.until_gate(job, "approve-merge");

    let mut r = Rig::new("ghf-agreed-retry");
    let (job, _) = r.merging_as_agreed();
    r.hub_ci(fake::Ci::Skipped);
    assert_eq!(r.stopped(job).0, "merge");
    r.hub_ci(fake::Ci::Green);
    r.retry(job);
    assert_eq!(r.merged_in_the_end(job), 1);
}

/// 過關之後主分支又往前走（沒衝突），程式併好的那一版檢查紅過一次又變綠、再次自己過關，合併那格又在等檢查。
fn carried_and_passed_again(name: &str) -> (Rig, JobId) {
    let mut r = Rig::new(name);
    let (job, _) = r.merging_as_agreed();
    let branch = r.branch(job);
    let before = r.site.remote_branch(&branch);
    on_main(&r.site, "news", "news.txt", "x\n");
    r.tick_until("併好主分支推上去", |r| {
        r.site.remote_branch(&branch) != before
    });
    let carried = r.site.remote_branch(&branch).unwrap();
    r.site.hub_set(|st| {
        st.faults.ci.insert(carried.clone(), fake::Ci::Red);
    });
    r.tick_until("併好的那一版紅了", |r| {
        !r.reasons(job, "merge").is_empty()
    });
    r.site.hub_set(|st| {
        st.faults.ci.remove(&carried);
        st.faults.ci_default = fake::Ci::Green;
    });
    {
        let mut behind = r.sys.behind.borrow_mut();
        behind.running = None;
        behind.hub = Some(r.site.hub());
    }
    r.until_merging();
    r.until_running(job, "merge");
    assert_eq!(r.pr(job).2, carried);
    (r, job)
}

#[test]
fn a_version_carried_over_main_follows_the_same_agreement() {
    let (mut r, job) = carried_and_passed_again("ghf-agreed-carried");
    assert_eq!(r.merged_in_the_end(job), 1, "什麼都不做");
}

#[test]
fn pausing_a_carried_version_stops_it() {
    let (mut r, job) = carried_and_passed_again("ghf-agreed-carried-pause");
    r.pause_and_start(job);
    assert_eq!(r.merged_in_the_end(job), 0);
}

#[test]
fn talking_then_retrying_a_carried_version_stops_it() {
    let (mut r, job) = carried_and_passed_again("ghf-agreed-carried-say");
    r.hub_ci(fake::Ci::Skipped);
    assert_eq!(r.stopped(job).0, "merge");
    r.said_and_heard(job);
    r.hub_ci(fake::Ci::Green);
    r.retry(job);
    assert_eq!(r.merged_in_the_end(job), 0);
}

/// PR 開著、AI 改到一半時暫停、打開卡、拉回本週按開始：抓得到改到一半的；PR、GitHub 上的分支、工作分支、AI 那份都沒變，
/// 回到同一格接著做，改到一半的也一起進 PR。
#[test]
fn a_paused_job_can_be_fetched_and_still_goes_on() {
    use foreman::web::source::{Ask, Live, Source as _};
    let mut r = Rig::new("flow-paused");
    r.publish_snap(returns_to_implement());
    let job = r.open_with(returns_to_implement());
    r.until_gate(job, "approve-merge");
    r.press(job, "B26", serde_json::json!({"reason": "再改一下"}));
    let Status::Running { step, .. } = r.status(job) else {
        panic!("該回到實作：{:?}", r.status(job));
    };
    assert_eq!(r.step_name(job, step), "implement");
    let (ai, b) = (r.site.ai(job), r.branch(job));
    std::fs::write(ai.join("half.txt"), "改到一半\n").unwrap();
    let seen = |r: &Rig| {
        let head = sh_git(&r.site.control(job), &["rev-parse", &b]);
        let open = r.site.hub_state().prs[0].state.clone();
        let files = workspace_common::fingerprint(&r.site.ai(job));
        (r.pr(job), open, r.site.remote_branch(&b), head, files)
    };
    let before = seen(&r);

    r.press(job, "B22", serde_json::Value::Null);
    assert_eq!(r.on_web(job)["place"], "paused");
    let live = Live {
        gate: foreman::worker::gate::Gate::new(true),
        places: Some(r.site.places.clone()),
    };
    let panel = |after: i64| {
        let reader = Reader::open(&r.db).unwrap();
        let all = live.panel(&reader, Ask::Job(job), cmd_job::now() + after);
        all.unwrap()["panel"]["paused_work"].clone()
    };
    assert_eq!(panel(0)["state"], "stopping");
    let card = panel(60_000);
    assert_eq!(
        (&card["state"], &card["unpushed"]),
        (&"ready".into(), &1.into())
    );
    let line = card["fetch"].as_str().unwrap();
    let done = std::process::Command::new("sh").args(["-c", line]).output();
    assert!(done.unwrap().status.success(), "{line}");
    let half = format!("{b}:half.txt");
    assert_eq!(
        sh_git(&r.site.user, &["cat-file", "-p", &half]),
        "改到一半\n"
    );

    assert_eq!(seen(&r), before);
    store_common::bring_in_and_start(&r.h, job);
    let Status::Running { step, .. } = r.status(job) else {
        panic!("該接著做：{:?}", r.status(job));
    };
    assert_eq!(r.step_name(job, step), "implement");
    assert_eq!(seen(&r), before);
    let reader = Reader::open(&r.db).unwrap();
    let all = live.panel(&reader, Ask::Job(job), cmd_job::now());
    assert!(all.unwrap()["panel"]["paused_work"].is_null(), "在做的不算");
    r.until_gate(job, "approve-merge");
    let prs = r.site.hub_state().prs;
    assert_eq!((prs.len(), prs[0].state.as_str()), (1, "OPEN"));
    let pushed = r.site.remote_branch(&b).unwrap();
    let half = format!("{pushed}:half.txt");
    assert_eq!(
        sh_git(&r.site.remote, &["cat-file", "-p", &half]),
        "改到一半\n"
    );
}

impl Rig {
    /// 用 `name` 登記同一個 repo，改到 `items` 就一定要本人按〔合併〕。
    fn only_you(&self, name: &str, items: &[&str]) {
        let project = foreman::store::Project {
            name: name.to_string(),
            ui_paths: Some(vec!["web/".to_string()]),
            only_you: Some(items.iter().map(ToString::to_string).collect()),
            ..self.site.project()
        };
        self.h.set_project(project, By::Program).unwrap();
        store_common::mark_checked(&self.db, name);
    }

    /// 停在「可以合併」那關、存著改到哪個檔；GitHub 還沒收到合併。
    fn waits_at_the_gate(&mut self, job: JobId, what: &str) {
        self.until_gate(job, "approve-merge");
        let sql = rusqlite::Connection::open(&self.db).unwrap();
        let kept: String = sql
            .query_row("SELECT only_you FROM prs WHERE job_id = ?1", [job], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(
            kept,
            r#"{"files":["src/lib.rs"],"total":1,"watched":["src/lib.rs"],"watched_total":1}"#,
            "{what}"
        );
        assert_eq!(self.calls("merged "), 0, "{what}");
        assert!(
            self.reasons(job, "merge").is_empty(),
            "{what}：停過合併那格"
        );
    }

    /// 停在合併那格、缺的是本人按；GitHub 還沒收到合併。
    fn waits_for_you(&mut self, job: JobId, what: &str) {
        let (step, why) = self.stopped(job);
        assert_eq!(step, "merge", "{what}：{why}");
        let want = "沒有你在網頁按〔合併〕的紀錄：這次改到你指定要自己按的檔（src/lib.rs），看過再按；PR #1";
        assert_eq!(why, want, "{what}");
        assert_eq!(self.calls("merged "), 0, "{what}");
    }

    /// 在網頁按 `button`，要收下。
    fn pressed(&self, job: JobId, button: &str, input: serde_json::Value) {
        let reply = self.press(job, button, input);
        assert_eq!(reply["ok"], true, "{button}：{reply}");
    }

    /// 按〔合併〕，走完，合一次。
    fn press_and_merge_once(&mut self, job: JobId, what: &str) {
        self.pressed(job, "B24", serde_json::Value::Null);
        self.until_gate(job, "after");
        assert_eq!(self.calls("merged "), 1, "{what}");
    }

    /// 照審過才推的表開一件，本人在關卡按〔合併〕，合併那格因為別的事停下（GitHub 說要排隊）。內容沒變、沒合。
    fn pressed_then_stuck(&mut self) -> JobId {
        let table = snap_of(&reviewed_first(""));
        self.publish_snap(table.clone());
        let job = self.open_with(table);
        self.until_gate(job, "approve-merge");
        self.site.hub_set(|st| st.faults.merge_queue = true);
        self.pressed(job, "B24", serde_json::Value::Null);
        let (step, why) = self.stopped(job);
        assert!(step == "merge" && why.contains("排隊合併"), "{step}：{why}");
        self.site.hub_set(|st| st.faults.merge_queue = false);
        job
    }
}

/// 三種先答應過的（〔做到好〕、〔檢查過了就自己合〕、解完衝突照先前的同意）：改到清單上的檔都停在「可以合併」那關、
/// GitHub 收到 0 次合併，本人按一次各合一次、合併那格沒再停；沒改到的照舊自己合。清單登記在另一個名字下、工作開始後才登記，一樣算。
#[test]
fn files_only_you_may_merge_wait_for_your_press_whatever_was_agreed() {
    for way in ["through", "ahead", "conflict"] {
        for (name, item, waits) in [
            ("demo", "src/", true),
            ("again", "src/*.rs", true),
            ("demo", "README.md", false),
        ] {
            let what = format!("{way}-{name}-{waits}");
            let mut r = Rig::new(&format!("ghf-only-{what}"));
            r.screens_known();
            let table = snap_of(&reviewed_first(""));
            let job = match way {
                "through" => {
                    r.publish_snap(table.clone());
                    let job = r.open_with(table);
                    r.through(job, true);
                    r.only_you(name, &[item]);
                    job
                }
                "ahead" => {
                    let job = r.agree_while_checks_run(table);
                    r.only_you(name, &[item]);
                    job
                }
                _ => {
                    r.main_moves(1);
                    r.only_you(name, &[item]);
                    r.agree_while_checks_run(table)
                }
            };
            if waits {
                r.waits_at_the_gate(job, &what);
                r.press_and_merge_once(job, &what);
            } else {
                r.until_gate(job, "after");
                assert_eq!(r.calls("merged "), 1, "{what}");
            }
            assert!(r.reasons(job, "merge").is_empty(), "{what}：停過合併那格");
            assert_eq!(
                r.passed_as_agreed(job).len(),
                usize::from(way == "conflict" && !waits),
                "{what}"
            );
        }
    }
}

/// `reviewed_first` 那份表，審程式的題目問「有沒有把檢查或權限放鬆」。
fn loosened_first() -> String {
    let text = reviewed_first("").replace("p/review.md", "p/review-loosened.md");
    assert!(text.contains("p/review-loosened.md"));
    text
}

/// 用問「有沒有放鬆」的題目審過、開著〔做到好〕：改到指定的檔也一路合進去，不停在「可以合併」、合併那格也不擋，合一次；
/// 合併後還記得動到哪些把關檔（給「剛做完」那行）。舊題目照停在 `files_only_you_may_merge_wait_for_your_press_whatever_was_agreed`。
#[test]
fn with_the_new_review_through_merges_your_files_without_a_press() {
    let mut r = Rig::new("ghf-only-loosened");
    r.screens_known();
    let table = snap_of(&loosened_first());
    r.publish_snap(table.clone());
    let job = r.open_with(table);
    r.through(job, true);
    r.only_you("demo", &["src/"]);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
    assert!(r.reasons(job, "merge").is_empty(), "停過合併那格");
    let sql = rusqlite::Connection::open(&r.db).unwrap();
    let (state, kept): (String, String) = sql
        .query_row(
            "SELECT state, only_you FROM prs WHERE job_id = ?1",
            [job],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(state, "merged");
    assert!(kept.contains(r#""watched":["src/lib.rs"]"#), "{kept}");
}

/// 同上，合併那格在等檢查時按〔停〕：〔做到好〕那一版不再蓋得到，檢查綠了也不合，停在合併等你按。
#[test]
fn with_the_new_review_stopping_keeps_your_files_from_merging() {
    let mut r = Rig::new("ghf-only-loosened-stop");
    r.only_you("demo", &["src/"]);
    let job = r.open_through(&loosened_first());
    r.until_merging();
    r.through(job, false);
    r.tick_until("合併那格被收掉", |r| {
        r.sys.behind.borrow().running.is_none()
    });
    r.hub_ci(fake::Ci::Green);
    for _ in 0..30 {
        r.engine.tick(cmd_job::now()).unwrap();
        // 秒數證明沒發生：按〔停〕之後檢查綠了，巡查跑幾輪也不會送出合併
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(r.calls("merged "), 0);
    let (step, why) = r.stopped(job);
    assert!(
        step == "merge" && why.contains("你按了〔停〕"),
        "{step}：{why}"
    );
    r.press_and_merge_once(job, "停過");
}

impl Rig {
    /// demo 標成自己的工具（沒有寫入的路，只有資料檔改版標得了，這裡直接寫），面板〔工具自己合〕照 `on` 開或關。
    fn own_tool(&self, on: bool) {
        let sql = rusqlite::Connection::open(&self.db).unwrap();
        sql.execute("UPDATE projects SET own_tool = 1 WHERE name = 'demo'", [])
            .unwrap();
        self.h.own_switch(on).unwrap();
    }
}

/// 〔工具自己合〕開著、demo 標成自己的工具、用新題目審過：沒按〔做到好〕、沒勾、沒按〔合併〕也合一次，合併那格沒停過；
/// 改到指定的檔也一樣（使用者選的「只有放鬆才停」）。開關關著的停在「可以合併」，按了才合。
#[test]
fn own_tools_merge_by_themselves_even_touching_your_files() {
    for (what, on, listed) in [
        ("開著", true, false),
        ("開著、改到指定的檔", true, true),
        ("關著", false, false),
    ] {
        let mut r = Rig::new(&format!("ghf-own-{on}-{listed}"));
        r.screens_known();
        if listed {
            r.only_you("demo", &["src/"]);
        }
        r.own_tool(on);
        let table = snap_of(&loosened_first());
        r.publish_snap(table.clone());
        let job = r.open_with(table);
        if on {
            r.until_gate(job, "after");
            assert_eq!(r.calls("merged "), 1, "{what}");
        } else {
            r.until_gate(job, "approve-merge");
            assert_eq!(r.calls("merged "), 0, "{what}");
            r.press_and_merge_once(job, what);
        }
        assert!(r.reasons(job, "merge").is_empty(), "{what}：停過合併那格");
    }
}

/// 〔工具自己合〕讓它過了合併那關、合併那格在背景等重跑的檢查時關掉開關：那次執行被收掉，檢查綠了也不合，
/// 停在合併寫「你關了〔工具自己合〕」；按〔合併〕才合一次。
#[test]
fn turning_own_merge_off_while_the_merge_waits_keeps_it_from_merging() {
    let mut r = Rig::new("ghf-own-off");
    r.screens_known();
    r.own_tool(true);
    r.sys.behind.borrow_mut().hub = Some(r.site.hub());
    let table = snap_of(&loosened_first());
    r.publish_snap(table.clone());
    let job = r.open_with(table);
    r.until_merging();
    assert_eq!(r.calls("merged "), 0);
    r.h.own_switch(false).unwrap();
    r.tick_until("合併那格被收掉", |r| {
        r.sys.behind.borrow().running.is_none()
    });
    r.hub_ci(fake::Ci::Green);
    for _ in 0..30 {
        r.engine.tick(cmd_job::now()).unwrap();
        // 秒數證明沒發生：關掉開關之後檢查綠了，巡查跑幾輪也不會送出合併
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(r.calls("merged "), 0);
    let (step, why) = r.stopped(job);
    assert!(
        step == "merge" && why.contains("你關了〔工具自己合〕"),
        "{step}：{why}"
    );
    r.press_and_merge_once(job, "關過");
}

/// 合併那格直接叫：改到指定的檔、本人沒按過時，派工單的 `through`（〔做到好〕過合併那關的那一版）就是這一版才合；
/// 沒帶、帶的是別的一版都停。只差 `through` 一欄，拿掉 `merge.rs` 那道的 `covers` 會紅。
#[test]
fn the_merge_takes_only_the_version_through_passed() {
    for (n, (what, through, merges)) in [
        ("沒帶", None, false),
        ("別的一版", Some("b".repeat(40)), false),
        ("就是這一版", Some(String::new()), true),
    ]
    .into_iter()
    .enumerate()
    {
        let s = site(&format!("only-through-{n}"));
        s.coded(1, "pub fn a() { 1; }\n");
        workspace_common::assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
        let pr = workspace_common::pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
        s.hub_set(|st| st.faults.ci_default = fake::Ci::Green);
        let mut order = s.gh_order(1, 7, "merge", Some(pr.clone()), &[&pr.head]);
        let gh = order.workspace.as_mut().unwrap().github.as_mut().unwrap();
        gh.only_you = vec!["src/".to_string()];
        gh.through = through.map(|t| if t.is_empty() { pr.head.clone() } else { t });
        let o = s.gh_act(&order);
        if merges {
            workspace_common::assert_passed(o);
        } else {
            let why = workspace_common::broken(o);
            assert!(why.contains("指定要自己按的檔"), "{what}：{why}");
        }
    }
}

/// 本人按過之後主分支往前走、程式自己併進來的那一版，不用再按第二次。
#[test]
fn your_press_still_counts_after_main_is_merged_in() {
    let mut r = Rig::new("ghf-only-moved");
    r.only_you("demo", &["src/"]);
    let job = r.open();
    r.until_gate(job, "approve-merge");
    let pressed = r.press_merge(job);
    on_main(&r.site, "news", "news.txt", "x\n");
    r.until_gate(job, "after");
    assert_ne!(r.pr(job).2, pressed, "合的是併過主分支的那一版");
    assert_eq!(r.calls("merged "), 1);
    assert!(r.reasons(job, "merge").is_empty(), "停過一次");
}

/// 停在「可以合併」那關之後才登記清單，再答應它自己合：那一關不知道，合併那格照樣擋住；本人按了才合。
#[test]
fn a_list_added_after_it_stopped_is_still_caught_at_the_merge() {
    let mut r = Rig::new("ghf-only-late");
    let table = snap_of(&reviewed_first(""));
    r.publish_snap(table.clone());
    let job = r.open_with(table);
    r.until_gate(job, "approve-merge");
    r.only_you("demo", &["src/"]);
    // 停在關卡時網頁沒有這顆，直接送。
    let act = GrantAct {
        job,
        what: GrantWhat::Merge,
        on: true,
        head: Some(r.pr(job).2),
        actor: Actor::Web {
            seen: r.version(job),
        },
        check: None,
    };
    r.h.grant(act).unwrap();
    r.waits_for_you(job, "停下之後才登記");
    r.press_and_merge_once(job, "停下之後才登記");
}

/// 本人按過、程式併進主分支的那一版檢查紅了又綠，會再走到「可以合併」那關：那一下還算數，不用再按，合一次。
#[test]
fn your_press_still_counts_when_the_carried_version_goes_red_then_green() {
    let mut r = Rig::new("ghf-only-red-green");
    r.only_you("demo", &["src/"]);
    r.sys.behind.borrow_mut().hub = Some(r.site.hub());
    let table = snap_of(&reviewed_first(""));
    r.publish_snap(table.clone());
    let job = r.open_with(table);
    r.through(job, true);
    r.waits_at_the_gate(job, "先停一次");
    let pressed = r.press_merge(job);
    r.until_merging();
    let branch = r.branch(job);
    let before = r.site.remote_branch(&branch);
    on_main(&r.site, "news", "news.txt", "x\n");
    r.tick_until("併好主分支推上去", |r| {
        r.site.remote_branch(&branch) != before
    });
    let carried = r.site.remote_branch(&branch).unwrap();
    r.site.hub_set(|st| {
        st.faults.ci.insert(carried.clone(), fake::Ci::Red);
    });
    r.tick_until("併好的那一版紅了", |r| {
        !r.reasons(job, "merge").is_empty()
    });
    r.site.hub_set(|st| {
        st.faults.ci.remove(&carried);
        st.faults.ci_default = fake::Ci::Green;
    });
    {
        let mut behind = r.sys.behind.borrow_mut();
        behind.running = None;
        behind.hub = None;
    }
    r.until_gate(job, "after");
    assert_eq!((r.pr(job).2, r.calls("merged ")), (carried.clone(), 1));
    assert_ne!(pressed, carried);
    assert_eq!(r.reasons(job, "merge").len(), 1, "只紅過那一次");
}

/// 本人按過之後主分支改了同一行、AI 解過衝突：內容變了，不照先前同意的合，要再按一次。
#[test]
fn a_solved_conflict_takes_your_press_away() {
    let mut r = Rig::new("ghf-only-conflict");
    r.only_you("demo", &["src/"]);
    r.sys.behind.borrow_mut().hub = Some(r.site.hub());
    let table = snap_of(&reviewed_first(""));
    r.publish_snap(table.clone());
    let job = r.open_with(table);
    r.until_gate(job, "approve-merge");
    let pressed = r.press_merge(job);
    r.until_merging();
    on_main(&r.site, "same", "src/lib.rs", "pub fn a() { 9; }\n");
    r.hub_ci(fake::Ci::Green);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.calls("merged "), 0);
    assert_ne!(r.pr(job).2, pressed);
    assert!(r.passed_as_agreed(job).is_empty(), "照先前同意過了關");
    r.hub_ci(fake::Ci::Green);
    r.pressed(job, "B24", serde_json::Value::Null);
    r.tick_until("合併那格又起來", |r| {
        r.sys.behind.borrow().running.is_some()
    });
    r.hub_ci(fake::Ci::Green);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
}

/// 本人按過、又按〔送回去修〕或〔退回去修〕：就算程式一行都沒變，先答應過的也不能讓它自己合，要再按一次。
/// 沒登記清單的專案照舊自己合。
#[test]
fn sending_it_back_takes_your_press_away_even_when_nothing_changed() {
    for listed in [true, false] {
        for way in ["through", "ahead"] {
            let what = format!("{way}-{listed}");
            let mut r = Rig::new(&format!("ghf-only-back-{what}"));
            r.screens_known();
            if listed {
                r.only_you("demo", &["src/"]);
            }
            let job = r.pressed_then_stuck();
            let head = r.pr(job).2;
            r.pressed(job, "B77", serde_json::json!({"text": "再看一次"}));
            if way == "through" {
                r.through(job, true);
            } else {
                r.until_gate(job, "approve-merge");
                std::fs::write(r.site.dir.join("leave-it"), "").unwrap();
                r.pressed(job, "B26", serde_json::json!({"reason": "再想想"}));
                r.until_running(job, "wait-ci");
                r.pressed(job, "B25", serde_json::json!({"on": true}));
            }
            if listed {
                r.until_gate(job, "approve-merge");
                assert_eq!(r.calls("merged "), 0, "{what}");
                assert_eq!(r.pr(job).2, head, "{what}：內容要沒變才驗得到");
                r.press_and_merge_once(job, &what);
            } else {
                r.until_gate(job, "after");
                assert_eq!((r.pr(job).2, r.calls("merged ")), (head, 1), "{what}");
            }
        }
    }
}

/// 本人按過、合併那格還在等檢查時按〔停〕：那一下不算了，要再按才合。
#[test]
fn stopping_takes_your_press_away() {
    let mut r = Rig::new("ghf-only-stop");
    r.only_you("demo", &["src/"]);
    r.sys.behind.borrow_mut().hub = Some(r.site.hub());
    let table = snap_of(&reviewed_first(""));
    r.publish_snap(table.clone());
    let job = r.open_with(table);
    r.through(job, true);
    r.waits_at_the_gate(job, "先停一次");
    r.pressed(job, "B24", serde_json::Value::Null);
    r.until_merging();
    r.through(job, false);
    r.tick_until("合併那格被收掉", |r| {
        r.sys.behind.borrow().running.is_none()
    });
    r.hub_ci(fake::Ci::Green);
    let (step, why) = r.stopped(job);
    assert!(
        step == "merge" && why.contains("你按了〔停〕"),
        "{step}：{why}"
    );
    let left = Reader::open(&r.db).unwrap().pressed_head(job).unwrap();
    assert_eq!(left, None, "停之前按的那一下還算數");
    r.press_and_merge_once(job, "停過");
}

/// 子模組（指到另一個 repo 的項目）只換指到哪一版，也算改到：直接叫等檢查那一格，交回的檔名要有它。
/// 沒登記的、沒改到的不交；本人按的就是這一版時記得下來。
#[test]
fn moving_a_submodule_pointer_counts_as_touching_it() {
    let s = site("only-submodule");
    s.coded(1, "pub fn a() { 1; }\n");
    let control = s.control(1);
    let point = |to: &str, at: &str| {
        let entry = format!("160000,{},{at}", to.repeat(40));
        sh_git(&control, &["update-index", "--add", "--cacheinfo", &entry]);
        sh_git(&control, &["commit", "-q", "-m", "換子模組"]);
    };
    point("a", "vendor/lib");
    for n in 1..=7 {
        point("b", &format!("many/{n}"));
    }
    workspace_common::assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let pr = workspace_common::pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
    s.hub_set(|st| st.faults.ci_default = fake::Ci::Green);
    let judge = |items: &[&str], pressed: Option<&str>| {
        let mut order = s.gh_order(1, 6, "wait-ci", Some(pr.clone()), &[]);
        let gh = order.workspace.as_mut().unwrap().github.as_mut().unwrap();
        gh.only_you = items.iter().map(ToString::to_string).collect();
        gh.pressed = pressed.map(str::to_string);
        workspace_common::pr_of(&s.gh_act(&order)).only_you
    };
    let found = judge(&["vendor/"], None).expect("子模組沒算到");
    assert_eq!(
        (found.files, found.total),
        (vec!["vendor/lib".to_string()], 1)
    );
    assert_eq!(found.pressed, None);
    let same = judge(&["vendor/"], Some(&pr.head)).unwrap();
    assert_eq!(same.pressed.as_deref(), Some(pr.head.as_str()));
    let many = judge(&["many/"], None).unwrap();
    assert_eq!((many.files.len(), many.total), (5, 7), "只列前 5 個");
    assert_eq!(judge(&["docs/"], None), None, "沒改到");
    assert_eq!(judge(&[], None), None, "沒登記");
}

/// 專案沒登記清單、改到 `.github/` 底下的：等檢查那格照樣記下動到的把關檔（給「剛做完」那行），指定的檔是空的，不會因此停。
#[test]
fn touching_ci_is_listed_even_without_a_list() {
    let s = site("only-watched");
    s.coded(1, "pub fn a() { 1; }\n");
    let control = s.control(1);
    std::fs::create_dir_all(control.join(".github/workflows")).unwrap();
    std::fs::write(control.join(".github/workflows/ci.yml"), "on: push\n").unwrap();
    sh_git(&control, &["add", "-A"]);
    sh_git(&control, &["commit", "-q", "-m", "改檢查設定"]);
    workspace_common::assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let pr = workspace_common::pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
    s.hub_set(|st| st.faults.ci_default = fake::Ci::Green);
    let order = s.gh_order(1, 6, "wait-ci", Some(pr), &[]);
    let found = workspace_common::pr_of(&s.gh_act(&order))
        .only_you
        .expect("沒記下動到的把關檔");
    assert_eq!(
        (found.files, found.watched, found.watched_total),
        (
            Vec::<String>::new(),
            vec![".github/workflows/ci.yml".to_string()],
            1
        )
    );
}

/// `reviewed_first` 那份表，另外交條件、鎖條件（一律被條件跳過，跳過時照樣鎖），推之前先在這台電腦跑檢查，審程式改在開 PR 之後逐條判。
fn judged_table() -> String {
    let checks = "[[step]]\nid = \"checks\"\nkind = \"program\"\naction = \"run-checks\"\n\
                  on_fail = { back_to = \"implement\", max = 1 }\n\n";
    let push = "[[step]]\nid = \"push\"";
    let plan =
        "[[step]]\nid = \"plan\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives_criteria = true\n\n";
    let lock = "[[step]]\nid = \"lock\"\nkind = \"gate\"\ntitle = \"鎖條件\"\nlocks_criteria = true\n\
                when = [{ fact = \"changed_lines\", op = \"lt\", value = 0 }]\n\n";
    let start = "[[step]]\nid = \"open-workspace\"";
    let wait = "[[step]]\nid = \"wait-ci\"";
    let text = reviewed_first("");
    let from = text.find("[[step]]\nid = \"review\"").unwrap();
    let to = text.find(push).unwrap();
    let review = text[from..to].trim_end().to_string() + "\nchecks_criteria = true\n\n";
    let text = format!("{}{lock}{checks}{}", &text[..from], &text[to..]);
    text.replace(start, &format!("{plan}{start}"))
        .replace(wait, &format!("{review}{wait}"))
}

/// 跑檢查那格只查了排版和語法（留了關給 GitHub），GitHub 又沒把留給它的跑完：等檢查那格先放行、不回答，
/// 合併那格的派工單帶著還沒答的那一條；按了〔合併〕在這台補跑過才合，合了之後那一條變成達到，證據寫在這台跑完。
#[test]
fn a_condition_left_open_by_the_ci_step_is_answered_by_the_merge() {
    let mut r = Rig::new("ghf-answer-at-merge");
    // 第一次（跑檢查那格）留 `rust (1)` 給 GitHub；之後（合併那格補跑）整套跑。假 GitHub 只列 `test`，`rust (1)` 一直沒出現。
    let count = r.site.dir.join("checks-ran");
    let script = format!(
        "#!/bin/sh\nn=$(cat '{c}' 2>/dev/null || echo 0); n=$((n+1)); echo $n > '{c}'\n\
         left=; [ $n -eq 1 ] && left=',\"left\":[\"test\",\"rust (1)\"]'\n\
         printf '{{\"format\":1,\"total\":5,\"red\":[],\"skipped\":[]%s}}' \"$left\" > \"$FOREMAN_REPORT\"\n",
        c = count.display()
    );
    r.site
        .on_main("checks", &[("check.sh", Some(script.as_bytes()))]);
    let mut project = r.site.project();
    project.checks = Some("check.sh".to_string());
    r.h.set_project(project, By::Program).unwrap();
    store_common::mark_checked(&r.db, "demo");
    let table = snap_of(&judged_table());
    r.publish_snap(table.clone());
    let job = r.open_with(table);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.calls("merged "), 0);
    let ran = || std::fs::read_to_string(&count).unwrap().trim().to_string();
    assert_eq!(ran(), "1", "等檢查那格不該在這台跑");
    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(
        (r.calls("merged "), ran().as_str()),
        (1, "2"),
        "補跑一次才合"
    );

    let runs = std::fs::read_dir(foreman::cmd_run::runs_dir(&r.db)).unwrap();
    let carried: Vec<bool> = runs
        .filter_map(|d| {
            program_message::read_order(&d.unwrap().path())
                .ok()
                .flatten()
        })
        .filter(|o| o.action == "merge")
        .map(|o| o.workspace.unwrap().github.unwrap().waiting.is_some())
        .collect();
    assert_eq!(carried, [true], "合併那格的派工單沒帶還沒答的條件");
    // 審程式的 AI 也知道測試留給 GitHub：題目叫它 place 都填 github，交回時填 local 的站不住（`proof.rs`）。
    let runs = std::fs::read_dir(foreman::cmd_run::runs_dir(&r.db)).unwrap();
    let told: Vec<Vec<String>> = runs
        .filter_map(|d| read_order(&d.unwrap().path()).ok().flatten())
        .filter(|o| o.step_name == "review")
        .map(|o| o.only_checks.unwrap().left)
        .collect();
    let left = vec!["test".to_string(), "rust (1)".to_string()];
    assert_eq!(told, [left], "審程式那格的派工單沒帶留給 GitHub 的關");
    let reader = Reader::open(&r.db).unwrap();
    let panel = data::panel(&reader, Ask::Job(job), cmd_job::now()).unwrap();
    let items = &panel["panel"]["criteria"]["items"];
    assert_eq!(items[1]["verdict"], "met", "{items}");
    let evidence = items[1]["evidence"].as_str().unwrap();
    assert!(
        evidence.contains("GitHub 沒有跑，合併前在這台電腦跑完"),
        "{evidence}"
    );
}

/// 審的 AI 看不到檢查結果：不停下來問，等檢查那格查到兩邊都過，那一條變成達到。
/// 開著〔做到好〕的自己合；沒開的停在〔合併〕，那時面板上就看得到。
#[test]
fn a_condition_that_only_waits_for_checks_reaches_the_merge_by_itself() {
    for through in [true, false] {
        let mut r = Rig::new(&format!("ghf-answer-{through}"));
        let script = "#!/bin/sh\nprintf '{\"format\":1,\"total\":5,\"red\":[],\"skipped\":[\"x\"]}' > \"$FOREMAN_REPORT\"\n";
        r.site
            .on_main("checks", &[("check.sh", Some(script.as_bytes()))]);
        let mut project = r.site.project();
        project.checks = Some("check.sh".to_string());
        r.h.set_project(project, By::Program).unwrap();
        store_common::mark_checked(&r.db, "demo");
        let table = snap_of(&judged_table());
        r.publish_snap(table.clone());
        let job = r.open_with(table);
        if through {
            r.through(job, true);
        } else {
            r.until_gate(job, "approve-merge");
            assert_eq!(r.calls("merged "), 0);
        }
        if through {
            r.until_gate(job, "after");
            assert_eq!(r.calls("merged "), 1);
        }
        // 中間沒有停下等使用者：審那格只跑一次、沒有不過，歷史也沒有停下那一筆。
        assert!(r.reasons(job, "review").is_empty());
        let stops = flow_common::query(
            &r.db,
            &format!("SELECT note FROM history WHERE job_id = {job} AND kind = 'stopped'"),
        );
        let at_gate = |s: &String| s.contains("\"gate\"");
        assert!(stops.iter().all(at_gate), "{stops:?}");
        let judged = flow_common::query(
            &r.db,
            &format!("SELECT note FROM history WHERE job_id = {job} AND kind = 'judged'"),
        );
        assert_eq!(judged.len(), 2, "{judged:?}");
        assert!(judged[0].contains("\"by_checks\":1"), "{judged:?}");

        let reader = Reader::open(&r.db).unwrap();
        let panel = data::panel(&reader, Ask::Job(job), cmd_job::now()).unwrap();
        let items = &panel["panel"]["criteria"]["items"];
        assert_eq!(items[0]["evidence"], "看了 a.rs:3", "{items}");
        assert_eq!(items[1]["verdict"], "met", "{items}");
        let evidence = items[1]["evidence"].as_str().unwrap();
        let at = &r.pr(job).2[..7];
        for part in [
            &format!("檢查全過。等自動檢查過關時的那一版（{at}）在 GitHub 全過；"),
            "共 5 個，過 4 個，跳過 1 個",
            "其餘部分：fmt 與 clippy 都跑過，結束碼 0。",
        ] {
            assert!(evidence.contains(part), "少了「{part}」：{evidence}");
        }
    }
}

/// 沒過的那一版的紀錄放進實作的題目；之後推了新的一版、被別的格子退回來，題目寫明那是舊的一版。
#[test]
fn the_red_log_reaches_the_ai_and_is_called_old_after_a_new_push() {
    use foreman::worker::parts::CI_TITLE;
    use foreman::worker::run::prompt_text;
    let mut r = Rig::new("ghf-log-told");
    let review = "[[step]]\nid = \"review\"\nkind = \"ai\"\nprompt = \"p/review.md\"\ngives = [\"review\"]\n\
                  on_fail = { back_to = \"implement\", max = 1 }\n\n";
    let wait = "[[step]]\nid = \"wait-ci\"";
    let table = flow_table("合併後看一下").replace(wait, &format!("{review}{wait}"));
    std::fs::write(r.site.dir.join("red-with-log"), "2").unwrap();
    let job = r.open_with(snap_of(&table));
    let (step, _) = r.stopped(job);
    assert_eq!(step, "review");
    r.retry(job);
    r.stopped(job);
    let mut heads = Vec::new();
    let mut seen = Vec::new();
    for row in Reader::open(&r.db).unwrap().runs(job).unwrap() {
        let dir = run_dir(&foreman::cmd_run::runs_dir(&r.db), job, row.run);
        let Ok(Some(order)) = read_order(&dir) else {
            continue;
        };
        let p = prompt_text(&order);
        if order.step_name != "implement" {
            assert!(!p.contains(CI_TITLE), "審程式的不該有：{p}");
            continue;
        }
        let ci = order.brief.unwrap().ci;
        assert_eq!(ci.is_some(), p.contains(CI_TITLE));
        if let Some(ci) = &ci {
            heads.push((ci.said.clone(), ci.head.clone()));
        }
        let old = p.contains("是舊的一版，之後推了");
        seen.push((old, p.contains("種子 還剩1次"), p.contains("種子 還剩0次")));
    }
    // 第 1 次開始做、第一版沒過、第二版沒過、審程式退回、審程式停下後按〔再試〕、審程式又退回（按了之後退回次數重算）。
    let old = (true, false, true);
    assert_eq!(
        seen,
        [
            (false, false, false),
            (false, true, false),
            (false, false, true),
            old,
            old,
            old,
        ]
    );
    let [first, second, later @ ..] = &heads[..] else {
        panic!("{heads:?}");
    };
    assert_eq!((&first.0, &second.0), (&first.1, &second.1));
    assert_ne!(first.0, second.0);
    let mut before = &second.1;
    for (said, head) in later {
        assert_eq!(said, &second.0, "說的都是第二版");
        assert_ne!(head, before, "每次都推了新的一版：{heads:?}");
        before = head;
    }
    assert_ne!(before, &r.pr(job).2[..7], "最後那次寫完又推了一版");
}

/// 沒過之後新的一版推上去了、開 PR 那格卻因為說明裡有金鑰退回：題目照樣寫沒過的是舊的一版（拿掉 `push.rs` 交回的那張 PR 會紅）。
#[test]
fn a_new_push_makes_the_red_version_old_even_when_the_pr_text_is_refused() {
    use foreman::worker::run::prompt_text;
    let mut r = Rig::new("ghf-log-refused");
    let table = flow_table("合併後看一下").replace(
        "action = \"open-pr\"",
        "action = \"open-pr\"\non_fail = { back_to = \"implement\", max = 2 }",
    );
    std::fs::write(r.site.dir.join("red-with-log"), "1").unwrap();
    std::fs::write(r.site.dir.join("key-in-pr"), "").unwrap();
    let job = r.open_with(snap_of(&table));
    r.until_gate(job, "approve-merge");
    let runs = Reader::open(&r.db).unwrap().runs(job).unwrap();
    let orders: Vec<Order> = (runs.iter())
        .filter_map(|row| {
            read_order(&run_dir(&foreman::cmd_run::runs_dir(&r.db), job, row.run)).unwrap()
        })
        .collect();
    let [_, red, refused] = &orders[..] else {
        panic!("實作該做三次：{}", orders.len());
    };
    let ci = |o: &Order| o.brief.as_ref().unwrap().ci.clone().unwrap();
    assert_eq!(ci(red).said, ci(red).head);
    let (said, head) = (ci(refused).said, ci(refused).head);
    assert_eq!(said, ci(red).said);
    assert_ne!(said, head);
    let told = format!("版本 {said} 是舊的一版，之後推了 {head}。");
    let p = prompt_text(refused);
    assert!(p.contains(&told), "{p}");
}

/// 第一版沒過 → 推第二版 → 第二版在 GitHub 上過了 → 審程式退回：寫程式那格的題目寫最新一版過了、第一版是舊的、不用再修。
/// 這裡寫程式那格是測試演的、不經過真的工人，所以等整件停下之後，才從執行資料夾讀回派工單、照工人的做法叫 `ci_now::fill`
/// 問假 GitHub（工人真的在 AI 起來之前叫、題目真的寫進去的在 `ci_in_prompt.rs`）。拿那句說的版本跟哪一版比，由那邊的表格測試抓。
#[test]
fn after_a_newer_version_passed_the_old_failure_is_marked_old() {
    use foreman::engine::program::github::ci_now::fill;
    use foreman::worker::run::prompt_text;
    let mut r = Rig::new("ghf-log-passed");
    let review = "[[step]]\nid = \"review\"\nkind = \"ai\"\nprompt = \"p/review.md\"\ngives = [\"review\"]\n\
                  on_fail = { back_to = \"implement\", max = 1 }\n\n";
    let wait = "[[step]]\nid = \"wait-ci\"";
    let table = flow_table("合併後看一下").replace(wait, &format!("{review}{wait}"));
    std::fs::write(r.site.dir.join("red-with-log"), "1").unwrap();
    let job = r.open_with(snap_of(&table));
    let (step, _) = r.stopped(job);
    assert_eq!(step, "review");
    let runs = Reader::open(&r.db).unwrap().runs(job).unwrap();
    let mut orders: Vec<Order> = (runs.iter())
        .filter_map(|row| {
            read_order(&run_dir(&foreman::cmd_run::runs_dir(&r.db), job, row.run)).unwrap()
        })
        .filter(|o| o.step_name == "implement")
        .collect();
    let mut last = orders.pop().expect("實作做過");
    let ci = last
        .brief
        .as_ref()
        .and_then(|b| b.ci.clone())
        .expect("退回原因有那句");
    assert_ne!(ci.said, ci.head, "審程式退回時已經推了新的一版");
    assert!(ci.log.is_some(), "第一版的紀錄存下來了");
    let (number, _, now, _) = r.pr(job);
    let asked = fill(&mut last).expect("有那句就問");
    assert!(asked.starts_with("問過 GitHub（"), "{asked}");
    let p = prompt_text(&last);
    for part in [
        format!(
            "開始前剛問過 GitHub：PR #{number} 現在是 {}，檢查都過了。",
            &now[..7]
        ),
        format!(
            "版本 {} 是舊的一版，它在 GitHub 上沒過的地方已經不用再修；退回原因裡有別的意見就照那些改。",
            ci.said
        ),
    ] {
        assert!(p.contains(&part), "少了「{part}」：{p}");
    }
    assert!(!p.contains("先看沒過的是不是這次改壞的"), "{p}");
}
