//! GitHub 沒開機器跑檢查（付款失敗、到花費上限）時，等檢查與合併兩格都停下說清楚，不叫 AI 修；看起來像、其實不是的照舊退回。
//!
//! 這台電腦的檢查結果能代替、照樣往下走的那半在 `github_local_pass.rs`；這裡的派工單都沒帶那份結果。
//!
//! 邊界：GitHub 的回應從哪來見 `workspace_common/no_machine.rs`；兩格的動作、假 GitHub 與 git 都是真的在跑。
//! 保護不到：真的 `gh api` 的參數（`tests/github_api_args.rs`）、GitHub 之後改掉那句英文。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use serde_json::{Value, json};
use workspace_common::no_machine::{ALL, GATES, RUN, Scene, desk, notes_of, run_path};
use workspace_common::{broken, failed, pr_of};

/// 把 `wait_ci.rs` 或 `merge.rs` 改回直接叫 `judge`，這支會紅（退回給 AI）。
#[test]
fn both_real_shapes_stop_and_never_go_back_to_the_ai() {
    let mut d = desk("nm-real");
    for gate in GATES {
        d.show(&Scene::whole(&d.head()));
        let why = d.stops(gate, ALL);
        for part in [
            "（付款失敗或到花費上限）",
            "不用按〔送回修正〕",
            "Billing",
            "Re-run jobs",
            "按〔重試〕（有的格子叫〔放行重跑〕）",
            "不會直接放過",
        ] {
            assert!(why.contains(part), "{gate} 少了「{part}」：{why}");
        }
        assert!(!why.contains("自己在 GitHub 上合併"), "一關都沒跑過：{why}");

        d.show(&Scene::last_only(&d.head()));
        let why = d.stops(gate, "總結果");
        assert!(
            why.contains("其他關都過了的話，也可以自己在 GitHub 上合併"),
            "{why}"
        );
    }
}

/// 一次改壞一項：只有那一關（或拿不齊的整輪）算真的紅，退回給 AI。
#[test]
fn anything_that_only_looks_like_it_still_goes_back_to_the_ai() {
    type Change = fn(&mut Scene);
    let cases: &[(&str, &str, Change)] = &[
        ("重跑前真的紅過", "檢查甲", |s| {
            s.job(101)["steps"] = json!([{"name": "第一步"}]);
        }),
        ("重跑前跑到逾時", "檢查甲", |s| {
            s.job(101)["steps"] = json!([{"name": "第一步"}]);
            s.job(101)["conclusion"] = json!("timed_out");
        }),
        ("有步驟", "檢查甲", |s| {
            s.job(104)["steps"] = json!([{"name": "第一步"}]);
        }),
        ("分到過機器", "檢查甲", |s| {
            s.job(104)["runner_id"] = json!(9);
        }),
        ("不是這一版", "檢查甲", |s| {
            s.job(104)["head_sha"] = json!("0".repeat(40));
        }),
        ("那一輪說它還沒跑完", "檢查甲", |s| {
            s.job(104)["status"] = json!("in_progress");
        }),
        ("那一輪說它是取消", "檢查甲", |s| {
            s.job(104)["conclusion"] = json!("cancelled");
        }),
        ("說明不是「沒有開始」那句", "檢查甲", |s| {
            s.api.get_mut(&notes_of(104)).unwrap()[0][0]["message"] =
                json!("Process completed with exit code 1.");
        }),
        ("說明有兩筆", "檢查甲", |s| {
            let notes = &mut s.api.get_mut(&notes_of(104)).unwrap()[0];
            let one = notes[0].clone();
            notes.as_array_mut().unwrap().push(one);
        }),
        ("沒有說明", "檢查甲", |s| {
            s.api.insert(notes_of(104), vec![json!([])]);
        }),
        ("少步驟那一欄", "檢查甲", |s| {
            s.job(104).as_object_mut().unwrap().remove("steps");
        }),
        ("少機器那一欄", "檢查甲", |s| {
            s.job(104).as_object_mut().unwrap().remove("runner_id");
        }),
        ("少版本那一欄", "檢查甲", |s| {
            s.job(104).as_object_mut().unwrap().remove("head_sha");
        }),
        ("少第幾次那一欄", ALL, |s| {
            s.job(101).as_object_mut().unwrap().remove("run_attempt");
        }),
        ("關太多一頁列不完", ALL, |s| {
            s.run()["total_count"] = json!(200);
        }),
        ("那一輪裡沒有這一關", "檢查甲", |s| {
            s.job(104)["id"] = json!(999);
        }),
        ("清單上沒有網址", "檢查甲", |s| {
            s.row("檢查甲")
                .as_object_mut()
                .unwrap()
                .remove("detailsUrl");
        }),
        ("網址是別的專案", "檢查甲", |s| {
            s.row("檢查甲")["detailsUrl"] =
                json!("https://github.com/fake/other/actions/runs/7001/job/104");
        }),
        ("另有一關真的紅", "別關", |s| {
            s.rows.push(
                json!({"__typename": "CheckRun", "name": "別關", "workflowName": "CI",
                               "status": "COMPLETED", "conclusion": "FAILURE"}),
            );
        }),
    ];
    let mut d = desk("nm-looks-like");
    for gate in GATES {
        for (case, names, change) in cases {
            let mut scene = Scene::whole(&d.head());
            change(&mut scene);
            d.show(&scene);
            d.sends_back(gate, names, case);
        }
    }
}

#[test]
fn another_reason_for_not_starting_stops_with_the_words_github_used() {
    let other = "The job was not started because the runner group is disabled.";
    let mut d = desk("nm-other-reason");
    for gate in GATES {
        let mut scene = Scene::whole(&d.head());
        for job in [104, 105, 106] {
            scene.api.get_mut(&notes_of(job)).unwrap()[0][0]["message"] = json!(other);
        }
        d.show(&scene);
        let why = d.stops(gate, ALL);
        assert!(
            why.contains(&format!("（GitHub 的原文：{other}）")),
            "{why}"
        );
        assert!(!why.contains("付款"), "{why}");
    }
}

/// 兩個查詢各斷線一次：接回來才判。把斷線當成「沒開機器」或「真的紅」，兩種接回來的結果總有一列紅。
#[test]
fn a_dropped_line_is_asked_again_before_deciding() {
    let mut d = desk("nm-dropped");
    for gate in GATES {
        for path in [RUN.to_string(), notes_of(104)] {
            let mut scene = Scene::whole(&d.head());
            scene.api.get_mut(&path).unwrap().insert(0, Value::Null);
            d.show(&scene);
            d.stops(gate, ALL);

            let mut scene = Scene::whole(&d.head());
            scene.api.get_mut(&notes_of(104)).unwrap()[0][0]["message"] = json!("真的紅");
            scene.api.get_mut(&path).unwrap().insert(0, Value::Null);
            d.show(&scene);
            d.sends_back(gate, "檢查甲", &path);

            // 一直接不回來：照現有的「連續回錯」規則停下，不當成哪一種。
            let mut scene = Scene::whole(&d.head());
            scene.api.insert(path.clone(), vec![Value::Null]);
            d.show(&scene);
            let why = broken(d.act(gate));
            assert!(why.contains("GitHub 一直回錯"), "{gate}、{path}：{why}");
        }
    }
}

/// 付款恢復後在同一輪按重跑、還沒跑完就回來按〔重試〕：等它，不又停在「沒有開機器」；都綠了就往下。
/// 清單上總結果那一關還列著上一次的、或已經不列，兩種都要對。
#[test]
fn a_rerun_in_progress_is_waited_for_and_then_passes() {
    for gate in GATES {
        for still_listed in [true, false] {
            let mut d = desk(&format!("nm-rerun-{gate}-{still_listed}"));
            let mut scene = Scene::whole(&d.head());
            scene.rerun_started();
            if !still_listed {
                scene.rows.retain(|r| r["name"] != "總結果");
            }
            d.show(&scene);
            let why = broken(d.act_short(gate));
            assert!(why.contains("還沒有結果"), "{gate}：{why}");

            // 前兩關剛綠，總結果還是上一次那筆：一樣要等。
            if still_listed {
                for name in ["檢查甲", "檢查乙"] {
                    scene.row(name)["status"] = json!("COMPLETED");
                    scene.row(name)["conclusion"] = json!("SUCCESS");
                }
                d.show(&scene);
                let why = broken(d.act_short(gate));
                assert!(why.contains("還沒有結果"), "{gate}：{why}");
            }
            assert_eq!(d.merges(), 0);

            // 等到一半跑完：同一次執行裡就過，不必再按。
            d.show(&scene);
            let mut done = scene.clone();
            done.rows = Scene::whole(&d.head()).rows;
            done.all_green();
            let head = d.head();
            let mut waited = 0;
            let o = d.act_marked(gate, false, &mut |site, m| {
                if m == "github:again" {
                    waited += 1;
                    let rows = Value::Array(done.rows.clone());
                    site.hub_set(|st| {
                        st.faults.rows.insert(head.clone(), rows);
                    });
                }
            });
            assert!(waited > 0, "{gate}：沒有等就往下了");
            let want = if gate == "merge" {
                "merged"
            } else {
                "mergeable"
            };
            assert_eq!(pr_of(&o).state, want, "{o:?}");
        }
    }
}

/// 重跑到一半、但有一關這次真的紅：退回給 AI，不等。
#[test]
fn a_rerun_that_really_fails_goes_back_to_the_ai() {
    let mut d = desk("nm-rerun-red");
    for gate in GATES {
        let mut scene = Scene::whole(&d.head());
        scene.rerun_started();
        scene.job(107)["status"] = json!("completed");
        scene.job(107)["conclusion"] = json!("failure");
        scene.row("檢查甲")["status"] = json!("COMPLETED");
        scene.row("檢查甲")["conclusion"] = json!("FAILURE");
        d.show(&scene);
        d.sends_back(gate, "檢查甲", "重跑的這次真的紅");
    }
}

/// 換成另一輪（編號 `run`）的同樣幾關，結論都是 `conclusion`。
fn another_run(scene: &Scene, run: u64, conclusion: &str) -> Vec<Value> {
    let mut rows = scene.rows.clone();
    for r in &mut rows {
        let url = r["detailsUrl"].as_str().unwrap();
        r["detailsUrl"] = json!(url.replace("/7001/", &format!("/{run}/")));
        r["conclusion"] = json!(conclusion);
        if conclusion.is_empty() {
            r["status"] = json!("IN_PROGRESS");
        }
    }
    rows
}

/// 總結果那一關的紀錄。
const LOGS: &str = "actions/jobs/106/logs";

/// 付款恢復後另開一輪（把 PR 關掉再打開）：新的那輪在跑、或還沒跑到最後一關就等，綠了就往下。
/// 等的時候每一輪都會再判一次，問過的關不再問 GitHub（每小時只准問 5,000 次）。
#[test]
fn a_newer_run_after_paying_is_waited_for_without_asking_again_and_then_passes() {
    for gate in GATES {
        let mut d = desk(&format!("nm-newer-{gate}"));
        let mut old = Scene::whole(&d.head());
        old.flow(7001, 1);
        old.flow(8001, 1);
        // 轉到第 3 輪才讓前兩關綠、總結果紅：用輪數決定何時停，不用時間，機器忙也一樣。
        let mut scene = old.clone();
        scene.rows.extend(another_run(&old, 8001, ""));
        d.show(&scene);
        let mut red = old.clone();
        red.rows.extend(another_run(&old, 8001, "SUCCESS"));
        red.rows.last_mut().unwrap()["conclusion"] = json!("TIMED_OUT");
        let (head, mut rounds) = (d.head(), 0);
        let o = d.act_marked(gate, false, &mut |site, m| {
            rounds += usize::from(m == "github:again");
            if rounds == 3 {
                let rows = Value::Array(red.rows.clone());
                site.hub_set(|st| {
                    st.faults.rows.insert(head.clone(), rows);
                    st.faults
                        .api
                        .insert(LOGS.to_string(), vec![json!("壞了\n")]);
                });
            }
        });
        assert!(failed(o).ends_with("檢查沒過：總結果"), "{gate}");
        let mut asked = d.site.hub_state().asked;
        // 等檢查那格紅了才抓紀錄（`ci_log.rs`）：只抓真的紅的那一關，一次。
        let logs: Vec<String> = asked.extract_if(.., |p| p.ends_with("/logs")).collect();
        let want: &[&str] = if gate == "merge" { &[] } else { &[LOGS] };
        assert_eq!(logs, want, "{gate}");
        asked.sort();
        assert_eq!(
            asked,
            [
                run_path(7001),
                RUN.to_string(),
                run_path(8001),
                notes_of(104),
                notes_of(105),
                notes_of(106)
            ],
            "{gate}：兩輪是哪一份設定檔、那一輪的關、三關的說明，各問一次"
        );

        // 前兩關綠了，總結果還沒建立。
        let mut scene = old.clone();
        let fresh = another_run(&old, 8001, "SUCCESS");
        let early = fresh.iter().filter(|r| r["name"] != "總結果").cloned();
        scene.rows.extend(early);
        d.show(&scene);
        let why = broken(d.act_short(gate));
        assert!(why.contains("還沒有結果"), "{gate}：{why}");
        assert_eq!(d.merges(), 0);

        // 新的那輪只是整輪跳過：不算較新的結果，照樣停下。
        let mut scene = old.clone();
        scene.rows.extend(another_run(&old, 8001, "SKIPPED"));
        d.show(&scene);
        d.stops(gate, ALL);

        // 新的那輪是同名的另一份設定檔：綠了也不算，照樣停下。
        let mut scene = old.clone();
        scene.flow(8001, 2);
        scene.rows.extend(another_run(&old, 8001, "SUCCESS"));
        d.show(&scene);
        d.stops(gate, ALL);

        let mut scene = old.clone();
        scene.rows.extend(fresh);
        d.show(&scene);
        let want = if gate == "merge" {
            "merged"
        } else {
            "mergeable"
        };
        let o = d.act(gate);
        assert_eq!(pr_of(&o).state, want, "{o:?}");
    }
}

/// 舊的一輪被取消、新的一輪整輪沒開機器：停下。找較新的一輪時看不到沒開機器的那幾列的話，被取消的會變回紅、退回給 AI。
#[test]
fn a_cancelled_run_followed_by_one_without_machines_stops() {
    let mut d = desk("nm-cancelled");
    for gate in GATES {
        let mut scene = Scene::whole(&d.head());
        let old = another_run(&scene, 6001, "CANCELLED");
        scene.rows.splice(0..0, old);
        scene.flow(6001, 1);
        scene.flow(7001, 1);
        d.show(&scene);
        d.stops(gate, ALL);
    }
}

/// 被取消的那輪要被較新的一輪蓋掉，兩輪得是同一份設定檔。只比名稱的話，同名的另一份設定檔（例如只印一句話就綠的）
/// 會讓沒跑完的檢查合進去。
#[test]
fn a_green_run_only_replaces_a_cancelled_one_from_the_same_file() {
    for gate in GATES {
        let mut d = desk(&format!("nm-same-file-{gate}"));
        let whole = Scene::whole(&d.head());
        let mut scene = whole.clone();
        scene.rows = another_run(&whole, 6001, "CANCELLED");
        scene.rows.extend(another_run(&whole, 6002, "SUCCESS"));
        scene.flow(6001, 1);

        scene.flow(6002, 2);
        d.show(&scene);
        d.sends_back(gate, ALL, "同名的另一份設定檔");

        scene.api.insert(run_path(6002), vec![json!({"id": 6002})]);
        d.show(&scene);
        d.sends_back(gate, ALL, "回應沒寫是哪一份設定檔");

        // 問的時候斷線一次：接回來是同一份，照新的那輪算過。
        scene.flow(6002, 1);
        let answers = scene.api.get_mut(&run_path(6002)).unwrap();
        answers.insert(0, Value::Null);
        d.show(&scene);
        let o = d.act(gate);
        let want = if gate == "merge" {
            "merged"
        } else {
            "mergeable"
        };
        assert_eq!(pr_of(&o).state, want, "{o:?}");
    }
}

/// 問到一半斷線、這時有人按了重跑：下一輪從頭問，看得到正在重跑，等它，不拿斷線前記住的答案停下。
#[test]
fn a_rerun_started_while_the_line_was_down_is_noticed() {
    let mut d = desk("nm-rerun-blip");
    for gate in GATES {
        let mut scene = Scene::whole(&d.head());
        let mut after = scene.clone();
        after.rerun_started();
        let later = after.run().clone();
        scene.api.get_mut(RUN).unwrap().push(later);
        // 清單上檢查乙排在檢查甲前面：乙問完了，問甲的說明時斷線。
        let notes = scene.api.get_mut(&notes_of(104)).unwrap();
        notes.insert(0, Value::Null);
        d.show(&scene);
        // 第 1 次再查是斷線之後，第 2 次是看到正在重跑、等過一輪之後：那時才讓它全綠。
        let mut done = scene.clone();
        done.all_green();
        let (head, mut rounds) = (d.head(), 0);
        let o = d.act_marked(gate, false, &mut |site, m| {
            rounds += usize::from(m == "github:again");
            if rounds == 2 {
                let rows = Value::Array(done.rows.clone());
                site.hub_set(|st| {
                    st.faults.rows.insert(head.clone(), rows);
                });
            }
        });
        let want = if gate == "merge" {
            "merged"
        } else {
            "mergeable"
        };
        assert_eq!(pr_of(&o).state, want, "{o:?}");
        assert!(rounds >= 2, "{gate}：沒有等就往下了");
    }
}
