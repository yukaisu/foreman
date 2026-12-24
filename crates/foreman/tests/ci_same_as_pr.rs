//! 守「合併後內容沒變就不重跑」與「推新的停舊的」：`scripts/ci-same-as-pr.sh` 的判斷，和 `.github/workflows/ci.yml` 裡靠它的設定。
//! 最要防的是沒驗過的東西顯示綠燈：五項少一項、查不到、GitHub 回錯，都要照跑整套。
//!
//! 另守 `CLAUDE.md` 教 AI 等檢查的那段指令：沒綠的不會當成綠。那段照原文取出來跑。
//!
//! 邊界：真的跑 repo 裡那支腳本；`gh` 是假的，照整串網址回 GitHub 原本格式的 JSON，再用真的 `jq` 套腳本傳來的篩選，
//! 沒登記的網址回錯。假的 `sleep` 不等。`ci.yml` 只看字面，不解析 YAML。需要機器上有 bash 與 jq。
//! 保護不到：GitHub 真的回的格式變了、`concurrency` 在 GitHub 上實際怎麼停（要看真的那一輪）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod exec_file;
mod scratch;

use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

/// 合併後的提交、PR 最後一版、合併前的 main。
const MERGED: &str = "aaaa";
const HEAD: &str = "bbbb";
const BEFORE: &str = "cccc";

const PULLS: &str = "repos/o/r/commits/aaaa/pulls";
const MERGED_COMMIT: &str = "repos/o/r/git/commits/aaaa";
const HEAD_COMMIT: &str = "repos/o/r/git/commits/bbbb";
const COMPARE: &str = "repos/o/r/compare/cccc...bbbb";
const RUNS: &str = "repos/o/r/actions/runs?head_sha=bbbb&event=pull_request&per_page=100";
const JOBS: &str = "repos/o/r/actions/runs/71/jobs";
const DRAFT_JOBS: &str = "repos/o/r/actions/runs/70/jobs";

/// 假的 GitHub 會回什麼（網址 → 內容，`null` 是回錯），和 GitHub 給腳本的環境。
struct World {
    replies: Map<String, Value>,
    /// 腳本等過一次（`sleep 5`）之後，這幾個網址改回這份。
    after_wait: Map<String, Value>,
    event: &'static str,
    attempt: &'static str,
}

fn run(id: u32, conclusion: &str) -> Value {
    json!({
        "id": id, "path": ".github/workflows/ci.yml", "conclusion": conclusion,
        "run_attempt": 1, "head_sha": HEAD,
    })
}

fn pull(number: u32, merge_commit: &str) -> Value {
    json!({
        "number": number, "merged_at": "2026-12-22T00:00:00Z",
        "merge_commit_sha": merge_commit, "head": {"sha": HEAD},
    })
}

impl World {
    /// 五項全部成立；每個例子從這份只改一處。
    fn all_good() -> World {
        // PR 那輪「省一輪」一定是跳過的，其他每步都真的跑完。
        let mut steps = vec![json!({"name": "省一輪", "conclusion": "skipped"})];
        for name in ["Set up job", "排版", "clippy", "測試", "網頁測試"] {
            steps.push(json!({"name": name, "conclusion": "success"}));
        }
        let replies = json!({
            PULLS: [pull(9, MERGED)],
            MERGED_COMMIT: {"tree": {"sha": "tree1"}, "parents": [{"sha": BEFORE}, {"sha": HEAD}]},
            HEAD_COMMIT: {"tree": {"sha": "tree1"}, "parents": [{"sha": BEFORE}]},
            COMPARE: {"behind_by": 0},
            RUNS: {"workflow_runs": [run(71, "success")]},
            JOBS: {"jobs": [{"name": "test", "conclusion": "success", "steps": steps}]},
            DRAFT_JOBS: {"jobs": [{"name": "test", "conclusion": "skipped", "steps": []}]},
        });
        World {
            replies: replies.as_object().unwrap().clone(),
            after_wait: Map::new(),
            event: "push",
            attempt: "1",
        }
    }

    fn at(&mut self, url: &str, pointer: &str) -> &mut Value {
        self.replies[url].pointer_mut(pointer).unwrap()
    }

    /// PR 那輪叫 `name` 的步驟。
    fn step(&mut self, name: &str) -> &mut Value {
        let steps = self.at(JOBS, "/jobs/0/steps").as_array_mut().unwrap();
        steps.iter_mut().find(|s| s["name"] == name).unwrap()
    }

    /// 跑腳本。
    fn judge(&self, dir: &Path) -> Said {
        let file = |name: &str| dir.join(name);
        std::fs::write(file("now.json"), json!(self.replies).to_string()).unwrap();
        let mut later = self.replies.clone();
        later.extend(self.after_wait.clone());
        std::fs::write(file("later.json"), json!(later).to_string()).unwrap();
        for name in ["output", "summary"] {
            std::fs::write(file(name), "").unwrap();
        }
        let path = format!(
            "{}:{}",
            dir.join("bin").display(),
            std::env::var("PATH").unwrap()
        );
        let out = Command::new("bash")
            .arg(repo_file("scripts/ci-same-as-pr.sh"))
            .env("PATH", path)
            .env("FAKE", dir)
            .env("GITHUB_EVENT_NAME", self.event)
            .env("GITHUB_RUN_ATTEMPT", self.attempt)
            .env("GITHUB_REPOSITORY", "o/r")
            .env("GITHUB_SHA", MERGED)
            .env("GITHUB_OUTPUT", file("output"))
            .env("GITHUB_STEP_SUMMARY", file("summary"))
            .output()
            .unwrap();
        Said {
            code: out.status.code(),
            stdout: String::from_utf8(out.stdout).unwrap(),
            output: std::fs::read_to_string(file("output")).unwrap(),
            summary: std::fs::read_to_string(file("summary")).unwrap(),
        }
    }
}

#[derive(Debug)]
struct Said {
    code: Option<i32>,
    stdout: String,
    output: String,
    summary: String,
}

fn repo_file(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

/// 放好假的 `gh` 與 `sleep` 的資料夾。
fn site(name: &str) -> PathBuf {
    let jq = Command::new("jq").arg("--version").output();
    assert!(jq.is_ok(), "這台機器找不到 jq，要先裝");
    let dir = scratch::make("foreman-name", &format!("ci-same-{name}"));
    std::fs::create_dir(dir.join("bin")).unwrap();
    exec_file::write(
        &dir.join("bin/gh"),
        r#"#!/bin/sh
[ "$#" = 4 ] && [ "$1" = api ] && [ "$3" = --jq ] || { echo "假的 gh 不認得：$*" >&2; exit 1; }
body=$(jq -ec --arg url "$2" '.[$url]' "$FAKE/now.json") || { echo "HTTP 404: $2" >&2; exit 1; }
printf '%s' "$body" | jq -r "$4"
"#,
    );
    exec_file::write(
        &dir.join("bin/sleep"),
        "#!/bin/sh\n[ \"$1\" = 0 ] || cp \"$FAKE/later.json\" \"$FAKE/now.json\"\n",
    );
    dir
}

fn assert_skips(said: &Said) {
    assert_eq!(said.code, Some(0), "{said:?}");
    assert_eq!(said.output, "same=true\n", "{said:?}");
    // 綠燈那頁要說得出是哪個 PR、哪一輪驗過的。
    for part in [
        "這次沒有重跑測試",
        "PR #9",
        "https://github.com/o/r/actions/runs/71",
    ] {
        assert!(said.summary.contains(part), "摘要少了 {part}：{said:?}");
        assert!(said.stdout.contains(part), "提示少了 {part}：{said:?}");
    }
}

#[test]
fn same_content_and_full_green_run_skips() {
    let dir = site("skips");
    assert_skips(&World::all_good().judge(&dir));

    // 每個 PR 的常態：草稿那輪整關跳過，標成可以審那輪整套綠。
    let mut w = World::all_good();
    *w.at(RUNS, "/workflow_runs") = json!([run(70, "skipped"), run(71, "success")]);
    assert_skips(&w.judge(&dir));

    // 剛合併時 GitHub 還沒連上是哪個 PR，等一下就查得到。
    let mut w = World::all_good();
    w.after_wait.insert(PULLS.into(), w.replies[PULLS].clone());
    w.replies[PULLS] = json!([]);
    assert_skips(&w.judge(&dir));
}

/// （哪裡不對、印的原因要含什麼、怎麼從「全部成立」改成這樣）。
type Doubt = (&'static str, &'static str, fn(&mut World));

const DOUBTS: &[Doubt] = &[
    (
        "內容不同",
        "內容跟 PR #9 最後一版不一樣",
        |w| {
            *w.at(MERGED_COMMIT, "/tree/sha") = json!("tree2");
        },
    ),
    ("PR 落後 main 一顆", "落後 main", |w| {
        *w.at(COMPARE, "/behind_by") = json!(1);
    }),
    ("沒有 PR", "找不到剛好一個 PR", |w| {
        w.replies[PULLS] = json!([]);
    }),
    ("兩個 PR", "找不到剛好一個 PR", |w| {
        w.replies[PULLS] = json!([pull(9, MERGED), pull(10, MERGED)]);
    }),
    (
        "PR 合成的是別的提交",
        "找不到剛好一個 PR",
        |w| {
            w.replies[PULLS] = json!([pull(9, "dddd")]);
        },
    ),
    ("PR 還沒合併", "找不到剛好一個 PR", |w| {
        *w.at(PULLS, "/0/merged_at") = Value::Null;
    }),
    ("那輪是紅的", "有一輪是紅的", |w| {
        *w.at(RUNS, "/workflow_runs/0/conclusion") = json!("failure");
    }),
    ("那輪逾時", "有一輪是紅的", |w| {
        *w.at(RUNS, "/workflow_runs/0/conclusion") = json!("timed_out");
    }),
    ("那輪被取消", "沒有整套真的跑過", |w| {
        *w.at(RUNS, "/workflow_runs/0/conclusion") = json!("cancelled");
    }),
    ("一輪綠、另一輪紅", "有一輪是紅的", |w| {
        *w.at(RUNS, "/workflow_runs") = json!([run(71, "success"), run(72, "failure")]);
    }),
    ("綠的那輪按過重跑", "按過 Re-run", |w| {
        *w.at(RUNS, "/workflow_runs/0/run_attempt") = json!(2);
    }),
    ("綠的那輪是別的版本", "不是最後一版", |w| {
        *w.at(RUNS, "/workflow_runs/0/head_sha") = json!("dddd");
    }),
    (
        "只有草稿那輪的跳過",
        "沒有整套真的跑過",
        |w| {
            *w.at(RUNS, "/workflow_runs") = json!([run(70, "skipped")]);
        },
    ),
    ("沒有任何一輪", "沒有整套真的跑過", |w| {
        *w.at(RUNS, "/workflow_runs") = json!([]);
    }),
    ("綠的是別支檢查", "沒有整套真的跑過", |w| {
        *w.at(RUNS, "/workflow_runs/0/path") = json!(".github/workflows/other.yml");
    }),
    ("test 那關不是綠的", "沒有整套真的跑過", |w| {
        *w.at(JOBS, "/jobs/0/conclusion") = json!("failure");
    }),
    ("綠的是別關", "沒有整套真的跑過", |w| {
        *w.at(JOBS, "/jobs/0/name") = json!("lint");
    }),
    (
        "「測試」那步跳過",
        "沒有整套真的跑過",
        |w| {
            w.step("測試")["conclusion"] = json!("skipped");
        },
    ),
    ("別的一步跳過", "沒有整套真的跑過", |w| {
        w.step("clippy")["conclusion"] = json!("skipped");
    }),
    (
        "沒有「測試」那步",
        "沒有整套真的跑過",
        |w| {
            w.step("測試")["name"] = json!("改了名");
        },
    ),
    ("查 PR 回錯", "查 PR 時 gh 出錯", |w| {
        w.replies[PULLS] = Value::Null
    }),
    ("讀合併的提交回錯", "讀不到這個提交", |w| {
        w.replies[MERGED_COMMIT] = Value::Null;
    }),
    (
        "讀 PR 最後一版回錯",
        "讀不到 PR #9 最後一版",
        |w| {
            w.replies[HEAD_COMMIT] = Value::Null;
        },
    ),
    ("比有沒有落後回錯", "比不出 PR #9", |w| {
        w.replies[COMPARE] = Value::Null;
    }),
    ("查 PR 的檢查回錯", "查不到 PR #9 的檢查", |w| {
        w.replies[RUNS] = Value::Null;
    }),
    (
        "讀那輪的步驟回錯",
        "讀不到 PR #9 那輪的步驟",
        |w| {
            w.replies[JOBS] = Value::Null;
        },
    ),
    ("手動按重跑", "手動重跑", |w| w.attempt = "2"),
    ("PR 上那輪", "不是合進 main 那輪", |w| {
        w.event = "pull_request"
    }),
];

#[test]
fn anything_doubtful_runs_everything() {
    let dir = site("doubts");
    for (what, why, change) in DOUBTS {
        let mut w = World::all_good();
        change(&mut w);
        let said = w.judge(&dir);
        // 結束碼 0：這步自己紅掉會讓人以為是測試紅。
        assert_eq!(said.code, Some(0), "{what}：{said:?}");
        assert_eq!(said.output, "", "{what} 卻說不必重跑：{said:?}");
        assert!(
            said.stdout.starts_with("照跑整套：") && said.stdout.contains(why),
            "{what} 的原因該有「{why}」：{said:?}"
        );
    }
}

/// `ci.yml` 去掉整行註解後的內容。
fn workflow() -> String {
    let text = std::fs::read_to_string(repo_file(".github/workflows/ci.yml")).unwrap();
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

#[test]
fn workflow_keeps_the_guards() {
    let yml = workflow();
    // 對著別的分支測綠、再把目標改成 main 的 PR，不能被當成驗過。
    let on = top(&yml, "on");
    let (_, on_pr) = on.split_once("  pull_request:\n").unwrap();
    has(on_pr, &["    branches: [main]\n"]);
    // 推上去的只收 main；標成可以審、之後再推，都要觸發。
    has(
        on,
        &[
            "  push:\n    branches: [main]\n",
            "    types: [opened, synchronize, reopened, ready_for_review]\n",
        ],
    );
    has(
        top(&yml, "permissions"),
        &["  actions: read", "  pull-requests: read"],
    );
    // 同一個 PR 一組、草稿另外一組、main 每輪自成一組；只有 PR 會停舊的。
    has(
        top(&yml, "concurrency"),
        &[
            "  group: ci-${{ github.event_name == 'pull_request' && format('pr-{0}-draft-{1}', \
             github.event.pull_request.number, github.event.pull_request.draft) || github.run_id }}\n",
            "  cancel-in-progress: ${{ github.event_name == 'pull_request' }}\n",
        ],
    );

    let jobs = top(&yml, "jobs");
    has(
        jobs,
        &[
            "\n  test:\n",
            "\n    if: github.event_name != 'pull_request' || !github.event.pull_request.draft\n",
        ],
    );
    // 別的步驟或整關帶了它，紅的會回報成綠的，腳本就認不出那一版沒過。
    let forgiving = jobs.matches("continue-on-error:").count();
    assert_eq!(forgiving, 1, "只有「省一輪」那步可以出錯不算");
    let (_, steps) = jobs.split_once("\n    steps:\n").unwrap();
    let steps: Vec<&str> = steps.split("      - ").skip(1).collect();
    assert!(steps[0].starts_with("uses: actions/checkout@"), "{steps:?}");
    // 排在 checkout 之後、其他步驟之前：搬到後面就永遠照跑。
    assert!(steps[1].starts_with("name: 省一輪\n"), "{}", steps[1]);
    has(
        steps[1],
        &[
            "  id: same\n",
            // PR 上拿不到 same，手動重跑也拿不到。
            "  if: github.event_name == 'push' && github.run_attempt == 1\n",
            "  continue-on-error: true\n",
            "  timeout-minutes: 2\n",
            "  GH_TOKEN: ${{ github.token }}\n",
            "  run: bash scripts/ci-same-as-pr.sh\n",
        ],
    );
    for step in &steps[2..] {
        let cond = step.lines().find(|l| l.starts_with("        if: "));
        let cond = cond.unwrap_or_else(|| panic!("這步沒有 if：\n{step}"));
        assert!(
            cond.contains("steps.same.outputs.same != 'true'") && !cond.contains("||"),
            "這步沒帶「不必重跑就跳過」的條件：\n{step}"
        );
    }
    assert!(
        steps[2..].iter().any(|s| s.starts_with("name: 測試\n")),
        "沒有「測試」那步"
    );

    // 腳本認的關名、步驟名、檔名跟這份設定要一致；改了一邊會變成每次都照跑。
    let script = std::fs::read_to_string(repo_file("scripts/ci-same-as-pr.sh")).unwrap();
    has(
        &script,
        &[
            ".name == \"test\"",
            ".name == \"測試\"",
            "startswith(\"省一輪\")",
            ".path == \".github/workflows/ci.yml\"",
        ],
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
