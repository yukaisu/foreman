//! PR 裡不是控制程式推的提交：等檢查與合併那兩格認得出來、交回清單；按了〔合併〕之後、真的合之前逐個查金鑰、
//! 再看一次自動檢查，有一樣沒過或沒查完就停下，原因不寫金鑰內容。
//! 直接叫那兩格（`engine/program/github/`），用本機的假遠端、假 GitHub（`github/fake.rs`）、假 gitleaks（`fake_gitleaks`）。
//!
//! 保護不到：巡查怎麼把清單帶進派工單、拿掉提交後走回合併卡、衝突解完清單還在（`github_flow.rs`）；真的 gitleaks 認得哪些
//! （`outbound_real_gitleaks.rs`）；畫面（`scripts/web-check.mjs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{PrSaid, ProgramOutcome};
use foreman::github::fake::{self, Ci as FakeCi};
use foreman::store::OtherCommit;
use workspace_common::{
    Site, act_with, assert_passed, broken, failed, fake_gitleaks, now_ms, pr_of, sh_git, site,
    write_exec,
};

const BRANCH: &str = "foreman/1217-1";

/// 改一個檔、推上去、開好 PR。
fn opened(name: &str) -> (Site, PrSaid) {
    let s = site(name);
    s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let pr = pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
    (s, kept(&pr))
}

/// 資料檔收下之後派工單會帶的那一列。
fn kept(pr: &PrSaid) -> PrSaid {
    PrSaid {
        updated_at: Some(now_ms()),
        others: Some(pr.others.clone().unwrap_or_default()),
        ..pr.clone()
    }
}

fn wait_ci(s: &Site, pr: &PrSaid) -> PrSaid {
    pr_of(&s.gh_act(&s.gh_order(1, 6, "wait-ci", Some(pr.clone()), &[])))
}

/// 你同意的就是 PR 現在那一版，叫合併那格。
fn merge(s: &Site, pr: &PrSaid) -> ProgramOutcome {
    s.gh_act(&s.gh_order(1, 7, "merge", Some(pr.clone()), &[&pr.head]))
}

fn titles(pr: &PrSaid) -> Vec<(String, String)> {
    let list = pr.others.clone().expect("該交回清單");
    list.into_iter().map(|c| (c.sha, c.title)).collect()
}

fn merges(s: &Site) -> usize {
    let st = s.hub_state();
    st.calls.iter().filter(|c| c.starts_with("merged")).count()
}

/// 誘餌（假 gitleaks 認的那種）。
fn decoy() -> String {
    format!("{}abc123", fake_gitleaks::MARK)
}

/// 停下、沒合、原因不含誘餌原文；回原因。
fn stopped(s: &Site, o: ProgramOutcome) -> String {
    let why = broken(o);
    assert_eq!(merges(s), 0, "沒過就不能合：{why}");
    assert!(!why.contains(fake_gitleaks::MARK), "原因寫出了金鑰：{why}");
    why
}

/// 等檢查判綠時，PR 那一版是不是控制程式自己最後做出來的：只有一模一樣才算，〔做到好〕靠它認出分支被倒回舊版。
#[test]
fn latest_is_only_our_own_newest() {
    type Do = fn(&Site, &PrSaid) -> PrSaid;
    let cases: [(&str, bool, Do); 4] = [
        ("就是最新那一版", true, |_, pr| pr.clone()),
        ("倒回更早推的一版", false, |s, pr| {
            s.coded(1, "pub fn a() { 2; }\n");
            pr.clone()
        }),
        ("別人推在上面", false, |s, pr| {
            s.push_other(BRANCH, "other.txt");
            pr.clone()
        }),
        ("控制程式那份不在", false, |s, pr| {
            std::fs::remove_dir_all(s.control(1)).unwrap();
            pr.clone()
        }),
    ];
    for (i, (name, want, change)) in cases.into_iter().enumerate() {
        let (s, pr) = opened(&format!("oth-latest-{i}"));
        // 上一次記的不能沿用：從派工單帶進來的一律當沒有。
        let pr = PrSaid {
            latest: !want,
            ..change(&s, &pr)
        };
        let got = wait_ci(&s, &pr);
        assert_eq!(
            (got.state.as_str(), got.latest),
            ("mergeable", want),
            "{name}"
        );
    }
}

#[test]
fn a_commit_pushed_while_checks_run_is_listed_and_our_own_is_not() {
    let (s, pr) = opened("oth-list");
    let own = wait_ci(&s, &pr);
    assert_eq!(titles(&own), [], "控制程式自己推的不列");
    let one = s.push_other_with(BRANCH, "a.txt", "x\n", "補清單\n\n第二段不算標題");
    let two = s.push_other(BRANCH, "b.txt");
    let got = wait_ci(&s, &kept(&own));
    assert_eq!(
        titles(&got),
        [(one, "補清單".into()), (two.clone(), "別人推的".into())],
        "舊的在前"
    );
    assert_eq!(got.head, two);
}

/// 工作分支的起點被移到別人推的那個提交上：照樣列得出來。
#[test]
fn a_moved_base_does_not_hide_someone_elses_commit() {
    let (s, pr) = opened("oth-base");
    let own = kept(&wait_ci(&s, &pr));
    let other = s.push_other(BRANCH, "a.txt");
    wait_ci(&s, &own); // 先把別人那個提交抓下來
    sh_git(
        &s.control(1),
        &["update-ref", "refs/foreman/base", other.as_str()],
    );
    let got = titles(&wait_ci(&s, &own));
    assert_eq!(got, [(other, "別人推的".into())]);
}

/// 主分支的記號整理不了（上層被換成捷徑）：再試一樣，等檢查馬上停下，不當成 GitHub 回錯一直重試。
#[test]
fn a_main_mark_that_cannot_be_tidied_stops_the_wait_at_once() {
    let (s, pr) = opened("oth-link");
    let own = kept(&wait_ci(&s, &pr));
    s.push_other(BRANCH, "a.txt");
    s.link_mains(1);
    let why = broken(s.gh_act(&s.gh_order(1, 8, "wait-ci", Some(own), &[])));
    assert!(why.starts_with("主分支的記號整理不了"), "{why}");
}

#[test]
fn a_commit_pushed_after_you_pressed_is_listed_when_it_goes_back() {
    let (s, pr) = opened("oth-pressed");
    let pr = kept(&wait_ci(&s, &pr));
    let other = s.push_other(BRANCH, "a.txt");
    let o = merge(&s, &pr);
    assert_eq!(titles(&pr_of(&o)), [(other, "別人推的".into())]);
    assert!(failed(o).contains("在同意合併之後換了一版"));
    assert_eq!(merges(&s), 0);
}

/// 查金鑰那段時間檢查變紅、或目標被改掉：不合。拿掉 `merge.rs` 的「查了就等下一輪再判」這支會紅。
#[test]
fn what_changed_while_looking_for_keys_is_seen_before_merging() {
    type Change = fn(&mut fake::State);
    let changes: [(&str, Change, &str); 2] = [
        ("red", |st| st.faults.ci_default = FakeCi::Red, "檢查沒過"),
        (
            "base",
            |st| st.prs[0].base = "release".to_string(),
            "目標現在是 release",
        ),
    ];
    for (name, change, want) in changes {
        let (s, pr) = opened(&format!("oth-keys-{name}"));
        let other = s.push_other(BRANCH, "a.txt");
        let pr = kept(&wait_ci(&s, &pr));
        let order = s.gh_order(1, 7, "merge", Some(pr), &[&other]);
        let o = act_with(&order, &mut |m| {
            if m == "merge:keys" {
                s.hub_set(change);
            }
            Ok(())
        })
        .unwrap();
        assert!(broken(o).contains(want), "{name}");
        assert_eq!(merges(&s), 0, "{name}");
    }
}

/// 別人先把主分支併進 PR 再推：只列別人做的那兩個，主分支上別件工作的提交不列。控制程式那份的主分支是舊的，
/// 拿掉「先抓主分支」這支會紅。
#[test]
fn commits_from_main_that_someone_merged_in_are_not_listed() {
    let (s, pr) = opened("oth-main");
    let main = [
        s.on_main("one", &[("one.txt", Some(b"1\n"))]),
        s.on_main("two", &[("two.txt", Some(b"2\n"))]),
    ];
    let tmp = s.other_clone(BRANCH, "up");
    sh_git(
        &tmp,
        &["merge", "-q", "--no-ff", "-m", "併主分支", "origin/main"],
    );
    let up = sh_git(&tmp, &["rev-parse", "HEAD"]).trim().to_string();
    std::fs::write(tmp.join("c.txt"), "x\n").unwrap();
    let own = s.push_from(&tmp, BRANCH, "別人的改動");
    let got = titles(&wait_ci(&s, &pr));
    assert_eq!(
        got,
        [(up, "併主分支".into()), (own, "別人的改動".into())],
        "主分支上的是 {main:?}"
    );
}

/// 控制字元換成空白、太長的切掉：標題會進資料檔、終端機與網頁。
#[test]
fn a_title_is_cut_and_has_no_control_characters() {
    let (s, pr) = opened("oth-title");
    s.push_other_with(
        BRANCH,
        "a.txt",
        "x\n",
        &format!("紅\u{1b}[31m{}", "字".repeat(300)),
    );
    let title = titles(&wait_ci(&s, &pr))[0].1.clone();
    assert_eq!(title.chars().count(), 200);
    assert!(title.starts_with("紅 [31m字"), "{title}");
}

#[test]
fn a_key_anywhere_in_someone_elses_commit_stops_the_merge() {
    let key = decoy();
    // 在內容、先加再刪、在標題、在說明第二段、在檔名（內容也有一份）。
    let (s, pr) = opened("oth-key");
    let base = pr.head.clone();
    let text = format!("a = 1\nkey = \"{key}\"\n");
    let c = s.push_other_with(BRANCH, "model.toml", &text, "門檻改成 0.4");
    let short = &c[..7];
    let line = format!("提交 {short}「門檻改成 0.4」的 model.toml 第 2 行像金鑰（");
    let got = kept(&wait_ci(&s, &pr));
    let why = stopped(&s, merge(&s, &got));
    assert!(why.contains(&line), "{why}");
    assert!(
        why.contains(&format!(
            "要把 {} 之後別人推的 1 個全部拿掉，在專案資料夾貼：\ngit fetch origin {BRANCH} && git push --force-with-lease={BRANCH}:{c} origin {base}:refs/heads/{BRANCH}\n",
            &base[..7]
        )),
        "{why}"
    );
    // 再推一個把它刪掉：前一個還在 PR 裡，照樣停、照樣指得出是前一個。
    let gone = s.push_other_with(BRANCH, "model.toml", "a = 1\n", "拿掉金鑰");
    let got = kept(&wait_ci(&s, &got));
    let why = stopped(&s, merge(&s, &got));
    assert!(
        why.contains(&line) && !why.contains(&format!("提交 {}", &gone[..7])),
        "{why}"
    );

    // 在標題、在說明第二段。標題那個內容也有一份：內容那筆平常會附標題，這時不能附，附了就把金鑰印出來。
    for (tag, message, text, want) in [
        (
            "title",
            format!("用 {key}"),
            text.as_str(),
            "的說明第 1 行像金鑰（",
        ),
        (
            "body",
            format!("標題\n\n{key}"),
            "x\n",
            "的說明第 3 行像金鑰（",
        ),
    ] {
        s.reset_remote(BRANCH, &base);
        s.push_other_with(BRANCH, &format!("{tag}.txt"), text, &message);
        let got = kept(&wait_ci(&s, &pr));
        let why = stopped(&s, merge(&s, &got));
        assert!(why.contains(want), "{tag}：{why}");
        assert_eq!(why.contains("title.txt 第 2 行"), tag == "title", "{why}");
    }
    s.reset_remote(BRANCH, &base);
    s.push_other_with(BRANCH, &format!("{key}.txt"), &text, "加一個檔");
    let got = kept(&wait_ci(&s, &pr));
    let why = stopped(&s, merge(&s, &got));
    assert!(
        why.contains("新加或改過的第 1 個檔的檔名像金鑰（")
            && why.contains("的一個檔（檔名裡可能有同一串字，不寫）第 2 行像金鑰（"),
        "{why}"
    );
}

#[test]
fn not_finishing_the_key_check_stops_the_merge() {
    let (s, pr) = opened("oth-tool");
    s.push_other(BRANCH, "a.txt");
    let pr = kept(&wait_ci(&s, &pr));
    let mut order = s.gh_order(1, 7, "merge", Some(pr.clone()), &[&pr.head]);
    order.outbound = None;
    let why = stopped(&s, s.gh_act(&order));
    assert!(
        why.contains("查 1 個不是控制程式推的提交有沒有金鑰時沒做完")
            && why.contains("加 --gitleaks <路徑>"),
        "{why}"
    );
    for (name, body) in [
        ("sleep", fake_gitleaks::SLEEP),
        ("garbage", fake_gitleaks::GARBAGE),
        ("code1", fake_gitleaks::CODE1),
    ] {
        let tool = s.dir.join(name);
        write_exec(&tool, body);
        let mut spec = fake_gitleaks::spec(&tool);
        if name == "sleep" {
            spec.timeout_ms = Some(300);
        }
        order.outbound = Some(spec);
        let why = stopped(&s, s.gh_act(&order));
        assert!(why.contains("沒做完"), "{name}：{why}");
    }
}

/// 沒有別人推的提交時跟以前一樣，沒給查金鑰的工具也合得進去。
#[test]
fn nothing_from_others_merges_without_the_tool() {
    let (s, pr) = opened("oth-none");
    let pr = kept(&wait_ci(&s, &pr));
    let mut order = s.gh_order(1, 7, "merge", Some(pr.clone()), &[&pr.head]);
    order.outbound = None;
    assert_eq!(pr_of(&s.gh_act(&order)).state, "merged");
}

/// 一次合三條以上分支的提交，git 列不出多了什麼：當成沒查完，不當成乾淨。
#[test]
fn a_commit_with_three_parents_is_not_taken_as_clean() {
    let (s, pr) = opened("oth-octopus");
    let tmp = s.other_clone(BRANCH, "octo");
    let rev = |r: &str| sh_git(&tmp, &["rev-parse", r]).trim().to_string();
    let side = |n: &str| {
        sh_git(&tmp, &["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", n])
            .trim()
            .to_string()
    };
    let (a, b) = (side("甲"), side("乙"));
    std::fs::write(tmp.join("k.txt"), format!("{}\n", decoy())).unwrap();
    sh_git(&tmp, &["add", "-A"]);
    let tree = sh_git(&tmp, &["write-tree"]).trim().to_string();
    let head = rev("HEAD");
    let made = sh_git(
        &tmp,
        &[
            "commit-tree",
            &tree,
            "-p",
            &head,
            "-p",
            &a,
            "-p",
            &b,
            "-m",
            "三條",
        ],
    );
    let made = made.trim();
    sh_git(
        &tmp,
        &[
            "push",
            "-q",
            "origin",
            &format!("{made}:refs/heads/{BRANCH}"),
        ],
    );
    let pr = kept(&wait_ci(&s, &pr));
    assert_eq!(pr.others.as_ref().unwrap().len(), 3);
    let why = stopped(&s, merge(&s, &pr));
    assert!(why.contains("一次合了三條以上的分支"), "{why}");
}

/// 別人推的只查金鑰：說明裡有你的 email（共同作者那行）照合。
#[test]
fn an_email_in_someone_elses_message_does_not_stop_the_merge() {
    let (s, pr) = opened("oth-email");
    s.push_other_with(
        BRANCH,
        "a.txt",
        "x\n",
        "補清單\n\nCo-authored-by: me <me@example.com>",
    );
    let pr = kept(&wait_ci(&s, &pr));
    assert_eq!(pr_of(&merge(&s, &pr)).state, "merged");
}

/// 你同意的那一版裡有別人推的提交、按完檢查才變紅：停下、不退回給 AI；變綠後再按一次就合。
#[test]
fn a_red_check_on_a_version_with_someone_elses_commit_stops_until_it_is_green() {
    let (s, pr) = opened("oth-red");
    let other = s.push_other(BRANCH, "a.txt");
    let pr = kept(&wait_ci(&s, &pr));
    s.hub_set(|st| {
        st.faults.ci.insert(other.clone(), FakeCi::Red);
    });
    let why = stopped(&s, merge(&s, &pr));
    assert!(
        why.contains(&format!(
            "現在這一版（{}）的自動檢查沒過：test。裡面有 1 個提交不是控制程式推的",
            &other[..7]
        )),
        "{why}"
    );
    for (ci, word) in [
        (FakeCi::Skipped, "檢查全部跳過"),
        (FakeCi::None, "一個檢查都沒有"),
    ] {
        s.hub_set(|st| {
            st.faults.ci.insert(other.clone(), ci);
        });
        let why = stopped(&s, merge(&s, &pr));
        assert!(why.contains("現在這一版") && why.contains(word), "{why}");
    }
    s.hub_set(|st| {
        st.faults.ci.insert(other, FakeCi::Green);
    });
    assert_eq!(pr_of(&merge(&s, &pr)).state, "merged");
}

/// 等檢查記的是別人那一版：分支改回控制程式推的、或改寫成別的，都跟著換，不等到時限、不停下。
#[test]
fn waiting_on_someone_elses_version_follows_whatever_the_branch_becomes() {
    let (s, pr) = opened("oth-follow");
    let ours = pr.head.clone();
    s.push_other(BRANCH, "a.txt");
    let theirs = kept(&wait_ci(&s, &pr));
    s.reset_remote(BRANCH, &ours);
    let back = wait_ci(&s, &theirs);
    assert_eq!((back.head.as_str(), titles(&back)), (ours.as_str(), vec![]));
    let rewritten = s.push_other(BRANCH, "b.txt");
    let got = wait_ci(&s, &theirs);
    assert_eq!(got.head, rewritten);
    assert_eq!(titles(&got), [(rewritten, "別人推的".into())]);
}

/// 等檢查跑完的每一輪不重查同一個提交：假工具每跑一次寫一行，查好幾輪還是一行。
#[test]
fn waiting_for_checks_does_not_scan_the_same_commit_every_round() {
    let (s, pr) = opened("oth-once");
    let other = s.push_other(BRANCH, "a.txt");
    let pr = kept(&wait_ci(&s, &pr));
    s.hub_set(|st| {
        st.faults.ci.insert(other, FakeCi::Running);
    });
    let (tool, log) = (s.dir.join("counting"), s.dir.join("count.log"));
    let body = fake_gitleaks::DECOY.replacen(
        "#!/bin/sh\n",
        &format!("#!/bin/sh\necho ran >> '{}'\n", log.display()),
        1,
    );
    write_exec(&tool, &body);
    let mut order = s.gh_order(1, 7, "merge", Some(pr.clone()), &[&pr.head]);
    order.outbound = Some(fake_gitleaks::spec(&tool));
    // 數到第 4 輪就停，不靠時間：機器忙時一輪可能要好幾百毫秒。
    let mut rounds = 0;
    let o = workspace_common::act_with(&order, &mut |m| {
        rounds += usize::from(m == "merge:viewed");
        if rounds == 4 {
            Err("夠了".to_string())
        } else {
            Ok(())
        }
    });
    assert_eq!(o.unwrap_err(), "夠了");
    let ran = std::fs::read_to_string(&log).unwrap();
    assert_eq!(ran.lines().count(), 1, "查了 {rounds} 輪");
}

/// 查錯（其實不是金鑰）的出路：你到 GitHub 上自己合，再按〔放行重跑〕，照實記成已合併。
#[test]
fn merging_it_yourself_on_github_is_recorded_as_merged() {
    let (s, pr) = opened("oth-self");
    s.push_other_with(BRANCH, "a.txt", &format!("{}\n", decoy()), "範例設定");
    let pr = kept(&wait_ci(&s, &pr));
    stopped(&s, merge(&s, &pr));
    let n = pr.number.to_string();
    let out = fake::run(
        &s.hub(),
        &s.remote,
        "fake/demo",
        &["pr", "merge", &n, "--squash"],
        "",
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(pr_of(&merge(&s, &pr)).state, "merged");
    assert_eq!(merges(&s), 1);
}

/// 清單記著的提交從 PR 拿掉就不見；控制程式那份裡沒有的（換過機器、清過）也當不在。
#[test]
fn a_commit_taken_out_of_the_pr_leaves_the_list() {
    let (s, pr) = opened("oth-gone");
    let mut old = kept(&pr);
    old.others = Some(vec![OtherCommit {
        sha: "0123456789012345678901234567890123456789".into(),
        title: "早就不在".into(),
    }]);
    assert_eq!(titles(&wait_ci(&s, &old)), []);
}

/// 查金鑰的工具只認得出內容那一處（標題、檔名裡同一串值沒認出來）：原因照樣不能印出那串值，短的、黏著別的字的、
/// 寫在變數名下一行的、內容是編碼過的都一樣；跟那串值無關的標題與檔名照寫。檔名裡的換行也不能多出一行。
#[test]
fn the_reason_never_prints_the_value_the_tool_only_saw_in_the_content() {
    let (s, pr) = opened("oth-echo");
    let base = pr.head.clone();
    let long = "86c7bd19e0f2a4";
    let short = "a!b9";
    // (檔名, 標題, 內容, 工具回的那串值, 該看到標題, 該看到檔名)；內容的第 1 行永遠是變數名那行。
    let same = format!("token = \"{long}\"\n");
    let next = format!("token:\n  {long}\n");
    let url = format!("token = {short}\n");
    let account = format!("admin:{short}");
    // 編碼過的寫法；拼出來，原始碼不放一整串像金鑰的字。
    let blob = "Zm9yZW1h".repeat(3);
    let coded = format!("token = {blob}\n");
    let cases = [
        (
            "api.yml".to_string(),
            "add api token".to_string(),
            &same,
            long,
            true,
            true,
        ),
        (
            "c.yml".into(),
            format!("換金鑰 {long}"),
            &same,
            long,
            false,
            true,
        ),
        (
            "c.yml".into(),
            format!("換成「{}」", &long[..10]),
            &next,
            long,
            false,
            true,
        ),
        (
            format!("{long}.yml"),
            "加設定".into(),
            &next,
            long,
            true,
            false,
        ),
        (
            "c.yml".into(),
            format!("密碼改成 pw={short}。"),
            &url,
            short,
            false,
            true,
        ),
        (
            "c.yml".into(),
            format!("密碼 pw{short}"),
            &url,
            short,
            false,
            true,
        ),
        (
            format!("{short}.yml"),
            "加設定".into(),
            &url,
            short,
            true,
            false,
        ),
        (
            "c.yml".into(),
            format!("換金鑰 {long}"),
            &coded,
            long,
            false,
            true,
        ),
        (
            "c.yml".into(),
            format!("換 {blob}"),
            &coded,
            long,
            false,
            true,
        ),
        // 工具把帳號一起包進那串值（連引號的在 `outbound_real_gitleaks.rs`），標題只寫密碼。
        (
            "c.yml".into(),
            format!("密碼改成 pw={short}。"),
            &url,
            &account,
            false,
            true,
        ),
        ("c.yml".into(), "加設定".into(), &url, &account, true, true),
        // 工具沒給那串值：不知道有沒有，標題與檔名都不寫。
        ("c.yml".into(), "加設定".into(), &same, "", false, false),
        (
            "a\ngit fetch origin x #".into(),
            "加設定".into(),
            &same,
            long,
            true,
            true,
        ),
    ];
    for (n, (file, message, text, secret, title, name)) in cases.into_iter().enumerate() {
        // 回報 `token` 開頭那行：學真的 gitleaks 要看前後文才認得的規則。
        let tool = s.dir.join(format!("context-{n}"));
        let row = format!(
            r#"{{"RuleID":"generic-api-key","StartLine":%d,"EndLine":%d,"Secret":"{secret}"}}"#
        );
        write_exec(
            &tool,
            &format!(
                "#!/bin/sh\nat=$(grep -n '^token' | cut -d: -f1)\nprintf '[{row}]\\n' $at $((at + 1))\nexit 42\n"
            ),
        );
        s.reset_remote(BRANCH, &base);
        s.push_other_with(BRANCH, &file, text, &message);
        let got = kept(&wait_ci(&s, &pr));
        let mut order = s.gh_order(1, 7, "merge", Some(got.clone()), &[&got.head]);
        order.outbound = Some(fake_gitleaks::spec(&tool));
        let why = stopped(&s, s.gh_act(&order));
        assert!(why.contains("第 1 行像金鑰（"), "{why}");
        assert_eq!(
            why.contains(&format!("「{message}」")),
            title,
            "{message}：{why}"
        );
        assert_eq!(
            why.contains(&file.replace('\n', " ")),
            name,
            "{file:?}：{why}"
        );
        assert!(secret.is_empty() || !why.contains(secret));
        assert!(!why.contains(short), "{why}");
        assert!(!why.contains(&long[..10]), "{why}");
        let lines = why.lines().filter(|l| l.starts_with("git fetch")).count();
        assert_eq!(lines, 1, "{why}");
    }
}

/// 派工單的清單是空的（這版之前就停著的工作）、主分支往前走：併過主分支之後別人的提交就進了控制程式那份，
/// 併完那版紅了交回時、衝突交回時，清單都要還有它。
#[test]
fn the_list_survives_merging_main_in_within_one_run() {
    for (tag, file, text) in [
        ("red", "news.txt", "x\n"),
        ("conflict", "src/lib.rs", "pub fn a() { 9; }\n"),
    ] {
        let (s, pr) = opened(&format!("oth-carry-{tag}"));
        let other = s.push_other(BRANCH, "a.txt");
        let mut pr = kept(&wait_ci(&s, &pr));
        pr.others = Some(Vec::new());
        s.hub_set(|st| {
            st.faults.ci.insert(other.clone(), FakeCi::Green);
            st.faults.red_next_new = 1;
        });
        s.on_main(tag, &[(file, Some(text.as_bytes()))]);
        let said = match merge(&s, &pr) {
            ProgramOutcome::Failed { pr, .. } if tag == "red" => pr,
            ProgramOutcome::Conflict { pr, .. } if tag == "conflict" => pr,
            o => panic!("{tag}：{o:?}"),
        };
        let said = said.unwrap_or_else(|| panic!("{tag} 沒交回清單"));
        assert_eq!(titles(&said), [(other, "別人推的".into())], "{tag}");
    }
}
