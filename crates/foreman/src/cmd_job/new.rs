//! `foreman job new <步驟表檔或表名> [--trial] --project … --title … [--stream 主線] [--sub 子專案] [--moved-from 舊線代號] [--now]
//! [--given 名字=值]… [--after 編號]… [--under 編號] [--not-before 時間] [--purpose 目標] [--about 說明] [--risk-why 理由]
//! [--know 懂多少] [--depth 要懂到多深] [--type 哪一種] [--issue 單號 | --no-issue]`：開一件工作。
//! 目標、說明、理由是寫給後面的 AI 看的，都選填；會跳過核准計畫的工作沒寫理由開不了（`writer.rs` 的 `prepare_job` 擋）。
//!
//! 給表名（只有小寫英文、數字、`-`）就拿登記的現行版，加 `--trial` 拿試用版；給檔案就現讀現凍結。
//! 用的那份要不要等於登記的版本由寫入那一層把關（`writer.rs` 的 `check_published`），這裡不另判一次。
//!
//! 開出來停著：還沒決定哪週做、還沒開始，要 `job start` 才動；帶 `--now` 直接放本週並開始，
//! 開工作與開始是同一次寫入，開始那步出錯就整件不開。
//! `--after`、`--not-before` 是開始前要等的：按過開始後（含 `--now`），要等的都做完、時間也到了，
//! 巡查才讓它真的開始。`+2h` 這種從現在算，印的「2 小時後」用同一個現在，所以一定印得跟寫的一樣。
//! `--under` 加在一件統籌工作底下（停在開著的子工作格的那種）；專案不自動帶，照這裡給的寫。
//! 登記過主線之後，沒給 `--stream` 的跟著統籌那件、再沒有就照專案帶（`store/mainline.rs`），開好時印掛了哪條；看不出來就不開，印有哪些。
//! 登記過子專案的專案，沒給 `--sub` 的照標題括號裡的字分（`store/subproject.rs`）；分不出來而那個專案標了要自己選時不開，
//! 印有哪些。算出來的只拿來決定開不開、不存：沒挑過的照標題現算，分法改了跟著變。名單外、指揮線帶 `--sub` 由寫入那一層擋。
//! 對應的 GitHub 工作單只從 `--issue` 進來；標題、目標、說明提到單號卻沒講要不要關，先不開；標題寫成會關別張單的樣子也不開（`which_issue`）。

use super::args::{IssueSaid, NewCmd, NotBefore};
use super::{Ctx, open_reader, report, text};
use crate::cmd_table::{print_problems, read_under, say};
use crate::engine::program::github::issue;
use crate::inbox::door::Door;
use crate::store::codes::label;
use crate::store::read::Reader;
use crate::store::{
    Brief, By, JobId, Millis, NO_PROJECT, NewJob, NoSubWhy, Opening, StoreError, SubHow, Words,
    mainline_fix,
};
use foreman_core::card;
use foreman_core::snapshot::{self, Frozen, Snapshot};
use foreman_core::table::{self, FactType, Table, Value};
use std::collections::BTreeMap;
use std::path::Path;

#[expect(
    clippy::too_many_lines,
    reason = "開一件工作前的檢查依序做，全部過了才碰資料檔；順序就是先報哪個錯"
)]
pub fn run(ctx: &Ctx, cmd: NewCmd) -> u8 {
    let NewCmd {
        table,
        trial,
        project,
        title,
        given,
        stream,
        sub,
        moved_from,
        now,
        after,
        under,
        not_before,
        purpose,
        about,
        risk_why,
        know,
        depth,
        work_type,
        issue,
        due,
    } = cmd;
    let table_path = table.as_path();
    let at = super::now();
    let not_before = match not_before {
        None => None,
        Some(NotBefore::At(t)) => Some(t),
        Some(NotBefore::In(d)) => match at.checked_add(d) {
            Some(t) => Some(t),
            None => {
                eprintln!("--not-before 太久了，算不出是什麼時候");
                return 2;
            }
        },
    };
    // 在碰任何檔之前擋：主線、舊線代號空白什麼都不建。
    let Ok(stream) = words(stream.as_deref(), "主線名不能是空白") else {
        return 2;
    };
    let Ok(moved_from) = words(moved_from.as_deref(), "舊線代號不能是空白") else {
        return 2;
    };
    // 前後空白去掉再比名單：跟主線一樣，空白的不收。
    let Ok(sub) = words(sub.as_deref(), "子專案（--sub）不能是空白") else {
        return 2;
    };
    let sub = sub.map(String::from);
    let Ok(purpose) = words(purpose.as_deref(), "目標（--purpose）不能是空白") else {
        return 2;
    };
    let Ok(about) = words(about.as_deref(), "說明（--about）不能是空白") else {
        return 2;
    };
    let Ok(risk_why) = words(risk_why.as_deref(), "風險的理由（--risk-why）不能是空白")
    else {
        return 2;
    };
    let name = table_name(table_path);
    if trial && name.is_none() {
        eprintln!(
            "--trial 只配表名（例如 foreman job new demo-gates --trial …）：給檔案時，檔案本身已經指明是哪一份"
        );
        return 2;
    }
    let (snapshot, frozen) = match &name {
        Some(name) => match from_registry(ctx, name, trial) {
            Ok(pair) => pair,
            Err(code) => return code,
        },
        None => match from_file(table_path) {
            Ok(pair) => pair,
            Err(code) => return code,
        },
    };
    let of_table = frozen.table.work_type.as_deref();
    let kind = card::type_for(work_type.as_deref(), &title, of_table);
    // 舊格式的表不擋：那時還沒有類型，擋了會讓還沒改版的表一件都開不了。
    if kind.is_none() && frozen.table.format >= 16 && !frozen.table.leads() {
        // 正式的 report 只會是這兩種；自己寫的表可能是任何一種。
        let may =
            |code: &str| frozen.table.name != "report" || ["measure", "document"].contains(&code);
        let ways: Vec<String> = (card::WORK_TYPES.iter().filter(|(code, _)| may(code)))
            .map(|(code, name)| format!("--type {code}（{name}）"))
            .collect();
        eprintln!("沒有開：看不出這件是哪一種工作，加 {}", ways.join("或 "));
        return 2;
    }
    let kind = kind.map(|k| card::type_name(k).to_string());
    let texts = [
        purpose.as_ref().map_or("", Words::as_str),
        about.as_ref().map_or("", Words::as_str),
    ];
    let issue = match which_issue(ctx, &frozen.table, &project, issue, &title, &texts) {
        Ok(n) => n,
        Err(code) => return code,
    };
    // 指揮線沒有子專案，不問；寫了 `--sub` 由寫入那一層擋。
    if sub.is_none()
        && !frozen.table.leads()
        && let Err(code) = must_pick(ctx, &project, &title)
    {
        return code;
    }
    if let Some(parent) = ctx.db.parent().filter(|p| !p.as_os_str().is_empty())
        && let Err(e) = crate::store::private::make_dir(parent)
    {
        eprintln!("建不了放資料檔的資料夾 {}：{e}", parent.display());
        return 2;
    }
    let door = match Door::open(&ctx.db, super::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let job_project = project.clone();
    let new = NewJob {
        project,
        title: title.clone(),
        snapshot,
        given: typed(&frozen.table, &given),
        after: after.clone(),
        not_before,
        moved_from,
        opening: if now {
            Opening::StartNow
        } else {
            Opening::Undecided
        },
        stream,
        by: By::Cli,
        brief: Brief {
            purpose,
            about,
            risk_why,
            issue,
            know,
            depth,
            work_type,
            came_from: None,
            sub,
            due,
        },
    };
    let fingerprint = new.snapshot.fingerprint.clone();
    let wrote = new.stream.is_some();
    let opened = door.open_job_under(new, under);
    let wait = waits(&after, not_before, at);
    // 先放掉寫入的那一支再讀回：讀的那一層開的是另一條只能讀的連線。
    drop(door);
    // 類型寫在這句裡，選錯當場看得到。
    let used = |id| {
        let line = mainline(ctx, id, wrote, under);
        let sub = sub_line(ctx, id, &job_project);
        let used = used_version(ctx, &fingerprint, name.is_some());
        let all: Vec<String> = (kind.iter().cloned().chain(line).chain(sub).chain(used)).collect();
        (!all.is_empty()).then(|| all.join("，"))
    };
    match opened {
        Ok(id) if now => {
            let back = open_reader(&ctx.db).and_then(|r| match r {
                Some(r) => r.job(id),
                None => Ok(None),
            });
            say(&text::opened_now(
                id,
                &title,
                used(id).as_deref(),
                under,
                back,
                wait.as_deref(),
                &ctx.cmd(&format!("show {id}")),
            ));
            0
        }
        Ok(id) => {
            // 讀不到編號就印數字：工作已經開好了，兩種指令都收。
            let code = (open_reader(&ctx.db).ok().flatten()).and_then(|r| r.code(id).ok()?);
            let used = used(id).map(|u| format!("，{u}")).unwrap_or_default();
            let id = label(id, code.as_deref());
            let wait = wait.map(|w| format!("；開始前{w}")).unwrap_or_default();
            let under = text::under(under);
            say(&format!(
                "開好了：工作 {id}「{title}」{under}{used}，還沒決定哪週做、還沒開始{wait}（第 1 版）。要它動：{}",
                ctx.cmd(&format!("start {id} --seen 1"))
            ));
            0
        }
        Err(StoreError::NoMainline {
            project,
            given,
            all,
        }) => {
            say(&pick_one(ctx, project, given, &all));
            1
        }
        Err(e @ StoreError::NoSub { .. }) => {
            say(&no_sub(&e));
            1
        }
        Err(e) => report(ctx, &e),
    }
}

/// 標題分不出子專案、那個專案又標了要自己選：印有哪些、回 `Err(1)`，什麼都不寫。讀不到資料檔照開，交給寫入那一層。
fn must_pick(ctx: &Ctx, project: &str, title: &str) -> Result<(), u8> {
    let Ok(Some(reader)) = open_reader(&ctx.db) else {
        return Ok(());
    };
    let found = reader
        .sub_for(project, title, None)
        .map_err(|e| report(ctx, &e))?;
    let Some(found) = found.filter(|s| s.how == SubHow::Rest { ask: true }) else {
        return Ok(());
    };
    let all = reader.sub_names(project).map_err(|e| report(ctx, &e))?;
    let all: Vec<String> = all.iter().map(|n| text::plain(n)).collect();
    say(&format!(
        "沒有開：「{}」這件分不出是哪個子專案。加 --sub <子專案> 再下一次，並告訴使用者選了哪個。\n      現有：{}",
        text::plain(&found.project),
        all.join("、")
    ));
    Err(1)
}

/// 挑的子專案不收、沒有開：講原因與下一次怎麼下；名單外的列出有哪些。
fn no_sub(e: &StoreError) -> String {
    let StoreError::NoSub { all, why, .. } = e else {
        return format!("沒有開：{e}");
    };
    match why {
        NoSubWhy::Lead | NoSubWhy::NoneHere => format!("沒有開：{e}，拿掉 --sub 再下一次"),
        NoSubWhy::NotListed => {
            let all: Vec<String> = all.iter().map(|n| text::plain(n)).collect();
            format!(
                "沒有開：{e}。改 --sub <子專案> 再下一次，並告訴使用者選了哪個。\n      現有：{}",
                all.join("、")
            )
        }
    }
}

/// 開好的這件分到哪個子專案、怎麼分到的。沒登記子專案、指揮線、讀不到就不印。
fn sub_line(ctx: &Ctx, id: JobId, project: &str) -> Option<String> {
    let reader: Reader = open_reader(&ctx.db).ok()??;
    let found = reader.sub_of(id).ok()??;
    let how = match found.how {
        SubHow::Picked => "你選的",
        SubHow::Rule if found.project != project => "照專案分的",
        SubHow::Rule => "照標題分的",
        SubHow::Rest { .. } => "其他都算這個",
    };
    Some(format!("{}（{how}）", text::sub(project, &found)))
}

/// 看不出掛哪條主線、沒有開：講原因、列出有哪些、下一次怎麼下。
fn pick_one(ctx: &Ctx, project: String, given: Option<String>, all: &[String]) -> String {
    let known = project != NO_PROJECT && given.is_none();
    let always = known.then(|| {
        let cmd = |rest: &str| ctx.mainline_cmd(rest);
        format!(
            "這個專案以後都掛同一條的話，{}",
            mainline_fix(&project, cmd)
        )
    });
    let e = StoreError::NoMainline {
        project,
        given,
        all: Vec::new(),
    };
    let head = format!("沒有開：{e}。加 --stream <主線> 再下一次，並告訴使用者選了哪條。");
    let all: Vec<String> = all.iter().map(|name| text::plain(name)).collect();
    let all = format!("現有：{}", all.join("、"));
    let lines: Vec<String> = [head, all].into_iter().chain(always).collect();
    lines.join("\n      ")
}

/// 開好的這件掛哪條主線，沒寫的附上是跟著哪裡來的。一條都沒登記過、讀不到就不印。
fn mainline(ctx: &Ctx, id: JobId, wrote: bool, under: Option<JobId>) -> Option<String> {
    let reader: Reader = open_reader(&ctx.db).ok()??;
    let name = reader.mainline_of(id).ok()??.name;
    let lead = under.and_then(|lead| reader.mainline_of(lead).ok()?);
    let from = match (wrote, lead) {
        (true, _) => "",
        (false, Some(_)) => "（跟著統籌那件）",
        (false, None) => "（照專案帶的）",
    };
    Some(format!("主線 {}{from}", text::plain(&name)))
}

/// 合併後要關哪張工作單。給了 `--issue`：這件要會開 PR、網址要是這個專案的，不然印原因、回 2。
/// 兩個選項都沒給、這件會開 PR、文字裡卻提到單號：先不開，印該加哪個選項、回 2。只印提醒會被略過，單就一直開著。
/// 標題寫了會關別張單的字（`Fix #12`）：不管給了哪個選項都不開，GitHub 看的是提交訊息，選項擋不住它。
/// 不連 GitHub：號碼其實是 PR、單已經關了，等開 PR 那格查到再照實寫進內文。只讀，不碰資料檔。
fn which_issue(
    ctx: &Ctx,
    table: &Table,
    project: &str,
    said: IssueSaid,
    title: &str,
    texts: &[&str],
) -> Result<Option<i64>, u8> {
    let registered = match open_reader(&ctx.db) {
        Ok(None) => None,
        Ok(Some(r)) => r.project(project).map_err(|e| report(ctx, &e))?,
        Err(e) => return Err(report(ctx, &e)),
    };
    let pr = issue::opens_pr(table, registered.as_ref());
    let repo = issue::repo_on_github(registered.as_ref());
    let no = |why: String| {
        eprintln!("沒有開：{why}");
        Err(2)
    };
    let mine = match &said {
        IssueSaid::Close(given) => Some(given.number),
        _ => None,
    };
    if pr && let Some((phrase, number)) = issue::title_closes(title, mine, repo.as_deref()) {
        let more = match (mine, number) {
            (Some(n), _) => format!("，跟 --issue 給的 #{n} 不是同一張。"),
            (None, Some(n)) => {
                format!("，加 --no-issue 也擋不住。要關它，加 --issue {n}；不要關，")
            }
            (None, None) => "，加 --no-issue 也擋不住。".to_string(),
        };
        return no(format!(
            "標題寫了「{phrase}」，合併時 GitHub 會照著關那張單{more}改標題，別把 fix、close、resolve 這類字接在單號前面"
        ));
    }
    if said == IssueSaid::No {
        return Ok(None);
    }
    let IssueSaid::Close(given) = said else {
        let mut found: Vec<i64> = Vec::new();
        for n in (std::iter::once(&title).chain(texts))
            .flat_map(|t| issue::mentioned(t, repo.as_deref()))
        {
            if !found.contains(&n) {
                found.push(n);
            }
        }
        let Some(first) = found.first().filter(|_| pr) else {
            return Ok(None);
        };
        let all: Vec<String> = found.iter().map(|n| format!("#{n}")).collect();
        let which = if found.len() > 1 {
            format!("合併後要自動關掉其中一張，加 --issue <號碼>（例如 --issue {first}）")
        } else {
            format!("合併後要自動關掉它，加 --issue {first}")
        };
        return no(format!(
            "文字裡提到 {}。{which}；只是提到，加 --no-issue",
            all.join("、")
        ));
    };
    if !pr {
        return no(format!(
            "這件不會有 PR，工作單 #{} 不會自動關；拿掉 --issue，寫進 --about 就好",
            given.number
        ));
    }
    if let Some(theirs) = &given.repo {
        let same = repo
            .as_deref()
            .is_some_and(|r| r.eq_ignore_ascii_case(theirs));
        if registered.is_none() {
            return no(format!(
                "專案 {project} 還沒登記，看不出 {theirs} 是不是它；--issue 改給號碼（--issue {}）",
                given.number
            ));
        }
        if !same {
            return no(format!(
                "{theirs} 不是專案 {project} 登記的 GitHub repo，別的專案的工作單不會自動關；拿掉 --issue，寫進 --about 就好"
            ));
        }
    }
    Ok(Some(given.number))
}

/// 給的是表名（只有小寫英文、數字、`-`，例如 `demo-gates`）就回它；其他（有 `/`、`.toml`）當檔案。
pub fn table_name(arg: &Path) -> Option<String> {
    let s = arg.to_str()?;
    (!s.is_empty() && table::is_name(s)).then(|| s.to_string())
}

/// 讀檔、凍結。讀不到回結束碼 2，表不合格印問題、回 1。
fn from_file(path: &Path) -> Result<(Snapshot, Frozen), u8> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        eprintln!("讀不到 {}：{e}", path.display());
        2u8
    })?;
    // 提示詞與腳本的路徑相對於表所在的資料夾，跟查表同一套讀法。
    let dir = path.parent().unwrap_or(Path::new(""));
    snapshot::freeze(&text, &|rel| read_under(dir, rel)).map_err(|problems| {
        print_problems(&problems);
        1
    })
}

/// 從登記拿表名的現行版（`trial` 時是試用版）。沒發布過、沒有試用版印說明回 1。
fn from_registry(ctx: &Ctx, name: &str, trial: bool) -> Result<(Snapshot, Frozen), u8> {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => {
            say(&format!("沒有照做：{}", never_published(name)));
            return Err(1);
        }
        Err(e) => return Err(report(ctx, &e)),
    };
    match reader.published(name, trial) {
        Ok(Some((snap, frozen, _))) => Ok((snap, frozen)),
        Ok(None) => {
            let why = match reader.table_state(name) {
                Ok(Some((current, _))) => format!(
                    "{name} 沒有試用版（現行版是表第 {current} 版）；要用現行版就拿掉 --trial"
                ),
                Ok(None) => never_published(name),
                Err(e) => return Err(report(ctx, &e)),
            };
            say(&format!("沒有照做：{why}"));
            Err(1)
        }
        Err(e) => Err(report(ctx, &e)),
    }
}

fn never_published(name: &str) -> String {
    format!(
        "{name} 這張表沒發布過，用表名開不了；給步驟表檔的路徑開，或先 foreman table publish <檔案> --why <原因>"
    )
}

/// 開好的這件用的是哪一版，印在「開好了」那句：用表名開、或用到試用版時印「用 X 表第 N 版」，
/// 試用版另加「（試用版）」。讀不到、沒登記、用檔案開到現行版不印。
fn used_version(ctx: &Ctx, fingerprint: &str, by_name: bool) -> Option<String> {
    let reader: Reader = open_reader(&ctx.db).ok()??;
    let (name, version) = reader.version_of(fingerprint).ok()??;
    let (_, trial) = reader.table_state(&name).ok()??;
    let is_trial = trial == Some(version);
    if !by_name && !is_trial {
        return None;
    }
    let tag = if is_trial { "（試用版）" } else { "" };
    Some(format!("用 {name} 表第 {version} 版{tag}"))
}

/// 「要等工作 1、3 做完、最早 2 小時後」；兩樣都沒有回 `None`。重複的編號只印一次。
fn waits(after: &[JobId], not_before: Option<Millis>, now: Millis) -> Option<String> {
    let mut ids: Vec<JobId> = after.to_vec();
    ids.sort_unstable();
    ids.dedup();
    let mut parts = Vec::new();
    if !ids.is_empty() {
        let ids: Vec<String> = ids.iter().map(|i| format!("工作 {i}")).collect();
        parts.push(format!("要等{} 做完", ids.join("、")));
    }
    if let Some(at) = not_before {
        parts.push(text::earliest(now, at));
    }
    (!parts.is_empty()).then(|| parts.join("、"))
}

/// 選填的一段字：沒給是 `Ok(None)`；給了但是空白，印 `blank` 那句、回 `Err`（呼叫的一方回結束碼 2）。
fn words(raw: Option<&str>, blank: &str) -> Result<Option<Words>, ()> {
    match raw.map(Words::new) {
        None => Ok(None),
        Some(Some(w)) => Ok(Some(w)),
        Some(None) => {
            eprintln!("{blank}");
            Err(())
        }
    }
}

/// 照表宣告的型別轉：bool 收 true／false、int 收整數。名字表裡沒有、或轉不過去的，原樣當字串放進去，
/// 由開工作那一層回「給的資料不對」——判斷給得對不對只有那一處。
fn typed(table: &Table, given: &[(String, String)]) -> BTreeMap<String, Value> {
    given
        .iter()
        .map(|(name, raw)| (name.clone(), typed_one(Some(table), name, raw)))
        .collect()
}

/// 一筆資料照表宣告的型別轉（`job new --given`、`job give` 共用）。表讀不回來、名字沒宣告、轉不過去的
/// 原樣當字串，由照表那段回「不對」。
pub fn typed_one(table: Option<&Table>, name: &str, raw: &str) -> Value {
    let ty = table.and_then(|t| t.facts.get(name)).map(|f| f.ty);
    let value = match ty {
        Some(FactType::Bool) => raw.parse::<bool>().ok().map(Value::Bool),
        Some(FactType::Int) => raw.parse::<i64>().ok().map(Value::Int),
        Some(FactType::String) | None => None,
    };
    value.unwrap_or_else(|| Value::Str(raw.to_string()))
}
