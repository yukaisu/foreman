//! GitHub 說不行時分是哪一種（`engine/program/github/trouble.rs`、`merge.rs` 的 `held`）：再試也沒用的只多查一次就停、
//! 登入失效當場停、斷線與認不出來的照舊試；停下的原因有白話、有原話。合併時「專案的規則不准」五種各走各的。
//!
//! 直接叫那四格，用本機的假遠端、假 GitHub（`github/fake.rs`）。推送那幾句由假遠端的 `pre-receive` 印出來再拒收，走真的
//! `git push`；其他的由假 GitHub 照抄句子。句子從哪來見 `trouble.rs` 檔頭。
//! 保護不到：GitHub 或 `gh` 改了句子（認不出來就退回照舊試到時限）；`git` 登入失效真的要等多久（它自己先試三次）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::github::trouble::{Kind, sort};
use foreman::engine::program::message::{PrSaid, ProgramOrder, ProgramOutcome, RETRY_FILE};
use foreman::github::fake::Ci as FakeCi;
use workspace_common::{
    Site, act_with, assert_passed, broken, failed, now_ms, pr_of, sh_git, site, write_exec,
};

const BRANCH: &str = "foreman/1217-1";

/// 做一格，數它回頭重試幾次。
fn act(order: &ProgramOrder) -> (ProgramOutcome, usize) {
    let mut again = 0;
    let o = act_with(order, &mut |m| {
        again += usize::from(m == "github:again");
        Ok(())
    });
    (o.unwrap(), again)
}

/// 推上去、開好 PR。
fn opened(name: &str) -> (Site, PrSaid) {
    let s = site(name);
    s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let pr = pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
    let pr = PrSaid {
        updated_at: Some(now_ms()),
        ..pr
    };
    (s, pr)
}

fn wait_ci(s: &Site, pr: &PrSaid) -> ProgramOrder {
    s.gh_order(1, 6, "wait-ci", Some(pr.clone()), &[])
}

fn merge(s: &Site, pr: &PrSaid) -> ProgramOrder {
    s.gh_order(1, 7, "merge", Some(pr.clone()), &[&pr.head])
}

/// 假 GitHub 接下來照順序回這幾句錯。
fn say(s: &Site, lines: &[&str]) {
    s.hub_set(|st| st.faults.fail_with = lines.iter().map(|l| (*l).to_string()).collect());
}

fn merged(s: &Site) -> usize {
    let calls = s.hub_state().calls;
    calls.iter().filter(|c| c.starts_with("merged ")).count()
}

const NO_SQUASH: &str =
    "GraphQL: Squash merges are not allowed on this repository. (mergePullRequest)";
const NO_REPO: &str =
    "GraphQL: Could not resolve to a Repository with the name 'o/r'. (repository)";

/// （GitHub 的原話, 停下時的白話）。
const REFUSED: &[(&str, &str)] = &[
    (
        "pull request create failed: GraphQL: No commits between main and foreman/1217-1 (createPullRequest)",
        "沒有比主分支多的改動",
    ),
    (NO_SQUASH, "不准用「壓成一個提交」的方式合併"),
    (
        "remote: Permission to o/r.git denied to someone.",
        "登入的帳號沒有這個專案的權限",
    ),
    (
        "GraphQL: Resource not accessible by personal access token (mergePullRequest)",
        "登入的帳號沒有這個專案的權限",
    ),
    (
        "remote: Write access to repository not granted.",
        "登入的帳號沒有這個專案的權限",
    ),
    (
        "GraphQL: someone does not have the correct permissions to execute `MergePullRequest` (mergePullRequest)",
        "登入的帳號沒有這個專案的權限",
    ),
    ("remote: Repository not found.", "找不到這個專案"),
    // 專案名裡有 timeout 不算斷線；大小寫不一樣也認得。
    (
        "remote: repository 'o/request-timeout' REPOSITORY NOT FOUND",
        "找不到這個專案",
    ),
    (NO_REPO, "找不到這個專案"),
];

/// 推送被拒：（遠端印的話, 白話）。
const PUSH_REFUSED: &[(&str, &str)] = &[
    (
        "error: GH001: Large files detected. You may want to try Git Large File Storage.",
        "檔案超過 GitHub 准的大小",
    ),
    (
        "refusing to allow an OAuth App to create or update workflow `.github/workflows/ci.yml` without `workflow` scope",
        "gh auth refresh -s workflow",
    ),
    (
        "error: GH006: Protected branch update failed for refs/heads/foreman/1217-1.",
        "分支受保護",
    ),
    (
        "error: GH013: Repository rule violations found for refs/heads/foreman/1217-1. path: src/client.timeout.ts:4",
        "違反專案在 GitHub 上設的規則",
    ),
    (
        "error: GH007: Your push would publish a private email address.",
        "不公開的 email",
    ),
];

/// 停下的那句：說 GitHub 不收、有白話有原話，沒有叫人查網路。
fn says(why: &str, plain: &str, raw: &str) {
    assert!(why.contains("時 GitHub 不收："), "{why}");
    assert!(why.contains(plain) && why.contains(raw), "{plain}：{why}");
    assert!(!why.contains("網路") && !why.contains("一直回錯"), "{why}");
}

#[test]
fn a_flat_no_is_asked_once_more_then_stops_in_every_step() {
    let (s, pr) = opened("ghr-no");
    let steps = [
        s.gh_order(1, 8, "open-pr", None, &[]),
        wait_ci(&s, &pr),
        merge(&s, &pr),
    ];
    for (raw, plain) in REFUSED {
        for order in &steps {
            say(&s, &[raw, raw, raw]);
            let (o, again) = act(order);
            says(&broken(o), plain, raw);
            assert_eq!(again, 1, "{}：{raw}", order.action);
        }
    }
    // 處理好了按重試：照常做完。
    say(&s, &[]);
    for order in &steps {
        assert_passed(s.gh_act(order));
    }
    assert_eq!(merged(&s), 1);
}

#[test]
fn a_push_the_remote_refuses_stops_with_what_it_said() {
    let s = site("ghr-push");
    s.coded(1, "pub fn a() { 1; }\n");
    let hook = s.remote.join("hooks/pre-receive");
    // 這台機器的 git 可能把 hook 都改到別的資料夾，假遠端寫死用自己的。
    let own = hook.parent().unwrap().to_str().unwrap();
    sh_git(&s.remote, &["config", "core.hooksPath", own]);
    let order = s.gh_order(1, 4, "push-branch", None, &[]);
    for (raw, plain) in PUSH_REFUSED {
        write_exec(
            &hook,
            &format!("#!/bin/sh\ncat >&2 <<'END'\n{raw}\nEND\nexit 1\n"),
        );
        let (o, again) = act(&order);
        says(&broken(o), plain, raw);
        assert_eq!((again, s.remote_branch(BRANCH)), (1, None), "{raw}");
    }
    std::fs::remove_file(&hook).unwrap();
    assert_passed(s.gh_act(&order));
}

#[test]
fn a_login_github_no_longer_accepts_stops_at_once() {
    let (s, pr) = opened("ghr-login");
    for (raw, how) in [
        (
            "HTTP 401: Bad credentials (https://api.github.com/graphql)",
            "gh auth login",
        ),
        ("HTTP 401 (https://api.github.com/graphql)", "gh auth login"),
        ("Bad credentials", "gh auth login"),
        (
            "fatal: Authentication failed for 'https://github.com/o/r.git/'",
            "gh auth login",
        ),
        (
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
            "gh auth login",
        ),
        (
            "git@github.com: Permission denied (publickey).",
            "ssh -T git@github.com",
        ),
    ] {
        say(&s, &[raw, raw]);
        let (o, again) = act(&wait_ci(&s, &pr));
        let why = broken(o);
        assert!(why.starts_with("GitHub 不認這台機器的"), "{why}");
        assert!(why.contains(how) && why.contains(raw), "{why}");
        assert!(!why.contains("網路"), "{why}");
        assert_eq!(again, 0, "{raw}");
    }
}

/// 只有連續兩次同一種才停：被拒一次就好的、兩種輪流的、中間斷過線或 GitHub 正常回過的，都接著做完。
#[test]
fn only_the_same_refusal_twice_in_a_row_stops() {
    let (s, pr) = opened("ghr-once");
    let down = "error connecting to api.github.com";
    for lines in [
        &[NO_REPO][..],
        &[NO_REPO, NO_SQUASH, NO_REPO, NO_SQUASH],
        &[NO_REPO, down, NO_REPO],
        &[NO_REPO, "沒看過的句子", NO_REPO],
        // 只有「沒有權限」那句的一半，不算認得。
        &[
            "Permission to continue",
            "Permission to continue",
            "denied to",
        ],
    ] {
        say(&s, lines);
        let (o, again) = act(&wait_ci(&s, &pr));
        assert_passed(o);
        assert_eq!(again, lines.len(), "{lines:?}");
    }

    // 被拒、檢查還在跑、又被拒。
    s.hub_set(|st| st.faults.ci_default = FakeCi::Running);
    say(&s, &[NO_REPO]);
    let mut again = 0;
    let o = act_with(&wait_ci(&s, &pr), &mut |m| {
        if m == "github:again" {
            again += 1;
            if again == 2 {
                say(&s, &[NO_REPO]);
                s.hub_set(|st| st.faults.ci_default = FakeCi::Green);
            }
        }
        Ok(())
    });
    assert_passed(o.unwrap());
    assert_eq!(again, 3);
}

/// GitHub 自己壞掉、斷線：同一段話裡也有「不收」「沒登入」的字，照樣一直試，好了自己接回。
#[test]
fn an_outage_keeps_trying_even_when_the_same_text_says_refused() {
    let (s, pr) = opened("ghr-soon");
    for word in [
        "remote: Internal Server Error",
        "HTTP 502: Bad Gateway",
        "The requested URL returned error: 503",
        "Could not resolve host: github.com",
        "Failed to connect to github.com port 443",
        "error connecting to api.github.com",
        "Recv failure: Connection reset by peer",
        "Connection closed by 140.82.112.4 port 22",
        "dial tcp: connection refused",
        "Operation timed out",
        "net/http: TLS handshake timeout",
        "read tcp: i/o timeout",
        "Client.Timeout exceeded while awaiting headers",
        "context deadline exceeded (Client.Timeout or context cancellation while reading body)",
        "SSL connection timeout",
        "net/http: timeout awaiting response headers",
        "HTTP 408: Request Timeout",
        "GraphQL: Something went wrong. This may be the result of a timeout",
        "504 Gateway Timeout",
        "unexpected EOF",
        "fatal: early EOF",
        "connect: Network is unreachable",
        "HTTP 403: API rate limit exceeded for user ID 1.",
    ] {
        let raw = format!("{word} ! [remote rejected] GH013 GH006 HTTP 401 Bad credentials");
        say(&s, &[&raw, &raw, &raw, &raw]);
        let (o, again) = act(&wait_ci(&s, &pr));
        assert_passed(o);
        assert_eq!(again, 4, "{word}");
    }
}

/// 試到時限才停的三種，最後那句不一樣：斷線叫人查網路；不認得的照實說不認得；不收的說是哪一種。
/// 找不到分支的那種：工作分支在 `github_actions.rs`，主分支不見連兩次就停，在下面那支。
#[test]
fn giving_up_says_what_to_look_at() {
    let (s, pr) = opened("ghr-give-up");
    for (raw, has, not) in [
        ("error connecting to api.github.com", "確定網路", "清單裡"),
        ("沒看過的句子", "這句不在程式認得的清單裡", "確定網路"),
        (NO_REPO, "找不到這個專案", "網路"),
    ] {
        // 認得的「不收」連兩次就停，所以跟另一種輪流。
        let turns = [raw, if raw == NO_REPO { NO_SQUASH } else { raw }];
        let lines: Vec<&str> = turns.into_iter().cycle().take(999).collect();
        say(&s, &lines);
        let mut order = wait_ci(&s, &pr);
        order.deadline = Some(now_ms() + 60_000 + 300);
        let why = broken(s.gh_act(&order));
        assert!(why.contains("一直回錯") && !why.contains(not), "{why}");
        let other = raw == NO_REPO && why.contains("壓成一個提交");
        assert!(why.contains(has) || other, "{why}");
    }
}

/// 「規則不准合」：檢查又在跑就等它跑完自己合，紅了就退回。
#[test]
fn a_policy_refusal_follows_the_checks_when_they_move() {
    for red in [false, true] {
        let (s, pr) = opened(&format!("ghr-policy-{red}"));
        s.hub_set(|st| st.faults.policy = 1);
        let mut again = 0;
        let o = act_with(&merge(&s, &pr), &mut |m| {
            if m == "merge:checked" && again == 0 {
                let now = if red { FakeCi::Red } else { FakeCi::Running };
                s.hub_set(|st| st.faults.ci_default = now);
            }
            if m == "github:again" {
                again += 1;
                if again == 3 {
                    s.hub_set(|st| st.faults.ci_default = FakeCi::Green);
                }
            }
            Ok(())
        });
        let o = o.unwrap();
        if red {
            assert!(failed(o).contains("檢查沒過"));
        } else {
            assert_passed(o);
        }
        assert_eq!(merged(&s), usize::from(!red));
    }
}

/// 要有人審過、審的人要求修改：第一次就停，各說各的；處理好按重試就合。
#[test]
fn a_policy_refusal_for_a_missing_review_stops_at_once() {
    let (s, pr) = opened("ghr-policy-review");
    for (review, want) in [
        ("REVIEW_REQUIRED", "請人在 PR 上按 Approve"),
        ("CHANGES_REQUESTED", "審的人要求修改"),
    ] {
        s.hub_set(|st| {
            st.faults.policy = 99;
            st.faults.review = review.to_string();
        });
        let (o, again) = act(&merge(&s, &pr));
        let why = broken(o);
        assert!(
            why.contains("PR #1 沒有合併") && why.contains(want),
            "{why}"
        );
        assert_eq!((again, merged(&s)), (0, 0), "{review}");
    }
    s.hub_set(|st| {
        st.faults.policy = 0;
        st.faults.review = "APPROVED".to_string();
    });
    assert_passed(s.gh_act(&merge(&s, &pr)));
}

/// 看得到的都過了還是不准：等一段時間（同「多久沒出現檢查」）才停；中途多出一關、或 PR 換成你也同意過的另一版，
/// 都重新算。等的時候不算 GitHub 回錯，不寫重試紀錄。
#[test]
fn a_policy_refusal_with_every_check_green_waits_before_it_stops() {
    const LIMIT: i64 = 400;
    let row = |name: &str| {
        serde_json::json!({"__typename": "CheckRun", "name": name, "workflowName": "ci",
                           "status": "COMPLETED", "conclusion": "SUCCESS"})
    };
    for new_version in [false, true] {
        let (s, pr) = opened(&format!("ghr-policy-green-{new_version}"));
        let other = s.push_other(BRANCH, "y.txt");
        s.reset_remote(BRANCH, &pr.head);
        let dir = s.dir.join("run-7");
        std::fs::create_dir_all(&dir).unwrap();
        let mut order = s.gh_order(1, 7, "merge", Some(pr.clone()), &[&pr.head, &other]);
        order.dir = Some(dir.clone());
        let github = order.workspace.as_mut().unwrap().github.as_mut().unwrap();
        github.no_checks_ms = Some(LIMIT.unsigned_abs());
        let one = serde_json::json!([row("一")]);
        s.hub_set(|st| {
            st.faults.policy = 9_999;
            st.faults.rows.insert(pr.head.clone(), one.clone());
            st.faults.rows.insert(other.clone(), one);
        });
        let mut changed = None;
        let o = act_with(&order, &mut |m| {
            if m != "github:again" {
                return Ok(());
            }
            assert!(!dir.join(RETRY_FILE).exists(), "等的時候不算回錯");
            if changed.is_none() {
                // 等過一半才換。程式停在這裡等，不會先到時限；自己等一半的話，電腦忙時一輪慢一點就先停了。
                std::thread::sleep(std::time::Duration::from_millis(LIMIT.unsigned_abs() / 2));
                if new_version {
                    s.reset_remote(BRANCH, &other);
                } else {
                    let two = serde_json::json!([row("一"), row("二")]);
                    s.hub_set(|st| {
                        st.faults.rows.insert(pr.head.clone(), two);
                    });
                }
                changed = Some(now_ms());
            }
            Ok(())
        });
        let why = broken(o.unwrap());
        let waited = now_ms() - changed.expect("一輪都沒等就停了");
        assert!(why.contains("可能有一關必過的檢查沒出現"), "{why}");
        assert!(waited >= LIMIT, "變了之後只等了 {waited} 毫秒");
        assert_eq!(merged(&s), 0);

        // 晚出現的那關過了、准了：自己合。時限放寬：電腦忙時光是被拒三次就可能超過上面那個。
        s.hub_set(|st| st.faults.policy = 3);
        let github = order.workspace.as_mut().unwrap().github.as_mut().unwrap();
        github.no_checks_ms = Some(60_000);
        let (o, _) = act(&order);
        assert_passed(o);
        assert_eq!(merged(&s), 1);
    }
}

/// 主分支在 GitHub 上不見：那句話裡也有「工作分支不見」的字，要說是主分支；連續兩次就停，不試到時限。
/// 工作分支不見照舊再試（剛推完偶爾查不到）。
#[test]
fn a_missing_main_branch_is_not_blamed_on_the_work_branch() {
    let (s, pr) = opened("ghr-no-main");
    let raw = "pull request create failed: GraphQL: Head sha can't be blank, Base sha can't be blank, No commits between main and foreman/1217-1, Base ref must be a branch (createPullRequest)";
    say(&s, &[raw; 999]);
    let (o, again) = act(&wait_ci(&s, &pr));
    says(&broken(o), "找不到登記的主分支", raw);
    assert_eq!(again, 1);
    // 抓主分支時是 git 印的這句；真的刪掉假遠端的主分支，`git` 自己要先試快一分鐘，這裡只看怎麼分。
    let kind = sort("git fetch：fatal: couldn't find remote ref refs/heads/main");
    assert!(
        matches!(kind, Kind::Refused(why) if why.contains("找不到登記的主分支")),
        "{kind:?}"
    );
    assert!(matches!(sort("Head sha can't be blank"), Kind::Soon(_)));
}
