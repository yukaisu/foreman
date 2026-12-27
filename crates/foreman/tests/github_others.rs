//! PR 裡不是控制程式推的提交：等檢查與合併那兩格認得出來、交回清單；按了〔合併〕之後、真的合之前逐個查金鑰、
//! 再看一次自動檢查，有一樣沒過或沒查完就停下，原因不寫金鑰內容。
//! 會收的表（派工單的 `take_in`，`taking_` 開頭的幾支）：等檢查那格先收進來、交回重審；收不進來的有哪幾種、停在哪、講什麼；
//! 沒審過的合併那格不合；推分支那格碰到別人推的怎麼辦。
//! 直接叫那兩格（`engine/program/github/`），用本機的假遠端、假 GitHub（`github/fake.rs`）、假 gitleaks（`fake_gitleaks`）。
//!
//! 保護不到：巡查怎麼把清單帶進派工單、拿掉提交後走回合併卡、衝突解完清單還在（`github_flow.rs`）；真的 gitleaks 認得哪些
//! （`outbound_real_gitleaks.rs`）；畫面（`scripts/web-check.mjs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;
mod workspace_common;

use foreman::engine::program::message::{OrderScript, PrSaid, ProgramOrder, ProgramOutcome};
use foreman::engine::program::run_checks;
use foreman::engine::program::workspace::rerun_mark;
use foreman::github::fake::{self, Ci as FakeCi};
use foreman::store::OtherCommit;
use foreman::worker::collect::{Collector, GitChanged};
use foreman::worker::message::CollectKind;
use foreman::workspace::{REF_COLLECTED, REF_HANDING, read_ref};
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

/// 專案最上層有檔名叫 `HEAD`：git 分不出要的是版本還是檔，沒講清楚就每次都回錯，等到逾時。
#[test]
fn a_file_called_head_does_not_stop_the_wait() {
    let s = site("oth-head-file");
    s.on_main("head", &[("HEAD", Some(b"x\n"))]);
    s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let pr = kept(&pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[]))));
    assert!(s.control(1).join("HEAD").is_file(), "現場沒做出來");
    let one = s.push_other(BRANCH, "a.txt");
    assert_eq!(titles(&wait_ci(&s, &pr)), [(one, "別人推的".into())]);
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
        seen: false,
        files: Vec::new(),
        cut: false,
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

/// 會收的表那樣叫一格；`small` 是小修（不准改 `.github/` 與檢查腳本）。合併那格的同意清單就是 PR 那一版。
fn taking_order(s: &Site, action: &str, pr: &PrSaid, small: bool) -> ProgramOrder {
    let mut o = s.gh_order(1, 8, action, Some(pr.clone()), &[&pr.head]);
    let ws = o.workspace.as_mut().unwrap();
    (ws.take_in, ws.no_judging) = (true, small);
    o
}

fn taking(s: &Site, action: &str, pr: &PrSaid, small: bool) -> ProgramOutcome {
    s.gh_act(&taking_order(s, action, pr, small))
}

/// 等檢查那格收進來了：回交回的原因與 PR。
fn taken(o: ProgramOutcome) -> (String, PrSaid) {
    match o {
        ProgramOutcome::Failed {
            reason,
            pr: Some(pr),
        } => (reason, kept(&pr)),
        other => panic!("該收進來、交回重審：{other:?}"),
    }
}

/// 照順序做、最多 30 輪（一直等的話這裡會紅）；`each` 收到第幾輪。
fn rounds(o: &ProgramOrder, mut each: impl FnMut(u32)) -> (u32, ProgramOutcome) {
    let mut n = 0;
    let end = act_with(o, &mut |m| {
        if m == "wait-ci:viewed" {
            n += 1;
            each(n);
        }
        if n < 30 {
            Ok(())
        } else {
            Err("30 輪還在等".into())
        }
    });
    (n, end.unwrap())
}

fn set_ci(s: &Site, at: &str, ci: FakeCi) {
    s.hub_set(|st| {
        st.faults.ci.insert(at.to_string(), ci);
    });
}

/// 你自己到 GitHub 上按合併。
fn merge_by_hand(s: &Site, pr: &PrSaid) {
    let n = pr.number.to_string();
    let args = ["pr", "merge", &n, "--squash"];
    let out = fake::run(&s.hub(), &s.remote, "fake/demo", &args, "");
    assert_eq!(out.code, 0, "{}", out.stderr);
}

/// 收進來、取回過，等檢查才算審過；沒取回過的不合：就算你同意的就是那一版，也退回去收。
#[test]
fn taking_in_counts_as_reviewed_only_after_it_was_collected() {
    let (s, pr) = opened("oth-take");
    let x = s.push_other(BRANCH, "x.txt");
    let there = PrSaid {
        head: x.clone(),
        ..pr.clone()
    };
    let (reason, back) = taken(taking(&s, "merge", &there, false));
    assert!(reason.contains("1 個別人推的提交還沒審過"), "{reason}");
    assert_eq!((back.state.as_str(), merges(&s)), ("checking", 0));
    let (_, pr) = taken(taking(&s, "wait-ci", &back, false));
    assert_eq!(pr.head, x);
    let mut c = s.order(1, 9, "collect-changes");
    let note = |name| read_ref(&s.control(1), name).unwrap();
    // 不會收的表取回過不算審過，不記；交回去的記號不分表都收掉。
    assert_passed(s.gh_act(&c));
    assert_eq!((note(REF_COLLECTED), note(REF_HANDING)), (None, None));
    c.workspace.as_mut().unwrap().take_in = true;
    assert_passed(s.gh_act(&c));
    assert_eq!(note(REF_COLLECTED), Some(x));
    let pr = kept(&pr_of(&taking(&s, "wait-ci", &pr, false)));
    assert!(pr.latest && pr.others.as_ref().unwrap()[0].seen);
    // 換到不會收的表：就算記號還在，也不當審過。
    s.push_other(BRANCH, "y.txt");
    let old = taken(merge(&s, &pr)).1.others.unwrap();
    assert!(old.len() == 2 && old.iter().all(|c| !c.seen), "{old:?}");
    s.reset_remote(BRANCH, &pr.head);
    assert_eq!(pr_of(&taking(&s, "merge", &pr, false)).state, "merged");
}

/// 收不進來的四種：檢查綠了照走到合併、那格停下；好幾輪之後才紅的停在等檢查，還講得出是哪一種。金鑰整段只查一次、不印出來。
#[test]
fn taking_in_is_refused_and_both_steps_say_why() {
    let key = format!("k = \"{}\"\n", decoy());
    for (tag, file, text, tool, small, want) in [
        ("key", "k.toml", key.as_str(), true, false, "查到金鑰"),
        ("tool", "a.txt", "x\n", false, false, "沒做完"),
        ("ci", ".github/x.yml", "x\n", true, true, "小修不能改的檔"),
        ("amend", "", "", true, false, "被改寫過"),
    ] {
        let (s, pr) = opened(&format!("oth-no-{tag}"));
        let at = if file.is_empty() {
            let tmp = s.other_clone(BRANCH, "re");
            sh_git(&tmp, &["commit", "-q", "--amend", "-m", "改寫"]);
            sh_git(&tmp, &["push", "-qf", "origin", BRANCH]);
            sh_git(&tmp, &["rev-parse", "HEAD"]).trim().to_string()
        } else {
            s.push_other_with(BRANCH, file, text, "別人")
        };
        let (count, log) = (s.dir.join("counting"), s.dir.join("count.log"));
        std::fs::write(&log, "").unwrap();
        let ran = format!("#!/bin/sh\necho ran >> '{}'\n", log.display());
        write_exec(
            &count,
            &fake_gitleaks::DECOY.replacen("#!/bin/sh\n", &ran, 1),
        );
        let outbound = tool.then(|| fake_gitleaks::spec(&count));
        set_ci(&s, &at, FakeCi::Running);
        let mut o = taking_order(&s, "wait-ci", &pr, small);
        o.outbound = outbound.clone();
        let (n, end) = rounds(&o, |n| {
            if n == 4 {
                set_ci(&s, &at, FakeCi::Red);
            }
        });
        let why = stopped(&s, end);
        assert!(
            n >= 4 && why.contains(want) && why.contains("先不要合"),
            "{tag}：{why}"
        );
        assert!(std::fs::read_to_string(&log).unwrap().lines().count() <= 1);
        // 綠了：等檢查過、還是沒審過，合併停下講同一種；自己看過合掉就記成已合併。
        set_ci(&s, &at, FakeCi::Green);
        let green = kept(&pr_of(&s.gh_act(&o)));
        assert!(!green.others.as_ref().unwrap()[0].seen, "{tag}");
        assert_eq!(
            (green.state.as_str(), green.head == at),
            ("mergeable", true)
        );
        let mut m = taking_order(&s, "merge", &green, small);
        m.outbound = outbound;
        let why = stopped(&s, s.gh_act(&m));
        assert!(
            why.contains(want) && why.contains("到 GitHub 上"),
            "{tag}：{why}"
        );
        merge_by_hand(&s, &green);
        assert_eq!(pr_of(&s.gh_act(&m)).state, "merged");
    }
}

/// 等的途中換成另一版：收不進來的原因跟著換，不留上一版的。
#[test]
fn taking_in_says_why_for_the_version_it_is_waiting_on() {
    let (s, pr) = opened("oth-swap");
    let x = s.push_other_with(BRANCH, "k.toml", &format!("{}\n", decoy()), "金鑰");
    set_ci(&s, &x, FakeCi::Running);
    s.hub_set(|st| st.faults.ci_default = FakeCi::Red);
    let (_, end) = rounds(&taking_order(&s, "wait-ci", &pr, true), |n| {
        if n == 3 {
            s.reset_remote(BRANCH, &pr.head);
            s.push_other(BRANCH, ".github/x.yml");
        }
    });
    let why = broken(end);
    assert!(
        why.contains("小修不能改的檔") && !why.contains("金鑰"),
        "{why}"
    );
}

/// GitHub 還回舊的那一版、遠端分支已經更新：先等它追上再收，一次收齊。
#[test]
fn taking_in_waits_for_github_to_catch_up() {
    let (s, pr) = opened("oth-behind");
    let x = s.push_other(BRANCH, "x.txt");
    let there = PrSaid {
        head: x.clone(),
        ..pr.clone()
    };
    set_ci(&s, &x, FakeCi::Running);
    let mut y = String::new();
    // 查完 PR 是 x 之後別人又推了 y。
    let end = act_with(&taking_order(&s, "wait-ci", &there, false), &mut |m| {
        if m == "wait-ci:viewed" && y.is_empty() {
            y = s.push_other(BRANCH, "y.txt");
            sh_git(&s.control(1), &["fetch", "-q", "origin", BRANCH]);
        }
        Ok(())
    });
    let (_, got) = taken(end.unwrap());
    assert_eq!((got.head.as_str(), titles(&got).len()), (y.as_str(), 2));
}

/// 解衝突也一樣先等 GitHub 追上：舊的那版收不進來、遠端已經改回去了，不當場停下。
#[test]
fn taking_in_a_conflict_waits_for_github_to_catch_up() {
    let (s, pr) = opened("oth-behind-con");
    s.push_other(BRANCH, ".github/x.yml");
    s.on_main("m", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
    let mut fixed = false;
    let end = act_with(&taking_order(&s, "wait-ci", &pr, true), &mut |m| {
        if m == "wait-ci:viewed" && !fixed {
            fixed = true;
            let tmp = s.other_clone(BRANCH, "fix");
            std::fs::remove_dir_all(tmp.join(".github")).unwrap();
            s.push_from(&tmp, BRANCH, "改回去");
            sh_git(&s.control(1), &["fetch", "-q", "origin", BRANCH]);
        }
        Ok(())
    });
    assert!(
        matches!(end, Ok(ProgramOutcome::Conflict { .. })),
        "{end:?}"
    );
}

/// 自己併好主分支、還沒推就被砍，主分支又動成衝突：那個是自己併的、丟得掉，照舊交給 AI 解，不說成 PR 被退回舊版。
#[test]
fn taking_in_a_conflict_still_works_after_our_own_unpushed_merge() {
    let (s, pr) = opened("oth-own-merge");
    s.on_main("one", &[("one.txt", Some(b"1\n"))]);
    let cut = act_with(&taking_order(&s, "merge", &pr, true), &mut |m| match m {
        "merge:advanced" => Err("砍".into()),
        _ => Ok(()),
    });
    assert!(cut.is_err(), "{cut:?}");
    let ours = sh_git(&s.control(1), &["rev-parse", "HEAD"]);
    assert_ne!(ours.trim(), pr.head, "自己併的還沒推");
    s.on_main("two", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
    let end = taking(&s, "wait-ci", &pr, true);
    assert!(matches!(end, ProgramOutcome::Conflict { .. }), "{end:?}");
}

/// 收進來之後 AI 接著改：開始前會把 AI 的資料夾還原成上次同步的樣子，那個樣子要有別人那段，不然下一次取回就把它默默倒退。
#[test]
fn what_was_taken_in_is_still_there_when_the_ai_goes_on() {
    let (s, pr) = opened("oth-ai-has-it");
    s.push_other(BRANCH, "x.txt");
    taken(taking(&s, "wait-ci", &pr, false));
    let mut o = worker_common::order("接著改", Vec::new());
    o.job = 1;
    o.ai.cwd = Some(s.ai(1));
    o.collect = CollectKind::Git;
    o.control = Some(s.control(1));
    o.restore = true;
    let runs = s.dir.join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    GitChanged.before(&o, &runs).unwrap();
    assert!(s.ai(1).join("x.txt").exists(), "AI 的資料夾要有別人那段");
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
    assert_passed(s.gh_act(&s.order(1, 9, "collect-changes")));
    let files = sh_git(&s.control(1), &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(files.lines().any(|f| f == "x.txt"), "{files}");
}

/// 記號被動過、來不及寫回（跑測試途中被強制停掉）：還沒收進來的提交照樣算沒審過，收進來重審。
#[test]
fn taking_in_does_not_trust_a_moved_mark_for_what_was_never_taken() {
    let (s, pr) = opened("oth-moved-mark");
    let x = s.push_other(BRANCH, "x.txt");
    set_ci(&s, &x, FakeCi::Green);
    sh_git(&s.control(1), &["fetch", "-q", "origin", BRANCH]);
    sh_git(&s.control(1), &["update-ref", "refs/foreman/collected", &x]);
    let (reason, pr) = taken(taking(&s, "wait-ci", &pr, false));
    assert!(reason.contains("x.txt"), "{reason}");
    assert_eq!(pr.others.unwrap().len(), 1);
}

/// 專案的測試把工作分支連同全部記號移到別人剛推、帶金鑰的提交上，檢查途中被強制停掉：重跑之後 AI 這一輪的提交還在，
/// 別人那個照樣算沒審過，推分支、等檢查、合併一路都不當成自己的，沒有合。AI 這一輪推過了沒，各走一次。
#[test]
fn a_kill_that_left_someone_elses_commit_as_ours_never_merges_it() {
    for pushed in [true, false] {
        let (s, mut pr) = opened(&format!("oth-killed-{pushed}"));
        if !pushed {
            std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
            assert_passed(s.act(1, 5, "collect-changes"));
        }
        let c = s.control(1);
        let mine = sh_git(&c, &["rev-parse", "HEAD"]).trim().to_string();
        let files = s.branch_files(1);
        let x = s.push_other_with(BRANCH, "k.txt", &format!("k = \"{}\"\n", decoy()), "別人的");
        set_ci(&s, &x, FakeCi::Green);

        rerun_mark::write(&c, Some("main")).unwrap();
        sh_git(&c, &["fetch", "-q", "origin", BRANCH]);
        sh_git(&c, &["reset", "-q", "--hard", &x]);
        let marks = ["for-each-ref", "--format=%(refname)", "refs/foreman/"];
        for name in sh_git(&c, &marks).lines() {
            sh_git(&c, &["update-ref", name, &x]);
        }

        let mut o = s.order(1, 6, "run-checks");
        o.script = Some(OrderScript {
            path: "checks/run.sh".to_string(),
            text: "#!/bin/sh\necho '{\"format\":1,\"total\":1,\"red\":[],\"skipped\":[]}' > \"$FOREMAN_REPORT\"\n"
                .to_string(),
        });
        let dir = s.dir.join("runs");
        std::fs::create_dir_all(&dir).unwrap();
        o.dir = Some(dir);
        // 「上次取回到哪」也被移走，分不出是不是自己做的：停下，照貼第二行就回到 AI 這一輪。
        let why = broken(run_checks::run(&o, &mut |_| Ok(())).unwrap().outcome);
        let paste = why.lines().find(|l| l.starts_with("git -C ")).unwrap();
        let did = std::process::Command::new("bash")
            .args(["-c", paste])
            .status();
        assert!(did.unwrap().success(), "{paste}");
        let done = run_checks::run(&o, &mut |_| Ok(())).unwrap();
        assert_passed(done.outcome);
        assert_eq!(done.checks.unwrap().head, mine, "測的是 AI 這一輪那個");
        assert_eq!(sh_git(&c, &["rev-parse", "HEAD"]).trim(), mine);
        assert_eq!(s.branch_files(1), files);

        let push = taking(&s, "push-branch", &pr, false);
        if pushed {
            assert_passed(push);
        } else {
            broken(push);
        }
        assert_eq!(s.remote_branch(BRANCH).as_deref(), Some(&x[..]));
        pr = kept(&pr_of(&taking(&s, "wait-ci", &pr, false)));
        let others = pr.others.clone().unwrap();
        assert!(!pr.latest && others.len() == 1, "{pr:?}");
        assert!(others[0].sha == x && !others[0].seen, "{others:?}");
        stopped(&s, taking(&s, "merge", &pr, false));
        assert_ne!(s.remote_branch("main"), Some(x));
    }
}

/// 每個提交都列得完、加起來超過 20 個檔：一樣說還有沒列出的。
#[test]
fn taking_in_two_commits_that_add_up_says_the_list_is_cut() {
    let (s, pr) = opened("oth-add-up");
    let tmp = s.other_clone(BRANCH, "add-up");
    for part in ["a", "b"] {
        for i in 0..15 {
            std::fs::write(tmp.join(format!("{part}{i:02}")), "x\n").unwrap();
        }
        s.push_from(&tmp, BRANCH, part);
    }
    let (reason, pr) = taken(taking(&s, "wait-ci", &pr, false));
    assert!(pr.others.unwrap().iter().all(|c| !c.cut));
    assert!(reason.contains("、b04，還有沒列出的。"), "{reason}");
}

/// 等檢查時跟主分支衝突、金鑰沒查完：不交給 AI 解，停下的字兩條路都寫（有的提交怎麼修都查不完）。
#[test]
fn taking_in_a_conflict_with_keys_unchecked_says_both_ways() {
    let (s, pr) = opened("oth-key-con");
    s.push_other(BRANCH, "x.txt");
    s.on_main("m", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
    let mut o = taking_order(&s, "wait-ci", &pr, true);
    o.outbound = None;
    let why = stopped(&s, s.gh_act(&o));
    for want in ["沒做完", "從 PR 拿掉再按〔放行重跑〕", "先不要合"] {
        assert!(why.contains(want), "少了「{want}」：{why}");
    }
}

/// 收進來、取回過，等檢查時才從 PR 拿掉：改等拿掉後的那一版，不會一直等；它不是最新，〔做到好〕靠這個停下。
/// GitHub 只是慢（遠端已經是新的、舊的那版又是紅的）不算被拿掉，照舊等到新版。
#[test]
fn taking_in_follows_what_was_taken_out_but_not_a_slow_github() {
    let (s, pr) = opened("oth-out");
    s.push_other(BRANCH, "x.txt");
    let (_, theirs) = taken(taking(&s, "wait-ci", &pr, false));
    let mut c = s.order(1, 9, "collect-changes");
    c.workspace.as_mut().unwrap().take_in = true;
    assert_passed(s.gh_act(&c));
    s.reset_remote(BRANCH, &pr.head);
    let (_, end) = rounds(&taking_order(&s, "wait-ci", &theirs, false), |_| {});
    let got = pr_of(&end);
    assert_eq!((got.head.as_str(), got.latest), (pr.head.as_str(), false));

    let (s, pr) = opened("oth-lag");
    let first = pr.head.clone();
    set_ci(&s, &first, FakeCi::Red);
    drop(taking(&s, "wait-ci", &pr, false));
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
    assert_passed(s.gh_act(&s.order(1, 9, "collect-changes")));
    assert_passed(taking(&s, "push-branch", &pr, false));
    let second = s.remote_branch(BRANCH).unwrap();
    s.hub_set(|st| st.faults.lag = 3);
    let now = PrSaid {
        head: second.clone(),
        ..pr
    };
    let (n, end) = rounds(&taking_order(&s, "wait-ci", &now, false), |_| {});
    let got = pr_of(&end);
    assert_eq!((n, got.head, got.latest), (4, second, true));
}

/// 推分支：遠端多了別人推的，這一輪 AI 沒改就算過、不推（等檢查那格會收）；AI 也改了就是分岔，停下、不蓋掉。
#[test]
fn taking_in_leaves_a_newer_branch_alone_and_stops_when_it_split() {
    let (s, pr) = opened("oth-push");
    let x = s.push_other(BRANCH, "x.txt");
    assert_passed(taking(&s, "push-branch", &pr, false));
    assert_eq!(s.remote_branch(BRANCH), Some(x.clone()));
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
    assert_passed(s.gh_act(&s.order(1, 9, "collect-changes")));
    let why = broken(taking(&s, "push-branch", &pr, false));
    assert!(why.contains("分岔") && why.contains("另開一件"), "{why}");
    assert_eq!(s.remote_branch(BRANCH), Some(x));
}

/// 不會收的表：合併那格自己併主分支（沒衝突）也會帶進別人的提交；推完之後才從 PR 拿掉的，推分支一樣停。
#[test]
fn what_a_clean_merge_of_main_brought_in_is_not_pushed_back_once_taken_out() {
    let (s, pr) = opened("oth-clean");
    let x = s.push_other(BRANCH, "x.txt");
    let theirs = PrSaid {
        head: x.clone(),
        ..pr.clone()
    };
    s.on_main("m", &[("m.txt", Some(b"m\n"))]);
    let o = s.gh_order(1, 8, "merge", Some(theirs), &[&x]);
    let end = act_with(&o, &mut |m| match m {
        "merge:pushed" => Err("停在推完".into()),
        _ => Ok(()),
    });
    assert!(end.is_err(), "要真的併過、推過：{end:?}");
    s.reset_remote(BRANCH, &pr.head);
    let why = broken(s.gh_act(&s.gh_order(1, 9, "push-branch", Some(pr.clone()), &[])));
    assert!(why.contains("從 PR 拿掉了"), "{why}");
    assert_eq!(s.remote_branch(BRANCH), Some(pr.head));
}

/// 不會收的表解衝突：控制程式那份對齊之後、AI 那份還沒換好檔就停下，AI 照樣解得完；之後才拿掉的，推分支一樣停。
#[test]
fn what_a_half_done_conflict_brought_in_is_not_pushed_back_once_taken_out() {
    for action in ["wait-ci", "merge"] {
        let (s, pr) = opened(&format!("oth-half-{action}"));
        let x = s.push_other(BRANCH, "x.txt");
        // 等檢查那格這時才看到別人推的；合併那格是你同意過含它的那一版。
        let head = if action == "merge" { &x } else { &pr.head };
        let theirs = PrSaid {
            head: head.clone(),
            ..pr.clone()
        };
        s.on_main("m", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
        let o = s.gh_order(1, 8, action, Some(theirs), &[&x]);
        let end = act_with(&o, &mut |m| match m {
            "merge:placing" => Err("換檔做不成".into()),
            _ => Ok(()),
        });
        assert_eq!(end.unwrap_err(), "換檔做不成", "{action}");
        std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 10; }\n").unwrap();
        std::fs::write(s.ai(1).join("x.txt"), "別人加的\n").unwrap();
        assert_passed(s.act(1, 9, "collect-changes"));
        s.reset_remote(BRANCH, &pr.head);
        let why = broken(s.gh_act(&s.gh_order(1, 10, "push-branch", Some(pr.clone()), &[])));
        assert!(why.contains("從 PR 拿掉了"), "{action}：{why}");
        assert_eq!(s.remote_branch(BRANCH), Some(pr.head));
    }
}

/// 每個提交改到哪些檔：改名兩邊都列、最多 20 個、合併提交是空的、檔名的換行不會多出一行；換版前列進清單、沒有檔名的補算。
#[test]
fn taking_in_lists_the_files_of_each_commit() {
    let (s, pr) = opened("oth-files");
    s.on_main("m", &[("m.txt", Some(b"m\n"))]);
    let tmp = s.other_clone(BRANCH, "f");
    let first = {
        std::fs::rename(tmp.join("run.sh"), tmp.join("新 的.sh")).unwrap();
        std::fs::write(tmp.join("a\nb.txt"), "x\n").unwrap();
        s.push_from(&tmp, BRANCH, "改名")
    };
    sh_git(&tmp, &["merge", "-q", "--no-edit", "origin/main"]);
    for i in 0..25 {
        std::fs::write(tmp.join(format!("f{i:02}")), "x\n").unwrap();
    }
    s.push_from(&tmp, BRANCH, "很多");
    let mut old = pr.clone();
    old.others = Some(vec![OtherCommit {
        sha: first,
        title: "改名".into(),
        seen: false,
        files: Vec::new(),
        cut: false,
    }]);
    sh_git(&s.control(1), &["fetch", "-q", "origin", BRANCH]);
    let (reason, pr) = taken(taking(&s, "wait-ci", &old, false));
    let list = pr.others.unwrap();
    assert_eq!(list[0].files, ["a b.txt", "run.sh", "新 的.sh"]);
    assert_eq!((list[1].files.len(), list[2].files.len()), (0, 20));
    assert_eq!((list[0].cut, list[2].cut), (false, true));
    assert_eq!(reason.lines().count(), 1, "{reason}");
    for want in [
        "多了 3 個",
        "改到：a b.txt、run.sh、新 的.sh、f00",
        "、f16，還有沒列出的。",
        "其中 1 個是合併",
    ] {
        assert!(reason.contains(want), "少了「{want}」：{reason}");
    }
}

/// 不會收的表：別人的提交跟著併主分支進來、推上去了。回（場地、含它的那一版、沒有它的那一版）。
fn carried_in_on_an_old_table(name: &str) -> (Site, PrSaid, String) {
    let (s, pr) = opened(name);
    let x = s.push_other(BRANCH, "x.txt");
    s.on_main("m", &[("m.txt", Some(b"m\n"))]);
    let theirs = PrSaid {
        head: x.clone(),
        ..pr.clone()
    };
    let o = s.gh_order(1, 8, "merge", Some(theirs), &[&x]);
    act_with(&o, &mut |m| match m {
        "merge:pushed" => Err("停在推完".into()),
        _ => Ok(()),
    })
    .unwrap_err();
    let ours = s.remote_branch(BRANCH).unwrap();
    let first = pr.head.clone();
    (s, PrSaid { head: ours, ..pr }, first)
}

#[test]
fn an_old_table_follows_what_was_taken_out_while_waiting() {
    let (s, now, first) = carried_in_on_an_old_table("oth-old-out");
    s.reset_remote(BRANCH, &first);
    let got = wait_ci(&s, &now);
    assert_eq!((got.head.as_str(), got.latest), (first.as_str(), false));
    assert_eq!(s.remote_branch(BRANCH), Some(first.clone()), "不推回去");
    // 拿掉之後又跟主分支衝突：停下的字說得出怎麼繼續，照做會停在推分支。
    s.on_main("c", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
    let why = broken(s.gh_act(&s.gh_order(1, 10, "wait-ci", Some(now.clone()), &[])));
    assert!(
        why.contains("又被拿掉") && why.contains("按〔送回去修〕"),
        "{why}"
    );
    let why = broken(s.gh_act(&s.gh_order(1, 11, "push-branch", Some(now), &[])));
    assert!(why.contains("從 PR 拿掉了"), "{why}");
    assert_eq!(s.remote_branch(BRANCH), Some(first));
}

/// GitHub 只是慢，遠端分支已經是新的那一版：照舊等，不改等舊的。
#[test]
fn an_old_table_still_waits_for_a_slow_github() {
    let (s, now, first) = carried_in_on_an_old_table("oth-old-lag");
    set_ci(&s, &first, FakeCi::Red);
    s.hub_set(|st| st.faults.lag = 3);
    let (n, end) = rounds(&s.gh_order(1, 9, "wait-ci", Some(now.clone()), &[]), |_| {});
    let got = pr_of(&end);
    assert_eq!((n, got.head, got.latest), (4, now.head, true));
}
