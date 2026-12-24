//! GitHub 沒開機器跑檢查（付款失敗、到花費上限）時，這台電腦整套跑過同樣內容、過了，等檢查與合併兩格照樣往下走，
//! 並在 PR 留一則言；少任何一項條件就停下或等，不合、不留言。
//!
//! 邊界：GitHub 的回應從哪來見 `workspace_common/no_machine.rs`；兩格的動作、假 GitHub 與 git 都是真的在跑，派工單帶的
//! 「這台電腦最近一次整套」由這裡給（從資料檔讀出來那段在 `github_flow.rs`）。
//! 保護不到：真的 GitHub 被規則擋住時回什麼字（不認得的一律停）；真的留言送出去的樣子。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{LocalPass, LocalRed, PrSaid, ProgramOutcome};
use serde_json::json;
use std::path::Path;
use workspace_common::no_machine::{ALL, Desk, GATES, LAST_RUN, Scene, notes_of};
use workspace_common::{Site, act_with, assert_passed, broken, failed, fake_gitleaks, now_ms};
use workspace_common::{pr_of, sh_git, site, write_exec};

/// 這台電腦跑完的時間：台北時間 2026-12-24 21:10。
const AT: i64 = 1_798_117_800_000;

/// 開好 PR 的場地。AI 做了兩輪、存成兩個提交，檢查跑的是第二個；推的時候壓成一個，編號不同、內容相同。
/// `on_main` 是先放進主分支的檔，`edit` 是第二輪另外改的。回場地與第一個提交（內容只差一個字）。
fn ready(name: &str, on_main: &[(&str, Option<&[u8]>)], edit: fn(&Path)) -> (Desk, String) {
    let site = site(name);
    if !on_main.is_empty() {
        site.on_main("before", on_main);
    }
    let first = site.coded(1, "pub fn a() { 1; }\n");
    std::fs::write(site.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
    edit(&site.ai(1));
    assert_passed(site.act(1, 4, "collect-changes"));
    let tested = sh_git(&site.control(1), &["rev-parse", "HEAD"]);
    assert_passed(site.gh_act(&site.gh_order(1, 5, "push-branch", None, &[])));
    let pr = PrSaid {
        updated_at: Some(now_ms()),
        ..pr_of(&site.gh_act(&site.gh_order(1, 6, "open-pr", None, &[])))
    };
    assert_ne!(pr.head, tested.trim(), "沒有壓成一個，沒驗到編號不同");
    let local = LocalPass {
        head: tested.trim().to_string(),
        total: 312,
        skipped: 3,
        flaky: 2,
        script_changed: false,
        re_registered: false,
        at: AT,
    };
    let desk = Desk {
        site,
        pr,
        run: 6,
        local: Some(local),
        local_red: None,
        checks: Some("./scripts/checks.sh".to_string()),
    };
    (desk, first)
}

fn plain(name: &str) -> Desk {
    ready(name, &[], |_| {}).0
}

fn comments(d: &Desk) -> Vec<String> {
    d.site.hub_state().prs[0].comments.clone()
}

/// 過了那格交回的 PR 狀態。
fn done(gate: &str) -> &'static str {
    if gate == "merge" {
        "merged"
    } else {
        "mergeable"
    }
}

/// 還沒有結果、沒有合併。
fn waits(d: &mut Desk, gate: &str, case: &str) {
    let why = broken(d.act_short(gate));
    assert!(why.contains("還沒有結果"), "{gate}、{case}：{why}");
    assert_eq!(d.merges(), 0, "{gate}、{case}");
}

#[test]
fn both_real_shapes_go_on_to_merge_with_one_comment() {
    for (shape, names) in [
        ("whole", "`檢查乙`、`檢查甲`、`總結果`"),
        ("last", "`總結果`"),
    ] {
        let mut d = plain(&format!("lp-real-{shape}"));
        let head = d.head();
        d.show(&match shape {
            "whole" => Scene::whole(&head),
            _ => Scene::last_only(&head),
        });
        for gate in GATES {
            let pr = pr_of(&d.act(gate));
            assert_eq!(
                (pr.state.as_str(), &pr.head, pr.local_only),
                (done(gate), &head, gate != "merge"),
                "{shape}：等檢查那格要說是靠這台電腦判的，合完就不說"
            );
        }
        assert_eq!(d.merges(), 1);
        let want = format!(
            "GitHub 沒有開機器跑這一版的檢查（付款失敗或到花費上限），foreman 改看跑 foreman 那台電腦上的結果：過了。\n\n\
             - 這一版：{head}\n\
             - 跑了什麼：專案登記的檢查腳本 `scripts/checks.sh`，主分支上那一版，整套\n\
             - 結果：共 312 個，過 309 個，跳過 3 個，2 個第一次紅、單獨重跑才過；2026-12-24 21:10（台北時間）跑完\n\
             - GitHub 沒開機器的：{names}\n\
             - 腳本不一定包含 GitHub 上的每一步，沒包含的這次沒有跑\n\n\
             <!-- foreman 本機檢查 {head} -->\n"
        );
        assert_eq!(comments(&d), [want], "兩格走完只有一則");
    }
}

enum Want {
    Stops(&'static str),
    /// 只差沒有能用的結果：等檢查那格停下，合併那格在這台電腦跑一次（`github_rerun.rs`）。
    NoResult(&'static str),
    Waits,
    Back,
}

/// 一次弄壞一項：不合、不留言，停下的說得出是哪一項。`local_pass.rs` 或 `settle` 拿掉任一項判斷，這裡有一列紅。
#[test]
fn any_missing_condition_never_merges() {
    use Want::*;
    type Change = fn(&mut Desk, &mut Scene, &str);
    fn local(d: &mut Desk) -> &mut LocalPass {
        d.local.as_mut().unwrap()
    }
    fn state(d: &Desk, word: &str) {
        d.site
            .hub_set(|st| st.faults.merge_state = vec![word.to_string()]);
    }
    let cases: &[(&str, Want, Change)] = &[
        ("有一關在跑", Waits, |_, s, _| {
            s.row("檢查甲")["status"] = json!("IN_PROGRESS");
        }),
        ("有一關在重跑", Waits, |_, s, _| s.rerun_started()),
        // 兩份檢查設定檔：一份整輪沒開，另一份剛按重跑、清單還列著舊的，所以清單上沒有一關在跑。
        ("另一輪剛按重跑", Waits, |d, s, _| {
            let mut other = Scene::last_only(&d.head());
            let run = &mut other.api.get_mut(LAST_RUN).unwrap()[0];
            let jobs = run["jobs"].as_array_mut().unwrap();
            let mut again = jobs[0].clone();
            again["id"] = json!(999);
            again["run_attempt"] = json!(9);
            again["status"] = json!("in_progress");
            again["conclusion"] = json!(null);
            jobs.push(again);
            run["total_count"] = json!(jobs.len());
            s.rows.extend(other.rows);
            s.api.extend(other.api);
            s.flow(7001, 1);
            s.flow(7002, 2);
        }),
        (
            "有一關不是付款原因",
            Stops("（GitHub 的原文：The job was not started because of X.）"),
            |_, s, _| {
                s.api.get_mut(&notes_of(104)).unwrap()[0][0]["message"] =
                    json!("The job was not started because of X.");
            },
        ),
        ("有一關真的紅", Back, |_, s, _| {
            s.job(104)["steps"] = json!([{"name": "第一步"}]);
        }),
        (
            "沒登記",
            Stops("專案沒有登記檢查腳本"),
            |d, _, _| d.checks = None,
        ),
        (
            "沒有過的結果",
            NoResult("最近一次整套檢查沒有過"),
            |d, _, _| d.local = None,
        ),
        (
            "改到腳本",
            Stops("這次改到登記的檢查腳本（scripts/checks.sh）"),
            |d, _, _| {
                local(d).script_changed = true;
            },
        ),
        (
            "重新登記過",
            NoResult("專案重新登記過"),
            |d, _, _| {
                local(d).re_registered = true;
            },
        ),
        (
            "內容差一個字",
            NoResult("不一樣"),
            |d, _, first| {
                local(d).head = first.to_string();
            },
        ),
        ("那次的版本不在", NoResult("比不了"), |d, _, _| {
            local(d).head = "0".repeat(40);
        }),
        (
            "GitHub 的規則擋著",
            Stops(
                "這台電腦整套跑過同樣的內容，過了（共 312 個，過 309 個，跳過 3 個），但 GitHub 不讓這張 PR 合\
                 （狀態 BLOCKED，多半是設了「檢查沒過不准合」）。",
            ),
            |d, _, _| state(d, "BLOCKED"),
        ),
        ("草稿", Stops("（狀態 DRAFT）"), |d, _, _| {
            state(d, "DRAFT")
        }),
        (
            "沒見過的字",
            Stops("（狀態 NEW_WORD）"),
            |d, _, _| state(d, "NEW_WORD"),
        ),
        ("GitHub 一直在算", Waits, |d, _, _| state(d, "UNKNOWN")),
    ];
    // 每跑一次多記一行、回一個紅的：真的跑了就停在紅，不會合。
    let script = "#!/bin/sh\necho x >> \"$(dirname \"$FOREMAN_REPORT\")/../ran\"\nprintf '{\"format\":1,\"total\":1,\"red\":[\"r\"],\"skipped\":[]}' > \"$FOREMAN_REPORT\"\nexit 1\n";
    let main: &[(&str, Option<&[u8]>)] = &[("scripts/checks.sh", Some(script.as_bytes()))];
    let (mut d, first) = ready("lp-missing", main, |_| {});
    let good = (d.local.clone(), d.checks.clone());
    let ran = |d: &Desk| std::fs::read_to_string(d.site.dir.join("runs/ran")).unwrap_or_default();
    for gate in GATES {
        for (case, want, change) in cases {
            (d.local, d.checks) = good.clone();
            d.site.hub_set(|st| st.faults.merge_state.clear());
            let mut scene = Scene::whole(&d.head());
            change(&mut d, &mut scene, &first);
            d.show(&scene);
            let before = ran(&d).lines().count();
            let runs = gate == "merge" && matches!(want, NoResult(_));
            match want {
                NoResult(_) if runs => {
                    let why = failed(d.act(gate));
                    assert!(why.contains("檢查沒過：1 個紅"), "{case}：{why}");
                    assert_eq!(d.merges(), 0, "{case}");
                }
                NoResult(part) => {
                    let why = d.stops_as(gate, ALL, true);
                    assert!(why.contains(part), "{gate}、{case}：{why}");
                }
                Waits => waits(&mut d, gate, case),
                Back => d.sends_back(gate, "檢查甲", case),
                Stops(part) => {
                    let why = d.stops(gate, ALL);
                    assert!(why.contains(part), "{gate}、{case}：{why}");
                    let rule = why.contains("你有略過這道規則的權限的話");
                    assert_eq!(rule, part.contains("BLOCKED"), "{gate}、{case}：{why}");
                }
            }
            assert_eq!(comments(&d), [""; 0], "{gate}、{case}：留了言");
            // 紅了單獨再跑一次，所以是兩行。
            let more = ran(&d).lines().count() - before;
            assert_eq!(more, if runs { 2 } else { 0 }, "{gate}、{case}：跑了幾次");
        }
    }
}

/// 同樣的內容剛才在這台電腦檢查沒過：等檢查那格直接退回，說得出是哪個，GitHub 的規則擋著也一樣。
/// 內容不同、之後重新登記過、改到腳本的不算數，停下。
#[test]
fn the_same_content_that_just_failed_here_goes_back() {
    let (mut d, first) = ready("lp-red", &[], |_| {});
    let tested = d.local.take().unwrap().head;
    let red = |head: &str, names: &[&str], re_registered| {
        Some(LocalRed {
            head: head.to_string(),
            names: names.iter().map(|n| (*n).to_string()).collect(),
            re_registered,
        })
    };
    d.show(&Scene::whole(&d.head()));
    for (names, part) in [
        (&["a::b", "c"][..], "沒過的是 a::b、c。"),
        (&[], "腳本沒交出結果。"),
    ] {
        for state in ["CLEAN", "BLOCKED"] {
            d.site
                .hub_set(|st| st.faults.merge_state = vec![state.to_string()]);
            d.local_red = red(&tested, names, false);
            let o = d.act("wait-ci");
            let ProgramOutcome::Failed { pr: Some(pr), .. } = &o else {
                panic!("{state}：{o:?}");
            };
            assert_eq!((&pr.head, pr.state.as_str()), (&d.head(), "checking"));
            assert!(!pr.local_only, "沒過的不能寫成靠這台電腦過了");
            let why = failed(o);
            assert!(
                why.starts_with("PR #1 的檢查沒過：GitHub 沒有開機器"),
                "{why}"
            );
            assert!(why.contains(part), "{state}：{why}");
        }
    }
    d.site.hub_set(|st| st.faults.merge_state.clear());
    for bad in [
        red(&tested, &["a::b"], true),
        red(&first, &["a::b"], false),
        red(&"0".repeat(40), &["a::b"], false),
    ] {
        d.local_red = bad;
        d.stops_as("wait-ci", ALL, true);
    }
    d.local_red = red(&tested, &["a::b"], false);
    d.checks = None;
    d.stops("wait-ci", ALL);
    assert_eq!((d.merges(), comments(&d).len()), (0, 0));
}

/// 新加、搬走 `.github/` 裡的檔都算改到；主分支自己有、這次沒動的不算。
#[test]
fn touching_the_github_checks_stops() {
    let main: &[(&str, Option<&[u8]>)] = &[(".github/workflows/ci.yml", Some(b"on: push\n"))];
    let moves = |ai: &Path| {
        std::fs::rename(ai.join(".github/workflows/ci.yml"), ai.join("old.yml")).unwrap();
    };
    let adds = |ai: &Path| std::fs::write(ai.join(".github/new.yml"), "x\n").unwrap();
    for (name, edit, file) in [
        (
            "lp-gh-moved",
            moves as fn(&Path),
            ".github/workflows/ci.yml",
        ),
        ("lp-gh-added", adds, ".github/new.yml"),
    ] {
        let (mut d, _) = ready(name, main, edit);
        d.show(&Scene::whole(&d.head()));
        for gate in GATES {
            let why = d.stops(gate, ALL);
            let part = format!("這次改到 GitHub 的檢查設定（{file}），腳本驗不到它");
            assert!(why.contains(&part), "{gate}：{why}");
        }
    }
    let (mut d, _) = ready("lp-gh-same", main, |_| {});
    d.show(&Scene::whole(&d.head()));
    assert_eq!(pr_of(&d.act("wait-ci")).state, "mergeable");
}

/// 落後、衝突：等檢查那格往下（合併那格會自己併主分支），合併那格等 GitHub 算完。還在算的等到算完才往下。
#[test]
fn a_state_that_settles_later_is_waited_for() {
    let mut d = plain("lp-states");
    d.show(&Scene::whole(&d.head()));
    let say = |d: &Desk, words: &[&str]| {
        let words = words.iter().map(|w| (*w).to_string()).collect();
        d.site.hub_set(|st| st.faults.merge_state = words);
    };
    for word in ["BEHIND", "DIRTY"] {
        say(&d, &[word]);
        assert_eq!(pr_of(&d.act("wait-ci")).state, "mergeable", "{word}");
        waits(&mut d, "merge", word);
    }
    for gate in GATES {
        say(&d, &["UNKNOWN", "UNSTABLE"]);
        assert_eq!(pr_of(&d.act(gate)).state, done(gate));
    }
}

/// 留完言，GitHub 那邊變了：真的紅就退回；有人按了重跑、最後一關還列著舊的那筆，就等。
/// 拿掉 `settle` 忘掉重問那段，重跑那半會合進去。
#[test]
fn a_change_on_github_after_the_comment_is_noticed() {
    for gate in GATES {
        for red in [true, false] {
            let mut d = plain(&format!("lp-after-{gate}-{red}"));
            let scene = Scene::whole(&d.head());
            d.show(&scene);
            let mut later = scene;
            later.rerun_started();
            for name in ["檢查甲", "檢查乙"] {
                later.row(name)["status"] = json!("COMPLETED");
                later.row(name)["conclusion"] = json!("SUCCESS");
            }
            if red {
                later.job(107)["status"] = json!("completed");
                later.job(107)["conclusion"] = json!("failure");
                later.row("檢查甲")["conclusion"] = json!("FAILURE");
            }
            let head = d.head();
            let o = d.act_marked(gate, !red, &mut |site, m| {
                if m == "ci:commented" {
                    let later = later.clone();
                    site.hub_set(|st| {
                        st.faults.rows.insert(head.clone(), json!(later.rows));
                        st.faults.api = later.api;
                    });
                }
            });
            let (why, part) = if red {
                (failed(o), "檢查沒過：檢查甲")
            } else {
                (broken(o), "還沒有結果")
            };
            assert!(why.contains(part), "{gate}：{why}");
            assert_eq!((comments(&d).len(), d.merges()), (1, 0), "{gate}");
        }
    }
}

/// 看完檢查、留言之前有人往 PR 推了新的一版：不替舊的那版留言，重判新的。
#[test]
fn a_new_version_before_the_comment_is_judged_again() {
    for gate in GATES {
        let mut d = plain(&format!("lp-moved-{gate}"));
        d.show(&Scene::whole(&d.head()));
        let mut newer = None;
        let o = d.act_marked(gate, false, &mut |site, m| {
            if m.ends_with(":viewed") && newer.is_none() {
                newer = Some(site.push_other("foreman/1217-1", "other.txt"));
            }
        });
        assert_eq!(Some(pr_of(&o).head), newer, "{gate}");
        assert_eq!((comments(&d).len(), d.merges()), (0, 0), "{gate}");
    }
}

/// 兩格每個小步驟各砍一次、換執行編號重來：留言一則、合併一次。留言回錯一次也一樣。
#[test]
fn a_kill_at_every_step_leaves_one_comment_and_one_merge() {
    for (i, killed) in GATES.iter().enumerate() {
        for k in 1.. {
            let mut d = plain(&format!("lp-kill-{i}-{k}"));
            d.show(&Scene::whole(&d.head()));
            let mut hit = false;
            for gate in GATES {
                if gate == *killed {
                    let (order, mut n) = (d.order(gate, false), 0);
                    let out = act_with(&order, &mut |m| {
                        n += 1;
                        if m == "ci:looked" {
                            d.site.hub_set(|st| st.faults.fail_next = 1);
                        }
                        if n == k {
                            return Err("被砍了".to_string());
                        }
                        Ok(())
                    });
                    hit = out.is_err();
                }
                if d.merges() == 0 || gate == "merge" {
                    assert_eq!(pr_of(&d.act(gate)).state, done(gate), "{killed} 第 {k} 步");
                }
            }
            assert_eq!(
                (comments(&d).len(), d.merges()),
                (1, 1),
                "{killed} 第 {k} 步"
            );
            if !hit {
                assert!(k > 4, "{killed} 只有 {k} 步，沒砍到留言前後");
                break;
            }
        }
    }
}

/// 留言送出去了、GitHub 的清單一直沒列：等的那幾輪不再留，最後照樣往下。
#[test]
fn a_comment_that_never_shows_up_is_not_posted_again() {
    let mut d = plain("lp-hidden");
    d.show(&Scene::whole(&d.head()));
    d.site.hub_set(|st| {
        st.faults.hide_comments = true;
        st.faults.merge_state = ["UNSTABLE", "UNKNOWN", "UNKNOWN", "UNSTABLE"]
            .map(String::from)
            .into();
    });
    assert_eq!(pr_of(&d.act("wait-ci")).state, "mergeable");
    assert_eq!(comments(&d).len(), 1);
}

/// 留言一版一則：PR 上有別版的留言、同一次執行裡替上一版留過，都不算替這一版留過。
#[test]
fn a_comment_for_another_version_does_not_count() {
    let mut d = plain("lp-other-sign");
    d.show(&Scene::whole(&d.head()));
    let old = format!("<!-- foreman 本機檢查 {} -->", "0".repeat(40));
    d.site.hub_set(|st| st.prs[0].comments.push(old));
    assert_eq!(pr_of(&d.act("wait-ci")).state, "mergeable");
    assert_eq!(comments(&d).len(), 2);

    // 剛留完言，別人推了一個內容相同的空提交：新的那版也沒開機器，要替它再留一則。
    let mut d = plain("lp-other-posted");
    d.show(&Scene::whole(&d.head()));
    let mut newer = String::new();
    let o = d.act_marked("wait-ci", false, &mut |site, m| {
        if m == "ci:commented" && newer.is_empty() {
            let b = "foreman/1217-1";
            let tmp = site.other_clone(b, "empty");
            sh_git(&tmp, &["commit", "-q", "--allow-empty", "-m", "空的"]);
            sh_git(&tmp, &["push", "-q", "origin", b]);
            newer = sh_git(&tmp, &["rev-parse", "HEAD"]).trim().to_string();
            let scene = Scene::whole(&newer);
            site.hub_set(|st| {
                st.faults.rows.insert(newer.clone(), json!(scene.rows));
                st.faults.api = scene.api;
            });
        }
    });
    assert_eq!(pr_of(&o).head, newer);
    let said = comments(&d);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[1].contains(&newer), "{said:?}");
}

/// 留言是公開的：關名帶金鑰、查金鑰的工具沒給或出錯，都不送、停下、不合。
#[test]
fn a_comment_with_a_key_or_not_scanned_is_not_sent() {
    let mut d = plain("lp-key");
    let decoy = format!("{}abc123", fake_gitleaks::MARK);
    let mut leaky = Scene::whole(&d.head());
    leaky.row("檢查甲")["name"] = json!(decoy);
    leaky.job(104)["name"] = json!(decoy);
    let broken_tool = d.site.dir.join("gitleaks-bad");
    write_exec(&broken_tool, fake_gitleaks::CODE1);
    let whole = Scene::whole(&d.head());
    let cases = [
        (
            &leaky,
            Some(d.site.gitleaks()),
            "查到不能送上 GitHub 的東西",
        ),
        (&whole, Some(broken_tool), "留言前查金鑰沒做完"),
        (&whole, None, "沒給推上 GitHub 前查金鑰的工具"),
    ];
    for gate in GATES {
        for (scene, tool, part) in &cases {
            d.show(scene);
            let mut order = d.order(gate, false);
            order.outbound = tool.as_deref().map(fake_gitleaks::spec);
            let why = broken(d.site.gh_act(&order));
            assert!(why.contains(part), "{gate}：{why}");
            assert_eq!((comments(&d).len(), d.merges()), (0, 0), "{gate}：{part}");
        }
    }
}

/// GitHub 有跑、過了：跟以前一樣，不問這一輪的細節、不留言。
#[test]
fn when_github_did_run_nothing_more_is_asked_or_posted() {
    let mut d = plain("lp-green");
    let mut scene = Scene::whole(&d.head());
    scene.all_green();
    d.show(&scene);
    for gate in GATES {
        let mut looked = false;
        let o = d.act_marked(gate, false, &mut |_: &Site, m| looked |= m == "ci:looked");
        let pr = pr_of(&o);
        assert_eq!(
            (pr.state.as_str(), pr.local_only, looked),
            (done(gate), false, false)
        );
    }
    let st = d.site.hub_state();
    assert_eq!((st.asked.len(), st.prs[0].comments.len()), (0, 0));
}
