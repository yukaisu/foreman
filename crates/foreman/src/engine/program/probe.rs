//! `probe-project`：查一個專案跑不跑得起來。在剛開好的全新資料夾裡，照真的跑檢查那格的做法跑專案的檢查腳本，
//! 把缺什麼、怎麼補記在專案上（`store/probe.rs`）；查過才開得了會碰程式碼的工作。
//!
//! 跑腳本那段（環境、判紅、單獨重跑）跟 `run-checks` 是同一段程式（`run_checks::one_round`），派工單帶的也一樣：
//! 在別的地方跑會拿到你真的登入，查過了真的跑還是會紅。
//!
//! 查了沒過也交「過」：這件工作照樣走到收尾、做完，過不過只看專案上記的。停下等人的話，重查要先放棄舊的那件，
//! 而放棄只收你本人。只有「沒查成」才停下，專案的狀態不動：抓不到主分支、下面兩種舊資料夾、關不住檢查腳本、
//! 它留下的程式收不掉（兩種都見 `pen.rs`；還有程式活著，連「缺什麼」都不能信）、途中別處的設定變了
//! （盯檔那道，`cmd_program.rs` 的 `finish`，會把這裡交的整份丟掉）。
//!
//! 一份資料夾只查一次（`PROBED`）：查第二次時上一次裝好的套件、改過的 git 設定都還在，會誤過。
//! 所以被砍掉重派、或按再試時，只要腳本已經跑過就停下，請人另開一件。
//!
//! 刻意不處理：檢查腳本自己悄悄少跑一塊、又沒列進跳過的，這裡看不出來（結果印總數讓人對）；
//! 分不出「連不上網」與「套件壞了」，兩種都算沒過，連上後重查。

use super::message::{OrderWorkspace, ProgramOrder, ProgramOutcome};
use super::pen::Stuck;
use super::run_checks::{Runner, Script, moved, on_main, one_round, put_script, take_turn};
use super::workspace::open::{checkout_main, fetch_main};
use super::workspace::{broken, need};
use super::{BackgroundDone, Mark};
use crate::cmd_job::shell_word;
use crate::guard::prints::GitSettings;
use crate::store::Project;
use crate::store::probe::{Found, ProbeSaid};
use crate::workspace::git::{Git, clear_locks};
use crate::workspace::{dirs_writable, git_dir, head};
use foreman_core::check_run::{Round, Verdict, judge};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// 真的跑檢查那格給多久（分鐘）。跟 `tables/` 底下正式的表 `run-checks` 那格的 `timeout_min` 同一個數
/// （tests/table_real.rs 對）：專案的測試真的要更久時，兩邊一起調長。
pub const CHECKS_MIN: u32 = 30;

/// 腳本結束後，等還在寫的程式收尾多久。測試框架的背景程式通常一兩秒內自己結束，5 秒夠寬；更久的多半不會自己停，
/// 等也沒用。真的有專案收尾就是比較久（訊息會說清不掉），再調長。
/// 正式跑時腳本自己起的已經先收光（`pen.rs`），這裡等的是別的服務裡還在收尾的程式；直接叫函式的測試收不到
/// 另開一組的，也靠它（tests/project_check.rs 的 `folders_turned_read_only_while_waiting_are_cleaned`）。
const SETTLE: Duration = Duration::from_secs(5);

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
        // 不用 `no_control`：這種工作只有 `foreman project check` 開得了，叫人另開一件走不通。
        return Ok(broken(format!(
            "控制程式那份專案資料夾不在：{}。開好之後才不見的，找得回來就放回原位再按〔重試〕；\
找不回來就按〔放棄〕，再下 foreman project check {}，會從全新的資料夾查起",
            control.display(),
            shell_word(&p.name)
        ))
        .into());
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
    found
        .missing
        .extend(own_paths(p, order.path_prepend.as_deref()));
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
        Ok(script) => run_script(order, ws, dir, &script, limit, &mut found, mark)?,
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

/// 有檢查腳本時：排本機檢查的位置、擺好腳本、跑三段（`run_all`）、收光、看有沒有改到進版控的檔與 git 設定。查到的寫進 `found`。
fn run_script(
    order: &ProgramOrder,
    ws: &OrderWorkspace,
    dir: &Path,
    script: &Script,
    limit: Duration,
    found: &mut Found,
    mark: Mark,
) -> Result<(), String> {
    let (control, p) = (&ws.control, &ws.project);
    let git = git_dir(control);
    // 跟真的跑檢查一樣排本機檢查的位置；排到這一段的時限還沒輪到就不跑，說原因。
    // 排隊最多等 `limit`；每一段的時限從輪到之後才算，「太多種就不再開始下一種」那道從排隊前算，這一格的總時限
    // （tables/project-check.toml）才裝得下。
    let queued_at = Instant::now();
    let Ok(turn) = take_turn(order, control, "查專案", Some(queued_at + limit)) else {
        queue_late(found, limit);
        return Ok(());
    };
    let before = GitSettings::of(control)?;
    let placed = put_script(control, dir, script, mark)?;
    let tested = head(control)?;
    // 先開關住腳本的那一組：開不出時腳本還沒跑，排除原因後可以直接再試。
    let mut runner = Runner::new(order, &placed, control, dir)?;
    runner.queue = turn.held().cloned();
    std::fs::write(git.join(PROBED), "")
        .map_err(|e| format!("寫不進 {}：{e}", git.join(PROBED).display()))?;
    mark("probe:marked")?;
    let ran = run_all(&mut runner, control, p, (limit, queued_at), found, mark);
    // 不管跑成什麼樣都先收光：之後的核對與比對才作數。
    runner.shut()?;
    ran?;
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
    Ok(())
}

/// 三段，查到的寫進 `found`：全部跑一次；登記兩種以上時每一種各跑一次（說得出是哪一種）；最後照真的跑檢查最久的走法走一趟
/// ——登記的合成一次跑、接著在同一份裡全部跑（真的工作只在挑的那輪一個都沒測到時才接全套，這裡量最壞的情況），
/// 兩次合起來不能超過 `limit`。時間只認走這一趟量到的，不拿前面的加加減減去估：
/// 套件誰裝、裝幾次每個專案不同，估的會把跑得完的擋下。只改到其中幾種的時間不會比合起來久。
/// 每一段開始前先回到剛開好的樣子（`clean`）：真的工作是在全新的一份裡跑，靠前一段裝好的套件才跑得動的要看得出來。
/// 拿掉清檔 tests/project_check.rs「每一種要自己裝得起來」會紅。
fn run_all(
    runner: &mut Runner,
    control: &Path,
    p: &Project,
    (limit, queued_at): (Duration, Instant),
    found: &mut Found,
    mark: Mark,
) -> Result<(), String> {
    let mut kinds: Vec<String> = Vec::new();
    for kind in p.pick.iter().flatten().flat_map(|x| &x.run) {
        if !kinds.contains(kind) {
            kinds.push(kind.clone());
        }
    }
    let began = Instant::now();
    // 跑一次（含重跑紅的），到 `until` 還沒完就收掉；回結果與是不是被收掉的。
    let mut go = |runner: &mut Runner, checks: &[String], until: Instant| {
        runner.until = Some(until);
        let got = one_round(runner, checks, checks.is_empty(), mark)?;
        Ok::<_, String>((got, std::mem::take(&mut runner.late)))
    };
    const WALK: &str = "先跑改到的那幾種、再接著全部跑一次";
    let left = |from: usize, why: &str| -> Vec<String> {
        (kinds.iter().skip(from))
            .map(|k| format!("{k} 這一種（{why}）"))
            .collect()
    };
    let dirty = |e: String| {
        format!(
            "跑測試留下清不掉的檔，後面的查不了；多半是用別的帳號建的檔，或別的服務裡的程式（例如 docker 的容器）還在寫。看檢查腳本有沒有開了沒收。{e}"
        )
    };

    let (got, late) = go(runner, &[], began + limit)?;
    if let Some(why) = full_problem(&[], &got, late, "測試", limit) {
        found.missing.push(why);
        found.unchecked.extend(left(0, "全部跑一次還沒過"));
        return Ok(());
    }
    if let Ok(round) = got {
        found.total = round.report.total;
        found.skipped = round.report.skipped;
    }
    let mut took = began.elapsed();
    if kinds.is_empty() {
        found.took_min = Some(minutes(took));
        return Ok(());
    }

    if kinds.len() > 1 {
        let kinds_from = Instant::now();
        for (i, kind) in kinds.iter().enumerate() {
            // 這一格的時限（tables/project-check.toml）要裝得下還沒開始的這一次與最後那一趟：太多種又都慢時自己停下說原因，
            // 不等巡查判逾時（那樣專案一直停在「還沒查」）。
            let per_kind =
                (i > 0).then(|| kinds_from.elapsed() / u32::try_from(i).unwrap_or(u32::MAX));
            let clock = KindsClock {
                since_queued: queued_at.elapsed(),
                since_began: began.elapsed(),
                per_kind,
                left: kinds.len() - i,
            };
            if let Some(why) = kinds_out_of_time(limit, &clock) {
                found.missing.push(why.to_string());
                found.unchecked.extend(left(i, "時間用完"));
                return Ok(());
            }
            if let Err(e) = clean(runner, control)? {
                found.missing.push(dirty(e));
                found.unchecked.extend(left(i, "清不掉上一次留下的檔"));
                return Ok(());
            }
            let (got, late) = go(runner, std::slice::from_ref(kind), Instant::now() + limit)?;
            if late {
                found
                    .missing
                    .push(too_long(&format!("{kind} 這一種"), limit));
                found.unchecked.extend(left(i + 1, "前一種沒跑完"));
                return Ok(());
            }
            found.kinds(&got, std::slice::from_ref(kind));
        }
    }
    let not_walked = format!("{WALK}（前面沒過）");
    if !found.missing.is_empty() {
        found.unchecked.push(not_walked);
        return Ok(());
    }

    if let Err(e) = clean(runner, control)? {
        found.missing.push(dirty(e));
        found.unchecked.push(WALK.to_string());
        return Ok(());
    }
    let start = Instant::now();
    let slow = format!("{WALK}，合起來算");
    let (part, late) = go(runner, &kinds, start + limit)?;
    if late {
        found.missing.push(too_long(&slow, limit));
        return Ok(());
    }
    found.kinds(&part, &kinds);
    if !found.missing.is_empty() {
        found.unchecked.push(not_walked);
        return Ok(());
    }
    let (got, late) = go(runner, &[], start + limit)?;
    let what = if late { &slow } else { WALK };
    let before: Vec<Round> = part.into_iter().collect();
    (found.missing).extend(full_problem(&before, &got, late, what, limit));
    took = took.max(start.elapsed());
    found.took_min = Some(minutes(took));
    Ok(())
}

/// 一種一種跑時、開始下一種之前量到的時間（`kinds_out_of_time` 用）。
#[derive(Debug, Clone, Copy)]
pub struct KindsClock {
    /// 從排隊前算到現在：排隊等的時間也占這一格的總時限。
    pub since_queued: Duration,
    /// 從輪到之後算到現在。
    pub since_began: Duration,
    /// 已經跑完的那幾種平均一種多久；還一種都沒跑完是空的。
    pub per_kind: Option<Duration>,
    /// 還沒跑的有幾種，含接下來這一種。
    pub left: usize,
}

/// 開始下一種之前：這一格的總時限（`limit` 的 3 倍，從排隊前算）用完了沒。沒用完是空的；用完了回要寫給人看的原因。
/// 用完了才分說法，擋不擋只看總時限：不算排隊、照已跑完那幾種的平均，剩下的每一種都還開始得了，才說是排隊吃掉的，
/// 叫人晚點再查；不然就是種類真的太多，叫人併。還沒有平均可用時只看從輪到之後算有沒有超過：排隊和第一段各最多一段時限，
/// 正常走不到這裡，走到了是準備或收尾拖太久。tests/project_check.rs 的 `kinds_out_of_time_tells_queue_from_too_many_kinds` 守。
pub fn kinds_out_of_time(limit: Duration, c: &KindsClock) -> Option<&'static str> {
    let total = limit * 3;
    if c.since_queued <= total {
        return None;
    }
    let rest = u32::try_from(c.left.saturating_sub(1)).unwrap_or(u32::MAX);
    let last_starts = (c.per_kind).map_or(Some(c.since_began), |d| {
        d.checked_mul(rest)
            .and_then(|r| r.checked_add(c.since_began))
    });
    Some(match last_starts {
        Some(at) if at <= total => {
            "前面排隊等本機檢查等太久，剩下的時間不夠一種一種跑完：晚點再查一次（不是種類太多，不用改登記）"
        }
        _ => "登記的種類太多，一種一種跑查不完：把幾種併成一種再登記（--pick）",
    })
}

/// 排本機檢查的位置排到時限還沒輪到：查到的寫進 `found`，腳本沒跑。
fn queue_late(found: &mut Found, limit: Duration) {
    found.missing.push(format!(
        "排隊等本機檢查到了查專案的時限（{} 分鐘），沒有跑：這台一直有別的檢查在跑，晚點再查一次",
        minutes(limit)
    ));
    found.unchecked.push("套件與測試（排隊沒輪到）".to_string());
}

fn minutes(d: Duration) -> u64 {
    u64::try_from(d.as_millis().div_ceil(60_000)).unwrap_or(u64::MAX)
}

fn too_long(what: &str, limit: Duration) -> String {
    format!(
        "{what}跑了 {} 分鐘還沒結束，收掉了：真的工作跑測試只給這麼久。讓檢查腳本快一點（分開同時跑），或看它卡在哪",
        minutes(limit)
    )
}

/// 全部跑一次沒過的原因；過了是空的。怎麼算過跟真的跑檢查同一套（`judge`）：同一格裡先跑過的（`before`）一起交，
/// 同一個測試兩次都要單獨重跑才過，真的工作會停下。
fn full_problem(
    before: &[Round],
    got: &Result<Round, String>,
    late: bool,
    what: &str,
    limit: Duration,
) -> Option<String> {
    let round = match got {
        _ if late => return Some(too_long(what, limit)),
        Err(why) => {
            return Some(format!(
                "{what}沒跑完，或回報跟結束碼對不上（沒寫回報的，多半是套件裝不起來或程式編不過）。{why}"
            ));
        }
        Ok(round) => round,
    };
    match judge(&[before, std::slice::from_ref(round)].concat(), &[]) {
        Verdict::Pass => None,
        Verdict::Fail(_) => Some(format!(
            "{what}有 {} 個紅的：{}。先在主分支修好",
            round.red.len(),
            round.red.join("、")
        )),
        // 時好時壞的那種，原因後面接著測試自己印的幾行：怎麼補要寫在原因前面。
        Verdict::Stop(why) if ran_some(round) => Some(format!(
            "{what}有測試時好時壞，真的工作跑到這裡也會停下，先在主分支把它修穩：{why}"
        )),
        Verdict::Stop(why) => Some(format!(
            "{what}：{why}，真的工作跑到這裡也會停下。看檢查腳本為什麼跑不到"
        )),
    }
}

/// 有沒有真的跑到測試：一個都沒有、全部跳過都不算（條件跟跑檢查那格共用 `check_run::ran_nothing`）。
fn ran_some(round: &Round) -> bool {
    foreman_core::check_run::ran_nothing(round.report.total, round.report.skipped.len()).is_none()
}

impl Found {
    /// 只跑登記的這幾種：沒過的記成缺的，跳過的併進去。整種都跳過不算沒過。
    /// 給兩種以上是合在一次跑，那時每一種各自都跑過了：還不行的，是合在一起才不行。
    fn kinds(&mut self, got: &Result<Round, String>, kinds: &[String]) {
        let names = kinds.join("、");
        let (known, only, hint) = if kinds.len() > 1 {
            let at = format!("{names} 合在一次跑時");
            let hint = "（每一種單獨跑都過；腳本要收得下空白隔開的好幾種）";
            (format!("{at}，"), at, hint)
        } else {
            let known = format!("登記了 {names} 這一種，");
            (known, format!("只跑 {names} 這一種時"), "")
        };
        match got {
            Err(why) => self.missing.push(format!(
                "{known}檢查腳本不認得或跑不起來{hint}：改腳本，或改登記的 --pick。{why}"
            )),
            Ok(r) if !r.red.is_empty() => self.missing.push(format!(
                "{only}有 {} 個紅的{hint}：{}",
                r.red.len(),
                r.red.join("、")
            )),
            Ok(r) if r.report.total == 0 => self.missing.push(format!(
                "{known}檢查腳本一個測試都沒跑{hint}：改腳本，或改登記的 --pick"
            )),
            Ok(r) => {
                for name in &r.report.skipped {
                    if !self.skipped.contains(name) {
                        self.skipped.push(name.clone());
                    }
                }
            }
        }
    }
}

/// 把沒進版控的檔清乾淨，回到剛開好的樣子。清不掉先當成有唯讀的資料夾（Go 的套件快取就是），補上寫入權限再清；
/// 還不行多半是別的帳號建的檔，或單位外的程式還在寫，從這時起每 0.2 秒再清一次、最多 `SETTLE`，再不行回裡層的錯。
/// 清之前先收掉前一段留在背景的程式（下一段要從全新的樣子開始）；收不掉回外層的錯，整格停下。
fn clean(runner: &mut Runner, control: &Path) -> Result<Result<(), String>, Stuck> {
    runner.shut()?;
    let sweep = || Git::local(control).args(["clean", "-ffdxq"]).run();
    if sweep().is_ok() {
        return Ok(Ok(()));
    }
    dirs_writable(control);
    let until = Instant::now() + SETTLE;
    loop {
        match sweep() {
            Ok(_) => return Ok(Ok(())),
            Err(e) if Instant::now() >= until => return Ok(Err(e)),
            Err(_) => {
                std::thread::sleep(Duration::from_millis(200));
                // 等的時候才冒出來的唯讀資料夾也要補。
                dirs_writable(control);
            }
        }
    }
}

/// `PATH` 裡指到你自己那份專案底下的：全新資料夾裡沒裝到的套件會從那裡拿到，查了也誤過。回一項缺的。
/// `guard` 是 `--ai-path-prepend` 給的那個資料夾：控制程式刻意排進來擋裝套件的，只放過它本身。
fn own_paths(p: &Project, guard: Option<&Path>) -> Option<String> {
    let real = |at: &Path| at.canonicalize().unwrap_or_else(|_| at.to_path_buf());
    let home = PathBuf::from(&p.path);
    let guard = guard.map(real);
    let path = std::env::var_os("PATH")?;
    let hits: Vec<String> = std::env::split_paths(&path)
        .filter(|d| guard.as_ref() != Some(&real(d)))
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
