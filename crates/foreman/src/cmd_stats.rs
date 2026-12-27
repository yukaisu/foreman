//! `foreman stats`：每週合併的工作各要你按幾次、AI 重做幾成、花多久、停下要人救幾件。只讀，不改任何東西。
//! 一件怎麼算在 `stats.rs`；這裡讀資料檔、分週、分類、印字。每個數字的說法在 README〈每週的數字〉。

use crate::cmd_job::{self, Ctx, open_reader};
use crate::cmd_stage::{is_stage, listed};
use crate::cmd_table::say;
use crate::exit;
use crate::stats::{Counted, StepIs, Times, add_steps, count, steps_of};
use crate::store::probe::PROBE_TABLE;
use crate::store::read::Reader;
use crate::store::snap::Snap;
use crate::store::{By, JobId, Millis, Read, StoreError, UPGRADE_TABLE};
use crate::taipei;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::PathBuf;

const WEEK: Millis = 7 * 86_400_000;
/// 沒給 `--weeks` 時看幾週、最多幾週。
const WEEKS: u32 = 4;
const MOST_WEEKS: u32 = 52;
/// AI 做滿幾次才印「約幾成」、合併滿幾件才印平均與中位數：太少時差一次就差很多，印了會被當成準的。
const ENOUGH_TIMES: u32 = 20;
const ENOUGH_JOBS: usize = 5;

/// `args` 是 `stats` 後面的參數。回結束碼。
pub fn main(args: &[OsString], usage: &str) -> u8 {
    let asked = match parse(args) {
        Ok(a) => a,
        Err(why) => {
            eprintln!("{why}\n{usage}");
            return exit::BAD_INPUT;
        }
    };
    let Some(db) = cmd_job::db_path(
        asked.db.as_deref(),
        std::env::var_os("XDG_DATA_HOME"),
        std::env::var_os("HOME"),
    ) else {
        eprintln!("找不到資料檔該放哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME");
        return exit::BAD_INPUT;
    };
    let stage = is_stage(&db);
    let ctx = Ctx {
        db,
        db_flag: asked.db.clone(),
    };
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => {
            say("還沒有工作（資料檔還沒建）");
            return exit::OK;
        }
        Err(e) => return cmd_job::report(&ctx, &e),
    };
    match lines(&reader, cmd_job::now(), asked.weeks, asked.jobs, stage) {
        Ok(all) => {
            say(&all.join("\n"));
            exit::OK
        }
        Err(e) => cmd_job::report(&ctx, &e),
    }
}

struct Asked {
    weeks: u32,
    jobs: bool,
    db: Option<PathBuf>,
}

fn parse(args: &[OsString]) -> Result<Asked, String> {
    let (mut weeks, mut jobs, mut db) = (None, false, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy();
        let mut value = || {
            it.next()
                .filter(|v| !v.is_empty() && !v.to_string_lossy().starts_with("--"))
                .ok_or_else(|| format!("{text} 後面要接一個值"))
        };
        match text.as_ref() {
            "--jobs" => jobs = true,
            "--db" if db.is_none() => db = Some(PathBuf::from(value()?)),
            "--weeks" if weeks.is_none() => {
                let given = value()?.to_string_lossy().into_owned();
                let n = given.parse().ok();
                weeks = Some(
                    n.filter(|n| (1..=MOST_WEEKS).contains(n))
                        .ok_or_else(|| format!("--weeks 要是 1～{MOST_WEEKS}，給的是 {given}"))?,
                );
            }
            "--db" | "--weeks" => return Err(format!("{text} 給了兩次")),
            _ => return Err(format!("stats 不認得 {text}")),
        }
    }
    Ok(Asked {
        weeks: weeks.unwrap_or(WEEKS),
        jobs,
        db,
    })
}

/// 一件（照清單開的子工作已經併進來）。
struct One {
    id: JobId,
    title: String,
    project: String,
    /// 用的步驟表叫什麼、有沒有合併那格。
    table: String,
    merges: bool,
    counted: Counted,
    /// 另外打字說的幾句（跟按鈕一起送的不算）。
    said: usize,
    /// 你處理的剩事幾件、其中從指令登記的幾件。
    settled: usize,
    settled_cli: usize,
    /// 用 `job new --under` 加在它底下的：各自獨立，不併進來。
    added: BTreeSet<JobId>,
}

/// 印出來那幾週裡，每一類的合計。
#[derive(Default)]
struct Rest {
    own: usize,
    own_pressed: u32,
    practice: usize,
    dropped: usize,
    talks: usize,
    talks_pressed: u32,
    talks_unsure: u32,
    unreadable: usize,
}

/// 要印的每一行。`now` 決定這一週是哪一週；`stage`：這份是測試環境的資料檔。
/// 全部在一次讀裡讀完：中途有人寫入，數字也對得起來。
pub fn lines(
    reader: &Reader,
    now: Millis,
    weeks: u32,
    each: bool,
    stage: bool,
) -> Result<Vec<String>, StoreError> {
    let this_week = taipei::week_start(now);
    let since = this_week - WEEK * Millis::from(weeks - 1);
    let (all, practice, broken) = reader.one_read(|s| {
        let practice: BTreeSet<String> = (s.projects()?.into_iter())
            .filter(|p| p.remote.as_deref().is_some_and(listed))
            .map(|p| p.name)
            .collect();
        let (all, broken) = load(s)?;
        Ok((all, practice, broken))
    })?;

    let mut rest = Rest {
        unreadable: broken.iter().filter(|at| **at >= since).count(),
        ..Rest::default()
    };
    // 每週合併的，鍵是那一週的開頭。
    let mut merged: BTreeMap<Millis, Vec<One>> = BTreeMap::new();
    let shown = |at: Option<Millis>| at.filter(|at| *at >= since);
    for one in all {
        let c = &one.counted;
        let ended = c.merged.or(c.finished).or(c.cancelled);
        if one.table == UPGRADE_TABLE || one.table == PROBE_TABLE {
            if shown(ended).is_some() {
                rest.own += 1;
                rest.own_pressed += c.yours();
            }
        } else if !stage && practice.contains(&one.project) {
            rest.practice += usize::from(shown(ended).is_some());
        } else if c.cancelled.is_some() {
            rest.dropped += usize::from(shown(c.cancelled).is_some());
        } else if !one.merges {
            if shown(c.finished).is_some() {
                rest.talks += 1;
                rest.talks_pressed += c.yours();
                rest.talks_unsure += c.unsure;
            }
        } else if let Some(at) = shown(c.merged) {
            merged.entry(taipei::week_start(at)).or_default().push(one);
        }
    }

    let mut out = Vec::new();
    if stage {
        out.push(
            "這是測試環境的資料檔：按鈕多半是 AI 按的，下面的「你」不一定是你；練習專案也一起算。"
                .to_string(),
        );
    }
    out.push("每週合併的工作（週一到週日，台北時間；算在合併的那一週）".to_string());
    out.push(String::new());
    for back in 0..weeks {
        let from = this_week - WEEK * Millis::from(back);
        let none = Vec::new();
        week_lines(
            &mut out,
            from,
            back == 0,
            merged.get(&from).unwrap_or(&none),
            each,
        );
    }
    let below = footer(&merged.into_values().flatten().collect::<Vec<_>>(), &rest);
    if !below.is_empty() {
        out.push(String::new());
        out.push(format!("以下是上面這 {weeks} 週合計："));
        out.extend(below);
    }
    Ok(out)
}

/// 每件的數字，與讀不出來的每件最後動到的時間。照清單開的子工作併進大工作；用 `job new --under` 加的各自算：
/// 統籌工作自己沒有合併那格，併進去它們就從每週數字消失。上層那件讀不出來時，底下的也各自算。
fn load(s: &Snap) -> Result<(Vec<One>, Vec<Millis>), StoreError> {
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    let mut tables: BTreeMap<String, Vec<StepIs>> = BTreeMap::new();
    let mut ones: BTreeMap<JobId, One> = BTreeMap::new();
    let mut parents: BTreeMap<JobId, JobId> = BTreeMap::new();
    let mut broken = Vec::new();
    for read in s.jobs()? {
        let row = match read {
            Read::Ok(r) => r.row,
            Read::Unreadable(u) => {
                broken.push(u.updated_at);
                continue;
            }
        };
        match one(s, &row, &mut names, &mut tables) {
            Ok(o) => {
                ones.insert(row.id, o);
                if let Some((parent, _)) = row.parent {
                    parents.insert(row.id, parent);
                }
            }
            // 只壞這一件，其他件照算。
            Err(
                StoreError::BadState { .. }
                | StoreError::BadSnapshot(_)
                | StoreError::NoSuchSnapshot(_),
            ) => broken.push(row.updated_at),
            Err(e) => return Err(e),
        }
    }
    // 照清單開的子工作編號一定比父工作大：從大的併起，孫工作先併進子工作。收進統籌工作底下的編號可能比較小，但它們不併（在 `added` 裡）。
    for (child, parent) in parents.iter().rev() {
        if (ones.get(parent)).is_none_or(|p| p.added.contains(child)) {
            continue;
        }
        let Some(c) = ones.remove(child) else {
            continue;
        };
        if let Some(p) = ones.get_mut(parent) {
            p.counted.add(&c.counted);
            p.said += c.said;
            p.settled += c.settled;
            p.settled_cli += c.settled_cli;
        }
    }
    Ok((ones.into_values().collect(), broken))
}

fn one(
    s: &Snap,
    row: &crate::store::JobRow,
    names: &mut BTreeMap<String, String>,
    tables: &mut BTreeMap<String, Vec<StepIs>>,
) -> Result<One, StoreError> {
    let history = s.history(row.id)?;
    let switched = history.iter().filter_map(|h| match &h.note {
        foreman_core::decide::Note::TableSwitched { from, to, .. } => Some([from, to]),
        _ => None,
    });
    for fp in switched.flatten().chain([&row.fingerprint]) {
        // 同一份表只解一次。
        if !tables.contains_key(fp) {
            let table = s.frozen(fp)?.table;
            tables.insert(fp.clone(), steps_of(&table));
            names.insert(fp.clone(), table.name);
        }
    }
    let added = (history.iter())
        .filter_map(|h| match &h.note {
            foreman_core::decide::Note::ChildAdded { job, .. }
            | foreman_core::decide::Note::ChildAttached { job, .. } => Some(*job),
            _ => None,
        })
        .collect();
    let results = (s.runs(row.id)?.into_iter())
        .filter_map(|r| Some((r.run, r.result?)))
        .collect();
    let counted = count(&history, &results, &row.fingerprint, tables).map_err(|detail| {
        StoreError::BadState {
            job: row.id,
            detail,
        }
    })?;
    let said = (s.chat(row.id)?.iter())
        .filter(|c| c.who == "you" && !counted.pressed_at.contains(&c.at))
        .count();
    let by = |who: By| move |a: &Option<String>| a.as_deref() == Some(who.as_str());
    let settled: Vec<Option<String>> =
        (s.leftovers(row.id)?.into_iter().map(|l| l.actor)).collect();
    let settled_cli = settled.iter().filter(|a| by(By::Cli)(a)).count();
    let settled_web = settled.iter().filter(|a| by(By::Web)(a)).count();
    Ok(One {
        id: row.id,
        title: row.title.clone(),
        project: row.project.clone(),
        table: names.get(&row.fingerprint).cloned().unwrap_or_default(),
        merges: (tables.get(&row.fingerprint)).is_some_and(|t| t.iter().any(|s| s.merge)),
        counted,
        said,
        settled: settled_cli + settled_web,
        settled_cli,
        added,
    })
}

fn week_lines(out: &mut Vec<String>, from: Millis, this: bool, ones: &[One], each: bool) {
    let name = format!(
        "{}～{}{}",
        taipei::month_day(from),
        taipei::month_day(from + WEEK - 1),
        if this { "（還沒過完）" } else { "" }
    );
    if ones.is_empty() {
        out.push(format!("{name}  沒有合併的工作"));
        return;
    }
    out.push(format!("{name}  {} 件", ones.len()));
    let sum = |f: &dyn Fn(&Counted) -> u32| -> u32 { ones.iter().map(|o| f(&o.counted)).sum() };
    let presses: Vec<String> = (ones.iter().map(|o| o.counted.yours().to_string())).collect();
    let yours = sum(&Counted::yours);
    let per_job = if ones.len() < ENOUGH_JOBS {
        format!("每件：{}", presses.join("、"))
    } else {
        format!("平均每件 {}", one_decimal(u64::from(yours), ones.len()))
    };
    out.push(format!(
        "  要你按      共 {yours} 次：核准這類 {}、其他 {}（{per_job}）",
        sum(&|c| c.gates),
        sum(&|c| c.others)
    ));
    let ai = Times {
        again: sum(&|c| c.ai_all().again),
        all: sum(&|c| c.ai_all().all),
    };
    let went_on = match sum(&|c| c.went_on) {
        0 => String::new(),
        n => format!("；另外接著做 {n} 次（額度用完、程式被砍這類，不算重做）"),
    };
    out.push(format!("  AI 重做     {}{went_on}", share(ai)));
    let mut took: Vec<Millis> = ones.iter().filter_map(|o| took(&o.counted)).collect();
    let took = if ones.len() < ENOUGH_JOBS {
        let all: Vec<String> = ones.iter().map(|o| took_text(&o.counted)).collect();
        format!("每件：{}", all.join("、"))
    } else {
        took.sort_unstable();
        // 偶數件取中間兩件的平均。
        let mid = took.len() / 2;
        match (took.get(mid), took.len() % 2) {
            (Some(m), 1) => format!("中位數 {}", span(*m)),
            (Some(m), _) => format!("中位數 {}", span((m + took[mid - 1]) / 2)),
            (None, _) => "看不出".to_string(),
        }
    };
    out.push(format!("  開始到合併  {took}"));
    let saved = ones.iter().filter(|o| o.counted.rescued() > 0).count();
    out.push(if saved == 0 {
        "  停下要人救  0 件".to_string()
    } else {
        format!(
            "  停下要人救  {saved} 件，共 {} 次（你按的 {}、從指令按的 {}）",
            sum(&Counted::rescued),
            sum(&|c| c.rescued_by_you),
            sum(&|c| c.rescued_by_cli)
        )
    });
    if each {
        for o in ones {
            let c = &o.counted;
            let ai = c.ai_all();
            out.push(format!(
                "  工作 {}「{}」  按 {} 次（核准這類 {}）、救 {} 次、AI 重做 {}／{}、{}",
                o.id,
                o.title,
                c.yours(),
                c.gates,
                c.rescued(),
                ai.again,
                ai.all,
                took_text(c)
            ));
        }
    }
}

/// 整段合計：重做在哪幾格、沒算進去的各幾件。沒有的那行不印。
fn footer(ones: &[One], rest: &Rest) -> Vec<String> {
    let mut out = Vec::new();
    let mut steps: Vec<(String, Times)> = Vec::new();
    for o in ones {
        add_steps(&mut steps, &o.counted.ai);
    }
    if !steps.is_empty() {
        let each: Vec<String> = (steps.iter())
            .map(|(name, t)| format!("{name} {}／{}", t.again, t.all))
            .collect();
        out.push(format!("重做在哪幾格：{}", each.join("、")));
    }
    let mut left_out = Vec::new();
    if rest.practice > 0 {
        left_out.push(format!("練習專案 {} 件", rest.practice));
    }
    if rest.own > 0 {
        left_out.push(format!(
            "foreman 自己開的 {0} 件（查專案、換步驟表，你在這 {0} 件上按了 {1} 次）",
            rest.own, rest.own_pressed
        ));
    }
    if rest.unreadable > 0 {
        left_out.push(format!("讀不出來 {} 件", rest.unreadable));
    }
    if !left_out.is_empty() {
        out.push(format!("沒算進去：{}", left_out.join("、")));
    }
    let unsure: u32 = ones.iter().map(|o| o.counted.unsure).sum();
    if unsure > 0 {
        out.push(format!(
            "從指令按的，分不出是你還是編輯器裡的 AI：{unsure} 次，沒算進「要你按」"
        ));
    }
    if rest.talks > 0 {
        let more = match rest.talks_unsure {
            0 => String::new(),
            n => format!("，另有從指令按的 {n} 次分不出是誰"),
        };
        out.push(format!(
            "不改程式的工作（討論、量測、寫文件）{} 件：你按與回話共 {} 次{more}",
            rest.talks, rest.talks_pressed
        ));
    }
    if rest.dropped > 0 {
        out.push(format!("放棄 {} 件", rest.dropped));
    }
    let total = |f: &dyn Fn(&One) -> usize| -> usize { ones.iter().map(f).sum() };
    let (said, settled, cli) = (
        total(&|o| o.said),
        total(&|o| o.settled),
        total(&|o| o.settled_cli),
    );
    if said + settled > 0 {
        out.push(format!(
            "另外打字說了 {said} 句（跟按鈕一起送的不算）、收尾處理了 {settled} 件剩下的事（其中從指令登記的 {cli} 件）；都沒算進次數"
        ));
    }
    out
}

/// 「2／24 次，約 1 成」：次數不夠多時不寫幾成。
fn share(t: Times) -> String {
    let times = format!("{}／{} 次", t.again, t.all);
    if t.all < ENOUGH_TIMES {
        return times;
    }
    match ((t.again * 20 + t.all) / (t.all * 2), t.again) {
        (_, 0) => format!("{times}，0 成"),
        (0, _) => format!("{times}，不到 1 成"),
        (tenths, _) => format!("{times}，約 {tenths} 成"),
    }
}

fn took(c: &Counted) -> Option<Millis> {
    Some(c.merged? - c.started?)
}

fn took_text(c: &Counted) -> String {
    took(c).map_or_else(|| "看不出多久".to_string(), span)
}

/// 花了多久：不到 1 小時寫分鐘，不到 2 天寫小時，再長寫天。
fn span(ms: Millis) -> String {
    let minutes = ms / 60_000;
    match minutes {
        ..60 => format!("{minutes} 分鐘"),
        60..2_880 => format!("{} 小時", (minutes + 30) / 60),
        _ => format!(
            "{} 天",
            one_decimal(u64::try_from(minutes).unwrap_or(0), 1_440)
        ),
    }
}

/// 除完四捨五入到一位小數；整數不寫「.0」。
fn one_decimal(sum: u64, by: usize) -> String {
    let by = by as u64;
    let tenths = (sum * 20 + by) / (by * 2);
    match tenths % 10 {
        0 => (tenths / 10).to_string(),
        n => format!("{}.{n}", tenths / 10),
    }
}
