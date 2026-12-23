//! `probe-project`：查一個專案跑不跑得起來。在剛開好的全新資料夾裡，照真的跑檢查那格的做法跑專案的檢查腳本，
//! 把缺什麼、怎麼補記在專案上（`store/probe.rs`）；查過才開得了會碰程式碼的工作。
//!
//! 跑腳本那段（環境、判紅、單獨重跑）跟 `run-checks` 是同一段程式（`run_checks::one_round`），派工單帶的也一樣：
//! 在別的地方跑會拿到你真的登入，查過了真的跑還是會紅。
//!
//! 查了沒過也交「過」：這件工作照樣走到收尾、做完，過不過只看專案上記的。停下等人的話，重查要先放棄舊的那件，
//! 而放棄只收你本人。只有「沒查成」才停下，專案的狀態不動：抓不到主分支、下面兩種舊資料夾、途中別處的設定變了
//! （盯檔那道，`cmd_program.rs` 的 `finish`，會把這裡交的整份丟掉）。
//!
//! 一份資料夾只查一次（`PROBED`）：查第二次時上一次裝好的套件、改過的 git 設定都還在，會誤過。
//! 所以被砍掉重派、或按再試時，只要腳本已經跑過就停下，請人另開一件。
//!
//! 刻意不處理：檢查腳本自己悄悄少跑一塊、又沒列進跳過的，這裡看不出來（結果印總數讓人對）；
//! 分不出「連不上網」與「套件壞了」，兩種都算沒過，連上後重查。

use super::message::{ProgramOrder, ProgramOutcome};
use super::run_checks::{Runner, moved, on_main, one_round, put_script};
use super::workspace::open::{checkout_main, fetch_main};
use super::workspace::{broken, need};
use super::{BackgroundDone, Mark};
use crate::cmd_job::shell_word;
use crate::guard::prints::GitSettings;
use crate::store::Project;
use crate::store::probe::{Found, ProbeSaid};
use crate::workspace::git::{Git, clear_locks};
use crate::workspace::{dirs_writable, git_dir, head};
use foreman_core::check_run::{Verdict, judge};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// 真的跑檢查那格給多久（分鐘）。跟 `tables/` 底下正式的表 `run-checks` 那格的 `timeout_min` 同一個數
/// （tests/table_real.rs 對）：專案的測試真的要更久時，兩邊一起調長。
pub const CHECKS_MIN: u32 = 30;

/// 這份資料夾跑過腳本了（控制程式那份的 `.git/` 底下；盯檔、比 git 設定都不看它）。
const PROBED: &str = "foreman-probed";

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<BackgroundDone, String> {
    probe(order, Duration::from_secs(u64::from(CHECKS_MIN) * 60), mark)
}

/// 同 `run`；`limit` 是每跑一次（含單獨重跑紅的）最多多久，也是真的跑檢查那格的時限。只有測試給別的數。
pub fn probe(order: &ProgramOrder, limit: Duration, mark: Mark) -> Result<BackgroundDone, String> {
    let ws = match need(order) {
        Ok(ws) => ws,
        Err(o) => return Ok(o.into()),
    };
    let (control, p) = (&ws.control, &ws.project);
    let Some(dir) = order.dir.as_deref() else {
        return Ok(broken("派工單沒有這次執行的資料夾").into());
    };
    let git = git_dir(control);
    if !git.is_dir() {
        return Ok(broken("還沒有控制程式那份：查專案之前要有開資料夾那格").into());
    }
    // 開好之後專案改登記到別的 repo、或這份已經查過：裡面不是要查的東西。拿掉任一個 tests/project_check.rs 會紅。
    let origin = Git::local(control)
        .args(["config", "--get", "remote.origin.url"])
        .output()?
        .line();
    if git.join(PROBED).exists() || origin != *p.remote.as_ref().unwrap_or(&p.path) {
        return Ok(broken(format!(
            "這份資料夾查過、查到一半，或開好之後專案改登記到別處，不能接著查。請下 foreman project check {}，會從全新的資料夾查起",
            shell_word(&p.name)
        ))
        .into());
    }
    clear_locks(&git)?;
    // 資料夾可能開好很久了：查的是現在的主分支。
    fetch_main(control, &p.branch)?;
    mark("probe:fetched")?;
    checkout_main(control, &p.branch)?;
    mark("probe:checked-out")?;

    let mut found = Found::default();
    found.missing.extend(own_paths(p));
    let script = match &p.checks {
        None => Err(format!(
            "沒登記檢查腳本（專案自己寫的、一次跑完測試的那支）：登記時加 --checks <{} 裡的腳本>",
            p.path
        )),
        Some(c) => on_main(ws, c, &[])?.ok_or_else(|| {
            format!(
                "檢查腳本 {c} 在主分支 {} 上找不到：先把它合進主分支",
                p.branch
            )
        }),
    };
    match script {
        Err(why) => {
            found.missing.push(why);
            found
                .unchecked
                .push("套件與測試（沒有檢查腳本可跑）".to_string());
        }
        Ok((text, _, same_in_repo)) => {
            let before = GitSettings::of(control)?;
            let script = put_script(control, dir, &text, same_in_repo.as_deref(), mark)?;
            let tested = head(control)?;
            std::fs::write(git.join(PROBED), "")
                .map_err(|e| format!("寫不進 {}：{e}", git.join(PROBED).display()))?;
            mark("probe:marked")?;
            let mut runner = Runner::new(order, &script, control, dir);
            run_all(&mut runner, control, p, limit, &mut found, mark)?;
            if let Some(why) = moved(control, &tested)? {
                (found.missing).push(format!(
                    "裝套件或跑測試會改到進了版控的檔，真的工作跑到這裡也會停：{why}"
                ));
            }
            let changed = before.changed(&GitSettings::of(control)?);
            if !changed.is_empty() {
                found.missing.push(format!(
                    "裝套件或跑測試會改 git 的設定，真的工作跑到這裡也會停：{}。多半是裝套件的工具順手改的，在檢查腳本裡把那一步關掉",
                    changed.join("、")
                ));
            }
        }
    }
    mark("probe:done")?;
    Ok(BackgroundDone {
        probe: Some(ProbeSaid {
            project: p.clone(),
            found,
        }),
        ..ProgramOutcome::Passed {
            facts: Default::default(),
            pr: None,
        }
        .into()
    })
}

/// 全部跑一次；過了再把登記的每一種各跑一次，最後算真的跑檢查那格最久要多久。查到的寫進 `found`。
/// 每一種跑之前把沒進版控的檔清乾淨：真的跑檢查是在全新的一份裡先跑改到的那種，那一種自己沒裝套件、靠別種編出來的東西，
/// 不清就看不出來。拿掉 tests/project_check.rs「每一種要自己裝得起來」會紅。
fn run_all(
    runner: &mut Runner,
    control: &Path,
    p: &Project,
    limit: Duration,
    found: &mut Found,
    mark: Mark,
) -> Result<(), String> {
    let minutes = |d: Duration| u64::try_from(d.as_millis().div_ceil(60_000)).unwrap_or(u64::MAX);
    let too_long = |what: &str| {
        format!(
            "{what}跑了 {} 分鐘還沒結束，收掉了：真的工作跑測試只給這麼久。讓檢查腳本快一點，或看它卡在哪",
            minutes(limit)
        )
    };
    let mut kinds: Vec<&String> = Vec::new();
    for kind in p.pick.iter().flatten().flat_map(|x| &x.run) {
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    let began = Instant::now();
    // 跑一次（含重跑紅的）：各自重新起算期限，回結果與花了多久。
    let mut go = |checks: &[String], full: bool| {
        let start = Instant::now();
        runner.until = Some(start + limit);
        let got = one_round(runner, checks, full, mark)?;
        Ok::<_, String>((got, std::mem::take(&mut runner.late), start.elapsed()))
    };

    let (got, late, full_took) = go(&[], true)?;
    let bad = match got {
        _ if late => Some(too_long("測試")),
        Err(why) => Some(format!(
            "檢查腳本沒跑完，或回報跟結束碼對不上（沒寫回報的，多半是套件裝不起來或程式編不過）。{why}"
        )),
        Ok(round) => {
            found.total = round.report.total;
            found.skipped.clone_from(&round.report.skipped);
            match judge(std::slice::from_ref(&round), &[]) {
                Verdict::Pass => None,
                Verdict::Fail(_) => Some(format!(
                    "測試有 {} 個紅的：{}。先在主分支修好",
                    round.red.len(),
                    round.red.join("、")
                )),
                Verdict::Stop(why) => Some(format!("{why}，等於沒驗：看檢查腳本為什麼跑不到")),
            }
        }
    };
    if let Some(why) = bad {
        found.missing.push(why);
        found.unchecked.extend(
            kinds
                .iter()
                .map(|k| format!("{k} 這一種（全部跑一次還沒過）")),
        );
        return Ok(());
    }

    let mut parts = Duration::ZERO;
    // 接在某一種後面再全部跑一次要多久。先當成跟從零開始一樣久；照這樣算會超過，才真的跑一次來量（`measured`）：
    // 那時套件已經裝好，裝很久的專案差很多，不量會把跑得完的也擋下。
    let (mut again, mut measured) = (full_took, false);
    let left = |from: usize, why: &str| -> Vec<String> {
        (kinds.iter().skip(from))
            .map(|k| format!("{k} 這一種（{why}）"))
            .collect()
    };
    for (i, kind) in kinds.iter().enumerate() {
        // 這一格的時限（tables/project-check.toml）要裝得下還沒開始的這一次：太多種又都慢時自己停下說原因，
        // 不等巡查判逾時（那樣專案一直停在「還沒查」）。
        if began.elapsed() > limit * 3 {
            (found.missing).push(
                "登記的種類太多，一種一種跑查不完：把幾種併成一種再登記（--pick）".to_string(),
            );
            found.unchecked.extend(left(i, "時間用完"));
            return Ok(());
        }
        if let Err(e) = clean(control) {
            (found.missing).push(format!(
                "跑測試留下清不掉的檔，後面幾種查不了；多半是還有程式在寫，讓檢查腳本結束前把自己開的程式收掉。{e}"
            ));
            found.unchecked.extend(left(i, "清不掉上一次留下的檔"));
            return Ok(());
        }
        let (got, late, took) = go(std::slice::from_ref(*kind), false)?;
        parts += took;
        if late {
            found.missing.push(too_long(&format!("{kind} 這一種")));
            found.unchecked.extend(left(i + 1, "前一種沒跑完"));
            return Ok(());
        }
        match got {
            Err(why) => found.missing.push(format!(
                "登記了 {kind} 這一種，檢查腳本不認得或跑不起來：改腳本，或改登記的 --pick。{why}"
            )),
            Ok(r) if !r.red.is_empty() => found.missing.push(format!(
                "只跑 {kind} 這一種時有 {} 個紅的：{}",
                r.red.len(),
                r.red.join("、")
            )),
            Ok(r) if r.report.total == 0 => found.missing.push(format!(
                "登記了 {kind} 這一種，檢查腳本一個測試都沒跑：改腳本，或改登記的 --pick"
            )),
            Ok(r) => {
                for name in r.report.skipped {
                    if !found.skipped.contains(&name) {
                        found.skipped.push(name);
                    }
                }
            }
        }
        if !measured && found.missing.is_empty() && parts.min(full_took) + again > limit {
            // 這一種跑完的東西都還在，跟真的跑檢查一樣接著全部跑一次。拿掉 tests/project_check.rs「裝很久的」會紅。
            let (got, late, took) = go(&[], true)?;
            let what = format!("接在 {kind} 這一種後面再全部跑一次");
            let bad = match got {
                _ if late => Some(too_long(&what)),
                Err(why) => Some(format!("{what}沒跑完。{why}")),
                Ok(r) if !r.red.is_empty() => Some(format!(
                    "{what}有 {} 個紅的：{}",
                    r.red.len(),
                    r.red.join("、")
                )),
                Ok(_) => None,
            };
            if let Some(why) = bad {
                found.missing.push(why);
                found.unchecked.extend(left(i + 1, "前面沒過"));
                return Ok(());
            }
            (again, measured) = (took, true);
        }
        // 已經超過就不用再跑：後面的種類只會更久。
        if measured && parts.min(full_took) + again > limit {
            found.unchecked.extend(left(i + 1, "已經太久了"));
            break;
        }
    }
    // 真的跑檢查：改到的那幾種合起來跑一次、再全部跑一次。合起來最久是各種加總，但不會比全部跑一次久。
    let worst = parts.min(full_took) + again;
    found.took_min = Some(minutes(worst));
    if measured && worst > limit {
        found.missing.push(format!(
            "跑完要 {} 分鐘，超過真的工作給的 {} 分鐘（先跑改到的那幾種、再全部跑一次，合起來算）：讓檢查腳本分開同時跑",
            minutes(worst),
            minutes(limit)
        ));
    }
    Ok(())
}

/// 把沒進版控的檔清乾淨，回到剛開好的樣子。唯讀的資料夾（Go 的套件快取就是）補上寫入權限再清；
/// 還有程式剛好在收尾、在寫的，每 0.2 秒再清一次、最多 5 秒，再不行就是腳本留了程式在背景，回錯。
fn clean(control: &Path) -> Result<(), String> {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        match Git::local(control).args(["clean", "-ffdxq"]).run() {
            Err(e) if Instant::now() >= until => return Err(e),
            Err(_) => {
                dirs_writable(control);
                std::thread::sleep(Duration::from_millis(200));
            }
            Ok(_) => return Ok(()),
        }
    }
}

/// `PATH` 裡指到你自己那份專案底下的：全新資料夾裡沒裝到的套件會從那裡拿到，查了也誤過。回一項缺的。
fn own_paths(p: &Project) -> Option<String> {
    let real = |at: &Path| at.canonicalize().unwrap_or_else(|_| at.to_path_buf());
    let home = PathBuf::from(&p.path);
    let path = std::env::var_os("PATH")?;
    let hits: Vec<String> = std::env::split_paths(&path)
        .filter(|d| d.starts_with(&home) || real(d).starts_with(real(&home)))
        .map(|d| d.display().to_string())
        .collect();
    (!hits.is_empty()).then(|| {
        format!(
            "控制程式找程式的路徑（PATH）指到你自己那份專案裡：{}。會拿到你裝好的套件，查了也誤過；從乾淨的終端機重裝一次服務（foreman service install）",
            hits.join("、")
        )
    })
}
