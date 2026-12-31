//! 逐條判完成條件的證據站不站得住（`worker/proof.rs`）：哪些寫法算「說自己跑過」、怎樣算真的跑過、站不住時怎麼改判；
//! 「只差檢查結果」的標記站不站得住。
//! 只測純函式；整輪（請 AI 補、紀錄從哪來、停下）在 `worker_criteria.rs`。
//! 保護不到：檢查照改動挑測試的專案，標 `github`、`local` 的測試這次有沒有真的跑到（只在題目講，`prompt_parts.rs` 守那句）；證據的內容對不對（輸出是不是真的長那樣）、參數不同（跑 A 測試寫成 B）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::worker::message::{CriteriaSaid, FormSaid, OnlyChecks, OrderCriteria, SaidCheck};
use foreman::worker::proof::{Against, Gap, Why, gaps, say, settle};
use foreman_core::criteria::{ByChecks, NamedRun, RunPlace, Verdict};
use worker_common::{order, sh};

fn check(verdict: Verdict, evidence: &str) -> SaidCheck {
    SaidCheck {
        quote: "甲".to_string(),
        verdict,
        evidence: evidence.to_string(),
        only_checks: None,
    }
}

/// 只比有沒有跑過：這一格沒有等檢查能回答，也沒有程式查過的。
fn ran_only(ran: Option<&[String]>) -> Against<'_> {
    Against {
        ran,
        ..Against::default()
    }
}

/// 一條「達到」、證據是 `evidence`、只跑過 `ran` 時，說跑過卻沒有的指令。
fn missing(evidence: &str, ran: &[&str]) -> Option<String> {
    let ran: Vec<String> = ran.iter().map(ToString::to_string).collect();
    let found = gaps(&[check(Verdict::Met, evidence)], ran_only(Some(&ran)));
    found.into_iter().next().map(|g| match g.why {
        Why::NotRun(cmd) => cmd,
        other => panic!("不是沒跑過：{other:?}：{evidence}"),
    })
}

#[test]
fn blank_evidence_is_a_gap_for_every_verdict() {
    for v in [Verdict::Met, Verdict::NotMet, Verdict::CantTell] {
        for blank in ["", "  \n\t", "\u{3000}\u{3000}"] {
            let said = [check(v, "看了 a.rs:3"), check(v, blank)];
            let want = vec![Gap {
                at: 1,
                why: Why::Empty,
            }];
            assert_eq!(gaps(&said, ran_only(None)), want, "{v:?} {blank:?}");
        }
    }
}

/// 紀錄是空的時，這幾句抓得到（在說自己跑過），回的是哪個指令。
#[test]
fn these_say_i_ran_it() {
    for (evidence, cmd) in [
        ("本機跑 cargo test 全過", "cargo test"),
        ("已跑 cargo test", "cargo test"),
        ("`cargo test` 最後一行 ok", "cargo test"),
        ("重跑 cargo test 全過", "cargo test"),
        ("看了 a.rs，自己跑 cargo test", "cargo test"),
        ("- 自己跑 cargo test 全過", "cargo test"),
        ("1. 重跑一次 cargo test 全過", "cargo test"),
        (
            "我自己跑了一次 bash scripts/check.sh",
            "bash scripts/check.sh",
        ),
        ("實際執行 cargo test", "cargo test"),
        ("`cargo test` 跑過", "cargo test"),
        ("cargo test 跑完全部通過", "cargo test"),
        ("這次在專案根目錄重跑 cargo test", "cargo test"),
        (
            "自己跑 bash scripts/check.sh 和 cargo test 全過",
            "bash scripts/check.sh、cargo test",
        ),
        (
            "TODO_FILE=/tmp/t.json python3 -m todo list 印出兩行",
            "python3 -m todo list",
        ),
        (
            "自己跑 bash scripts/check.sh，最後一行「全部過（共 35 個，跳過 0 個）」",
            "bash scripts/check.sh",
        ),
        ("自己跑bash scripts/check.sh", "bash scripts/check.sh"),
        (
            "`cargo test --locked` 印出 30 passed",
            "cargo test --locked",
        ),
        ("看了 a.rs。實際執行 npm test 全過", "npm test"),
        ("看了 a.rs。跑 cargo test 全過", "cargo test"),
        ("程式改在 a.rs。自己跑 cargo test 全過", "cargo test"),
        ("程式改在 a.rs。我跑 cargo test 全過", "cargo test"),
        ("程式改在 a.rs。親手跑 cargo test 全過", "cargo test"),
        ("程式改在 a.rs。手動跑 cargo test 全過", "cargo test"),
        ("`cargo test` exit 0", "cargo test"),
        ("`cargo test`：exit 0", "cargo test"),
        ("`cargo test` (exit code: 0)", "cargo test"),
        ("`cargo test` exit=0", "cargo test"),
        ("`pytest tests/test_a.py` rc=0", "pytest tests/test_a.py"),
        (
            "FOREMAN_CHECKS=py bash scripts/check.sh 結束碼 0",
            "bash scripts/check.sh",
        ),
        (
            "跑 python3 -m todo；再跑 make lint",
            "python3 -m todo、make lint",
        ),
    ] {
        assert_eq!(missing(evidence, &[]).as_deref(), Some(cmd), "{evidence}");
        assert_eq!(
            missing(evidence, &["ls -la"]).as_deref(),
            Some(cmd),
            "{evidence}"
        );
    }
}

/// 紀錄是空的也不抓：沒在說自己跑過、或認不準。前十句是真的審查寫過的證據。
#[test]
fn these_are_left_alone() {
    for evidence in [
        "todo/cli.py 第 1 行、第 65 行",
        "README.md 第 20 行就是這一行，# 跟上面幾行對齊",
        "grep 只在 README.md 第 30 行找到 tally-20，文字相符；tally-19 在第 29 行。",
        "git diff 看到 README 在 tally-5 那行下面多了 tally-6 那行，# 跟上面幾行對齊",
        "changes.txt 裡 README.md 第 17 行，也就是 tally-4 那行下面，多了「python3 -m todo tally-5           # 跟 tally-3 一樣，印沒做完、做完了各幾件」。",
        "手動跑印出兩行 0 件，結束碼 0，暫存資料夾裡沒有產生檔；test_tally6_empty 通過",
        "本地沒有 main 分支，改用 git diff --stat HEAD（HEAD 就是 main 最新的 a2bc620），只列出這三個檔",
        "test_tally10_empty 通過；手動用空的 TODO_FILE 跑，印出兩行 0 件、exit 0，資料夾裡沒有產生檔案",
        "照原文跑，最後一行是「全部過（共 106 個，跳過 0 個）」。改動裡新加的測試剛好 3 支；開工前的 103 個是 PR 說明記的，這一格沒有重跑開工前的版本。",
        "跑 tail -n 6 README.md，最後兩行依序是「VSCode 來過 29」「小修走過 30」，中間沒有空行",
        // 別人跑的
        "CI 跑過 cargo test，全過",
        "審程式那格跑過 bash scripts/check.sh",
        "PR 說明記錄跑 cargo test 全過",
        "作者跑過 cargo test，全過",
        "作者自己跑 cargo test 全過",
        "合併前的自動檢查跑過 cargo test，全過",
        "前一輪跑過 cargo test",
        "另一個 AI 跑過 bash scripts/check.sh",
        "這是別人跑的 cargo test，結果全過",
        "使用者跑過 docker compose up",
        // 跑了一支，轉述它裡面又叫了什麼
        "裡面跑 cargo test 印 30 passed",
        "其中 cargo test 全過",
        "輸出 node --test 全過",
        // 在講程式、條件
        "按下〔推送〕時執行 git push --force-with-lease",
        "程式先跑 git fetch 再比對",
        "push() 執行 git push 之前先查金鑰",
        "這支腳本執行 docker build 再推",
        "bash scripts/check.sh 執行 cargo test",
        "工人執行 git push 失敗時印錯誤",
        "`npm install` 的結果快取起來",
        "docs 要求執行 docker compose up",
        "條件說的是跑 npm test 要全過",
        "cargo test 作者跑過",
        "`cargo test` 由作者跑過，全過",
        "作者在本機，跑過 cargo test",
        "作者自己跑 bash scripts/check.sh 和 cargo test 全過",
        "使用者用 bash scripts/check.sh 和 cargo test 全過",
        "看了那段程式，先執行 git fetch，再執行 git push",
        "按下按鈕後，執行 git push --force-with-lease",
        "在測試裡執行 git push 用的是假的遠端",
        "`git push` 失敗時印錯誤",
        "用 bash scripts/check.sh 和 cargo test 全過",
        // 主詞在前一小句，或在講程式
        "程式先檢查金鑰，再跑 git push",
        "按下按鈕後，跑 git push --force-with-lease",
        "同事在本機，跑過 cargo test",
        "在推送之前先跑 git fetch",
        "`cargo test` 由同事跑過",
        "`git push` 失敗就印錯誤",
        "`git push` 的輸出留在紀錄裡",
        "`npm install` 跑完才跑 npm test",
        "推送失敗時，重新執行 git push",
        "按下按鈕後，在本機執行 git push",
        "失敗後，重跑 npm test",
        "程式先查金鑰。再跑 git push",
        "程式先查金鑰；再跑 git push",
        "`git push` 失敗印錯誤",
        "`git push` 前先印提示",
        "`git push` 之前先印提示",
        "`git push` 成功印網址",
        "`git push` 完成印網址",
        "看了那段程式碼。再跑 git push",
        "看了 a.rs。再跑 git push",
        "`git push` 出錯印錯誤",
        "`git push` 若失敗印錯誤",
        "`git push` 錯誤輸出留在紀錄裡",
        "程式先 fetch。重跑 git push",
        "程式查金鑰。這次跑 git push",
        "程式查金鑰。`git push` 印錯誤",
        "這支腳本查金鑰。跑 git push",
        "程式先 fetch。跑 git push，推到自己的分支",
        "程式先查金鑰。這次跑 git push 推到自己的分支",
        "按下〔推〕。`git push` 印網址，我照著看",
        "`git push` 失敗 exit 1",
        "`git push` 被擋 exit 1",
        "`cargo test` 由同事跑過 exit 0",
        "`npm test` 裡面呼叫 process.exit",
        "`git push || exit 1`",
        "`git push && exit 1`",
        "`git push; exit 1`",
        // 指令自己的參數裡有 exit
        "`npm test -- --exit`",
        "`npm test -- --exit 1`",
        "`node exit.js`",
        "`git commit -m \"exit 1\"`",
        "`git commit -m exit`",
        "bash scripts/exit.sh",
        "作者跑過 bash scripts/check.sh。cargo test 全過",
        "裡面查金鑰。跑 git push",
        "工人查金鑰。跑 git push",
        "按下〔推〕。跑 git push",
        "服務查金鑰。跑 git push",
        "流程查金鑰。跑 git push",
        "按鈕查金鑰。跑 git push",
        "畫面轉圈。跑 git push",
        "先 fetch。跑 git push",
        "程式先 fetch。跑 git push",
        // 只查語法的：照實寫也對不到別的，不比
        "自己跑 `bash -n`: 語法正確",
        "自己跑 `bash -n`, 語法正確",
        "自己跑 bash -n.",
        "自己跑 `bash -n`; 語法正確",
        "自己跑 `bash -n`! 好",
        "自己跑 `bash -n`，語法正確",
        "跑 `bash -n` 檢查 scripts/check.sh",
        "自己跑 bash -n scripts/check.sh 語法正確",
        // 沒跑
        "沒有跑 docker compose up",
        "這裡無法執行 npm test",
        // 檔案裡寫的
        "在 scripts/check.sh 執行 bash scripts/lint.sh",
        "`src/push.rs:40` 執行 git push 之前先查金鑰",
        "程式第 40 行執行 git push 之前先查金鑰",
        "程式第 3-8 行執行 git push 之前先查金鑰",
        "README 教使用者執行 docker compose up",
        // 認不出是跑哪一個
        "跑 bash <腳本>",
        "跑在 node 24 上",
        "執行 rebash x.sh",
        // 只提到指令，沒說跑
        "`cargo test` 是專案的檢查指令",
    ] {
        assert_eq!(missing(evidence, &[]), None, "{evidence}");
    }
}

/// 證據說跑過左邊、真的下過右邊：算跑過。
#[test]
fn these_really_ran() {
    let script = "自己跑 bash scripts/check.sh";
    let test = "自己跑 cargo test -p a";
    for (evidence, line) in [
        (
            "自己跑 bash scripts/check.sh 跑 cargo test",
            "bash scripts/check.sh",
        ),
        (script, "git bisect run bash scripts/check.sh"),
        (script, "git rebase --exec \"bash scripts/check.sh\" HEAD~2"),
        (script, "cat scripts/check.sh | bash -s small"),
        (
            "跑 pytest tests/test_a.py",
            "pytest -k \"(a or b) and c\" -q tests/test_a.py",
        ),
        (
            test,
            "find crates -name Cargo.toml -exec cargo test --manifest-path {} \\;",
        ),
        ("跑 npm test", "npm --prefix=\"$(pwd)/web\" test"),
        // 腳本裡面又叫的不必另外找得到
        (
            "自己跑 bash scripts/check.sh；cargo test 全過",
            "bash scripts/check.sh",
        ),
        (
            "自己跑 bash scripts/check.sh，cargo test 印 30 passed",
            "bash scripts/check.sh",
        ),
        (
            "自己跑 bash scripts/check.sh 和 cargo test 那一步全過",
            "bash scripts/check.sh",
        ),
        (
            "自己跑 bash scripts/check.sh 執行 cargo test",
            "bash scripts/check.sh",
        ),
        (
            script,
            "PATH=\"$(ls -d ~/x/*/bin | tail -1):$PATH\" bash scripts/check.sh",
        ),
        (script, "X=$(cat f) bash scripts/check.sh"),
        (script, "timeout $(echo 60) bash scripts/check.sh"),
        (script, "bash $(ls scripts/check.sh)"),
        (script, "bash \"$(find . -name check.sh | head -1)\""),
        // 交給別支跑
        (script, "ls scripts/*.sh | xargs -n1 bash"),
        (script, "find scripts -name 'check.sh' -exec bash {} \\;"),
        (script, "cat scripts/check.sh | bash"),
        (
            "`pytest tests/test_a.py::test_x` 印 1 passed",
            "pytest tests/test_a.py -q",
        ),
        ("自己跑 npm run test", "npm test"),
        ("自己跑 npm test", "npm run test"),
        (script, "bash scripts/check.sh"),
        (script, "cd web && ./scripts/check.sh 2>&1 | tail -3"),
        (script, "X=1 timeout 60 bash /abs/scripts/check.sh > out"),
        (script, "if bash scripts/check.sh; then echo ok; fi"),
        (script, "(bash scripts/check.sh)"),
        // 結果放進變數、比對用的
        (script, "echo \"$(bash scripts/check.sh)\""),
        (script, "diff <(bash scripts/check.sh) want"),
        (script, "[ \"$(bash scripts/check.sh | tail -1)\" = ok ]"),
        (script, "echo `bash scripts/check.sh`"),
        // 變數、迴圈
        (script, "S=scripts/check.sh; bash \"$S\""),
        (script, "for s in check lint; do bash scripts/$s.sh; done"),
        (script, "for s in scripts/*.sh; do bash $s; done"),
        // 沒講明是自己跑的那支不比，後面轉述它印了什麼的也不比
        (
            "重新執行 bash scripts/check.sh，cargo test 印 30 passed",
            "bash scripts/check.sh",
        ),
        (
            "看了 a.rs，重跑 `bash scripts/check.sh`，結束碼 0；`cargo test` 全過",
            "bash scripts/check.sh",
        ),
        (
            "`bash scripts/check.sh` 前 35 個全過，cargo test 全過",
            "bash scripts/check.sh",
        ),
        (
            "自己跑 bash scripts/check.sh 沒有失敗，cargo test 全過",
            "bash scripts/check.sh",
        ),
        (
            "自己跑 ./scripts/check.sh，cargo test 全過",
            "./scripts/check.sh",
        ),
        ("自己跑 just check，cargo test 全過", "just check"),
        (
            "小檢查全綠；`cargo test` 印 30 passed",
            "bash scripts/checks.sh small",
        ),
        ("全套檢查通過。cargo test 全過", "bash scripts/check.sh"),
        (
            "重新執行整套，cargo test 印 30 passed",
            "bash scripts/check.sh",
        ),
        ("`make` 全過，cargo test 印 30 passed", "make"),
        (
            "scripts/check.sh 沒有紅，cargo test 全過",
            "scripts/check.sh",
        ),
        ("./check 沒有紅，cargo test 全過", "./check"),
        (
            "全套 `bash scripts/check.sh` 通過；`cargo test` 印 30 passed",
            "bash scripts/check.sh",
        ),
        ("cargo clippy 沒有紅；npm test 全過", "cargo clippy"),
        // 前面自己跑過，後面那句在講程式
        (
            "自己跑 bash scripts/check.sh。程式先查金鑰。然後跑 git push",
            "bash scripts/check.sh",
        ),
        (
            "自己跑 bash scripts/check.sh；腳本先編譯。再跑 cargo test",
            "bash scripts/check.sh",
        ),
        // 輸出寫到檔，緊黏著也一樣
        (script, "S=scripts/check.sh; bash \"$S\">/tmp/o.log"),
        (script, "S=scripts/check.sh; bash 2>/dev/null \"$S\""),
        (
            script,
            "for s in check lint; do bash scripts/$s.sh>/tmp/$s.log; done",
        ),
        (script, "cat scripts/check.sh | bash >\"$OUT\""),
        (script, "cat scripts/check.sh | bash > \"$OUT\""),
        (script, "cat scripts/check.sh | bash 2>/dev/null"),
        (script, "S=scripts/check.sh; timeout 60 \"$S\">/tmp/o"),
        // 一批檔
        (script, "bash scripts/*.sh"),
        (script, "timeout 60 bash scripts/chec*.sh"),
        (script, "bash scripts/{check,lint}.sh"),
        (script, "bash scripts/{check,lint}.sh>/tmp/o"),
        (script, "bash scripts/{x/check,lint}.sh"),
        (script, "bash scripts/chec?.sh"),
        (script, "bash scripts/chec[k].sh"),
        (script, "ls scripts/check.sh; bash scripts/*"),
        (script, "timeout 60 bash scripts/*"),
        (script, "timeout 60 bash pkg*/scripts/check*.sh"),
        (script, "timeout 9 bash scripts/[!l]*"),
        (script, "bash scripts/{check,lint}.{sh,bash}"),
        (script, "timeout 60 bash {scripts,tools}/*"),
        ("自己跑 pytest tests/test_a.py", "uv run pytest tests/*"),
        ("自己跑 pytest tests/test_a.py", "uv run pytest */tests/*"),
        (
            "自己跑 pytest tests/test_a.py",
            "bash -c 'uv run pytest tests/*'",
        ),
        (
            "自己跑 pytest tests/test_a.py",
            "uv run pytest crates/a*/tests/test_*.py",
        ),
        (script, "for s in scripts/*; do timeout 60 bash $s; done"),
        // 參數裡有變數
        (script, "S=scripts/check.sh; timeout 60 \"$S\""),
        (script, "S=scripts/check.sh; env A=1 bash -c \"bash $S\""),
        (
            script,
            "for s in check lint; do timeout 60 ./scripts/$s.sh; done",
        ),
        (
            "自己跑 pytest tests/test_a.py",
            "T=tests/test_a.py; pytest -n 4 \"$T\"",
        ),
        (
            "自己跑 pytest tests/test_a.py",
            "T=tests/test_a.py; uv run python -m pytest \"$T\"",
        ),
        (script, "S=scripts/check.sh; timeout 60 bash \"$S\""),
        (
            script,
            "for s in check lint; do uv run bash scripts/$s.sh; done",
        ),
        (
            "自己跑 pytest tests/test_a.py",
            "T=tests/test_a.py; uv run pytest \"$T\" -q",
        ),
        (
            "自己跑 python tools/gen.py",
            "F=tools/gen.py; docker compose run --rm app python $F",
        ),
        (test, "cargo test --locked -p b"),
        (test, "out=$(cargo +nightly test 2>&1); echo \"$out\""),
        (test, "cargo \\\n  test"),
        (
            test,
            "python3 -c \"import subprocess; subprocess.run(['cargo','test'])\"",
        ),
    ] {
        assert_eq!(missing(evidence, &[line]), None, "{line}");
        assert_eq!(missing(evidence, &["ls", line]), None, "{line}");
    }
}

/// 只讀過、只設過變數、跑的是別支：不算。拿掉 `READERS` 前幾列會紅。
#[test]
fn these_did_not_run_it() {
    for line in [
        "true # bash scripts/check.sh",
        "git diff main -- scripts/check.sh",
        "git show HEAD:scripts/check.sh",
        "bash -n scripts/check.sh",
        "shellcheck scripts/check.sh",
        "chmod +x scripts/check.sh",
        "for f in scripts/check.sh; do cat $f; done",
        "find scripts -name check.sh -exec cat {} \\;",
        "cat scripts/check.sh",
        "grep -n x scripts/check.sh | head",
        "sed -n 1,20p scripts/check.sh && ls",
        "/bin/cat scripts/check.sh",
        "x=$(cat scripts/check.sh)",
        "test -f scripts/check.sh",
        "# bash scripts/check.sh",
        "uv run pytest -q; cat scripts/check.sh",
        "uv run pytest tests/*.py",
        "timeout 60 bash scripts/lint*.sh",
        "docker ps --format '{{.Names}}'",
        "cargo fmt -- *",
        "python3 -c \"print(2 * 3)\"",
        "cat scripts/check.sh; cargo test > \"$OUT\"",
        "S=scripts/check.sh; echo \"$S\"",
        "bash scripts/precheck.sh",
        "bash scripts/check.shx",
        "bash \"$OTHER\"",
    ] {
        let got = missing("自己跑 bash scripts/check.sh", &[line]);
        assert_eq!(got.as_deref(), Some("bash scripts/check.sh"), "{line}");
    }
    assert!(missing("跑過 cargo test", &["cargo build", "npm test"]).is_some());
    // 一整個資料夾只對檔名，不對子指令。
    assert!(missing("自己跑 git push", &["git add src/*"]).is_some());
}

/// 沒有完整紀錄時不比；沒達到、看不出來的也不比。
#[test]
fn only_met_is_compared_and_only_with_a_record() {
    let said = "自己跑 bash scripts/check.sh";
    assert!(gaps(&[check(Verdict::Met, said)], ran_only(None)).is_empty());
    for v in [Verdict::NotMet, Verdict::CantTell] {
        assert!(
            gaps(&[check(v, said)], ran_only(Some(&[]))).is_empty(),
            "{v:?}"
        );
    }
}

/// 改判後的字：為什麼、怎麼辦、原本的證據；另外兩種判定不動。
#[test]
fn settling_turns_met_into_cant_tell_and_keeps_the_rest() {
    let mut o = order("審", sh("true"));
    let items = ["甲", "乙", "丙", "丁"].map(str::to_string).to_vec();
    o.criteria = Some(OrderCriteria { version: 1, items });
    let said = vec![
        check(Verdict::Met, ""),
        check(Verdict::Met, "自己跑 bash x.sh"),
        check(Verdict::NotMet, " "),
        check(Verdict::Met, "a.rs:3"),
    ];
    let found = gaps(&said, ran_only(Some(&[])));
    assert_eq!(say(&found).len(), 3);
    let mut crit = CriteriaSaid {
        criteria: None,
        check: Some(said),
    };
    let changed = settle(&o, &mut crit, &mut FormSaid::default(), &found);
    assert_eq!(
        changed,
        [
            "第 1 條的「達到」當成看不出來",
            "第 2 條的「達到」當成看不出來"
        ]
    );
    let got: Vec<(Verdict, String)> = (crit.check.unwrap().into_iter())
        .map(|c| (c.verdict, c.evidence))
        .collect();
    let want = [
        (
            Verdict::CantTell,
            "AI 填了「達到」卻沒寫證據，所以程式當成看不出來。條件不用改；按〔重試〕會照步驟表重做再審一次。",
        ),
        (
            Verdict::CantTell,
            "AI 說跑過 bash x.sh，但這次審查的紀錄裡沒有真的跑過（沒下過，或每次都被安全規則擋下），所以程式當成看不出來。條件不用改；按〔重試〕會照步驟表重做再審一次。AI 原本寫的證據：自己跑 bash x.sh",
        ),
        (Verdict::NotMet, "AI 沒寫原因"),
        (Verdict::Met, "a.rs:3"),
    ];
    assert_eq!(got, want.map(|(v, e)| (v, e.to_string())));
}

/// 條件是 `item`、標了 `rest` 與 `runs`（指令、哪裡、哪一行）時，標記站不住的原因；`ran` 是真的跑過的。
fn mark(
    item: &str,
    rest: &str,
    runs: &[(&str, RunPlace, &str)],
    script_changed: bool,
    ran: Option<&[String]>,
) -> Option<String> {
    mark_left(item, rest, runs, script_changed, ran, &[])
}

/// 同 `mark`，另外帶最近一次跑檢查留給 GitHub 的關名（`left`）。
fn mark_left(
    item: &str,
    rest: &str,
    runs: &[(&str, RunPlace, &str)],
    script_changed: bool,
    ran: Option<&[String]>,
    left: &[&str],
) -> Option<String> {
    let mut said = check(Verdict::CantTell, "看不到 GitHub 的結果");
    let runs = runs.iter().map(|(command, place, at)| NamedRun {
        command: (*command).to_string(),
        place: *place,
        at: (*at).to_string(),
    });
    said.only_checks = Some(ByChecks {
        rest: rest.to_string(),
        runs: runs.collect(),
    });
    let only = OnlyChecks {
        script: Some("scripts/checks.sh".to_string()),
        script_changed,
        left: left.iter().map(ToString::to_string).collect(),
    };
    let against = Against {
        items: &[item.to_string()],
        only_checks: Some(&only),
        ran,
        skip: &[],
    };
    let found = gaps(&[said], against);
    assert!(found.len() <= 1, "{found:?}");
    found.into_iter().next().map(|g| match g.why {
        Why::Mark(why) => why,
        other => panic!("不是標記的問題：{other:?}"),
    })
}

/// 這次的測試留給 GitHub 跑（這台只查了排版和語法）：點名的指令不能算這台跑到，填 github 的照收、自己跑過的照收。
/// 拿掉 `proof.rs` 那道，填 local 的那列會紅。
#[test]
fn with_tests_left_to_github_nothing_counts_as_run_here() {
    use RunPlace::{Github, Local};
    let small = "`bash scripts/checks.sh small` 結束碼 0";
    let left = ["test", "rust (1)"];
    let local = [("bash scripts/checks.sh small", Local, "scripts/checks.sh:3")];
    let why =
        mark_left(small, "沒有其餘部分", &local, false, None, &left).expect("填 local 該站不住");
    assert!(why.contains("這次的測試留給 GitHub 跑"), "{why}");
    let github = [(
        "bash scripts/checks.sh small",
        Github,
        ".github/workflows/ci.yml:12",
    )];
    assert_eq!(
        mark_left(small, "沒有其餘部分", &github, false, None, &left),
        None
    );
    assert_eq!(
        mark(small, "沒有其餘部分", &local, false, None),
        None,
        "沒留東西給 GitHub 的照舊收 local"
    );
}

/// 「只差檢查結果」的標記：查得出有沒有寫的三道，拿掉哪一道都有一列紅。
#[test]
fn a_mark_needs_the_rest_and_who_runs_each_command() {
    use RunPlace::{Github, Local};
    const A: &str = "cargo test --locked -p foreman --test all a::";
    const B: &str = "cargo test --locked -p foreman --test all b::";
    let two = format!("跑 `{A}` 與 `{B}` 全過");
    let comma = format!("`{A}`, `{B}` 全過");
    let yml = ".github/workflows/ci.yml:12";
    let small = "`bash scripts/checks.sh small` 結束碼 0";
    let none = "沒有其餘部分";
    // 工作 32 那種：沒點名哪個指令，其餘部分自己跑過。
    let loose = "fmt 與 clippy 結束碼 0，這件工作的檢查全部過";
    let ran = ["cargo fmt --all --check".to_string()];
    let said_fmt = "自己跑 `cargo fmt --all --check`，結束碼 0";

    // 站得住的。
    type Row<'a> = (
        &'a str,
        &'a str,
        &'a str,
        Vec<(&'a str, RunPlace, &'a str)>,
        bool,
    );
    let quoted = format!("`{A}`");
    let good: Vec<Row> = vec![
        ("沒點名指令", loose, said_fmt, vec![], false),
        (
            "點名的由 GitHub 跑到",
            small,
            none,
            vec![("bash scripts/checks.sh small", Github, yml)],
            false,
        ),
        (
            "點名的由這台電腦跑到",
            small,
            none,
            vec![("bash scripts/checks.sh small", Local, "scripts/checks.sh:3")],
            false,
        ),
        (
            "兩個測試檔都交代了",
            &two,
            none,
            vec![(A, Github, yml), (B, Local, "x.sh:1")],
            false,
        ),
        (
            "中間是半形逗號、都交代了",
            &comma,
            none,
            vec![(A, Github, yml), (B, Github, yml)],
            false,
        ),
        (
            "連反引號一起抄",
            &format!("`{A}` 全過"),
            none,
            vec![(&quoted, Github, yml)],
            false,
        ),
        (
            "自己跑過、後面接 rc=0",
            "`cargo fmt --all --check` 結束碼 0",
            "自己跑 `cargo fmt --all --check` rc=0",
            vec![],
            false,
        ),
        (
            "改了檢查腳本、由 GitHub 跑到",
            small,
            none,
            vec![("bash scripts/checks.sh small", Github, yml)],
            true,
        ),
    ]
    .into_iter()
    .map(|(w, i, r, runs, c)| {
        (
            w,
            Box::leak(i.to_string().into_boxed_str()) as &str,
            r,
            runs,
            c,
        )
    })
    .collect();
    for (what, item, rest, runs, changed) in &good {
        assert_eq!(mark(item, rest, runs, *changed, Some(&ran)), None, "{what}");
    }

    // 站不住的。
    let bad: Vec<(Row, &str)> = vec![
        (
            (
                "條件沒提到檢查",
                "按鈕是藍色的",
                "看了 a.css:3",
                vec![],
                false,
            ),
            "沒提到檢查",
        ),
        (
            (
                "沒寫其餘部分",
                small,
                " ",
                vec![("bash scripts/checks.sh small", Github, yml)],
                false,
            ),
            "rest 沒寫",
        ),
        (
            (
                "沒說哪一行",
                small,
                none,
                vec![("bash scripts/checks.sh small", Github, " ")],
                false,
            ),
            "哪個檔的哪一行",
        ),
        (
            ("指令沒說是哪個檢查跑到的", small, none, vec![], false),
            "bash scripts/checks.sh small 沒交代",
        ),
        (
            (
                "兩個測試檔只交代一個",
                &two,
                none,
                vec![(A, Github, yml)],
                false,
            ),
            B,
        ),
        (
            (
                "半形逗號、只交代第一個",
                &comma,
                none,
                vec![(A, Github, yml)],
                false,
            ),
            B,
        ),
        (
            (
                "少抄一個參數",
                small,
                none,
                vec![("bash scripts/checks.sh", Github, yml)],
                false,
            ),
            "沒交代",
        ),
        (
            (
                "認不出參數",
                "`bash -n x.sh` 結束碼 0",
                none,
                vec![("bash -n x.sh", Github, yml)],
                false,
            ),
            "認不出參數",
        ),
        (
            (
                "改了檢查腳本、說是這台電腦跑到",
                small,
                none,
                vec![("bash scripts/checks.sh small", Local, "scripts/checks.sh:3")],
                true,
            ),
            "主分支那版",
        ),
        (
            (
                "說自己跑過、紀錄裡沒有",
                loose,
                "自己跑 `cargo clippy --locked`，結束碼 0",
                vec![],
                false,
            ),
            "cargo clippy",
        ),
    ];
    for ((what, item, rest, runs, changed), words) in &bad {
        let why = mark(item, rest, runs, *changed, Some(&ran));
        let why = why.unwrap_or_else(|| panic!("{what}：當成站得住"));
        assert!(why.contains(words), "{what}：{why}");
    }
    // 紀錄不完整的不比有沒有跑過，其他幾道照查。
    let unsure = "自己跑 `cargo clippy --locked`，結束碼 0";
    assert_eq!(mark(loose, unsure, &[], false, None), None);
    assert!(mark(small, unsure, &[], false, None).is_some());
}

/// 標記跟達到、沒達到一起交的不看；這一格沒有等檢查能回答的，看不出來照舊只查有沒有寫原因。
#[test]
fn a_mark_only_counts_with_cant_tell_where_the_ci_step_can_answer() {
    let marked = |v| SaidCheck {
        only_checks: Some(ByChecks {
            rest: String::new(),
            runs: Vec::new(),
        }),
        ..check(v, "看了 a.rs:3")
    };
    let items = ["檢查全過".to_string()];
    let only = OnlyChecks::default();
    for (verdict, only, wrong) in [
        (Verdict::CantTell, Some(&only), true),
        (Verdict::CantTell, None, false),
        (Verdict::Met, Some(&only), false),
        (Verdict::NotMet, Some(&only), false),
    ] {
        let against = Against {
            items: &items,
            only_checks: only,
            ..Against::default()
        };
        assert_eq!(
            !gaps(&[marked(verdict)], against).is_empty(),
            wrong,
            "{verdict:?}"
        );
    }
}
