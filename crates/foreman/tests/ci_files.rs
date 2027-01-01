//! 守 GitHub 上三份設定：`.github/workflows/ci.yml`（小檢查，合併前，分 9 台同時跑）、`full.yml`（大檢查，合進 main 之後攢一批、分 9 台跑）、
//! `packages.yml`（在 main 上把外部套件編好存起來，給小檢查拿）。
//! 最要防的是該跑的沒跑卻顯示綠燈：叫的不是 `scripts/checks.sh`、出錯不算、標成可以審了卻不觸發、跑完沒把結果標回去。
//! 另一件是寫得到 GitHub 的權杖：只有大檢查有、只能標提交狀態，跑測試的那一步拿不到。
//!
//! 後端測試那 4 台要不要開（看 repo 是不是私人與變數 `PR_TESTS`）那句條件，照原文取出來用 node 算；瀏覽器那 4 台是同一句。
//! 瀏覽器那幾台「有要跑的才裝瀏覽器」那一步也照原文取出來跑，裝與檢查都是假的。
//!
//! 另守 `CLAUDE.md` 教 AI 等檢查的那段指令：沒綠的、有幾台沒跑的不會當成綠，那段照原文取出來跑；開 PR 的步驟分公開、私人兩種寫。
//!
//! 邊界：三份設定只看字面，不解析 YAML；那句條件換成 node 的寫法算（GitHub 比字串不分大小寫，先轉成小寫）。等檢查那段用假的 `gh`，回 GitHub 原本格式的 JSON，再用真的 `jq` 套篩選；
//! 假的 `sleep` 不等。需要機器上有 bash、jq 與 node。腳本裡跑哪幾步在 `checks_script.rs`。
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
    // 小檢查跑的是還沒合的程式，只給讀；大檢查多一項「標提交狀態」，改不了程式碼；存套件那份也只給讀。
    let rights: [(&str, &[&str]); 3] = [
        ("ci.yml", &["contents: read"]),
        ("full.yml", &["contents: read", "statuses: write"]),
        ("packages.yml", &["contents: read"]),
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
    // 1 台跑排版、語法檢查、行數、網頁測試。關名：等檢查與合併前的檢查都認它。
    let test = between(jobs, "\n  test:\n", "\n  rust:\n");
    has(
        test,
        &[
            "\n    if: ${{ !github.event.pull_request.draft }}\n",
            "          bash scripts/checks.sh small --base HEAD^1 --no-browser --no-tests",
        ],
    );
    // 4 台分跑後端測試：台數要跟 `--part` 的分母一樣，少一台就有一份沒人跑。
    let rust = between(jobs, "\n  rust:\n", "  browser:\n");
    let parts = rust.lines().find(|l| l.trim_start().starts_with("part: ["));
    let parts = parts.unwrap().split(['[', ']']).nth(1).unwrap();
    assert_eq!(parts, "1, 2, 3, 4");
    has(
        rust,
        &[
            "      fail-fast: false",
            "          bash scripts/checks.sh small --base HEAD^1 --part ${{ matrix.part }}/4\n",
        ],
    );
    // 另外 4 台開真瀏覽器：配假資料那種分成幾份，每一份都要有人跑，分母要跟份數一樣。條件跟後端測試那幾台同一句。
    let browser = between(jobs, "\n  browser:\n", "");
    let runs = browser
        .lines()
        .find(|l| l.trim_start().starts_with("run: ["));
    let runs = runs.unwrap().split(['[', ']']).nth(1).unwrap();
    let mut runs: Vec<&str> = runs.split(", ").map(|r| r.trim_matches('\'')).collect();
    assert_eq!(runs.pop(), Some("real"));
    let want: Vec<String> = (1..=runs.len())
        .map(|n| format!("fake {n}/{}", runs.len()))
        .collect();
    assert_eq!(runs, want);
    assert_eq!(runs.len(), 3);
    let rule = |job: &str| {
        let line = job.lines().find(|l| l.starts_with("    if: "));
        line.unwrap().to_string()
    };
    assert_eq!(rule(browser), rule(rust));
    has(browser, &["      fail-fast: false"]);
    for job in [test, rust, browser] {
        // 少抓一層就沒有 main 可以比。
        has(
            job,
            &["          fetch-depth: 2", "    timeout-minutes: 15\n"],
        );
        // 只有整關那個條件：步驟自己帶條件，跳過了整關照樣是綠的。
        assert_eq!(job.matches(" if:").count(), 1, "{job}");
    }
    // 三關不互相等：等的話，後開的那幾台還沒出現時會被當成全綠。
    assert!(!jobs.contains("needs:"), "{jobs}");
}

/// `ci.yml` 每一關展開 matrix 之後在 GitHub 上顯示的名字，照檔裡的順序：`rust` 帶 `part: [1, 2]` 是 `rust (1)`、`rust (2)`。
fn ci_runs(yml: &str) -> Vec<String> {
    let jobs = top(yml, "jobs");
    let mut out = Vec::new();
    let lines: Vec<&str> = jobs.lines().collect();
    for (i, l) in lines.iter().enumerate() {
        let Some(job) = l.strip_prefix("  ").and_then(|l| l.strip_suffix(':')) else {
            continue;
        };
        if job.starts_with(' ') {
            continue;
        }
        let body = lines[i + 1..].iter().take_while(|l| l.starts_with("   "));
        let values = body
            .skip_while(|l| l.trim() != "matrix:")
            .nth(1)
            .and_then(|l| l.split(['[', ']']).nth(1));
        match values {
            Some(v) => out.extend(
                v.split(", ")
                    .map(|v| format!("{job} ({})", v.trim_matches('\''))),
            ),
            None => out.push(job.to_string()),
        }
    }
    out
}

/// 只查排版和語法時，腳本把測試留給 GitHub 上這幾台（`checks.sh` 的 `GITHUB_RUNS`），foreman 逐台核對都綠才算檢查過。
/// 那份名單是抄 `ci.yml` 的：多一台、少一台、改名都要紅，不然每件都會等滿 10 分鐘才在這台補跑，或少核對一台。
#[test]
fn the_runs_left_to_github_are_exactly_the_small_ones() {
    let out = Command::new("bash")
        .arg(repo_file("scripts/checks.sh"))
        .arg("names")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let listed: Vec<String> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(ToString::to_string)
        .collect();
    let want = ci_runs(&workflow("ci.yml"));
    let extra: Vec<&String> = listed.iter().filter(|n| !want.contains(n)).collect();
    let missing: Vec<&String> = want.iter().filter(|n| !listed.contains(n)).collect();
    assert!(
        extra.is_empty() && missing.is_empty(),
        "checks.sh 的 GITHUB_RUNS 跟 ci.yml 不一樣：多了 {extra:?}、少了 {missing:?}"
    );
    assert_eq!(listed, want, "順序也照 ci.yml 寫");
    // 展開的寫法本身：看得到分份的每一台。
    assert!(want.contains(&"rust (4)".to_string()), "{want:?}");
    assert!(want.contains(&"browser (fake 3/3)".to_string()), "{want:?}");
    assert_eq!(
        ci_runs(
            "on: x\njobs:\n  a:\n    x: 1\n  b:\n    strategy:\n      matrix:\n        n: [1, 'two']\n"
        ),
        ["a", "b (1)", "b (two)"]
    );
}

/// 4 台後端測試那句條件照原文算：草稿不開；私人的整關不開，`PR_TESTS` 蓋得過；寫錯字、讀不到時寧可多跑。
#[test]
fn a_private_repo_leaves_tests_out_unless_told_otherwise() {
    let yml = workflow("ci.yml");
    let rust = between(top(&yml, "jobs"), "\n  rust:\n", "  browser:\n");
    let line = rust.lines().find(|l| l.starts_with("    if: ")).unwrap();
    let rule = line
        .strip_prefix("    if: ${{ ")
        .and_then(|l| l.strip_suffix(" }}"))
        .expect(line);
    let mut asks = Vec::new();
    let mut wants = Vec::new();
    // 每列：變數的值，私人、公開、讀不到時各跑不跑測試。
    for (pr_tests, runs) in [
        ("", [false, true, true]),
        ("yes", [true, true, true]),
        ("Yes", [true, true, true]),
        ("no", [false, false, false]),
        ("NO", [false, false, false]),
        ("on", [false, true, true]),
    ] {
        for (private, runs) in ["true", "false", "null"].into_iter().zip(runs) {
            for draft in [false, true] {
                let ask = (rule
                    .replace("vars.PR_TESTS", &format!("'{}'", pr_tests.to_lowercase())))
                .replace("github.event.repository.private", private)
                .replace("github.event.pull_request.draft", &draft.to_string());
                assert!(!ask.contains("github.") && !ask.contains("vars."), "{ask}");
                asks.push(format!("!!({ask})"));
                wants.push((
                    format!("PR_TESTS={pr_tests} 私人={private} 草稿={draft}"),
                    runs && !draft,
                ));
            }
        }
    }
    let out = Command::new("node")
        .args(["-p", &format!("[{}].join(' ')", asks.join(","))])
        .output()
        .unwrap();
    let got = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    let got: Vec<&str> = got.split_whitespace().collect();
    assert_eq!(got.len(), wants.len(), "{got:?}");
    for (got, (at, want)) in got.iter().zip(wants) {
        assert_eq!(*got, want.to_string(), "{at}：{rule}");
    }
    // 沒開的那幾台顯示「跳過」；test 那台照跑，結果裡寫明沒跑後端測試（checks_script.rs）。
    let test = between(top(&yml, "jobs"), "\n  test:\n", "\n  rust:\n");
    assert!(
        !test.contains("PR_TESTS") && !test.contains("private"),
        "{test}"
    );
}

/// 某一步 `run: |` 底下的整段指令，去掉縮排。
fn script(yml: &str, step: &str) -> String {
    let from = between(yml, &format!("\n      - name: {step}\n"), "");
    let body = between(from, "        run: |\n", "");
    let lines = body.lines().skip(1);
    lines
        .take_while(|l| l.starts_with("          "))
        .map(|l| format!("{}\n", &l[10..]))
        .collect()
}

/// 瀏覽器那一步照原文跑：有要跑的才裝、裝完才跑；列不出來時整步紅，不當成不用跑；裝的時候斷網再試一次，兩次都不行就紅。
#[test]
fn the_browser_is_installed_only_when_needed_and_a_failed_list_is_red() {
    let step = script(&workflow("ci.yml"), "瀏覽器檢查");
    let install: Vec<String> = script(&workflow("full.yml"), "裝瀏覽器")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(install.len(), 3, "{install:?}");
    // 版本與字型兩邊各寫一份：只改一邊，合併前後看的就不是同一個瀏覽器。
    let (_, rest) = step.split_once("install() {\n").expect(&step);
    let (body, _) = rest.split_once("\n}\n").expect(&step);
    let mine: Vec<&str> = (body.lines())
        .map(|l| l.trim().trim_end_matches(" &&"))
        .collect();
    assert_eq!(mine, install, "跟 full.yml 裝的不一樣");

    let step = step.replace("${{ matrix.run }}", "fake 2/3");
    assert!(!step.contains("${{"), "{step}");
    let dir = scratch::make("foreman-ws", "ci-browser");
    let bin = dir.join("bin");
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    // 前 `$NO_NET` 次裝不起來。
    exec_file::write(
        &bin.join("sudo"),
        "#!/bin/sh\necho \"sudo $*\" >> \"$LOG\"\n[ \"$2\" != update ] || [ \"$(grep -c 'apt-get update' \"$LOG\")\" -gt \"$NO_NET\" ]\n",
    );
    exec_file::write(&bin.join("npx"), "#!/bin/sh\necho \"npx $*\" >> \"$LOG\"\n");
    exec_file::write(
        &dir.join("scripts/checks.sh"),
        "case \"$*\" in *' --list') [ \"$WILL\" != broken ] || exit 2; echo \"會跑：$WILL\"; echo 沒跑：瀏覽器 ;; *) echo \"checks $*\" >> \"$LOG\"; exit \"$RED\" ;; esac\n",
    );
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let run = |will: &str, no_net: &str, red: &str| {
        let log = dir.join("log");
        std::fs::write(&log, "").unwrap();
        // GitHub 跑 `run` 的方式：`bash -e`。
        let out = Command::new("bash")
            .args(["-e", "-c", &step])
            .current_dir(&dir)
            .env("PATH", &path)
            .env("LOG", &log)
            .env("WILL", will)
            .env("NO_NET", no_net)
            .env("RED", red)
            .output()
            .unwrap();
        let log = std::fs::read_to_string(&log).unwrap();
        let log: Vec<String> = log.lines().map(str::to_string).collect();
        (out.status.success(), log)
    };
    let checks = "checks small --base HEAD^1 --browser fake 2/3".to_string();
    let with = [&install[..], std::slice::from_ref(&checks)].concat();
    let again = [&install[..1], &with].concat();
    let twice = vec![install[0].clone(); 2];
    let will = "瀏覽器配假資料";
    assert_eq!(run(will, "0", "0"), (true, with.clone()));
    assert_eq!(run(will, "0", "1"), (false, with), "檢查紅了這步要紅");
    assert_eq!(run("", "0", "0"), (true, vec![checks]), "沒有要跑的不裝");
    assert_eq!(run("broken", "0", "0"), (false, vec![]), "列不出來要紅");
    assert_eq!(run(will, "1", "0"), (true, again), "斷網一次");
    assert_eq!(run(will, "2", "0"), (false, twice), "兩次都裝不起來要紅");
}

/// 編好的外部套件：只有 main 上那份設定存，PR 只拿不存；大檢查兩樣都不做。兩邊的鑰匙、路徑、編譯設定要一樣，不然存了也用不上。
#[test]
fn packages_are_kept_from_main_and_only_read_by_prs() {
    let (ci, full, keep) = (
        workflow("ci.yml"),
        workflow("full.yml"),
        workflow("packages.yml"),
    );
    // PR 裡是還沒審的程式：`cache` 這支會自己存，只准用拆開的 `restore`。
    assert!(
        !ci.contains("actions/cache@") && !ci.contains("actions/cache/save"),
        "{ci}"
    );
    assert_eq!(
        ci.matches("uses: actions/cache/restore@").count(),
        3,
        "三關都要拿"
    );
    assert!(!full.contains("actions/cache"), "大檢查要從零編");
    // 只在 main 上存：推上 main 而且套件有變、每天看一次。
    assert_eq!(
        top(&keep, "on"),
        "on:\n  push:\n    branches: [main]\n    paths: [Cargo.lock, Cargo.toml, rust-toolchain.toml, .github/workflows/packages.yml]\n  schedule:\n    - cron: '41 3 * * *'\n\n"
    );
    assert!(!keep.contains("pull_request"), "{keep}");
    let jobs = top(&keep, "jobs");
    has(
        jobs,
        &[
            "    if: ${{ !github.event.repository.private }}\n",
            "          lookup-only: true\n",
            "          cargo clippy --workspace --all-targets --locked\n          cargo test --workspace --locked --no-run\n          cargo clean -p foreman -p foreman-core\n",
            "uses: actions/cache/save@",
        ],
    );
    // 還在就不重編、不重存；其他步驟不能自己帶條件。
    assert_eq!(jobs.matches(" if:").count(), 3, "{jobs}");
    assert_eq!(
        jobs.matches("        if: ${{ steps.have.outputs.cache-hit != 'true' }}\n")
            .count(),
        2
    );

    let lines = |yml: &str, start: &str| -> Vec<String> {
        let all = yml.lines().map(str::trim).filter(|l| l.starts_with(start));
        all.map(str::to_string).collect()
    };
    let key = lines(&keep, "key: ")[0].clone();
    for file in [
        "Cargo.lock",
        "Cargo.toml",
        "rust-toolchain.toml",
        ".github/workflows/packages.yml",
    ] {
        assert!(key.contains(&format!("'{file}'")), "{key}");
    }
    let paths = "          path: |\n            ~/.cargo/registry\n            target\n";
    for (yml, times) in [(&ci, 3), (&keep, 2)] {
        assert_eq!(
            top(yml, "env"),
            "env:\n  CARGO_INCREMENTAL: 0\n  CARGO_PROFILE_DEV_DEBUG: 0\n\n"
        );
        assert!(!yml.contains("    env:\n"), "某一關另外設的會蓋過去：{yml}");
        assert_eq!(lines(yml, "key: "), vec![key.clone(); times]);
        assert_eq!(yml.matches(paths).count(), times, "{yml}");
    }
    // 沒有剛好的那份時拿最近一份舊的；都沒有就從零編，不能讓整關停下來。
    assert_eq!(lines(&ci, "restore-keys: "), ["restore-keys: packages-"; 3]);
    assert!(!ci.contains("fail-on-cache-miss"), "{ci}");
}

/// `CLAUDE.md` 與 README 開 PR 的步驟分「公開」「私人」兩種寫，兩種都要最後一版審過、檢查綠了才合。
#[test]
fn the_guide_tells_public_and_private_apart() {
    let read = |name: &str| std::fs::read_to_string(repo_file(name)).unwrap();
    let guide = read("CLAUDE.md");
    let steps = between(
        &guide,
        "# foreman 開 PR 的步驟\n",
        "\n## 標可以審後的等法\n",
    );
    let step = |n: usize| {
        let line = steps.lines().position(|l| l.starts_with(&format!("{n}. ")));
        let rest: Vec<&str> = steps.lines().skip(line.unwrap()).collect();
        let end = rest
            .iter()
            .skip(1)
            .position(|l| l.starts_with(|c: char| c.is_ascii_digit()));
        rest[..end.map_or(rest.len(), |e| e + 1)].join("\n")
    };
    // 推之前、寫計畫的驗收都是 near；私人時它自己跑完整的。
    for n in [2, 6] {
        has(&step(n), &["`bash scripts/checks.sh near`", "公開", "私人"]);
    }
    assert!(!step(6).contains("checks.sh small"), "{}", step(6));
    let three = step(3);
    let (public, private) = three.split_once("- **私人").expect(&three);
    has(public, &["- **公開", "送審的同時", "標成可以審"]);
    has(private, &["審查沒剩問題", "才標成可以審"]);
    has(&three, &["最後一版", "審過", "檢查綠了"]);
    // 有幾台沒跑（等法的結束碼 3）時要在這台跑完整的小檢查。
    has(&three, &["結束碼 3", "bash scripts/checks.sh small"]);

    let readme = read("README.md");
    let part = readme
        .lines()
        .find(|l| l.starts_with("推上去之前跑 `bash scripts/checks.sh near`"));
    has(
        part.unwrap(),
        &["公開", "私人", "bash scripts/checks.sh small"],
    );
    let part = readme
        .lines()
        .find(|l| l.starts_with("PR 在「草稿」狀態時"));
    has(
        part.unwrap(),
        &["公開", "送審的同時", "私人", "最後一版審過、檢查綠了才合"],
    );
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

/// 合進 main 或手動才跑，正在跑的不會被停；要不要跑先判斷，判斷壞了照跑；分 9 台跑，不管怎麼結束都由 end 收齊、把結果標回去。
#[test]
fn the_full_one_runs_in_batches_and_always_marks_the_commit() {
    let yml = workflow("full.yml");
    // 合進 main 就看一次（攢滿才真的跑，判斷在 scripts/batch.mjs），不再定時。
    assert_eq!(
        top(&yml, "on"),
        "on:\n  push:\n    branches: [main]\n  workflow_dispatch:\n\n"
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
        between(jobs, "\n  due:\n", "\n  basic:\n"),
        &[
            // 合進來自動看的看開關；手動叫的不看，換正式版前要在這裡補跑。
            "    if: ${{ github.event_name != 'push' || vars.BATCH_WHERE != 'local' }}\n",
            "      run: ${{ steps.due.outputs.run }}\n",
            // 只抓最近一筆的話，急修的 rc 每一次都查不出來、一輪都跑不成。
            "          fetch-depth: 0",
            "      - id: due\n",
            "        run: node scripts/batch.mjs due \"$GITHUB_EVENT_NAME\" >> \"$GITHUB_OUTPUT\"",
        ],
    );
    let run_if = "!cancelled() && needs.due.result != 'skipped' && (needs.due.outputs.run == 'yes' || (needs.due.outputs.run != 'no' && !startsWith(github.ref, 'refs/heads/rc/')))";
    // 三關：每台照舊從零編，跑一部分；先記下是哪一台，紅了、被停也交出結果給 end。
    for (name, next, command) in [
        (
            "basic",
            "rust",
            "bash scripts/checks.sh full --no-browser --no-tests\n",
        ),
        (
            "rust",
            "browser",
            "bash scripts/checks.sh full --part ${{ matrix.part }}/4\n",
        ),
        (
            "browser",
            "end",
            "bash scripts/checks.sh full --browser '${{ matrix.run }}'\n",
        ),
    ] {
        let part = between(jobs, &format!("\n  {name}:\n"), &format!("\n  {next}:\n"));
        has(
            part,
            &[
                &format!("    if: ${{{{ {run_if} }}}}\n"),
                "    needs: due\n",
                "    timeout-minutes: 40",
                "printf '%s\\n%s\\n' \"$GITHUB_RUN_ATTEMPT\" \"$MACHINE\" > target/checks/who.txt\n",
                command,
                "      - name: 結果寫進摘要\n        if: ${{ !cancelled() }}\n",
                "      - name: 交出結果\n        if: ${{ always() }}\n",
                "          name: result-${{ github.job }}-${{ strategy.job-index }}-${{ github.run_attempt }}\n",
                "            target/checks/who.txt\n            target/checks/result.txt\n",
            ],
        );
        // 記下台名在跑檢查之前：停在檢查裡的那台，end 也認得出是哪台沒跑完。
        let step = script(part, "大檢查");
        assert!(step.find("who.txt") < step.find("checks.sh"), "{step}");
        if name != "basic" {
            has(part, &["      fail-fast: false"]);
        }
    }
    // end 收齊 9 台才標：needs 要有 due（條件裡要讀它，漏了每次不滿的推送都會標「沒跑完」）；三關紅了、被取消也要收、要標。
    let end = between(jobs, "\n  end:\n", "");
    has(
        end,
        &[
            &format!(
                "    if: ${{{{ {} }}}}\n",
                run_if.replacen("!cancelled()", "always()", 1)
            ),
            "    needs: [due, basic, rust, browser]\n",
            "          pattern: result-*\n          path: target/checks/all\n",
            "cat target/checks/result.txt",
        ],
    );
    // 測的就是觸發它的那一筆，不能另外指定。條件：五關各一個、三關各兩步（寫摘要、交結果）、end 兩步（標結果、寫摘要）。
    // 別的步驟自己帶條件，跳過了整關照樣是綠的。
    assert!(!jobs.contains(" ref:"), "{jobs}");
    assert_eq!(jobs.matches(" if:").count(), 5 + 3 * 2 + 2, "{jobs}");
    // 標結果在收結果之後，收不到也要標。
    assert_eq!(
        between(
            end,
            "      - name: 標綠或紅\n",
            "      - name: 結果寫進摘要\n"
        )
        .trim_end(),
        "      - name: 標綠或紅\n        if: ${{ always() }}\n        env:\n          GH_TOKEN: ${{ github.token }}\n        run: node scripts/batch.mjs end"
    );
    assert!(end.find("收 9 台的結果") < end.find("標綠或紅"), "{end}");
    // 權杖只在判斷與標結果那兩步：跑測試的那些步驟拿不到。
    assert_eq!(yml.matches("github.token").count(), 2, "{yml}");
    assert_eq!(yml.matches("GH_TOKEN").count(), 2, "{yml}");
    assert!(!yml.contains("secrets."), "{yml}");
    has(
        between(jobs, "      - id: due\n", "\n  basic:\n"),
        &["          GH_TOKEN: ${{ github.token }}\n"],
    );
}

/// 大檢查的 9 台跟小檢查分法一樣（只有第一台叫 basic），`scripts/batch.mjs` 的 `MACHINES`（end 照它點名）也是這 9 台、同樣的順序。
/// 多一台、少一台、改名都要紅：end 會把少的那台當成沒跑完，或點不到新加的那台就標綠。
#[test]
fn the_full_one_runs_the_same_machines_as_the_small_one() {
    let full: Vec<String> = ci_runs(&workflow("full.yml"))
        .into_iter()
        .filter(|n| n != "due" && n != "end")
        .collect();
    let small: Vec<String> = ci_runs(&workflow("ci.yml"))
        .into_iter()
        .map(|n| if n == "test" { "basic".to_string() } else { n })
        .collect();
    assert_eq!(full, small, "full.yml 跟 ci.yml 分的台不一樣");
    let batch = std::fs::read_to_string(repo_file("scripts/batch.mjs")).unwrap();
    let line = batch
        .lines()
        .find(|l| l.starts_with("export const MACHINES = ["))
        .expect("batch.mjs 要有 MACHINES");
    let listed: Vec<String> = line
        .split('\'')
        .skip(1)
        .step_by(2)
        .map(ToString::to_string)
        .collect();
    assert_eq!(listed, full, "batch.mjs 的 MACHINES 跟 full.yml 不一樣");
    // 每台寫的台名跟 GitHub 顯示的一樣：end 照 who.txt 認台。
    let yml = workflow("full.yml");
    for machine in [
        "MACHINE: basic ",
        "MACHINE: rust (${{ matrix.part }}) ",
        "MACHINE: browser (${{ matrix.run }}) ",
    ] {
        assert!(yml.contains(machine), "少了 `{machine}`");
    }
}

/// GitHub 上小檢查的每一台（`checks.sh names` 印的）。
fn every_run() -> Vec<String> {
    let out = Command::new("bash")
        .arg(repo_file("scripts/checks.sh"))
        .arg("names")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    text.lines().map(ToString::to_string).collect()
}

/// 一次查到的那幾列，逗號隔開：`<關名>=<結論>` 一列；`running` 是還沒跑完的；`all` 是每一台都 `success`；
/// `but:<關名>` 是除了那一台每一台都 `success`。
fn check_runs(reply: &str) -> Vec<Value> {
    let done = |name: &str, conclusion: &str| json!({"status": "completed", "conclusion": conclusion, "name": name, "html_url": "u"});
    let mut out = Vec::new();
    for token in reply.split(',').filter(|t| !t.is_empty()) {
        if token == "running" {
            out.push(json!({"status": "in_progress", "conclusion": null, "name": "test"}));
        } else if token == "all" || token.starts_with("but:") {
            let but = token.strip_prefix("but:").unwrap_or("");
            let runs = every_run().into_iter().filter(|n| n != but);
            out.extend(runs.map(|n| done(&n, "success")));
        } else {
            let (name, conclusion) = token.split_once('=').expect(token);
            out.push(done(name, conclusion));
        }
    }
    out
}

/// `CLAUDE.md`〈標可以審後的等法〉那段照原文在 `at` 底下跑：`replies` 是第 1、2… 次查到的結論（`-` 是斷線，
/// 用完一直回最後一個），回（結束碼, 查了幾次, 印的字）。
fn wait_for_ci_at(at: &Path, name: &str, replies: &[&str]) -> (Option<i32>, usize, String) {
    let dir = scratch::make("foreman-name", &format!("ci-wait-{name}"));
    let bin = dir.join("bin");
    std::fs::create_dir(&bin).unwrap();
    for (i, reply) in replies.iter().enumerate() {
        let text = if *reply == "-" {
            String::new()
        } else {
            json!({ "check_runs": check_runs(reply) }).to_string()
        };
        std::fs::write(dir.join(format!("{}.json", i + 1)), text).unwrap();
    }
    exec_file::write(
        &bin.join("gh"),
        r#"#!/bin/sh
[ "$1 $2" = "pr ready" ] && exit 0
[ "$#" = 4 ] && [ "$1 $2 $3" = "api repos/{owner}/{repo}/commits/aaaa/check-runs?per_page=100 --jq" ] || { echo "$*" >>"$FAKE/odd"; exit 1; }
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
        .current_dir(at)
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
        .map(|a| a.lines().count())
        .unwrap_or(0);
    let said = [out.stdout, out.stderr].concat();
    (out.status.code(), asked, String::from_utf8(said).unwrap())
}

fn wait_for_ci(name: &str, replies: &[&str]) -> (Option<i32>, usize, String) {
    wait_for_ci_at(&repo_file(""), name, replies)
}

/// 每一台都真的跑完、全綠才是結束碼 0；跳過的那筆排在前面後面都不算數。紅的那次多查一次，把沒過的列出來。
/// 有幾台被跳過、或等滿 15 分鐘沒出現是結束碼 3，印是哪幾台。
#[test]
fn waiting_for_checks_never_takes_anything_else_for_green() {
    let mut cut = vec!["running"; 94];
    cut.extend(["-", "all"]);
    let tests = "rust (1)、rust (2)、rust (3)、rust (4)";
    let browsers = "browser (fake 1/3)、browser (fake 2/3)、browser (fake 3/3)、browser (real)";
    let private = format!("這幾台沒跑：{tests}、{browsers}。推之前");
    // 整關跳過時 GitHub 只列一列 `rust`。
    let whole = format!(
        "test=success,rust=skipped,{}",
        browsers
            .split('、')
            .map(|n| format!("{n}=success"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let tests_only = format!("這幾台沒跑：{tests}。推之前");
    for (name, replies, code, asked, word) in [
        (
            "green",
            &[
                "test=skipped",
                "",
                "test=skipped,running",
                "test=skipped,all",
            ][..],
            0,
            4,
            "CI 綠了",
        ),
        (
            "red",
            &["test=failure,rust=skipped"][..],
            1,
            2,
            "test failure u",
        ),
        (
            "cancelled",
            &["test=cancelled,all"][..],
            1,
            2,
            "test cancelled u",
        ),
        ("only-skipped", &["test=skipped"][..], 1, 90, "還沒有檢查"),
        ("offline", &["-"][..], 1, 90, "還沒有檢查"),
        ("slow", &["running"][..], 1, 240, "還沒跑完"),
        // 檢查出現過之後斷線一次：接著等，不當成沒有檢查。
        ("cut-once", &cut[..], 0, 96, "CI 綠了"),
        // 專案私人時只有 `test` 一台綠、其他整關跳過。
        (
            "private",
            &["test=success,rust=skipped,browser=skipped"][..],
            3,
            1,
            private.as_str(),
        ),
        (
            "whole-skipped",
            &[whole.as_str()][..],
            3,
            1,
            tests_only.as_str(),
        ),
        // 少一台沒出現：等滿 15 分鐘（90 次）才算沒跑。
        (
            "missing",
            &["but:browser (real)"][..],
            3,
            90,
            "這幾台沒跑：browser (real)。推之前",
        ),
    ] {
        let got = wait_for_ci(name, replies);
        assert_eq!((got.0, got.1), (Some(code), asked), "{name}：{}", got.2);
        assert!(got.2.contains(word), "{name}：{}", got.2);
    }
    // 列不出該跑哪幾台（不在這條分支的資料夾裡）：名單是空的時什麼都不缺，不能當成綠。
    let elsewhere = scratch::make("foreman-name", "ci-wait-elsewhere");
    let got = wait_for_ci_at(&elsewhere, "elsewhere-run", &["test=success"]);
    assert_eq!((got.0, got.1), (Some(1), 0), "{}", got.2);
    assert!(got.2.contains("列不出該跑哪幾台"), "{}", got.2);
}
