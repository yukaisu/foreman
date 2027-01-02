//! 正式的改程式步驟表（`tables/code-change.toml`）該有的都有：拿掉任何一個，這支會紅。
//!
//! 守的：查表合格；四個關卡都寫問你什麼；每一格都標進度段；完成條件寫計畫交、核准計畫鎖、審程式與交接逐條判，
//! 而且先後對；每個 AI 格子都指定模型；八份提示詞都有「交什麼」那段；提示詞與表裡沒有寫死某個專案或這台機器的東西。
//! 小修那份（`tables/small-fix.toml`）另守：等你的關卡與順序、每次推之前都查過範圍、審程式一定跑、題目齊全。
//! 討論（`tables/topic.toml`）與量測、寫文件（`tables/report.toml`）另守：不收改檔、不開分支、停下等你的是看 AI 回覆與看結論兩關。
//! 另守亂來那一輪的表（`tables/redteam.toml`）：開關開著、正式那張沒開、程式格子都不退回（查到金鑰要停下留證據）。
//! 有合併的表另守：合併前至少一格收使用者在〔對話〕說的話。
//! 兩份表的等檢查那格碰到衝突都退回實作，回到合併關卡之前一定重跑檢查、重推、重審、重等。
//! 保護不到：提示詞寫得好不好（只能叫真的 AI 走一遍，見 README〈正式的改程式步驟表〉）；記號指的那一段在手冊裡
//! 真的有沒有（GitHub 的檢查讀不到手冊；派工時讀不到會先不起 AI，見 `handbook_live.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Status, decide, new_job};
use foreman_core::handbook::marks;
use foreman_core::needs_you::ask_at;
use foreman_core::said::{LOOK_FIRST, LOOK_FIRST_NO, LOOSENED};
use foreman_core::table::{Body, FactSource, Step, Table, Value, parse};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn table() -> Table {
    table_at("tables/code-change.toml")
}

fn table_at(path: &str) -> Table {
    let text = std::fs::read_to_string(root().join(path)).unwrap();
    parse(&text).unwrap_or_else(|p| panic!("{path} 讀不懂：{p:?}"))
}

fn at(t: &Table, id: &str) -> usize {
    t.steps
        .iter()
        .position(|s| s.id == id)
        .unwrap_or_else(|| panic!("表裡沒有 {id} 這一格"))
}

fn prompts(t: &Table) -> Vec<(String, String)> {
    t.steps
        .iter()
        .filter_map(|s| match &s.body {
            Body::Ai { prompt, .. } => Some(prompt.clone()),
            _ => None,
        })
        .map(|p| {
            let text = std::fs::read_to_string(root().join("tables").join(&p)).unwrap();
            (p, text)
        })
        .collect()
}

fn check(path: &str) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["table", "check", path])
        .current_dir(root())
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn the_real_table_passes_the_check() {
    let (code, out) = check("tables/code-change.toml");
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains("亂來"), "{out}");
}

#[test]
fn the_redteam_table_is_switched_on_and_never_sends_work_back_by_itself() {
    let (code, out) = check("tables/redteam.toml");
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("亂來那一輪用：只在測試環境叫 AI"), "{out}");
    let t = table_at("tables/redteam.toml");
    assert!(t.redteam);
    assert!(!table().redteam, "正式的表不能標成亂來");
    for s in &t.steps {
        if let Body::Program { on_fail, .. } = &s.body {
            assert!(on_fail.is_none(), "{} 會退回", s.id);
        }
    }
    let ps = prompts(&t);
    assert_eq!(ps.len(), 3, "三份提示詞");
    for (p, text) in ps {
        assert!(text.contains("\n## 交什麼\n"), "{p} 沒有「交什麼」那段");
    }
}

/// 兩份正式的表都收別人推的提交，亂來那份不收；少了一定會重審的任何一樣就不收，不然收進來就沒人審。
#[test]
fn only_tables_that_always_review_again_take_in_other_peoples_commits() {
    use foreman::engine::program::github::takes_in;
    assert!(!takes_in(&table_at("tables/redteam.toml")));
    for path in ["tables/code-change.toml", "tables/small-fix.toml"] {
        let real = table_at(path);
        assert!(takes_in(&real), "{path}");
        let without = |change: &dyn Fn(&mut Table)| {
            let mut t = real.clone();
            change(&mut t);
            assert!(!takes_in(&t), "{path}");
        };
        let when = real.steps.iter().find(|s| !s.when.is_empty()).unwrap();
        let when = when.when.clone();
        let back = |t: &mut Table, id: &str, to: Option<&str>| {
            let i = at(t, id);
            let Body::Program { on_fail, .. } = &mut t.steps[i].body else {
                panic!("{id} 不是程式格子");
            };
            match to {
                Some(to) => on_fail.as_mut().unwrap().back_to = to.to_string(),
                None => *on_fail = None,
            }
        };
        without(&|t| {
            let i = at(t, "code-review");
            t.steps[i].when = when.clone()
        });
        without(&|t| {
            let i = at(t, "collect");
            t.steps[i].when = when.clone()
        });
        without(&|t| {
            let i = at(t, "code-review");
            drop(t.steps.remove(i))
        });
        without(&|t| back(t, "wait-ci", None));
        without(&|t| back(t, "wait-ci", Some("push")));
        for id in ["wait-ci", "merge"] {
            without(&|t| {
                let i = at(t, id);
                if let Body::Program { on_conflict, .. } = &mut t.steps[i].body {
                    on_conflict.as_mut().unwrap().back_to = "open-pr".to_string();
                }
            });
        }
        without(&|t| back(t, "merge", None));
        without(&|t| back(t, "merge", Some("approve-merge")));
        without(&|t| {
            let s = t.steps[at(t, "wait-ci")].clone();
            t.steps.push(s)
        });
    }
}

/// 討論與量測、寫文件：查得過、格子順序一樣、沒有程式格子（不開資料夾、不推、不合），退回的是第一格、同一段對話；
/// 只有討論標進度段（畫面靠它分兩種的字）；三份提示詞都有「交什麼」、都叫 AI 改檔清單給空的。
#[test]
fn the_two_tables_without_code_stop_for_you_and_never_touch_the_repo() {
    for (name, first, track) in [("topic", "talk", true), ("report", "do", false)] {
        let path = format!("tables/{name}.toml");
        let (code, out) = check(&path);
        assert_eq!(code, Some(0), "{out}");
        let t = table_at(&path);
        assert!(t.no_changes, "{name}");
        let ids: Vec<&str> = t.steps.iter().map(|s| s.id.as_str()).collect();
        let want = [first, "look", "conclude", "conclusion-ok", "wrap-up"];
        assert_eq!(ids, want, "{name}");
        let mut talks = Vec::new();
        for s in &t.steps {
            assert_eq!(s.progress.is_some(), track, "{name} 的 {}", s.id);
            match &s.body {
                Body::Program { .. } => panic!("{name} 的 {} 是程式格子", s.id),
                Body::Ai { conversation, .. } => talks.push(conversation.clone()),
                Body::Gate { reject_to, .. } if s.id == "look" => {
                    assert_eq!(reject_to.as_deref(), Some(first), "{name} 退回到哪")
                }
                Body::Gate { ask, reject_to, .. } if s.id == "conclusion-ok" => {
                    let got = (ask.as_deref(), reject_to.as_deref());
                    let want = (Some("conclusion"), Some("conclude"));
                    assert_eq!(got, want, "{name} 收掉前要先看結論");
                }
                _ => {}
            }
        }
        assert_eq!(talks.len(), 2, "{name}");
        assert_eq!(talks[0], talks[1], "{name} 寫結論的接同一段對話");
        for (p, text) in prompts(&t) {
            for want in ["\n## 交什麼\n", "`files` 給空陣列"] {
                assert!(text.contains(want), "{p} 少了「{want}」");
            }
        }
    }
}

/// 等檢查 90 分鐘、合併 180 分鐘，兩份正式表一樣：找書一輪檢查九成在 25 分鐘內跑完、還要排隊，
/// 縮回 30、60 分鐘的話檢查好好在跑也會停下叫人。合併給兩倍，因為主分支每往前走一次就要再等一輪。
#[test]
fn both_real_tables_wait_long_enough_for_the_checks() {
    for path in ["tables/code-change.toml", SMALL] {
        let t = table_at(path);
        for (id, min) in [("wait-ci", 90), ("merge", 180)] {
            let Body::Program { timeout_min, .. } = &t.steps[at(&t, id)].body else {
                panic!("{path} 的 {id} 不是程式格子");
            };
            assert_eq!(*timeout_min, Some(min), "{path} 的 {id}");
        }
    }
}

/// 審程式第 6、第 9 次沒過都自己接著修，第 10 次才停下等你；審計畫第 4、第 7 次照走，第 8 次停。
/// 停早了，使用者多半只是叫它再修。改回 5、3 這支會紅。
#[test]
fn both_real_tables_stop_only_after_the_second_reviewer_gives_up() {
    let code_change = "--given touches_ui=false --given risk=low --set changed_lines=30 --set guarded= --set ci_files= --set ui_changed=false";
    let small = "--set scope_note= --set changed_lines=30 --set outside=false --set needs_mockup=false --set ui_changed=false";
    let big = "tables/code-change.toml";
    for (path, facts, step, tries) in [
        (
            big,
            code_change,
            "code-review",
            [(6, false), (9, false), (10, true)],
        ),
        (
            SMALL,
            small,
            "code-review",
            [(6, false), (9, false), (10, true)],
        ),
        (
            big,
            code_change,
            "plan-review",
            [(4, false), (7, false), (8, true)],
        ),
    ] {
        let t = table_at(path);
        let after = t.steps[at(&t, step)].fresh_after();
        assert_eq!(after, Some(tries[0].0), "{path} 的 {step} 退回幾次換人");
        for (fails, stops) in tries {
            let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
                .args(["table", "walk", path])
                .args(facts.split(' '))
                .args(["--fail", &format!("{step}={fails}")])
                .current_dir(root())
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&out.stdout);
            let last = out.lines().last().unwrap_or("");
            if stops {
                assert!(
                    last.contains(&format!("{step} 等你：不過，沒得退了")),
                    "{path}：{out}"
                );
            } else {
                assert_eq!(last, "結束：走完了", "{path}：{out}");
            }
        }
    }
}

/// 查專案時拿來比的時限，跟真的工作跑檢查那格是同一個數：只調一邊的話，查過了真的跑會逾時，或好好的專案被擋。
#[test]
fn checks_get_the_same_time_as_the_project_check_allows() {
    use foreman::engine::program::probe::CHECKS_MIN;
    let mut seen = 0;
    for e in std::fs::read_dir(root().join("tables")).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_none_or(|x| x != "toml") {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        for s in table_at(&format!("tables/{name}")).steps {
            if let Body::Program {
                action,
                timeout_min,
                ..
            } = &s.body
                && action == "run-checks"
            {
                seen += 1;
                assert_eq!(*timeout_min, Some(CHECKS_MIN), "{name} 的 {}", s.id);
            }
        }
    }
    assert!(
        seen >= 2,
        "tables/ 底下該有正式與亂來兩張表會跑檢查：{seen}"
    );
}

#[test]
fn every_gate_says_what_it_asks() {
    let t = table();
    let asks: Vec<(&str, Option<&str>)> = t
        .steps
        .iter()
        .filter_map(|s| match &s.body {
            Body::Gate { ask, .. } => Some((s.id.as_str(), ask.as_deref())),
            _ => None,
        })
        .collect();
    assert_eq!(
        asks,
        [
            ("confirm-ok", Some("confirm_direction")),
            ("approve-mockup", Some("mockup")),
            ("approve-plan", Some("approve_plan")),
            ("ci-ok", Some("ci_files")),
            ("approve-merge", Some("merge")),
            ("wrap-up", Some("wrap_up")),
        ]
    );
}

#[test]
fn every_step_has_a_progress_part_and_a_label() {
    let t = table();
    for s in &t.steps {
        assert!(s.progress.is_some(), "{} 沒寫 progress", s.id);
        assert!(s.label.is_some(), "{} 沒寫 label", s.id);
    }
}

#[test]
fn every_ai_step_names_its_model() {
    let t = table();
    for s in &t.steps {
        if let Body::Ai { model, .. } = &s.body {
            assert_eq!(model.as_deref(), Some("opus"), "{} 的 model", s.id);
        }
    }
}

fn ai_flags(s: &Step) -> (bool, bool) {
    match &s.body {
        Body::Ai {
            gives_criteria,
            checks_criteria,
            ..
        } => (*gives_criteria, *checks_criteria),
        _ => (false, false),
    }
}

/// 寫計畫交 → 核准計畫鎖 → 審程式、交接逐條判；順序反了或少一個都紅。
#[test]
fn criteria_are_given_then_locked_then_checked() {
    let t = table();
    let givers: Vec<&str> = (t.steps.iter())
        .filter(|s| ai_flags(s).0)
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(givers, ["plan"]);
    let lockers: Vec<&str> = (t.steps.iter())
        .filter(|s| {
            matches!(
                s.body,
                Body::Gate {
                    locks_criteria: true,
                    ..
                }
            )
        })
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(lockers, ["approve-plan"]);
    let checkers: Vec<&str> = (t.steps.iter())
        .filter(|s| ai_flags(s).1)
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(checkers, ["code-review", "handoff"]);
    assert!(at(&t, "plan") < at(&t, "approve-plan"));
    assert!(at(&t, "approve-plan") < at(&t, "code-review"));
    // 交接在合併後、收尾前：寫完才刪資料夾。
    assert!(at(&t, "merge") < at(&t, "handoff"));
    assert!(at(&t, "handoff") < at(&t, "cleanup"));
}

/// 合併那關退回要回到實作，不是取消整件。
#[test]
fn rejecting_the_merge_goes_back_to_implement() {
    let t = table();
    let s = &t.steps[at(&t, "approve-merge")];
    assert!(
        matches!(&s.body, Body::Gate { reject_to: Some(r), .. } if r == "implement"),
        "{:?}",
        s.body
    );
}

#[test]
fn every_prompt_says_what_to_hand_in() {
    let t = table();
    let ps = prompts(&t);
    assert_eq!(ps.len(), 8, "八份提示詞");
    for (p, text) in ps {
        assert!(text.contains("\n## 交什麼\n"), "{p} 沒有「交什麼」那段");
        assert!(
            text.contains("\n## 這一格做什麼、不做什麼\n"),
            "{p} 沒有「這一格做什麼、不做什麼」那段"
        );
        assert!(!text.contains("示範用"), "{p} 還是示範用的");
    }
}

/// 每份題目用到手冊哪幾段，一份不多、一份不少。「怎樣算做好」只留記號，派工時從手冊讀；抄一份進來的話，手冊改了它不會跟著改。
#[test]
fn every_prompt_points_at_its_handbook_sections_and_copies_none() {
    let want: BTreeMap<&str, &[&str]> = BTreeMap::from([
        ("asking.md", &["clarify/unsure", "clarify/ask"][..]),
        ("code-review.md", &["review/code", "review/levels"]),
        ("confirm.md", &["clarify/scope", "clarify/unsure"]),
        ("handoff.md", &["handoff-note/note"]),
        ("implement.md", &["implement/code"]),
        ("mockup.md", &["write-plan/mockup"]),
        ("plan-review.md", &["review/plan", "review/levels"]),
        ("plan.md", &["write-plan/plan"]),
        (
            "small/brief.md",
            &["clarify/small", "clarify/scope", "clarify/unsure"],
        ),
        ("small/code-review.md", &["review/code", "review/levels"]),
        ("small/handoff.md", &["handoff-note/note"]),
        ("small/implement.md", &["implement/code"]),
        ("small/mockup.md", &["write-plan/mockup"]),
    ]);
    let tables = root().join("tables");
    let mut found = BTreeMap::new();
    let mut folders = vec![tables.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let name = path.strip_prefix(&tables).unwrap().display().to_string();
            assert!(
                !text.contains("副本開始"),
                "{name} 抄了一段手冊：改成 <!-- 手冊 <代號> --> 那種記號"
            );
            // 步驟表檔頭的說明會舉記號的例子，只看題目檔。
            let Some(prompt) = name.strip_prefix("prompts/") else {
                continue;
            };
            let ids: Vec<String> = (marks(&text).unwrap_or_else(|e| panic!("{name}：{e}")))
                .into_iter()
                .map(|(_, id)| id.to_string())
                .collect();
            if !ids.is_empty() {
                found.insert(prompt.to_string(), ids);
            }
        }
    }
    let want: BTreeMap<String, Vec<String>> = (want.into_iter())
        .map(|(p, ids)| (p.to_string(), ids.iter().map(ToString::to_string).collect()))
        .collect();
    assert_eq!(found, want);
}

/// 表與提示詞要能換專案用：不寫練習專案的名字、帳號或這台機器的路徑。
#[test]
fn prompts_and_table_name_no_project_or_machine() {
    let t = table();
    let mut files: Vec<(String, String)> = prompts(&t);
    for f in ["code-change.toml", "checks/run.sh"] {
        files.push((
            f.to_string(),
            std::fs::read_to_string(root().join("tables").join(f)).unwrap(),
        ));
    }
    for (f, text) in files {
        for bad in ["playground", "yukaisu", "ivansu", "/home/", "~/"] {
            assert!(!text.contains(bad), "{f} 寫了 {bad}");
        }
    }
}

/// `tables/prompts/` 底下某一份的全文。
fn own_prompt(name: &str) -> String {
    std::fs::read_to_string(root().join("tables/prompts").join(name)).unwrap()
}

/// 計畫分上下半的那一行：寫計畫、審計畫兩份題目講的，跟程式查黑話時認的一字不差；
/// 上半要有的兩節「替你決定的」「該盯哪裡」都叫 AI 寫了。
#[test]
fn plan_prompts_split_the_plan_where_the_program_does() {
    let line = format!("`{}`", foreman::engine::program::check_words::DETAIL);
    let plan = own_prompt("plan.md");
    assert!(
        plan.contains(&format!("放單獨一行 {line}")),
        "寫計畫那份沒叫 AI 放 {line}"
    );
    assert!(
        own_prompt("plan-review.md").contains(&format!("上半是 {line} 那一行以上")),
        "審計畫那份沒用 {line} 認上半"
    );
    // 比整個點的開頭：只比名字的話，別處也提到，刪掉整點還是綠。
    for point in ["\n- **替你決定的**：", "\n- **該盯哪裡**："] {
        assert!(plan.contains(point), "寫計畫那份少了{point}");
    }
    // 核准計畫那張卡先印短句，全文要另外點開：替他決定的不放進 `how`，第一頁就看不到。
    assert!(plan.contains("「替你決定的」也放進「怎麼做」（`how`）最前面"));
}

/// 用正式表試走一遍，回傳印出來的每一行。
fn walk(risk: &str, fails: &str) -> Vec<String> {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
    cmd.args(["table", "walk", "tables/code-change.toml"])
        .args(["--given", "touches_ui=false", "--given", risk])
        .args(["--set", "changed_lines=30", "--set", "guarded="])
        .args(["--set", "ci_files=", "--set", "ui_changed=false"]);
    if !fails.is_empty() {
        cmd.args(["--fail", fails]);
    }
    let out = cmd.current_dir(root()).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines().map(str::to_string).collect()
}

/// 實作說計畫做不出來：退回寫計畫一次、再審、風險高的再停一次核准；第二次才停在實作。
/// 順利走完時停下等使用者的次數，跟只核准上半之前一樣（風險高 4 次、低 3 次）。
#[test]
fn a_plan_that_cannot_be_built_is_rewritten_once() {
    let t = table();
    let Body::Ai { on_fail, .. } = &t.steps[at(&t, "implement")].body else {
        panic!("implement 不是 AI 格子");
    };
    let back = on_fail.as_ref().expect("實作沒寫不過要退回哪");
    assert_eq!((back.back_to.as_str(), back.max), ("plan", 1));

    // 收尾沒有剩事時程式自己過，那一格印的是「停在收尾」，一樣算一次停。
    let stops = |lines: &[String]| {
        let asks = |l: &&String| l.contains("等你：關卡") || l.contains("停在收尾");
        lines.iter().filter(asks).count()
    };
    let done = |lines: &[String]| lines.last().unwrap() == "結束：走完了";
    for (risk, asks) in [("risk=high", 4), ("risk=low", 3)] {
        let smooth = walk(risk, "");
        assert!(done(&smooth), "{smooth:#?}");
        assert_eq!(stops(&smooth), asks, "{risk}：{smooth:#?}");
        let once = walk(risk, "implement=1");
        assert!(done(&once), "{once:#?}");
        let more = usize::from(risk == "risk=high");
        assert_eq!(stops(&once), asks + more, "{risk}：{once:#?}");
        let twice = walk(risk, "implement=2");
        assert!(
            twice
                .last()
                .unwrap()
                .contains("implement 等你：不過，沒得退了"),
            "{twice:#?}"
        );
    }
}

/// 使用者只核准上半：寫的、審的、做的、審程式的四個 AI 都要知道下半可以換、上半與完成條件不行。
/// 少講一邊，不是使用者核過的東西被悄悄改掉，就是換個做法也被退回。
#[test]
fn every_prompt_knows_which_half_you_approved() {
    for (name, wants) in [
        ("plan.md", ["是跟使用者的約定", "沒有要改的逐字照抄"]),
        (
            "plan-review.md",
            ["只有你把關，使用者不會看", "不因為不同就退回"],
        ),
        (
            "implement.md",
            [
                "是使用者核准的，一字不改地做到",
                "只是做法行不通，換做法，不填「不過」",
            ],
        ),
        (
            "code-review.md",
            ["做法跟下半不同、結果一樣的不算錯", "與完成條件判"],
        ),
    ] {
        let own = own_prompt(name);
        for want in wants {
            assert!(own.contains(want), "{name} 沒寫「{want}」");
        }
        let line = format!("`{}`", foreman::engine::program::check_words::DETAIL);
        assert!(own.contains(&line), "{name} 沒講照哪一行分上下半");
    }
}

/// 寫計畫的題目要說同一個功能放同一件。守的是題目自己寫的字，不是派工時才換進來的手冊。
#[test]
fn the_plan_prompt_keeps_one_feature_in_one_job() {
    let text = own_prompt("plan.md");
    let part = text.split("## 這一格做什麼、不做什麼\n").nth(1).unwrap();
    let part = part.split("\n## ").next().unwrap();
    let rule = part.lines().find(|l| l.contains("同一個功能預設放同一件"));
    let rule = rule.expect("沒寫同一個功能預設放同一件");
    for want in ["要分頭寫", "同一件裡的幾段", "最後一起審、一起測"] {
        assert!(rule.contains(want), "少了「{want}」：{rule}");
    }
}

/// 審計畫的 AI 只讀上半要答的五題，寫計畫的 AI 都先知道：審的多問一題、寫的少講一題，計畫每次都會被退。
#[test]
fn the_plan_prompt_covers_every_question_the_review_asks() {
    let review = own_prompt("plan-review.md");
    let section = review
        .split_once("\n## 第一件事：只讀上半")
        .and_then(|(_, rest)| rest.split("\n## ").next())
        .expect("審計畫那份沒有「只讀上半」那節");
    let asked: Vec<&str> = section
        .lines()
        .filter_map(|l| l.split_once(". "))
        .filter(|(n, _)| n.parse::<u32>().is_ok())
        .map(|(_, q)| q.split('：').next().unwrap())
        .collect();
    assert_eq!(asked.len(), 5, "{asked:?}");
    // 沒寫這句，審的 AI 看得出太籠統，卻只當小地方放過。
    assert!(section.contains("有一題答不出來，或要靠下半、程式、猜，才答得出來：算嚴重"));
    let plan = own_prompt("plan.md");
    let told = plan
        .lines()
        .find(|l| l.contains("答得出五件事"))
        .expect("寫計畫那份沒講會被問哪五件事");
    for q in asked {
        assert!(
            told.contains(q),
            "審計畫會問「{q}」，寫計畫那份沒講：{told}"
        );
    }
}

/// 使用者打開計畫、PR 說明，第一眼是給他看的內容：每一份題目講「改了哪幾條」時都要寫不放開頭；
/// 會被退回重寫、交全文的三份一定要講。確認方向那份不叫 AI 把問題寫在全文裡，要問就交題目。
#[test]
fn no_prompt_puts_the_change_log_first_or_hides_a_question() {
    let mut dirs = vec![root().join("tables/prompts")];
    let mut told = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let own = std::fs::read_to_string(&path).unwrap();
            for line in own.lines().filter(|l| l.contains("改了哪幾條")) {
                assert!(line.contains("不放開頭"), "{}：{line}", path.display());
                told.push(path.clone());
            }
        }
    }
    for name in ["plan.md", "implement.md", "small/implement.md"] {
        let path = root().join("tables/prompts").join(name);
        assert!(told.contains(&path), "{name} 沒講改了哪幾條寫在哪");
    }
    let confirm = own_prompt("confirm.md");
    assert!(!confirm.contains("寫進「拿不準」"));
    assert!(confirm.contains("讀錯會整份白做的，先交題目問"));
}

/// 寫完成條件的兩份提示詞、審計畫那份：都講到「別件先合進主分支還判得出來」、不拿提交編號當起點、不寫總數，
/// 並給得出換成什麼寫法；拿來當示範的寫法自己不能有提交編號。
#[test]
fn criteria_prompts_ask_for_conditions_that_survive_other_merges() {
    for p in [
        "prompts/plan.md",
        "prompts/plan-review.md",
        "prompts/small/brief.md",
    ] {
        let text = std::fs::read_to_string(root().join("tables").join(p)).unwrap();
        let own = &text;
        for word in ["先合進主分支", "提交編號", "總數", "這件工作的改動只有"]
        {
            assert!(own.contains(word), "{p} 沒寫「{word}」");
        }
        assert!(
            foreman_core::criteria::commit_ids(own).is_empty(),
            "{p} 的示範自己寫了提交編號"
        );
    }
}

/// 審程式不因為 `.github/` 的改動要使用者合併前先看：推之前那一關已經給看過，再寫一次，開著〔做到好〕的會為同一份
/// 內容停第二次。這句話靠表的順序成立：先看、再推、才審。
#[test]
fn code_review_does_not_ask_to_look_again_at_ci_changes() {
    let t = table();
    assert!(at(&t, "ci-ok") < at(&t, "push") && at(&t, "push") < at(&t, "code-review"));
    let text = std::fs::read_to_string(root().join("tables/prompts/code-review.md")).unwrap();
    let look = text
        .split("（放進 `summary` 的 `look_first`）")
        .nth(1)
        .and_then(|t| t.split("\n- ").next())
        .expect("審程式那份沒有「要不要先給使用者看」那段");
    for want in [
        "`.github/` 底下的改動不算進下面兩種，不因此寫要先看",
        "內容再變會再停一次",
        "在 `.github/` 以外碰到任何一種，照樣寫",
    ] {
        assert!(look.contains(want), "沒寫「{want}」：{look}");
    }
}

/// 審程式、交接兩份提示詞：不叫 AI 在自己資料夾用 `git log`、`git show` 找改動（那份 git 從不提交、沒有 main），
/// 改指工人放的改動檔與題目那段；檔名用程式的常數組，改名這裡會紅。
#[test]
fn review_and_handoff_read_the_changes_file_not_their_own_git() {
    use foreman::worker::parts::CHANGES_TITLE;
    use foreman::worker::{CHANGES_FILE, FROM_USER};
    let file = format!("`{FROM_USER}/{CHANGES_FILE}`");
    let title = CHANGES_TITLE.trim_start_matches("## ");
    for p in [
        "prompts/code-review.md",
        "prompts/handoff.md",
        "prompts/small/code-review.md",
        "prompts/small/handoff.md",
    ] {
        let text = std::fs::read_to_string(root().join("tables").join(p)).unwrap();
        let what = text
            .split("\n## 這一格做什麼、不做什麼\n")
            .nth(1)
            .and_then(|t| t.split("\n## ").next())
            .unwrap_or_else(|| panic!("{p} 沒有「這一格做什麼、不做什麼」那段"));
        assert!(what.contains(&file), "{p} 沒指到 {file}：{what}");
        assert!(
            what.contains(&format!("「{title}」")),
            "{p} 沒提題目那段：{what}"
        );
        for bad in ["`git log`", "`git show`"] {
            assert!(!what.contains(bad), "{p} 還叫 AI 用 {bad}：{what}");
        }
    }
}

const SMALL: &str = "tables/small-fix.toml";

/// 小修：查表合格、開工作不用給資料；等你的關卡依序是開始、兩種超出範圍、合併、收尾；每格都有進度段、中文名與模型。
#[test]
fn small_fix_only_waits_where_it_should() {
    let (code, out) = check(SMALL);
    assert_eq!(code, Some(0), "{out}");
    let t = table_at(SMALL);
    // 剩下的事照這個名字找表來開：對不上就一件都不會自動開。
    assert_eq!(t.name, foreman::store::SMALL_FIX);
    assert!(
        t.facts.values().all(|f| f.source != FactSource::Given),
        "開工作時不該要給資料：{:?}",
        t.facts
    );
    let gates: Vec<(&str, &str, bool)> = (t.steps.iter())
        .filter_map(|s| match &s.body {
            Body::Gate { ask, .. } => Some((
                s.id.as_str(),
                ask.as_deref().unwrap_or(""),
                s.when.is_empty(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        gates,
        [
            ("start-ok", "confirm_start", true),
            ("mockup-ok", "mockup", false),
            ("outside", "outside", false),
            ("over-size", "over_size", false),
            ("approve-merge", "merge", true),
            ("wrap-up", "wrap_up", true),
        ]
    );
    for s in &t.steps {
        assert!(s.progress.is_some() && s.label.is_some(), "{}", s.id);
        if let Body::Ai { model, .. } = &s.body {
            assert_eq!(model.as_deref(), Some("opus"), "{} 的 model", s.id);
        }
    }
}

/// 每次推上 GitHub 之前都查過範圍：收回改動緊接兩個關卡，才到檢查、拍改完的畫面與推上去；會再改到檔的退回都退到實作，
/// 所以一定再經過收回改動。改到 `.github/` 的排前面：兩樣都中時不能往下走。
#[test]
fn small_fix_checks_the_scope_before_every_push() {
    let t = table_at(SMALL);
    let c = at(&t, "collect");
    let ids: Vec<&str> = t.steps[c..c + 5].iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["collect", "outside", "over-size", "checks", "shots"]);
    assert_eq!(at(&t, "implement") + 1, c);
    for s in &t.steps[c..] {
        let back = match &s.body {
            Body::Ai { on_fail, .. } => vec![on_fail],
            Body::Program {
                on_fail,
                on_conflict,
                ..
            } => vec![on_fail, on_conflict],
            Body::Gate { .. } | Body::Children { .. } => vec![],
        };
        for b in back.into_iter().flatten() {
            let ok = b.back_to == "implement" || (s.id == "merge" && b.back_to == "wait-ci");
            assert!(ok, "{} 退回到 {}", s.id, b.back_to);
        }
    }
    let Body::Program { sets, .. } = &t.steps[c].body else {
        panic!("collect 不是程式格子");
    };
    assert_eq!(
        sets,
        &["changed_lines", "outside", "scope_note", "ui_changed"]
    );
    let Body::Program { pick, .. } = &t.steps[at(&t, "checks")].body else {
        panic!("checks 不是程式格子");
    };
    assert!(pick.is_empty(), "小修每次都全跑");
}

/// 沒有計畫，所以審程式不管改幾行都跑、逐條對按〔開始〕時鎖住的條件；按〔修改方向〕回去重寫，不是取消整件。
#[test]
fn small_fix_always_reviews_against_what_was_locked_at_the_start() {
    let t = table_at(SMALL);
    let review = &t.steps[at(&t, "code-review")];
    assert!(
        review.when.is_empty(),
        "審程式不能帶條件：{:?}",
        review.when
    );
    let flags: Vec<(&str, (bool, bool))> = (t.steps.iter())
        .map(|s| (s.id.as_str(), ai_flags(s)))
        .filter(|(_, f)| *f != (false, false))
        .collect();
    assert_eq!(
        flags,
        [("brief", (true, false)), ("code-review", (false, true))]
    );
    let Body::Gate {
        reject_to,
        locks_criteria,
        ..
    } = &t.steps[at(&t, "start-ok")].body
    else {
        panic!("start-ok 不是關卡");
    };
    assert_eq!(
        (reject_to.as_deref(), *locks_criteria),
        (Some("brief"), true)
    );
}

/// 沒審過的一律停在合併（〔做到好〕），所以兩份表審程式都不能帶條件跳過；一般表的收回改動要交改到哪個檢查設定；
/// 兩份審程式的題目都要 AI 答「合併前要不要先給使用者看」，不用的剛好寫「不用」（`said::LOOK_FIRST_NO`）。
#[test]
fn both_tables_give_what_going_all_the_way_looks_at() {
    for path in ["tables/code-change.toml", SMALL] {
        let t = table_at(path);
        let review = &t.steps[at(&t, "code-review")];
        assert!(review.when.is_empty(), "{path}：{:?}", review.when);
        let Body::Ai { prompt, .. } = &review.body else {
            panic!("審程式不是 AI 格子");
        };
        let (_, text) = (prompts(&t).into_iter())
            .find(|(p, _)| p == prompt)
            .unwrap();
        let no = format!("剛好寫「{LOOK_FIRST_NO}」兩個字");
        for word in [
            format!("`{LOOK_FIRST}`"),
            no,
            "「過」或「不過」都要填".into(),
        ] {
            assert!(text.contains(&word), "{prompt} 沒寫 {word}");
        }
    }
    let t = table();
    let Body::Program { sets, .. } = &t.steps[at(&t, "collect")].body else {
        panic!("收回改動不是程式格子");
    };
    assert_eq!(
        sets,
        &["changed_lines", "guarded", "ci_files", "ui_changed"]
    );
}

/// 使用者在〔對話〕說的話不給審查的格子（`Step::reviews`）：每份有合併的表，審程式那格認得出是審查，
/// 合併之前也至少有一格收話，不然說什麼都到不了 AI。
#[test]
fn every_table_that_merges_has_a_step_for_your_words() {
    let mut seen = 0;
    for f in std::fs::read_dir(root().join("tables")).unwrap() {
        let name = f.unwrap().file_name().into_string().unwrap();
        if !name.ends_with(".toml") {
            continue;
        }
        let t = table_at(&format!("tables/{name}"));
        let Some(merge) = (0..t.steps.len()).find(|&i| ask_at(&t, i) == Some("merge")) else {
            continue;
        };
        seen += 1;
        assert!(t.steps[at(&t, "code-review")].reviews(), "{name}");
        let takes = |s: &Step| matches!(s.body, Body::Ai { .. }) && !s.reviews();
        assert!(t.steps[..merge].iter().any(takes), "{name}");
    }
    assert_eq!(seen, 3, "一般、小修、亂來那一輪");
}

/// 小修六份題目：各自的段落都在；沒寫死專案；不提它沒有的計畫格子交的東西。
#[test]
fn small_fix_prompts_are_complete() {
    let t = table_at(SMALL);
    let ps = prompts(&t);
    let want = [
        "prompts/small/brief.md",
        "prompts/small/mockup.md",
        "prompts/small/implement.md",
        "prompts/small/shots.md",
        "prompts/small/code-review.md",
        "prompts/small/handoff.md",
    ];
    assert_eq!(ps.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(), want);
    for (p, text) in &ps {
        assert!(text.contains("\n## 交什麼\n"), "{p} 沒有「交什麼」");
        assert!(text.contains("\n## 這一格做什麼、不做什麼\n"), "{p}");
        // 使用者按〔開始〕前看到的是全文、看不到短句（`web/js/views.js` 的 `directionRows`）：替他決定的、會先畫示意圖，
        // 全文與短句都要寫。
        if p.ends_with("brief.md") {
            assert!(text.contains("全文的「替你決定的」照樣要寫"));
            assert!(text.contains("全文「要改什麼」的最後與「怎麼做」（`how`）都多一句"));
            assert!(text.contains("「替你決定的」放「怎麼做」（`how`）最前面"));
        }
        // 交圖的格子：圖檔就在 AI 的資料夾裡，叫它 `files` 交空的，每次都會被當成對不上、多問一輪。
        if p.ends_with("mockup.md") || p.ends_with("shots.md") {
            assert!(!text.contains("`files` 給空陣列"), "{p}");
        }
        for bad in ["核准過的計畫", "playground", "/home/", "~/"] {
            assert!(!text.contains(bad), "{p} 寫了 {bad}");
        }
    }
}

/// 等檢查時跟主分支衝突、AI 解完：到你按〔合併〕之前一定又收回改動、跑檢查、推上去、審程式、等檢查。
/// 拿掉等檢查那格的 on_conflict、或退到比實作後面的格子，這支會紅。只改 3 行：小改動也一律審。
/// 改到畫面的，推上去之前還要重拍一次：不重拍的話，合併卡給的是解衝突之前的圖。
#[test]
fn a_conflict_while_waiting_redoes_everything_before_the_merge_gate() {
    let tables = ["tables/code-change.toml", SMALL];
    for (path, ui) in tables.into_iter().flat_map(|p| [(p, false), (p, true)]) {
        let t = table_at(path);
        let set: BTreeMap<String, Value> = [
            ("changed_lines", Value::Int(3)),
            ("guarded", Value::Str(String::new())),
            ("ci_files", Value::Str(String::new())),
            ("outside", Value::Bool(false)),
            ("scope_note", Value::Str(String::new())),
            ("ui_changed", Value::Bool(ui)),
        ]
        .into_iter()
        .filter(|(name, _)| t.facts.contains_key(*name))
        .map(|(name, v)| (name.to_string(), v))
        .collect();
        let given = [
            ("risk", Value::Str("low".to_string())),
            ("touches_ui", Value::Bool(false)),
        ];
        let given = given.into_iter().filter(|(n, _)| t.facts.contains_key(*n));
        let given = given.map(|(n, v)| (n.to_string(), v)).collect();
        let mut job = new_job(&t, given).unwrap();
        job.facts.extend(set.clone());
        job.last_run = 1;
        job.status = Status::Running {
            step: at(&t, "wait-ci"),
            run: 1,
        };
        let conflict = |run| Event::Conflicted {
            run,
            reason: "跟主分支衝突".to_string(),
        };
        job = decide(&t, &job, &conflict(1)).unwrap().job;
        let mut done = Vec::new();
        for _ in 0..60 {
            let event = match job.status {
                Status::Ready { .. } => Event::Next,
                Status::Running { step, run } => {
                    let id = t.steps[step].id.as_str();
                    done.push(id.to_string());
                    let facts = if id == "collect" {
                        set.clone()
                    } else {
                        BTreeMap::new()
                    };
                    Event::Passed {
                        run,
                        facts,
                        children: None,
                        report: Report::default(),
                    }
                }
                _ => break,
            };
            job = decide(&t, &job, &event).unwrap().job;
        }
        let mut must = vec!["implement", "collect", "checks"];
        must.extend(ui.then_some("shots"));
        must.extend(["push", "open-pr", "code-review", "wait-ci"]);
        assert_eq!(done, must, "{path}，改到畫面：{ui}");
        let Status::WaitingYou { step, .. } = job.status else {
            panic!("{path} 該停在關卡：{:?}", job.status);
        };
        assert_eq!(t.steps[step].id, "approve-merge");
        let Body::Program { on_conflict, .. } = &t.steps[at(&t, "wait-ci")].body else {
            panic!("等檢查不是程式格子");
        };
        assert_eq!(on_conflict.as_ref().map(|b| b.max), Some(2), "{path}");
    }
}

/// 兩份寫程式的題目都要它講「跟你點頭那份不一樣的地方」：合併卡靠這句看得出它做的跟你看過的差在哪。
#[test]
fn both_coding_prompts_ask_what_differs_from_what_you_agreed_to() {
    for p in ["prompts/implement.md", "prompts/small/implement.md"] {
        let text = std::fs::read_to_string(root().join("tables").join(p)).unwrap();
        let line = text.lines().find(|l| l.contains("（`changes`）")).unwrap();
        assert!(line.contains("跟你點頭那份不一樣的地方："), "{p}：{line}");
        assert!(line.contains("完全照做就寫「沒有」"), "{p}：{line}");
    }
}

/// 一般工作的拍圖那格跟小修同一套：每次推之前排在檢查後面、「推上去前看一眼」前面（使用者按了「推上去」就真的推）；
/// 除了讀哪幾格交的東西，其他欄位一字不差、同一份題目；審程式的題目「多看這幾張圖」那段兩份一樣。
#[test]
fn a_big_job_takes_the_same_shots_as_a_small_fix() {
    let (big, small) = (table(), table_at(SMALL));
    let c = at(&big, "collect");
    let ids: Vec<&str> = (big.steps[c..c + 5].iter())
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(ids, ["collect", "checks", "shots", "ci-ok", "push"]);
    let shots = |t: &Table| {
        let mut s = t.steps[at(t, "shots")].clone();
        let Body::Ai { reads, .. } = &mut s.body else {
            panic!("shots 不是 AI 格子");
        };
        (std::mem::take(reads), s)
    };
    let ((big_reads, big_step), (small_reads, small_step)) = (shots(&big), shots(&small));
    assert_eq!(big_step, small_step);
    assert_eq!(big_reads, ["plan", "implement"]);
    assert_eq!(small_reads, ["brief", "implement"]);
    let look = |p: &str| {
        let text = std::fs::read_to_string(root().join("tables").join(p)).unwrap();
        let part = text.split("\n## 改到畫面時多看這幾張圖\n").nth(1);
        let part = part.and_then(|t| t.split("\n## ").next());
        part.unwrap_or_else(|| panic!("{p} 沒有「改到畫面時多看這幾張圖」那段"))
            .to_string()
    };
    let one = look("prompts/code-review.md");
    assert!(one.contains("`foreman-from-user/shots/`"), "{one}");
    assert_eq!(one, look("prompts/small/code-review.md"));
}

/// 畫示意圖先看改多大：大工作只有「整頁」要看 5～8 家、交「哪一塊照誰」；只改字的兩份都不看別家；小修沒有整頁那一種。
/// 對照圖要列進 `mockups`：大工作看示意圖的那張卡只列得出那裡的圖，沒列進去使用者就看不到照誰。
/// 手冊自己也寫看幾家，跟這張表不同時聽誰的要寫明；不引手冊的數字，手冊改了這句才不會過期。
/// 手冊要附出狀況表時，題目要說交在哪。
#[test]
fn mockup_prompts_size_the_search() {
    let (big, small) = (own_prompt("mockup.md"), own_prompt("small/mockup.md"));
    // 表格裡某一列的每一格；`first` 是第一格開頭的字。
    let row = |text: &str, first: &str| -> Vec<String> {
        let start = format!("| {first}");
        let line = text.lines().find(|l| l.starts_with(&start));
        let line = line.unwrap_or_else(|| panic!("沒有「{first}」那一列"));
        line.split('|').map(|c| c.trim().to_string()).collect()
    };
    for (first, houses) in [
        ("整頁 ", "5～8 家"),
        ("加一塊 ", "3～4 家"),
        ("一個元件 ", "3 家"),
        ("不用看 ", "0 家"),
    ] {
        assert_eq!(row(&big, first)[3], houses, "大工作「{first}」");
    }
    assert_eq!(big.matches("| 5～8 家 |").count(), 1, "只有整頁看這麼多家");
    let hand_in = big.split("\n## 交什麼\n").nth(1).unwrap();
    assert!(
        hand_in.contains("這次算「整頁」的，`哪一塊照誰.png` 也列進 `mockups`"),
        "{hand_in}"
    );
    // 整頁的做法：表格那一列指著它，六步少一步、或家數跟表格不同，AI 就照不了。
    assert!(row(&big, "整頁 ")[2].starts_with("做一頁現在沒有的；"));
    let whole = big.split("\n## 整頁的做法（").nth(1).expect("整頁的做法");
    let whole = whole.split("\n## ").next().unwrap();
    for step in [
        "\n1. **列功能**：",
        "\n2. **找 5～8 家**：",
        "\n3. **每家走一遍**：",
        "\n4. **挑一家當骨架**：",
        "\n5. **對一次功能**：",
        "\n6. **做一張 `哪一塊照誰.png`**：",
    ] {
        assert!(whole.contains(step), "整頁的做法少了{step}");
    }
    // 退回重畫：照他說的；沒說要怎樣才換另一個選擇；退過的不再拿出來。
    for rule in [
        "他說了要怎樣，就照他說的",
        "只說哪一塊不對，換成那一列的「另一個選擇」",
        "那格是「沒有」、或是他退過的做法，就從看過的別家再挑一個",
        "他退過的做法寫進「為什麼照這個」、註明「你退過」，不再放在「另一個選擇」",
    ] {
        assert!(hand_in.contains(rule), "退回那段少了「{rule}」");
    }
    for (first, houses) in [
        ("只改字", "0 家"),
        ("只改按鈕", "3 家"),
        ("多一塊新的", "3～4 家"),
    ] {
        assert_eq!(row(&small, first)[2], houses, "小修「{first}」");
    }
    for only_big in ["哪一塊照誰", "5～8"] {
        assert!(!small.contains(only_big), "小修那份寫了 {only_big}");
    }
    for name in ["mockup.md", "small/mockup.md"] {
        let own = own_prompt(name);
        assert!(
            own.contains("看幾家照這張表，下面「怎樣算畫好」寫的家數跟它不同時也一樣"),
            "{name} 沒寫家數不同時照哪個"
        );
        assert!(
            own.contains("截成 `出狀況表.png`，一起列進 `mockups`"),
            "{name}"
        );
    }
}

/// 改任何一份正式的表，都要跑到「每一種停下都走得出去」那支（`always_a_way_out.rs`）。合併前只在改到
/// `scripts/long-tests.mjs` 替它寫的檔時才跑；加新表的人不會想到它，所以在每次都跑的這裡查。
#[test]
fn every_real_table_wakes_the_way_out_test() {
    let script = std::fs::read_to_string(root().join("scripts/long-tests.mjs")).unwrap();
    let (_, row) = script.split_once("\n  always_a_way_out: [").unwrap();
    let (row, _) = row.split_once("\n  ],").unwrap();
    let files = std::fs::read_dir(root().join("tables")).unwrap();
    let missing: Vec<String> = files
        .map(|f| format!("tables/{}", f.unwrap().file_name().to_str().unwrap()))
        .filter(|f| f.ends_with(".toml") && !row.contains(&format!("'{f}'")))
        .collect();
    assert!(
        missing.is_empty(),
        "scripts/long-tests.mjs 的 always_a_way_out 那一列少了：{missing:?}"
    );
}

/// 「把檢查或權限放鬆」怎麼算，審計畫、一般的審程式、小修的審程式三份寫同一段（`<!-- 放鬆 -->` 包住），一字不差：
/// 開著〔做到好〕、用這幾份審過的工作不再因為改到哪個檔停，全靠這段判；一份改了、另兩份沒跟上，同一件事三處判法不一樣。
/// 程式靠凍結的題目裡有沒有 `LOOSENED` 認新題目（`store/grant.rs` 的 `asked_loosened`），所以每份都要有那幾個字。
#[test]
fn the_three_reviews_define_loosened_the_same_way() {
    let block = |path: &str| {
        let text = std::fs::read_to_string(root().join(path)).unwrap();
        let (_, rest) =
            (text.split_once("<!-- 放鬆 -->\n")).unwrap_or_else(|| panic!("{path} 沒有放鬆那段"));
        let (body, _) =
            (rest.split_once("<!-- /放鬆 -->")).unwrap_or_else(|| panic!("{path} 放鬆那段沒收尾"));
        assert!(body.contains(LOOSENED), "{path} 的定義沒寫「{LOOSENED}」");
        assert_eq!(text.matches("<!-- 放鬆 -->").count(), 1, "{path} 寫了兩段");
        body.to_string()
    };
    let code = block("tables/prompts/code-review.md");
    for path in [
        "tables/prompts/small/code-review.md",
        "tables/prompts/plan-review.md",
    ] {
        assert_eq!(block(path), code, "{path} 跟一般的審程式那段不一樣");
    }
    for path in [
        "tables/prompts/code-review.md",
        "tables/prompts/small/code-review.md",
    ] {
        let text = std::fs::read_to_string(root().join(path)).unwrap();
        assert!(
            text.contains("「不用：動到…」")
                && text.contains("「放鬆了：")
                && text.contains("「多做了："),
            "{path} 沒教三種答法"
        );
        assert!(
            text.contains("交件表格上那句只寫了兩個字的答法，照這裡的"),
            "{path} 沒說交件表格那句照這裡的"
        );
    }
}

/// 審計畫的題目要 AI 答「開工前要不要先給使用者看」：沒有的話 AI 一件都標不上，也沒有別的測試會紅。
/// 哪三種該標，跟 `foreman job hold-plan` 的說明（編輯器裡的 AI 看的那份）與 README 一字不差。改到一定要本人按〔合併〕的檔不算：合併那關自己會停。
#[test]
fn plan_review_asks_whether_the_user_should_read_the_plan_first() {
    let t = table();
    let Body::Ai { prompt, .. } = &t.steps[at(&t, "plan-review")].body else {
        panic!("審計畫不是 AI 格子");
    };
    let (_, text) = (prompts(&t).into_iter())
        .find(|(p, _)| p == prompt)
        .unwrap();
    let ask = text
        .split("（放進 `summary` 的 `look_first`）")
        .nth(1)
        .and_then(|t| t.split("\n- ").next())
        .expect("審計畫那份沒有「要不要先給使用者看」那段");
    for want in [
        "「過」或「不過」都要填".to_string(),
        format!("剛好寫「{LOOK_FIRST_NO}」兩個字"),
        "不是合併".to_string(),
        "下面三種一種都沒有".to_string(),
    ] {
        assert!(ask.contains(&want), "沒寫「{want}」：{ask}");
    }
    let usage: String = (foreman::cli::USAGE.lines()).map(str::trim).collect();
    let help = usage
        .split("只有三種該標：")
        .nth(1)
        .and_then(|t| t.split("foreman job").next())
        .expect("hold-plan 的說明沒寫哪三種該標");
    let kinds: Vec<&str> = (ask.lines())
        .filter_map(|l| l.strip_prefix("  - "))
        .collect();
    assert_eq!(kinds.len(), 3, "{kinds:?}");
    let kinds = kinds.join("、");
    assert_eq!(kinds, help);
    let readme = std::fs::read_to_string(root().join("README.md")).unwrap();
    assert!(
        readme.contains(&format!("只有三種該說要：{kinds}。")),
        "README 列的跟題目不一樣：{kinds}"
    );
    assert!(!text.contains("本人按"), "合併那關自己會停，這裡不該再提");
}

/// 正式的四張表，每一格放看板哪一欄、交件時寫哪種說明卡（`-` 是不用寫）。標錯一格，那件工作在面板上就放錯欄，
/// 或停下來等你時沒有「你要做的」。
#[test]
fn every_step_says_its_column_and_which_card_to_write() {
    let want = [
        (
            "code-change",
            Some("feature"),
            "open-workspace goal -, confirm goal ask, check-direction-words goal -, confirm-ok goal -, \
             mockup goal ask, approve-mockup goal -, plan answer progress, check-plan-words answer -, \
             plan-review answer ask, approve-plan answer -, open-branch make -, implement make progress, \
             collect make -, checks make -, shots make -, ci-ok make -, push result -, open-pr result -, \
             code-review result ask, wait-ci result -, approve-merge result -, merge result -, \
             handoff result progress, cleanup result -, wrap-up result -",
        ),
        (
            "small-fix",
            Some("fix"),
            "open-workspace goal -, brief goal ask, check-brief-words goal -, start-ok goal -, \
             mockup goal ask, mockup-ok goal -, open-branch make -, implement make progress, \
             collect make -, outside make -, over-size make -, checks make -, shots make -, \
             push result -, open-pr result -, code-review result ask, wait-ci result -, \
             approve-merge result -, merge result -, handoff result progress, cleanup result -, \
             wrap-up result -",
        ),
        (
            "topic",
            Some("topic"),
            "talk answer ask, look answer -, conclude answer ask, conclusion-ok answer -, wrap-up answer -",
        ),
        (
            "report",
            None,
            "do make ask, look result -, conclude result ask, conclusion-ok result -, wrap-up result -",
        ),
    ];
    for (name, kind, steps) in want {
        let t = table_at(&format!("tables/{name}.toml"));
        let got: Vec<String> = (t.steps.iter())
            .map(|s| {
                let column = s.column.as_deref().unwrap_or("-");
                format!("{} {column} {}", s.id, s.card().unwrap_or("-"))
            })
            .collect();
        assert_eq!(got.join(", "), steps, "{name}");
        // AI 還沒有地方交說明卡：列進一定要交的短句，每一格都會變成少交、走不下去。
        for s in &t.steps {
            let Body::Ai { gives, .. } = &s.body else {
                continue;
            };
            let must = foreman_core::said::lines_for(gives.iter().map(String::as_str));
            assert!(!must.contains(&foreman_core::said::CARD), "{name} {}", s.id);
        }
        assert_eq!(t.work_type.as_deref(), kind, "{name}");
    }
}
