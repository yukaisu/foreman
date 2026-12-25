//! 守 GitHub 上兩份自動檢查的設定：`.github/workflows/ci.yml`（小檢查，合併前）與 `full.yml`（大檢查，合進 main 之後攢一批跑）。
//! 最要防的是該跑的沒跑卻顯示綠燈：叫的不是 `scripts/checks.sh`、出錯不算、標成可以審了卻不觸發、跑完沒把結果標回去。
//! 另一件是寫得到 GitHub 的權杖：只有大檢查有、只能標提交狀態，跑測試的那一步拿不到。
//!
//! 小檢查要不要跑 Rust 測試（看 repo 是不是私人與變數 `PR_TESTS`）那段，照原文取出來跑。
//!
//! 另守 `CLAUDE.md` 教 AI 等檢查的那段指令：沒綠的不會當成綠。那段照原文取出來跑。
//!
//! 邊界：兩份設定只看字面，不解析 YAML；取出來跑的那段配假的 `scripts/checks.sh`，只記拿到的參數。等檢查那段用假的 `gh`，回 GitHub 原本格式的 JSON，再用真的 `jq` 套篩選；
//! 假的 `sleep` 不等。需要機器上有 bash 與 jq。腳本裡跑哪幾步在 `checks_script.rs`。
//! 保護不到：GitHub 真的回的格式變了、`concurrency` 在 GitHub 上實際怎麼停與排隊（要看真的那一輪）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod exec_file;
mod scratch;

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_file(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

/// `.github/workflows/` 底下那份設定，去掉整行註解。
fn workflow(name: &str) -> String {
    let text = std::fs::read_to_string(repo_file(".github/workflows").join(name)).unwrap();
    let lines = text.lines().filter(|l| !l.trim_start().starts_with('#'));
    lines.map(|l| format!("{l}\n")).collect()
}

/// 最外層 `key:` 底下那一段。
fn top<'a>(yml: &'a str, key: &str) -> &'a str {
    let from = yml.find(&format!("\n{key}:\n")).expect(key) + 1;
    let body = &yml[from..];
    let ends = body.match_indices('\n').map(|(i, _)| i + 1);
    let end = ends
        .into_iter()
        .find(|&i| body[i..].starts_with(|c: char| c.is_ascii_alphabetic()));
    &body[..end.unwrap_or(body.len())]
}

fn has(part: &str, wanted: &[&str]) {
    for w in wanted {
        assert!(part.contains(w), "少了 `{w}`：\n{part}");
    }
}

/// 每一份設定都要守的：權限只有列出來的那幾項、別人寫的步驟釘到 commit、紅的不會被當成綠的。
#[test]
fn every_workflow_has_only_the_listed_rights_and_is_pinned_and_strict() {
    let mut names: Vec<String> = std::fs::read_dir(repo_file(".github/workflows"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    // 小檢查跑的是還沒合的程式，只給讀；大檢查多一項「標提交狀態」，改不了程式碼。
    let rights: [(&str, &[&str]); 2] = [
        ("ci.yml", &["contents: read"]),
        ("full.yml", &["contents: read", "statuses: write"]),
    ];
    assert_eq!(
        names,
        rights.map(|(name, _)| name),
        "多了一份設定，這裡要一起看"
    );
    for (name, rights) in rights {
        let yml = workflow(name);
        assert_eq!(
            top(&yml, "permissions")
                .lines()
                .skip(1)
                .map(|l| l.split('#').next().unwrap().trim())
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>(),
            rights,
            "{name} 的權限"
        );
        // 只有最外層那一份：某一關自己另寫會蓋過它。
        assert_eq!(yml.matches("permissions:").count(), 1, "{name}");
        assert!(!yml.contains("continue-on-error:"), "{name}：出錯要算紅");
        let uses: Vec<&str> = yml.lines().filter(|l| l.contains(" uses:")).collect();
        assert!(!uses.is_empty(), "{name}");
        for line in uses {
            let version = line.split('@').nth(1).unwrap_or("");
            let sha = version.split(' ').next().unwrap();
            assert!(
                sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
                "{name}：第三方步驟要釘到 commit：{line}"
            );
        }
    }
}

#[test]
fn the_small_one_runs_for_every_pr_that_is_ready() {
    let yml = workflow("ci.yml");
    // 只有 PR 會觸發，目標是 main 或急修的 rc；標成可以審、之後再推，都要跑。
    assert_eq!(
        top(&yml, "on"),
        "on:\n  pull_request:\n    branches: [main, 'rc/**'] # rc/ 是急修：把修正挑進正式版那條分支的 PR\n    types: [opened, synchronize, reopened, ready_for_review]\n\n"
    );
    // 同一個 PR 一組、草稿另外一組，新的停舊的。
    has(
        top(&yml, "concurrency"),
        &[
            "  group: ci-pr-${{ github.event.pull_request.number }}-draft-${{ github.event.pull_request.draft }}\n",
            "  cancel-in-progress: true\n",
        ],
    );
    let jobs = top(&yml, "jobs");
    has(
        jobs,
        &[
            // 關名：等檢查與合併前的檢查都認它。
            "\n  test:\n",
            "\n    if: ${{ !github.event.pull_request.draft }}\n",
            // 少抓一層就沒有 main 可以比。
            "          fetch-depth: 2",
            "          bash scripts/checks.sh small --base HEAD^1 --no-browser \"${less[@]}\"\n",
            // 兩個值原樣傳進去，怎麼判斷由下一支測試照原文跑。
            "          PR_TESTS: ${{ vars.PR_TESTS }}\n",
            "          PRIVATE: ${{ github.event.repository.private }}\n",
        ],
    );
    // 只有整關那個草稿條件：步驟自己帶條件，跳過了整關照樣是綠的。
    assert_eq!(jobs.matches(" if:").count(), 1, "{jobs}");
}

/// 「小檢查」那步照原文跑：私人才不跑 Rust 測試，`PR_TESTS` 蓋得過；寫錯字、讀不到時寧可多跑。
/// 不跑時頁面上要有提示；檢查紅了這一步也要紅。
#[test]
fn a_private_repo_leaves_tests_out_unless_told_otherwise() {
    let yml = workflow("ci.yml");
    let step = between(&yml, "      - name: 小檢查\n", "");
    let run = step.split_once("        run: |\n").unwrap().1;
    let run: String = (run.lines())
        .map(|l| format!("{}\n", l.strip_prefix("          ").expect(l)))
        .collect();
    let dir = scratch::make("foreman-name", "ci-small-args");
    std::fs::create_dir(dir.join("scripts")).unwrap();
    std::fs::write(
        dir.join("scripts/checks.sh"),
        "echo \"參數：$*\"\nexit \"$CODE\"\n",
    )
    .unwrap();
    // 每列：變數的值，私人、公開、讀不到時各跑不跑測試。
    for (pr_tests, runs) in [
        ("", [false, true, true]),
        ("yes", [true, true, true]),
        ("Yes", [true, true, true]),
        ("no", [false, false, false]),
        ("NO", [false, false, false]),
        ("on", [false, true, true]),
    ] {
        for (private, runs) in ["true", "false", ""].into_iter().zip(runs) {
            for code in [0, 1] {
                // GitHub 沒寫 shell 時就是這樣叫。
                let out = Command::new("bash")
                    .args(["-e", "-c", &run])
                    .current_dir(&dir)
                    .env("PR_TESTS", pr_tests)
                    .env("PRIVATE", private)
                    .env("CODE", code.to_string())
                    .output()
                    .unwrap();
                let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
                let at = format!("PR_TESTS={pr_tests} PRIVATE={private}：{said}");
                let less = if runs { "" } else { " --no-tests" };
                let want = format!("參數：small --base HEAD^1 --no-browser{less}");
                assert_eq!(said.lines().last(), Some(want.as_str()), "{at}");
                assert_eq!(
                    said.contains("::notice::這一輪沒跑 Rust 測試"),
                    !runs,
                    "{at}"
                );
                assert_eq!(out.status.code(), Some(code), "{at}");
            }
        }
    }
}

/// `jobs` 底下、從 `from` 這一行到 `to` 之前（`to` 是空的就到最後）。
fn between<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    let start = text.find(from).expect(from);
    let rest = &text[start..];
    if to.is_empty() {
        return rest;
    }
    &rest[..rest.find(to).expect(to)]
}

/// 定時或手動才跑，正在跑的不會被停；要不要跑先判斷，判斷壞了照跑；不管怎麼結束都把結果標回去。
#[test]
fn the_full_one_runs_in_batches_and_always_marks_the_commit() {
    let yml = workflow("full.yml");
    assert_eq!(
        top(&yml, "on"),
        "on:\n  schedule:\n    - cron: '17 */4 * * *'\n  workflow_dispatch:\n\n"
    );
    has(
        top(&yml, "concurrency"),
        &[
            "  group: full-${{ github.ref_name }}\n",
            "  cancel-in-progress: false\n",
        ],
    );
    let jobs = top(&yml, "jobs");
    has(
        between(jobs, "\n  due:\n", "\n  full:\n"),
        &[
            // 定時的看開關；手動叫的不看，換正式版前要在這裡補跑。
            "    if: ${{ github.event_name != 'schedule' || vars.BATCH_WHERE != 'local' }}\n",
            "      run: ${{ steps.due.outputs.run }}\n",
            // 只抓最近一筆的話，急修的 rc 每一次都查不出來、一輪都跑不成。
            "          fetch-depth: 0",
            "      - id: due\n",
            "        run: node scripts/batch.mjs due \"$GITHUB_EVENT_NAME\" >> \"$GITHUB_OUTPUT\"",
        ],
    );
    let full = between(jobs, "\n  full:\n", "");
    has(
        full,
        &[
            "    needs: due\n",
            "    if: ${{ !cancelled() && needs.due.result != 'skipped' && (needs.due.outputs.run == 'yes' || (needs.due.outputs.run != 'no' && !startsWith(github.ref, 'refs/heads/rc/'))) }}\n",
            "          bash scripts/checks.sh full\n",
            "cat target/checks/result.txt",
        ],
    );
    // 測的就是觸發它的那一筆，不能另外指定。條件只有四個：兩關各一個、寫摘要、標結果；別的步驟自己帶條件，跳過了整關照樣是綠的。
    assert!(!jobs.contains(" ref:"), "{jobs}");
    assert_eq!(jobs.matches(" if:").count(), 4, "{jobs}");
    has(
        between(
            full,
            "      - name: 結果寫進摘要\n",
            "      - name: 標綠或紅\n",
        ),
        &["        if: ${{ !cancelled() }}\n"],
    );
    // 標結果是最後一步，跑到一半被停掉也要標。
    assert_eq!(
        between(full, "      - name: 標綠或紅\n", "").trim_end(),
        "      - name: 標綠或紅\n        if: ${{ always() }}\n        env:\n          GH_TOKEN: ${{ github.token }}\n        run: node scripts/batch.mjs end"
    );
    // 權杖只在判斷與標結果那兩步：跑測試的那些步驟拿不到。
    assert_eq!(yml.matches("github.token").count(), 2, "{yml}");
    assert_eq!(yml.matches("GH_TOKEN").count(), 2, "{yml}");
    assert!(!yml.contains("secrets."), "{yml}");
    has(
        between(jobs, "      - id: due\n", "\n  full:\n"),
        &["          GH_TOKEN: ${{ github.token }}\n"],
    );
}

/// `CLAUDE.md`〈標可以審後的等法〉那段照原文跑：`replies` 是第 1、2… 次查到的結論（`-` 是斷線，用完一直回最後一個），
/// 回（結束碼, 查了幾次, 印的字）。
fn wait_for_ci(name: &str, replies: &[&str]) -> (Option<i32>, usize, String) {
    let dir = scratch::make("foreman-name", &format!("ci-wait-{name}"));
    let bin = dir.join("bin");
    std::fs::create_dir(&bin).unwrap();
    for (i, reply) in replies.iter().enumerate() {
        let runs: Vec<Value> = (reply.split(' ').filter(|r| !r.is_empty()))
            .map(|r| match r {
                "running" => json!({"status": "in_progress", "conclusion": null}),
                done => json!({"status": "completed", "conclusion": done, "name": "test", "html_url": "u"}),
            })
            .collect();
        let text = json!({ "check_runs": runs }).to_string();
        let text = if *reply == "-" { String::new() } else { text };
        std::fs::write(dir.join(format!("{}.json", i + 1)), text).unwrap();
    }
    exec_file::write(
        &bin.join("gh"),
        r#"#!/bin/sh
[ "$1 $2" = "pr ready" ] && exit 0
[ "$#" = 4 ] && [ "$1 $2 $3" = "api repos/{owner}/{repo}/commits/aaaa/check-runs --jq" ] || { echo "$*" >>"$FAKE/odd"; exit 1; }
echo x >>"$FAKE/asked"
n=$(wc -l <"$FAKE/asked")
[ "$n" -le "$LAST" ] || n=$LAST
[ -s "$FAKE/$n.json" ] || exit 1
jq -r "$4" "$FAKE/$n.json"
"#,
    );
    exec_file::write(&bin.join("git"), "#!/bin/sh\necho aaaa\n");
    exec_file::write(&bin.join("sleep"), "#!/bin/sh\nexit 0\n");
    let guide = std::fs::read_to_string(repo_file("CLAUDE.md")).unwrap();
    let part = guide.split("## 標可以審後的等法").nth(1).unwrap();
    let block = part.split("```\n").nth(1).unwrap().replace("<N>", "1");
    let out = Command::new("bash")
        .args(["-c", &block])
        .env(
            "PATH",
            format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()),
        )
        .env("FAKE", &dir)
        .env("LAST", replies.len().to_string())
        .output()
        .unwrap();
    assert!(
        !dir.join("odd").exists(),
        "問了別的：{:?}",
        std::fs::read_to_string(dir.join("odd"))
    );
    let asked = std::fs::read_to_string(dir.join("asked"))
        .unwrap()
        .lines()
        .count();
    let said = [out.stdout, out.stderr].concat();
    (out.status.code(), asked, String::from_utf8(said).unwrap())
}

/// 只有真的跑完、全綠才是結束碼 0；跳過的那筆排在前面後面都不算數。紅的那次多查一次，把沒過的列出來。
#[test]
fn waiting_for_checks_never_takes_anything_else_for_green() {
    let mut cut = vec!["running"; 94];
    cut.extend(["-", "success"]);
    for (name, replies, code, asked, word) in [
        (
            "green",
            &["skipped", "", "skipped running", "skipped success"][..],
            0,
            4,
            "綠",
        ),
        ("red", &["failure skipped"][..], 1, 2, "test failure u"),
        (
            "cancelled",
            &["cancelled success"][..],
            1,
            2,
            "test cancelled u",
        ),
        ("only-skipped", &["skipped"][..], 1, 90, "還沒有檢查"),
        ("offline", &["-"][..], 1, 90, "還沒有檢查"),
        ("slow", &["running"][..], 1, 240, "還沒跑完"),
        // 檢查出現過之後斷線一次：接著等，不當成沒有檢查。
        ("cut-once", &cut[..], 0, 96, "綠"),
    ] {
        let got = wait_for_ci(name, replies);
        assert_eq!((got.0, got.1), (Some(code), asked), "{name}：{}", got.2);
        assert!(got.2.contains(word), "{name}：{}", got.2);
    }
}
