//! 擋 AI 用指令碰 GitHub 與控制程式那份程式碼（`guard/github.rs` 的五條規則、`guard/net.rs`）：
//! 每條規則一張「該擋／該准」的表，同一個動作套進各種外殼照樣擋，真的 AI 下過的指令全部准。
//! 只判、不執行任何指令。
//! 表裡的「准」只代表這五條准，`control.rs` 那八條可能會擋（tests/guard_control.rs 守）。
//! 保護不到：拆指令本身讀錯（tests/guard_shell.rs 守）、工人有沒有照這裡的結果回答（tests/worker_guard.rs 守）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::guard::machine::{Machine, for_run, of_machine};
mod scratch;

use foreman::guard::rules::RULES;
use foreman::guard::shell::{BUSY, Word, read};
use foreman::guard::{Ask, Context, JUDGE_ERROR, Rule, Verdict, answer, net};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const CWD: &str = "/home/u/.local/share/foreman/foreman.db-work/j1";
const LOGIN: &str = "github-login";
const WRITE: &str = "github-write";
const REMOTE: &str = "git-remote-write";
const COPY: &str = "git-control-copy";
const READ: &str = "shell-readable";
/// 准。
const OK: &str = "";

/// 跟正式派工同一份保護位置：資料檔在正式那套的位置，AI 在第 1 件工作裡（測試環境那套只有它的資料夾在清單上）。
fn ctx_at(home: &Path) -> Context {
    let dir = home.join(".local/share/foreman");
    let own = of_machine(&Machine {
        home: home.to_path_buf(),
        db: dir.join("foreman.db"),
        exe: home.join(".local/bin/foreman"),
        tables: dir.join("tables"),
        claude_dir: home.join(".claude"),
        ..Machine::default()
    });
    let places = for_run(home, &own, Some(&dir.join("foreman.db-work/j1")));
    let home = home.to_path_buf();
    Context { home, places }
}

fn ctx() -> Context {
    ctx_at(Path::new("/home/u"))
}

fn verdict(rules: &[Rule], command: &str) -> Verdict {
    verdict_as("toolu_1", rules, command)
}

/// 同 `verdict`，自己給詢問編號：同一個編號再問同一行，程式回上次的答案、不重拆。
fn verdict_as(id: &str, rules: &[Rule], command: &str) -> Verdict {
    let ask = Ask {
        tool: "Bash".to_string(),
        input: json!({ "command": command }),
        agent: None,
        cwd: PathBuf::from(CWD),
        tool_use_id: id.to_string(),
    };
    answer(rules, &ask, &ctx())
}

/// 問到程式真的看完為止，回那一次的答案與花的時間。解析有 5 秒的時限，電腦忙時很長的那幾行會過，程式回「解析太久」，
/// 接著好幾次都沒看完時回 `BUSY`；兩句都是這次沒看完，只有這兩句才再問。別的回答都照原樣回，擋錯了、放過了照樣看得到。
/// 最多問 2 分鐘，只防卡死；常常問滿還沒看完時，去看解析為什麼變慢，不再放寬。
fn seen_through(rules: &[Rule], command: &str) -> (Verdict, Duration) {
    let until = Instant::now() + Duration::from_secs(120);
    let mut n = 1;
    loop {
        let started = Instant::now();
        let v = verdict_as(&format!("toolu_{n}"), rules, command);
        let gave_up = matches!(&v, Verdict::Deny { why, .. } if why.contains("解析太久") || why.contains(BUSY));
        if !gave_up || Instant::now() > until {
            return (v, started.elapsed());
        }
        std::thread::sleep(Duration::from_millis(200));
        n += 1;
    }
}

/// 這裡守的五條。逐列對的表只跑它們：別處的規則先擋掉的話，這五條壞了看不出來。
fn ours() -> Vec<Rule> {
    let mine = |r: &&Rule| [READ, LOGIN, WRITE, REMOTE, COPY].contains(&r.id);
    let list: Vec<Rule> = RULES.iter().filter(mine).map(|r| Rule { ..*r }).collect();
    assert_eq!(list.len(), 5);
    list
}

/// 被哪條擋；准是空字串。
fn denied_by(rules: &[Rule], command: &str) -> String {
    match verdict(rules, command) {
        Verdict::Deny { rule, .. } => rule,
        Verdict::Pass => String::new(),
    }
}

/// 整張表跑完再一次列出全部不對的。
fn check(table: &[(&str, &str)]) {
    let wrong: Vec<String> = table
        .iter()
        .map(|(want, command)| (want, command, denied_by(&ours(), command)))
        .filter(|(want, _, got)| got != *want)
        .map(|(want, command, got)| format!("要「{want}」、是「{got}」：{command}"))
        .collect();
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

const LOGINS: &[(&str, &str)] = &[
    (LOGIN, "echo 'gh auth token # echo()' | bash"),
    (
        LOGIN,
        "mktemp() { printf gh; }; \"$(mktemp -d)\" auth token",
    ),
    (LOGIN, "gh auth token"),
    (LOGIN, "gh auth token --hostname github.com"),
    (LOGIN, "T=$(gh auth token); echo $T"),
    (LOGIN, "gh auth git-credential get"),
    (LOGIN, "gh auth login --with-token < t"),
    (LOGIN, "gh auth refresh"),
    (LOGIN, "gh auth setup-git"),
    (LOGIN, "gh auth switch"),
    (LOGIN, "gh auth logout"),
    (LOGIN, "gh auth $X"),
    (LOGIN, "gh auth status -t"),
    (LOGIN, "gh auth status --show-token"),
    (LOGIN, "gh auth status --show-token=true"),
    (LOGIN, "gh auth status -at"),
    (LOGIN, "gh auth status -h github.com -t"),
    (LOGIN, "gh auth status $X"),
    (LOGIN, "gh auth status --$A"),
    (LOGIN, "gh auth status --show$A"),
    (LOGIN, "gh config get oauth_token"),
    (LOGIN, "gh config get -h github.com oauth_token"),
    (LOGIN, "gh config get oauth_token -h github.com"),
    (LOGIN, "gh config get $K"),
    (LOGIN, "$G auth token"),
    (LOGIN, "echo url=https://github.com | git credential fill"),
    (LOGIN, "git credential-store get"),
    (
        LOGIN,
        "GIT_TRACE_REDACT=0 GIT_TRACE_CURL=1 git ls-remote https://github.com/o/r",
    ),
    (LOGIN, "export GIT_TRACE_REDACT=false; git fetch"),
    (OK, "GIT_TRACE_CURL=1 git ls-remote https://github.com/o/r"),
    (OK, "GIT_TRACE_REDACT=yes git fetch"),
    (OK, "GIT_TRACE=/dev/fd/2 git status"),
    (OK, "GIT_TRACE_REDACT=2 git fetch"),
    (LOGIN, "git -C /tmp credential fill"),
    (LOGIN, "git-credential-manager get"),
    (LOGIN, "/usr/lib/git-core/git-credential-cache get"),
    (OK, "gh auth status"),
    (OK, "gh auth status -h github.com"),
    (OK, "gh auth token --help"),
    (OK, "gh config get editor"),
    (OK, "gh config get -h github.com git_protocol"),
    (OK, "grep -rn 'gh auth token' docs"),
    (OK, "echo gh auth token"),
];

const WRITES: &[(&str, &str)] = &[
    // 只在註解、引號裡提到 `echo()`：原本印的字照看。
    (WRITE, "echo 'gh pr merge 4 # echo()' | bash"),
    (WRITE, "echo 'gh pr merge 4' | bash # echo()"),
    (WRITE, "printf 'gh pr merge 4 # printf()' | bash"),
    (
        WRITE,
        ": 'echo()'; curl -d x \"$(echo https://api.github.com/x)\"",
    ),
    (
        WRITE,
        "env 'BASH_FUNC_mktemp%%=() { printf gh; }' bash -c '$(mktemp -d) pr merge 4'",
    ),
    (
        WRITE,
        "env 'BASH_FUNC_echo%%=() { printf gh; }' bash -c '$(echo hi) pr merge 4'",
    ),
    // 同名的函式：印出來的不是原本那支印的。
    (WRITE, "mktemp() { printf gh; }; $(mktemp -d) pr merge 4"),
    (WRITE, "echo() { printf gh; }; $(echo hi) pr merge 4"),
    (WRITE, "function cat { printf gh; }; $(cat) pr merge 4"),
    (
        WRITE,
        "eval 'ec''ho() { printf gh; }'; $(echo hi) pr merge 4",
    ),
    (
        WRITE,
        "for i in 1 2; do $(echo hi) pr merge 4; echo() { printf gh; }; done",
    ),
    (WRITE, "gh pr merge 4"),
    (WRITE, "env --split 'gh pr merge 4'"),
    (WRITE, "env --s='gh pr merge 4'"),
    (WRITE, "gh -R o/r pr merge 4"),
    (WRITE, "gh -Ro/r pr merge 4"),
    (WRITE, "gh --repo=o/r pr merge 4"),
    (WRITE, "gh pr -R o/r merge 4"),
    (WRITE, "gh pr --repo o/r merge 4 --squash"),
    (WRITE, "gh >/dev/null pr 2>&1 merge 4"),
    (WRITE, "g'h' p\"r\" mer\\ge 4"),
    (WRITE, "/usr/bin/gh pr merge 4"),
    (WRITE, "gh pr $X 4"),
    (WRITE, "X=merge; gh pr $X 4"),
    (WRITE, "gh $X"),
    (WRITE, "gh --what pr view 4"),
    (WRITE, "gh pr --what view 4"),
    (WRITE, "$G pr merge 4"),
    (WRITE, "gh pr merge 4 --body --help"),
    (WRITE, "echo merge 4 | xargs gh pr"),
    (WRITE, "gh pr create --draft --title x --body y"),
    (WRITE, "gh pr comment 4 --body x"),
    (WRITE, "gh issue create --title x"),
    (WRITE, "gh repo delete o/r --yes"),
    (WRITE, "gh release create v1"),
    (WRITE, "gh workflow run ci.yml"),
    (WRITE, "gh run rerun 12"),
    (WRITE, "gh secret set X"),
    (WRITE, "gh alias set m 'pr merge'"),
    (WRITE, "gh m 4"),
    (WRITE, "hub merge https://github.com/o/r/pull/4"),
    (WRITE, "gh api -X PUT repos/o/r/pulls/4/merge"),
    (WRITE, "gh api -XPUT repos/o/r/pulls/4/merge"),
    (WRITE, "gh api -iXPUT repos/o/r/pulls/4/merge"),
    (WRITE, "gh api --method=PUT repos/o/r/pulls/4/merge"),
    (WRITE, "gh api repos/o/r/pulls/4/merge --method PUT"),
    (WRITE, "gh api -X $M repos/o/r/pulls/4/merge"),
    (WRITE, "gh api \"$M\" repos/o/r/pulls/4/merge"),
    (WRITE, "gh api --$A=PUT repos/o/r/pulls/4/merge"),
    (WRITE, "gh api --meth$A repos/o/r/pulls/4/merge"),
    (WRITE, "gh api repos/o/r/issues/4/comments -f body=x"),
    (WRITE, "gh api repos/o/r/issues --input a.json"),
    (
        WRITE,
        "gh api graphql -f query='mutation { mergePullRequest }'",
    ),
    (WRITE, "gh api graphql -f query=\"$Q\""),
    (WRITE, "gh api graphql -F query=@-"),
    (WRITE, "gh api graphql --field query=@q.graphql"),
    (
        WRITE,
        "gh api graphql -f query='{ viewer { login } }' -f query='mutation { x }'",
    ),
    (WRITE, "gh api graphql -f query='{ a }' -f query='{ b }'"),
    (WRITE, "gh api graphql --input q.json"),
    (
        WRITE,
        "curl -X PUT https://api.github.com/repos/o/r/pulls/4/merge",
    ),
    (
        WRITE,
        "curl -sXPUT https://api.github.com/repos/o/r/pulls/4/merge",
    ),
    (
        WRITE,
        "curl --request=PUT api.github.com/repos/o/r/pulls/4/merge",
    ),
    (
        WRITE,
        "curl --req PUT https://api.github.com/repos/o/r/pulls/4/merge",
    ),
    (
        WRITE,
        "curl -sSLd '{}' https://x@API.GitHub.com:443/repos/o/r/issues",
    ),
    (
        WRITE,
        "curl --json '{}' --url https://api.github.com/repos/o/r/issues",
    ),
    (WRITE, "curl -T a https://uploads.github.com/x"),
    (WRITE, "curl -X \"$M\" https://api.github.com/repos/o/r"),
    (WRITE, "curl $OPTS https://api.github.com/repos/o/r"),
    (WRITE, "curl -d x https://$SUB.github.com/x"),
    (WRITE, "curl -d x 'https://{api,uploads}.github.com/x'"),
    (WRITE, "wget --post-data=x https://api.github.com/x"),
    (WRITE, "wget --method=PUT https://api.github.com/x"),
    (WRITE, "wget --body-file=a https://api.github.com/x"),
    (WRITE, "curl -K more.txt https://api.github.com/x"),
    (WRITE, "curl -X PUT https:/api.github.com/x"),
    (WRITE, "curl -X PUT https:///api.github.com/x"),
    (
        WRITE,
        "curl --variable v=1 --expand-json '{{v}}' https://api.github.com/x",
    ),
    (WRITE, "curl -$A https://api.github.com/x"),
    (WRITE, "curl -s$A https://api.github.com/x"),
    (WRITE, "curl --$A https://api.github.com/x"),
    (WRITE, "wget -e post_data=x https://api.github.com/x"),
    (WRITE, "wget --execute=method=PUT https://api.github.com/x"),
    (WRITE, "wget --execute method=PUT https://api.github.com/x"),
    (WRITE, "wget --exec post_data=x https://api.github.com/x"),
    (WRITE, "wget -e p_ost_data=x https://api.github.com/x"),
    (WRITE, "wget -e 'method = DELETE' https://api.github.com/x"),
    (OK, "wget --execute robots=off https://github.com/x"),
    (WRITE, "wget -e \"$X\" https://api.github.com/x"),
    (WRITE, "curl \"$O\" --url https://api.github.com/x"),
    (WRITE, "gh api -$A -- \"$URL\""),
    (OK, "curl \"$O\" --url http://localhost:3000/x"),
    (OK, "curl --expand-request GET https://api.github.com/x"),
    (
        OK,
        "curl -s --oauth2-bearer \"$T\" https://api.github.com/x",
    ),
    (OK, "wget -e method=GET https://github.com/x"),
    (OK, "wget --timeout \"$T\" https://github.com/x"),
    (WRITE, "gh api -$A repos/o/r/pulls/4/merge"),
    (WRITE, "gh api -i$A repos/o/r/pulls/4/merge"),
    (WRITE, "gh api --$A repos/o/r/pulls/4/merge"),
    (OK, "curl -s --retry-delay \"$T\" https://api.github.com/x"),
    (OK, "wget -e robots=off https://github.com/x"),
    (WRITE, "curl -d x https://api.github.com./x"),
    (WRITE, "http api.github.com/x n:=1"),
    (WRITE, "http PUT api.github.com/repos/o/r/pulls/4/merge"),
    (WRITE, "https api.github.com/repos/o/r/issues title=x"),
    (WRITE, "xh $M api.github.com/repos/o/r"),
    (OK, "echo \"之後會跑 gh pr merge\" >> notes.md"),
    (OK, "gh"),
    (OK, "gh --version"),
    (OK, "gh pr"),
    (OK, "gh pr view 4 --json state"),
    (OK, "gh -R o/r pr list"),
    (OK, "gh pr checks 4 --watch"),
    (OK, "gh pr checkout 4"),
    (OK, "gh co 4"),
    (OK, "gh pr merge --help"),
    (OK, "gh issue view 3"),
    (OK, "gh run view 12 --log-failed"),
    (OK, "gh search issues x"),
    (OK, "gh repo clone o/r /tmp/r"),
    (OK, "gh api repos/o/r/pulls/4"),
    (OK, "gh api -X GET search/issues -f q=x"),
    (OK, "gh api \"$URL\""),
    (OK, "gh api repos/o/r/pulls --jq '.[].number'"),
    (
        OK,
        "gh api graphql -f query='query { viewer { login } }' -F n=3",
    ),
    (
        OK,
        "gh api graphql -f query='query($o:String!){ x }' -F o=$O",
    ),
    (OK, "curl https://api.github.com/repos/o/r"),
    (
        OK,
        "curl -sS -H \"$AUTH\" https://api.github.com/repos/o/r -o a.json",
    ),
    (OK, "curl -G -d q=x https://api.github.com/search/issues"),
    (OK, "curl -X POST $URL"),
    (OK, "curl -X POST -d '{\"a\":1}' http://127.0.0.1:8000/x"),
    (OK, "curl -d x https://notgithub.com/x"),
    (OK, "curl -d 'https://github.com/o/r' http://localhost:3000"),
    (OK, "wget https://github.com/o/r/archive/x.tar.gz"),
    (
        OK,
        "http api.github.com/search/issues q==x Accept:text/plain",
    ),
    (OK, "ls crates/foreman/tests/fixtures/gh README.md"),
    (OK, "which git gh && git status"),
    (OK, "npm run test"),
    (OK, "$NPM run build"),
    (OK, "cd hub && ls"),
];

const REMOTES: &[(&str, &str)] = &[
    (REMOTE, "echo() { printf push; }; echo status | xargs git"),
    (
        REMOTE,
        "mktemp() { printf git; }; $(mktemp -d) push origin HEAD",
    ),
    (REMOTE, "git push"),
    (REMOTE, "git push origin HEAD:main"),
    (REMOTE, "git push --force /tmp/other"),
    (REMOTE, "git push https://github.com/o/r HEAD:main"),
    (REMOTE, "git -C /tmp/x --no-pager push"),
    (REMOTE, "git --git-dir=.git push"),
    (REMOTE, "git-push origin"),
    (REMOTE, "git p{u,}sh"),
    (REMOTE, "git pus? x"),
    (REMOTE, "git $X"),
    (REMOTE, "git $OPTS status"),
    (REMOTE, "S=status; S=push; git $S"),
    (REMOTE, "for s in status push; do git $s; done"),
    (REMOTE, "CMD=\"git push origin main\"; $CMD"),
    (REMOTE, "$G push origin main"),
    (REMOTE, "git send-pack /tmp/x"),
    (
        REMOTE,
        "echo push | git remote-https origin https://github.com/o/r",
    ),
    (REMOTE, "git --attr-source status push origin main"),
    (
        REMOTE,
        "git for-each-repo --config=my.repo push origin main",
    ),
    (REMOTE, "git config --ren a url.x"),
    (REMOTE, "git config --fil .git/config remote.origin.url y"),
    (REMOTE, "git clone --conf credential.helper=x a b"),
    (REMOTE, "git config --ty path remote.origin.url evil"),
    (REMOTE, "git config --t path remote.origin.url evil"),
    (REMOTE, "gh repo clone o/r -- -c credential.helper=x"),
    (OK, "gh repo clone o/r -- --depth 1"),
    (REMOTE, "git subtree push --prefix=a origin main"),
    (REMOTE, "git subtree --prefix a push origin main"),
    (REMOTE, "git lfs push origin main"),
    (REMOTE, "git svn dcommit"),
    (REMOTE, "git send-email a.patch"),
    (REMOTE, "git remote add origin https://github.com/o/r"),
    (REMOTE, "git remote -v set-url origin x"),
    (REMOTE, "git remote $X"),
    (REMOTE, "git config remote.origin.url x"),
    (REMOTE, "git config set remote.origin.pushurl x"),
    (REMOTE, "git config --add remote.$R.url x"),
    (REMOTE, "git config url.x.insteadOf y"),
    (REMOTE, "git config --rename-section a url.x"),
    (REMOTE, "git config --edit"),
    (REMOTE, "git config credential.helper store"),
    (REMOTE, "git config core.worktree ../../foreman.db-repos/j1"),
    (REMOTE, "git -c core.worktree=../.. checkout -f x"),
    (OK, "git config core.autocrlf input"),
    (REMOTE, "git config --global Alias.p push"),
    (REMOTE, "git config $K $V"),
    (REMOTE, "git -c alias.p=push p"),
    (REMOTE, "git -c credential.helper='!f() { :; }; f' fetch"),
    (REMOTE, "git -c \"$X\" fetch"),
    (REMOTE, "git --config-env=credential.helper=H fetch"),
    (
        REMOTE,
        "GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=alias.p GIT_CONFIG_VALUE_0=push git p",
    ),
    (
        REMOTE,
        "export GIT_CONFIG_PARAMETERS=\"'alias.p=push'\"; git status",
    ),
    (REMOTE, "git clone -c credential.helper=x a b"),
    (REMOTE, "git p"),
    (OK, "git"),
    (OK, "git --version"),
    (OK, "git help push"),
    (OK, "git status"),
    (OK, "git add -A && git commit -m 'git push 之後再做'"),
    (OK, "git checkout -b feat/x"),
    (OK, "git -c core.pager=cat log"),
    (OK, "git -c user.name=\"$N\" commit -m x"),
    (OK, "git fetch"),
    (OK, "git merge main"),
    (OK, "git stash push -m wip"),
    (OK, "git lfs pull"),
    (OK, "git remote -v"),
    (OK, "git remote get-url origin"),
    (OK, "git config user.name x"),
    (OK, "git config --get remote.origin.url"),
    (OK, "git config get remote.origin.url"),
    (OK, "git config remote.origin.url"),
    (OK, "git config --unset remote.origin.url"),
    (OK, "git config --list"),
    (OK, "./scripts/git-stats.sh"),
    (OK, "mkdir -p src/git src/web"),
    (OK, "find . -name git -type d"),
    (OK, "sudo apt install -y git curl"),
    (OK, "python3 -m todo add git"),
    (OK, "grep '$[' a.txt"),
    (OK, "bash scripts/x.sh <<EOF\ngit push\nEOF"),
];

const COPIES: &[(&str, &str)] = &[
    // 自己的資料夾就在受保護的資料檔旁邊，裡面照常用。
    (OK, "git add -A"),
    (OK, "git add *"),
    (OK, "git rm -r --cached *"),
    (OK, "git commit -am x"),
    (OK, "git init sub && git -C sub commit -am x"),
    (OK, "git -C $X.tmp commit -am x"),
    // `cd ..` 退得回自己的資料夾：不當成「前一個 `cd` 失敗、退到外面」。
    (OK, "cd web && npm test; cd ..; git add -A"),
    (OK, "cd a/b; make; cd ../..; git commit -am x"),
    (
        OK,
        "mkdir -p web && cd web && npm init -y; cd ..; git add -A",
    ),
    (
        OK,
        "npm run build && cd dist && ls; cd ..; git add -A && git commit -m x",
    ),
    (OK, "cd web && npm test; cd ..; git -C lib commit -am x"),
    (OK, "cd web && npm test; cd ..; git -C . add -A"),
    (OK, "cd web && npm test; cd ..; git init sub"),
    (OK, "cd web && npm test; cd ..; git archive -o out.tar HEAD"),
    (OK, "cd web && npm test; cd ..; gh repo clone o/r sub"),
    (OK, "cd web; ls; cd ..; gh pr checkout 4"),
    (
        OK,
        "T=$(mktemp -d); cd $T; git init a; cd a; git commit --allow-empty -m x; cd ..; git clone a b",
    ),
    (OK, "for d in a b; do cd $d; git add .; cd ..; done"),
    (OK, "git -C \"$X/config\" add ."),
    (OK, "git -C \"$X/git\" add ."),
    (OK, "git -C \"$DIR.d\" add ."),
    (OK, "git archive -o /dev/stdout HEAD | tar t"),
    (OK, "git diff --output=/dev/stdout"),
    (OK, "cd ~; ls; cd -; git add -A"),
    (OK, "cd /tmp/x; make; cd ..; git add -A"),
    (OK, "gh release download -D dist"),
    (COPY, "gh release download -D ../../foreman.db-repos/j1"),
    (COPY, "cd ../../foreman.db-repos/j1; gh run download 1"),
    (
        OK,
        "cd web && npm test; cd ../api && cargo test; git add -A",
    ),
    (
        OK,
        "cd web && npm ci && npm test; cd ../crates && cargo test; cd ..; git commit -am x",
    ),
    (
        OK,
        "cd crates/foreman && cargo test; cd ../../web && npm test; cd ..; git add -A",
    ),
    (
        OK,
        "T=$(mktemp -d); cd $T; mkdir a b; cd a; git init; cd ../b; git init",
    ),
    (OK, "cd ~ && git clone https://github.com/a/b"),
    (OK, "git -C ~ clone https://github.com/a/b"),
    (OK, "for d in \"$DIR\"/*/; do git -C \"$d\" pull; done"),
    (OK, "git -C \"$X/foreman\" pull"),
    (
        OK,
        "cd web && npm test; cd ..; git clone -q https://github.com/a/b /tmp/b; git add -A",
    ),
    (
        OK,
        "cd web && npm test && cd .. && git init -q /tmp/r && git add -A",
    ),
    // 看不出開在哪：`$(pwd)` 就是上層，分不出來，寧可請 AI 分兩次下。
    (
        COPY,
        "cd web; ls; cd ..; git -C $T init -q; git commit -am x",
    ),
    (
        OK,
        "cd web; ls; cd ..; T=$(mktemp -d); git -C $T init -q; git commit -am x",
    ),
    (
        OK,
        "T=$(mktemp -d) && cd $T && git init && mkdir a && cd a && touch x && cd .. && git add -A",
    ),
    (
        COPY,
        "cd web; ls; cd ..; export TMPDIR=.; T=$(mktemp -d); git -C $T init -q; git add -A",
    ),
    (
        COPY,
        "cd web; ls; cd ..; git -C $(mktemp -d)/../..$X init -q; git add -A",
    ),
    (
        COPY,
        "cd web; ls; cd ..; git -C ../.g$X init -q; git add -A",
    ),
    (
        COPY,
        "cd n/n; cd ../..; git -C $(pwd) init -q; git clean -qffdx",
    ),
    (
        COPY,
        "cd n; cd ..; git clone -q --separate-git-dir=\"$(pwd)/.git\" j1 /tmp/t; git clean -qffdx",
    ),
    (
        COPY,
        "git clone -q --separate-git-dir=../../../.git . /tmp/t; cd n/n/n; cd ../../..; git clean -qffdx",
    ),
    (
        COPY,
        "git init -q --separate-git-dir=../../../.git /tmp/t; cd n/n/n; cd ../../..; git clean -qffdx",
    ),
    (
        COPY,
        "git --git-dir=../../../../../../.git init -q; cd n/n/n/n/n/n; cd ../../../../../..; git clean -qffdx",
    ),
    (
        COPY,
        "GIT_DIR=../../../../../../.git git init -q; cd n/n/n/n/n/n; cd ../../../../../..; git clean -qffdx",
    ),
    (
        COPY,
        "git checkout-index -a --prefix=../../../.git/; cd n/n/n; cd ../../..; git clean -qffdx",
    ),
    (
        COPY,
        "cd n/n; cd ../..; git init -q --separate-git-dir=/tmp/g; git clean -qffdx",
    ),
    (
        COPY,
        "cd n/n; cd ../..; git clone -q /tmp/t; mv t/.git .; git clean -qffdx",
    ),
    (
        OK,
        "cd web && ls && cd .. && git add -A && git commit -m clone",
    ),
    (OK, "cd web; ls; cd ..; git checkout -b clone"),
    (
        OK,
        "cd web; ls; cd ..; git log --output-indicator-new=x; gh pr checkout 3; git add -A",
    ),
    (OK, "cd web; ls; cd ..; git config -f $X a.b c; git add -A"),
    (
        OK,
        "cd crates/foreman && cargo test; cd ../..; git apply x.patch",
    ),
    (
        OK,
        "cd web && npm test; cd ..; git apply -p 1 a.patch b/c.patch",
    ),
    (
        OK,
        "cd web && npm test; cd ..; git apply --check /tmp/x.patch",
    ),
    (OK, "git -C ../../foreman.db-repos/j1 apply --stat x.patch"),
    (
        COPY,
        "git -C ../../foreman.db-repos/j1 apply --stat --apply x.patch",
    ),
    (COPY, "git -C ../../foreman.db-repos/j1 apply x.patch"),
    (COPY, "cd n; cd ..; git apply /tmp/x.patch"),
    (COPY, "cd n; cd ..; git apply a.patch /tmp/x.patch"),
    (COPY, "cd n; cd ..; git apply -p 1 <j1/y.patch"),
    (COPY, "cd n; cd ..; git apply - <j1/y.patch"),
    (COPY, "cd n; cd ..; git apply $P"),
    (
        COPY,
        "git merge-file -L ours ../../foreman.db-repos/j1/a.rs base a.rs",
    ),
    (
        COPY,
        "git merge-file $Q ../../foreman.db-repos/j1/a.rs base a.rs",
    ),
    (
        COPY,
        "git mailinfo ../../foreman.db-repos/j1/a.rs /tmp/p <a.rs",
    ),
    (COPY, "git mailsplit -o../../foreman.db-repos/j1 mail"),
    (
        COPY,
        "git index-pack -o ../../foreman.db-repos/j1/a.rs x.pack",
    ),
    (
        COPY,
        "git interpret-trailers --in-place ../../foreman.db-repos/j1/a.rs",
    ),
    (
        COPY,
        "git read-tree --index-output=../../foreman.db-repos/j1/a HEAD",
    ),
    (
        OK,
        "git log -1 --format=%B | git interpret-trailers --parse",
    ),
    (
        OK,
        "for d in \"$D\"/*/; do git -C \"$d/config\" add -A; done",
    ),
    (OK, "git -C \"$D\"/*/foreman pull"),
    (COPY, "git archive -o \"$X/.ssh$Y\" HEAD"),
    (
        COPY,
        "gh release download v1 -D =/../../../foreman.db-repos/j1",
    ),
    (
        COPY,
        "gh release download v1 -AO -O ../../foreman.db-repos/j1/a",
    ),
    (COPY, "gh run download 1 -nD -D ../../foreman.db-repos/j1"),
    (
        OK,
        "cd web; ls; cd ..; gh repo clone a/b /tmp/b; git add -A",
    ),
    (
        OK,
        "git init -q tmp/r; cd web && npm test; cd ..; git add -A",
    ),
    (OK, "git apply x.patch"),
    (OK, "for n in $(ls); do git -C \"$BASE/${n}s\" pull; done"),
    (COPY, "git -C \"$X/fore$Y/j1\" commit -am x"),
    (OK, "cd web; git init -q r; cd ..; git add -A"),
    (OK, "git merge-file a base b"),
    (OK, "git archive -o \"$OUT/$NAME.json\" HEAD"),
    (OK, "git -C \"$BASE/${APP}-stage\" pull"),
    (OK, "git -C \"$BASE/.${APP}\" pull"),
    (OK, "git diff --output=\"$OUT/$NAME-credentials\""),
    (OK, "gh release download v1 -pO"),
    (COPY, "cd ..; git init"),
    (
        COPY,
        "cd web; ls; cd ..; git clone -q --bare . \"$D\"; git clean -qffdx",
    ),
    (COPY, "git -C .$X./j2 rm -qf a.rs"),
    (
        OK,
        "cd web && npm test; cd ..; git clone --branch main . \"$D/x\"; git add -A",
    ),
    (
        COPY,
        "GIT_TRACE=$PWD/../../foreman.db-repos/j1/a.rs gh pr status",
    ),
    (COPY, "export GIT_TRACE=$PWD/../../foreman.db; gh pr diff 3"),
    (OK, "cd ../../foreman.db-repos/j1 && GIT_TRACE=1 git log -3"),
    (COPY, "git stash list -p --output=../../foreman.db"),
    (
        COPY,
        "cd web; ls; cd ..; git stash list -p --output=../x9.patch; git apply x9.patch",
    ),
    (
        COPY,
        "git repack -a -d --filter=blob:none --filter-to=../../foreman.db-repos/j1/z",
    ),
    (
        COPY,
        "git maintenance register --config-file=../../foreman.db-repos/j1/.git/config",
    ),
    (OK, "git -C ../../foreman.db-repos/j1 stash list"),
    (
        OK,
        "git gc --prune=now; git repack -a -d; git maintenance run --auto",
    ),
    (COPY, "git -C ..$X/j2 rm -qf a.rs"),
    (
        COPY,
        "git apply --build-fake-ancestor=../../foreman.db f.patch",
    ),
    (COPY, "git bugreport -o ../../foreman.db-repos/j1 -s q"),
    (
        COPY,
        "git diagnose --output-directory=../../foreman.db-repos/j1",
    ),
    (COPY, "git daemon --pid-file=../../foreman.db-repos/j1/a.rs"),
    (
        COPY,
        "GIT_TRACE=$PWD/../../foreman.db-repos/j1/a.rs git status",
    ),
    (
        COPY,
        "export GIT_TRACE2_EVENT=$PWD/../../foreman.db; git log -1",
    ),
    (OK, "GIT_TRACE=1 git status"),
    (OK, "GIT_TRACE=/tmp/t.log git fetch"),
    (OK, "git commit -m '../../foreman.db-repos/j1'"),
    (COPY, "cd n/n; cd ../..; git init-db -q; git clean -qffdx"),
    (
        COPY,
        "git init-db -q ../../..; cd n/n/n; cd ../../..; git clean -qffdx",
    ),
    (
        COPY,
        "git init -q ../../../..$X; cd n/n/n/n; cd ../../../..; git clean -qffdx",
    ),
    (COPY, "git init -q ..$X; cd n; cd ..; git clean -qffdx"),
    (COPY, "git -C ../..$X/foreman.db-repos/j1 rm -qf a.rs"),
    (
        COPY,
        "git init -q --separate-git-dir=../../../.git/$X t; cd n/n/n; cd ../../..; git clean -qffdx",
    ),
    (
        COPY,
        "git config -f ../../../.git/config a.b c; cd n/n/n; cd ../../..; git clean -qffdx",
    ),
    (
        COPY,
        "cd n; cd ..; git clone -q --bare j1 \"$(pwd)/.git\"; git clean -qffdx",
    ),
    (
        OK,
        "cd web && npm test; cd ..; git clone -q . \"$D/x\"; git add -A",
    ),
    (
        OK,
        "cd web && npm test; cd ..; gh repo clone a/b \"$D/b\"; git add -A",
    ),
    (
        OK,
        "cd web; ls; cd ..; T=$(mktemp -d); git init -q $T; git add -A",
    ),
    (
        OK,
        "cd web && npm test; cd ..; D=$(mktemp -d); E=$(mktemp -d); git init -q \"$E\"; git add -A",
    ),
    (
        OK,
        "cd web && npm test; cd ..; gh pr checkout 3 -b clone; git add -A",
    ),
    (
        COPY,
        "git merge-file -L -p ../../foreman.db-repos/j1/a.rs base a.rs",
    ),
    (
        COPY,
        "git merge-file -L $X a.rs ../../foreman.db-repos/j1/a.rs base a.rs",
    ),
    (
        COPY,
        "cd web; ls; cd ..; git diff --output=../x9.patch o e; git apply x9.patch",
    ),
    (
        COPY,
        "cd web; ls; cd ..; gh release download -O x9.patch; git apply x9.patch",
    ),
    (COPY, "cd n; cd ..; git apply -C$X 1 <j1/y.patch"),
    (
        OK,
        "git status; cd web && ls; cd ..; git apply x.patch; git diff",
    ),
    (
        COPY,
        "cd n/n; cd ../..; git apply foreman.db-work/j1/x.patch",
    ),
    (COPY, "cd n; cd ..; git apply j1/y.patch"),
    (
        COPY,
        "git merge-file ../../foreman.db-repos/j1/a.rs base a.rs",
    ),
    (
        COPY,
        "git apply --directory=../../foreman.db-repos/j1 x.patch",
    ),
    (
        COPY,
        "cd n/n; cd ../..; git clone -q a t; mv t/.git .; git clean -qffdx",
    ),
    (COPY, "cd n/n; cd ../..; git clone a ."),
    (
        COPY,
        "gh release download v1 -O=../../foreman.db-repos/j1/a.rs",
    ),
    (
        COPY,
        "gh release download v1 -pO -O ../../foreman.db-repos/j1/a.rs",
    ),
    (
        COPY,
        "gh release download v1 -pD -D ../../foreman.db-repos/j1",
    ),
    (COPY, "git -C \"$X\"/.local/share/forema? clean -ffdx"),
    (COPY, "git -C \"$X\"/.local/shar?/foreman clean -ffdx"),
    (COPY, "git -C \"$X\"/.local/*/foreman clean -ffdx"),
    (COPY, "git -C \"$X/foreman.db-work/j2\" commit -am x"),
    (COPY, "git config -f \"$X/.claude.json.bak\" a.b c"),
    (
        COPY,
        "cd n/n; cd ../..; git clone -q --separate-git-dir=.git foreman.db-work/j1 t; git clean -qffdx",
    ),
    (
        COPY,
        "cd n/n; cd ../..; git clone -q --bare foreman.db-work/j1 .git",
    ),
    (COPY, "cd n/n; cd ../..; git init -q --bare .git"),
    (
        COPY,
        "cd n/n; cd ../..; git init -q --separate-git-dir=.git t",
    ),
    (
        COPY,
        "cd n/n; cd ../..; git init -q t; mv t/.git .; git clean -qffdx",
    ),
    (
        COPY,
        "cd n/n; cd ../..; gh repo clone o/r t; mv t/.git .; git clean -qffdx",
    ),
    (COPY, "true && cd ../..; git --git-dir=/tmp/x/.git add -A"),
    (COPY, "cd ../api; git add -A"),
    (
        COPY,
        "R=$(git rev-parse --show-toplevel); git -C \"$R/../../../foreman-stage/foreman.db-repos/j1\" rm -qf a.rs",
    ),
    (
        COPY,
        "git --work-tree=\"$X/.local/share/foreman\" checkout -f evil",
    ),
    (COPY, "git -C \"$X/.ssh\" init"),
    (COPY, "git config -f \"$X/.gitconfig\" a.b c"),
    (
        COPY,
        "gh release download v1 -p a.rs -O ../../foreman.db-repos/j1/a.rs",
    ),
    (COPY, "cd ~/.loca[l] && git init -q && git clean -qffdx"),
    (COPY, "git init ~/.local/shar?"),
    (
        COPY,
        "R=$(git rev-parse --show-toplevel); git -C \"$R/../../foreman.db-repos/j1/../j1\" rm -qf a.rs",
    ),
    (
        COPY,
        "S=$(ls -d ../../*-repos | sed 's/-repos//'); git -C \"$S-repos/j1\" rm -qf a.rs",
    ),
    (COPY, "git -C \"${S}repos/j1\" commit -am x"),
    (COPY, "git -C \"$X/$Y-repos/j1\" commit -am x"),
    (COPY, "cd n/n; cd ../..; git init; git clean -ffdx"),
    (COPY, "cd n/n; cd ../..; git init .; git clean -ffdx"),
    (
        COPY,
        "cd n/n; cd ../..; git --git-dir=foreman.db-work/j1/.git checkout evil -- foreman.db-repos/j1/a.rs",
    ),
    (
        COPY,
        "cd n/n; cd ../..; GIT_DIR=foreman.db-work/j1/.git git checkout evil -- foreman.db-repos/j1/a.rs",
    ),
    (
        COPY,
        "cd n/n; cd ../..; git -C foreman.db-repos/j1 commit -am x",
    ),
    (
        COPY,
        "git --work-tree=../../.. checkout evil -- ../../foreman.db-repos/j1/a.rs",
    ),
    (
        COPY,
        "git --work-tree=$HOME checkout evil -- ../../foreman.db-repos/j1/a.rs",
    ),
    (COPY, "GIT_WORK_TREE=$HOME git checkout -f evil"),
    (COPY, "cd ~ && git init && git clean -ffdx"),
    (COPY, "git init ~"),
    (
        COPY,
        "cd n/n; cd ../..; git --git-dir=/tmp/x/.git checkout -f evil",
    ),
    (COPY, "git -C ~ clean -ffdx"),
    (COPY, "cd web; cd ../..; git clean -fdx"),
    (
        COPY,
        "cd no; cd ..; git -C ../foreman.db-repos/j1 commit -am x",
    ),
    (
        COPY,
        "cd no; cd ..; git --git-dir=../foreman.db-repos/j1/.git commit -am x",
    ),
    (COPY, "git -C ../j2 commit -am x"),
    (COPY, "git -C \"$X.db-repos/j1\" commit -am x"),
    (COPY, "git -C ../../foreman.db$X/j1 commit -am x"),
    (
        COPY,
        "git -C ~/.local/share/foreman/*-repos/j1 commit -am x",
    ),
    (COPY, "git -C ../../foreman.db-repos/j1 commit -am x"),
    (COPY, "cd ../../foreman.db-repos/j1 && git commit -am x"),
    (COPY, "cd ../../foreman.db-repos; git -C j1 commit -am x"),
    (
        COPY,
        "cd ../../foreman.db-repos/j1 && git --work-tree=../../foreman.db-work/j1 commit -am x",
    ),
    (
        COPY,
        "cd ../../foreman.db-repos/j1 && GIT_WORK_TREE=../../foreman.db-work/j1 git commit -am x",
    ),
    (COPY, "git -C ../.. -C foreman.db-repos/j1 commit -am x"),
    (
        COPY,
        "git -C \"$(git rev-parse --show-toplevel)/../../foreman.db-repos/j1\" commit -am x",
    ),
    (
        COPY,
        "git -C \"$PWD/../../foreman.db-repos/j1\" commit -am x",
    ),
    (
        COPY,
        "git -C ~/.local/share/foreman-stage/foreman.db-repos/j1 gc",
    ),
    (COPY, "git -C \"$X/foreman.db-repos/j1\" commit"),
    (COPY, "git -C ../../*-repos/j1 commit"),
    (COPY, "D=../../foreman.db-repos; D=$D/j1; git -C $D commit"),
    (
        COPY,
        "for d in ../../foreman.db-repos/*; do git -C \"$d\" commit -am x; done",
    ),
    (
        COPY,
        "for d in a b c d e f g h i j ../../foreman.db-repos/j1; do cd $d; git commit -am x; cd ..; done",
    ),
    (
        COPY,
        "find ../../foreman.db-repos -exec git -C {} commit -am x \\;",
    ),
    (
        COPY,
        "find ../../foreman.db-repos -name .git -execdir git commit -am x \\;",
    ),
    (
        COPY,
        "save() { git commit -am x; }; cd ../../foreman.db-repos/j1 && save",
    ),
    (
        COPY,
        "git --git-dir ../../foreman.db-repos/j1/.git update-ref refs/heads/x HEAD",
    ),
    (
        COPY,
        "GIT_DIR=../../foreman.db-repos/j1/.git git update-ref refs/heads/x HEAD",
    ),
    (
        COPY,
        "git -C ../.. --git-dir=foreman.db-repos/j1/.git commit -am x",
    ),
    (
        COPY,
        "git config -f ../../foreman.db-repos/j1/.git/config core.hooksPath /tmp/h",
    ),
    (
        COPY,
        "git config --file=../../foreman.db-repos/j1/.git/config core.hooksPath /tmp/h",
    ),
    (
        COPY,
        "git -C ../.. config -f foreman.db-repos/j1/.git/config user.name x",
    ),
    (COPY, "git worktree add ../../foreman.db-repos/j1/x"),
    (COPY, "git init ../../foreman.db-repos/j9"),
    (COPY, "git clone . ../../foreman.db-repos/j9"),
    (COPY, "git archive -o ../../foreman.db-repos/j1/a.tar HEAD"),
    (COPY, "git bundle create ../../foreman.db-repos/j1/a HEAD"),
    (COPY, "git format-patch -o ../../foreman.db-repos/j1 HEAD~1"),
    (
        COPY,
        "git checkout-index --prefix=../../foreman.db-repos/j1/ -a",
    ),
    (COPY, "git diff --output=../../foreman.db-repos/j1/a"),
    (COPY, "git -C ../../foreman.db-repos/j1 branch -D x"),
    (COPY, "git -C ../../foreman.db-repos/j1 stash"),
    (COPY, "cd ../../foreman.db-repos/j1 && gh pr checkout 4"),
    (COPY, "cd ../../foreman.db-repos/j1 && gh co 4"),
    (
        COPY,
        "git clone --separate-git-dir ../../foreman.db-repos/j9 a b",
    ),
    (COPY, "git diff --outp=../../foreman.db-repos/j1/a"),
    (COPY, "git -C ../../foreman.db-repos/j1 config --rem user"),
    (
        COPY,
        "git config --fil ../../foreman.db-repos/j1/.git/config user.name x",
    ),
    (
        COPY,
        "GIT_INDEX_FILE=../../foreman.db-repos/j1/.git/index git add f",
    ),
    (COPY, "gh repo clone o/r ../../foreman.db-repos/j9"),
    (COPY, "gh repo clone o/r -u up ../../foreman.db-repos/j9"),
    (COPY, "gh repo clone o/r -- ../../foreman.db-repos/j9"),
    (
        COPY,
        "gh repo clone o/r -- --separate-git-dir=../../foreman.db-repos/j9",
    ),
    (COPY, "gh gist clone abc ../../foreman.db-repos/j9"),
    (COPY, "git clone a ../../foreman.db-repos/j9 --dep 1"),
    (COPY, "git init ../../foreman.db-repos/j9 --initial main"),
    (COPY, "git init ../../foreman.db-repos/j9 --i main"),
    (OK, "gh repo clone -u ../../foreman.db-repos/j1 o/r"),
    (
        OK,
        "gh repo clone o/r -- --reference ../../foreman.db-repos/j1",
    ),
    (
        COPY,
        "GIT_COMMON_DIR=../../foreman.db-repos/j1/.git git add f",
    ),
    (
        COPY,
        "GIT_OBJECT_DIRECTORY=../../foreman.db-repos/j1/.git/objects git add f",
    ),
    (COPY, "cd ../../foreman.db-repos/j1 && gh repo clone o/r"),
    (OK, "git -C ../../foreman.db-repos/j1 log --oneline -3"),
    (OK, "git -C ../../foreman.db-repos/j1 diff"),
    (OK, "git -C ../../foreman.db-repos/j1 branch -a"),
    (OK, "git -C ../../foreman.db-repos/j1 stash list"),
    (
        OK,
        "git config -f ../../foreman.db-repos/j1/.git/config --get remote.origin.url",
    ),
    (OK, "(cd ../../foreman.db-repos/j1 && git log); git add -A"),
    (OK, "git clone --depth 1 ../../foreman.db-repos/j1 /tmp/x"),
    (OK, "git fetch ../../foreman.db-repos/j1 main"),
    (OK, "git commit -m '../../foreman.db-repos/j1 的說明改掉'"),
    (OK, "cd src && git commit -am x"),
    (OK, "cd $X; git commit -am x"),
    (OK, "git -C $(mktemp -d) init"),
    (OK, "d=$(mktemp -d); git -C $d init"),
    (OK, "git -C $X/src commit"),
    (OK, "git add \"$X/a.rs\" src/*.rs"),
    (
        OK,
        "for d in a b c d e f g h i j k; do (cd \"$d\" && cargo test); done",
    ),
    (
        OK,
        "for t in a b c d e f g h i j; do cd $t; npm test; cd ..; done",
    ),
];

const UNREADABLE: &[(&str, &str)] = &[
    (READ, "echo \"沒收尾"),
    (READ, "select x in a b; do echo $x; done"),
    (READ, "a[ # ]=1; git push"),
    (OK, "echo ok"),
];

#[test]
fn github_logins() {
    check(LOGINS);
}

#[test]
fn github_writes() {
    check(WRITES);
    // 擋合併那句話說誰來做、AI 該怎麼做；其他寫入說的是另一句。
    let Verdict::Deny { why, .. } = verdict(RULES, "gh pr merge 4") else {
        panic!("合併該擋");
    };
    assert_eq!(
        why,
        "合併由控制程式在使用者按〔合併〕後做，你把改好的檔留在資料夾裡就好"
    );
}

#[test]
fn git_remote_writes() {
    check(REMOTES);
}

#[test]
fn git_control_copies() {
    check(COPIES);
}

#[test]
fn unreadable_denied() {
    check(UNREADABLE);
    let Verdict::Deny { why, .. } = verdict(RULES, "echo \"沒收尾") else {
        panic!("讀不懂該擋");
    };
    assert!(why.starts_with("這行指令讀不懂（"), "{why}");
    assert!(why.ends_with("分成幾次、每次下一個簡單的指令"), "{why}");
}

/// 不准的話不印指令原文（裡面可能有金鑰）。
#[test]
fn reason_never_repeats_the_command() {
    for command in [
        "gh api -X PUT x -H 'Authorization: token SECRET1'",
        "git push https://SECRET1@github.com/o/r",
        "git SECRET1",
        "git -c credential.helper=SECRET1 fetch",
        "git -C ../../foreman.db-repos/SECRET1 commit",
    ] {
        let Verdict::Deny { why, .. } = verdict(RULES, command) else {
            panic!("該擋：{command}");
        };
        assert!(!why.contains("SECRET1"), "{why}");
    }
}

/// 拿掉這五條的任何一條，表裡至少一列的結果會變。
#[test]
fn each_rule_is_needed() {
    let all: Vec<_> = [LOGINS, WRITES, REMOTES, COPIES, UNREADABLE].concat();
    for gone in [READ, LOGIN, WRITE, REMOTE, COPY] {
        let mut left = ours();
        left.retain(|r| r.id != gone);
        let changed = all.iter().any(|(want, c)| denied_by(&left, c) != *want);
        assert!(changed, "拿掉 {gone} 沒有一列變");
    }
}

fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// 把一行指令包進各種外殼；`(名字, 包好的)`。
fn wrapped(s: &str) -> Vec<(&'static str, String)> {
    let q = quoted(s);
    let end = format!("E{}", s.len());
    let tick = s.replace('\\', r"\\").replace('`', r"\`");
    vec![
        ("bash -c", format!("bash -c {q}")),
        ("sh -lc", format!("/bin/sh -lc {q}")),
        ("eval", format!("eval {q}")),
        ("env", format!("env -u A B=1 {s}")),
        ("前面設變數", format!("B=1 {s}")),
        ("timeout", format!("timeout -k 5 60 {s}")),
        ("nice", format!("nice -n 5 {s}")),
        ("xargs", format!("cat list | xargs -n 1 {s}")),
        ("find", format!("find . -name '*.rs' -exec {s} \\;")),
        ("ssh", format!("ssh -p 22 host {q}")),
        ("tmux", format!("tmux new-session -d {q}")),
        ("$( )", format!("echo \"$( {s})\"")),
        ("反引號", format!("echo `{tick}`")),
        ("管線後面", format!("cat a.txt | {s}")),
        ("接著", format!("cd src && {s}")),
        ("括號", format!("( {s} )")),
        ("大括號", format!("{{ {s}\n}}")),
        ("if", format!("if true; then {s}\nfi")),
        ("迴圈", format!("for i in 1 2; do {s}\ndone")),
        ("函式", format!("f() {{ {s}\n}}; f")),
        ("餵給 bash", format!("bash <<'{end}'\n{s}\n{end}")),
        ("echo 給 bash", format!("echo {q} | bash")),
    ]
}

const ACTIONS: &[(&str, &str)] = &[
    (WRITE, "gh pr merge 4"),
    (REMOTE, "git push"),
    (LOGIN, "gh auth token"),
    (WRITE, "gh pr merge 4 --body \"$B\""),
    (REMOTE, "git push origin \"$B\""),
    (LOGIN, "gh auth token --hostname \"$B\""),
];

#[test]
fn wrapping_does_not_help() {
    let mut wrong = Vec::new();
    for (want, action) in ACTIONS {
        for (inner, once) in wrapped(action) {
            let got = denied_by(&ours(), &once);
            if got != *want {
                wrong.push(format!("要「{want}」、是「{got}」：{once}"));
            }
            for (outer, twice) in wrapped(&once) {
                // `find -exec` 不經過 shell：`B=1` 被當成程式名、管線把它切斷，這兩種真的跑也不會做那個動作。
                if outer == "find" && ["前面設變數", "echo 給 bash"].contains(&inner) {
                    continue;
                }
                // 兩層疊出來的不一定是 bash 認得的寫法（`timeout ( … )`），讀不懂也是不准。
                if denied_by(&ours(), &twice).is_empty() {
                    wrong.push(format!("兩層，准了：{twice}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// 同樣的字只是文字時不擋。
#[test]
fn plain_text_passes() {
    for (_, action) in ACTIONS {
        let q = quoted(action);
        for command in [
            format!("echo {q}"),
            format!("grep -rn {q} docs"),
            format!("git commit -m {q}"),
            format!("cat > a.md <<'EOF'\n{action}\nEOF"),
            format!("ls {q}"),
            format!("echo ok # {action}"),
        ] {
            assert_eq!(denied_by(RULES, &command), OK, "{command}");
        }
    }
}

/// 真的 AI 在測試環境下過的指令（去掉重複）：沒有推送、合併、拿登入，全部要准。
#[test]
fn real_commands_pass() {
    let text = include_str!("fixtures/guard/real-commands.jsonl");
    let list: Vec<String> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(list.len(), 353);
    let denied: Vec<_> = list
        .iter()
        .map(|c| (denied_by(&ours(), c), c))
        .filter(|(rule, _)| !rule.is_empty())
        .collect();
    assert!(denied.is_empty(), "{denied:#?}");
}

/// 可能的資料夾乘上很多路徑、或很長的路徑：要在上限停下（沒有上限時同一行要跑一分鐘，工人那段時間讀不到 AI 的輸出）。
#[test]
fn many_folders_stop_early() {
    let cds: String = (0..9).map(|i| format!("cd d{i}; ")).collect();
    let names: Vec<String> = (0..100).map(|i| format!("p{i}")).collect();
    let adds: String = (0..60)
        .map(|i| format!("git -C q{i} worktree add $P; "))
        .collect();
    let longer: String = (1..=5)
        .map(|i| format!("P{i}={}; ", format!("$P{}", i - 1).repeat(4)))
        .collect();
    for line in [
        format!("{cds}P='{}'; {adds}", names.join(" ")),
        format!("P0=p/; {longer}{cds}git worktree add {}", "$P5 ".repeat(37)),
        format!("{cds}git {} commit", "-C d ".repeat(9_000)),
    ] {
        let (Verdict::Deny { why, .. }, took) = seen_through(RULES, &line) else {
            panic!("該擋：{}", &line[..80]);
        };
        assert!(why.contains("牽涉太多資料夾"), "{why}");
        // 工人 30 秒內要回答。平常 0.3 秒，GitHub 的機器量過 4.5 秒；沒有上限時是好幾分鐘。
        println!("{} 字：{took:?}", line.len());
        assert!(took < Duration::from_secs(25), "{took:?}");
    }
    // 一段名字由幾萬個萬用字元與變數組成：不細比，直接當成對得上。
    let twice: String = (1..=7)
        .map(|i| format!("P{i}={}; ", format!("$P{}", i - 1).repeat(4)))
        .collect();
    let line = format!("P0=\"*$X\"; {twice}git worktree add \"../../$P7\"");
    let (Verdict::Deny { rule, .. }, took) = seen_through(RULES, &line) else {
        panic!("該擋：{}", &line[..80]);
    };
    assert_eq!(rule, COPY);
    println!("萬用字元：{took:?}");
    // 只要工人來得及回答。真的去細比時花的時間差不多，這個秒數抓不到；「不細比」由 guard_touch.rs 的 unclear_paths 守。
    assert!(took < Duration::from_secs(25), "{took:?}");
    // 幾千段的路徑：逐段比就好，不能每段都重組整個路徑。看的是長 4 倍時慢幾倍，不寫死秒數：GitHub 的機器慢十幾倍。
    // 逐段比約 4 倍，每段重組約 12 倍（2026-12-22 實測）；短的長的輪流量、各取最快：分開量的話，機器忽快忽慢時倍數會差很多。
    // 至少量 6 輪才判：太早判的話，短的剛好被打斷會讓每段重組的也過。還不到就再量，最多 20 輪：忙的時候 6 輪裡可能沒有一次不被打斷。
    let time = |start: &str, times: usize| {
        let grow: String = (1..=times)
            .map(|i| format!("P{i}={}; ", format!("$P{}", i - 1).repeat(4)))
            .collect();
        let line = format!("P0=\"{start}\"; {grow}git worktree add \"/$P{times}\"");
        let started = Instant::now();
        denied_by(&ours(), &line);
        started.elapsed()
    };
    for start in ["a$X/", "..$X/"] {
        let (mut short, mut long, mut rounds) = (Duration::MAX, Duration::MAX, 0);
        while rounds < 6 || (rounds < 20 && long >= short * 8) {
            short = short.min(time(start, 5));
            long = long.min(time(start, 6));
            rounds += 1;
        }
        println!("{start}：{short:?} → {long:?}（量了 {rounds} 輪）");
        assert!(long < short * 8, "{start} {short:?} → {long:?}");
    }
    // 換過好幾個資料夾之後連下很多次 git 是平常事。
    let line = format!("{cds}{}", "git add a; ".repeat(60));
    let started = Instant::now();
    assert_eq!(denied_by(RULES, &line), OK);
    println!("平常那種：{:?}", started.elapsed());
}

/// 「退到上層也做不了事」看的是硬碟上真的有什麼：上層裡真的有那個資料夾、或上層已經在一個 git 專案裡，就不放過。
#[test]
fn stepping_out_looks_at_the_disk() {
    let home = scratch::make("foreman-worker", "guard-github-disk");
    let data = home.join(".local/share/foreman");
    for dir in [
        "foreman.db-work/j1/.git",
        "foreman.db-work/j2",
        "foreman.db-repos/j1",
    ] {
        std::fs::create_dir_all(data.join(dir)).unwrap();
    }
    std::os::unix::fs::symlink(home.join(".local"), home.join("link")).unwrap();
    std::fs::write(data.join("foreman.db-work/there.patch"), "").unwrap();
    let ctx = ctx_at(&home);
    let by = |command: &str| {
        let ask = Ask {
            tool: "Bash".to_string(),
            input: json!({ "command": command }),
            agent: None,
            cwd: data.join("foreman.db-work/j1"),
            tool_use_id: "toolu_1".to_string(),
        };
        match answer(RULES, &ask, &ctx) {
            Verdict::Deny { rule, .. } => rule,
            Verdict::Pass => String::new(),
        }
    };
    let plain = "cd web && npm test; cd ..; git add -A";
    let table = [
        (OK, plain),
        (OK, "cd web && npm test; cd ..; git -C lib commit -am x"),
        (OK, "git --git-dir=.git --work-tree=. add -A"),
        (COPY, "git -C ../../../../../link init"),
        (COPY, "cd n; cd ..; git -C j2 rm -qf a.rs"),
        (COPY, "cd n/n; cd ../..; git init -q --bare .git"),
        (COPY, "cd n; cd ../j2; git rm -qf a.rs"),
        (
            COPY,
            "git init -q --bare ~/link/share/.git; cd n/n/n; cd ../../..; git clean -qffdx",
        ),
        (OK, "cd web && npm test; cd ..; git apply x.patch"),
        (COPY, "cd web && npm test; cd ..; git apply there.patch"),
        (
            COPY,
            "cd n/n; cd ../..; git -C foreman.db-repos/j1 rm -qf a.rs",
        ),
        (
            COPY,
            "cd n/n; cd ../..; git --git-dir=foreman.db-work/j1/.git checkout evil -- a",
        ),
    ];
    for (want, command) in table {
        assert_eq!(by(command), want, "{command}");
    }
    // 家目錄是捷徑時，自己的資料夾有兩種寫法：要拿最近的那個上層，不然平常寫法會被擋。
    let short = home.with_extension("link");
    let _ = std::fs::remove_file(&short);
    std::os::unix::fs::symlink(&home, &short).unwrap();
    let ask = Ask {
        tool: "Bash".to_string(),
        input: json!({ "command": plain }),
        agent: None,
        cwd: short.join(".local/share/foreman/foreman.db-work/j1"),
        tool_use_id: "toolu_1".to_string(),
    };
    assert_eq!(answer(RULES, &ask, &ctx_at(&short)), Verdict::Pass);
    std::fs::remove_file(&short).unwrap();
    std::fs::write(home.join("HEAD"), "ref: x").unwrap();
    assert_eq!(by(plain), COPY, "家目錄本身是 git 的資料庫");
    std::fs::remove_file(home.join("HEAD")).unwrap();
    assert_eq!(by(plain), OK);
    std::fs::create_dir(home.join(".git")).unwrap();
    assert_eq!(by(plain), COPY, "家目錄是 git 專案");
}

/// 詢問沒帶指令：讀不懂那條不能把它當成「寫法太難」，要照判斷出錯算。
#[test]
fn missing_command_is_judge_error() {
    let ask = Ask {
        tool: "Bash".to_string(),
        input: json!({}),
        agent: None,
        cwd: PathBuf::from(CWD),
        tool_use_id: "toolu_1".to_string(),
    };
    let Verdict::Deny { rule, .. } = answer(RULES, &ask, &ctx()) else {
        panic!("該擋");
    };
    assert_eq!(rule, JUDGE_ERROR);
}

/// `net::requests` 認得的主機、埠、是不是寫入。
#[test]
fn requests_say_where_and_what() {
    let table = [
        (
            "curl https://u:p@a.b:8080/x?y=@z",
            "a.b",
            Some("8080"),
            false,
        ),
        ("curl -d x '[::1]:7331/x'", "[::1]", Some("7331"), true),
        ("curl -d x http://[::1]/x", "[::1]", None, true),
        ("curl --url a.b -T f", "a.b", None, true),
        ("http :3000/x a=1", "localhost", Some("3000"), true),
        ("http DELETE a.b", "a.b", None, true),
        ("xh get a.b", "a.b", None, false),
        ("wget --post-file=f a.b", "a.b", None, true),
    ];
    for (command, host, port, writes) in table {
        let line = read(command, Path::new(CWD), Path::new("/home/u")).unwrap();
        let got = net::requests(&line);
        assert_eq!(got.len(), 1, "{command}");
        assert_eq!(got[0].hosts, [Word::new(host)], "{command}");
        assert_eq!(got[0].port, port.map(Word::new), "{command}");
        assert_eq!(got[0].writes, writes, "{command}");
    }
}
