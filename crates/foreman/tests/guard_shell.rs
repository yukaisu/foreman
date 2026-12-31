//! 拆指令（`guard/shell.rs`）：一行 shell 指令會執行哪些程式、各帶什麼字、在哪個資料夾。
//! 升 `brush-parser` 的版本時這裡紅就不升：它讀錯一種寫法，擋合併與推送就漏一種。
//! 保護不到：還沒找到的讀錯寫法；規則拿拆開的結果怎麼判（歸各條規則自己的測試）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::guard::shell::{Line, Part, Stuck, Word, Wrap, flags, read, read_within};
use std::path::Path;
use std::time::{Duration, Instant};

const CWD: &str = "/home/u/w/j1";

fn line(command: &str) -> Line {
    read(command, Path::new(CWD), Path::new("/home/u")).unwrap_or_else(|e| panic!("{command}\n{e}"))
}

/// 看不出來的印 `<?>`、樣式照印。
fn show(w: &Word) -> String {
    let one = |p: &Part| match p {
        Part::Text(t) | Part::Glob(t) => t.clone(),
        Part::Unknown => "<?>".to_string(),
    };
    w.parts().iter().map(one).collect()
}

/// 每個 `Run` 的字用 `|` 隔開；沒有字的（只有指派）略過。
fn runs(command: &str) -> Vec<String> {
    let all = line(command).runs;
    let words = all
        .iter()
        .map(|r| r.words.iter().map(show).collect::<Vec<_>>());
    words
        .filter(|w| !w.is_empty())
        .map(|w| w.join("|"))
        .collect()
}

fn dirs(command: &str) -> Vec<String> {
    let last = line(command).runs.pop().expect("一個 Run 都沒有");
    last.dirs.iter().map(show).collect()
}

/// 一行指令 → 每個 `Run` 的字。
#[test]
fn splits_into_runs() {
    let table: &[(&str, &[&str])] = &[
        // 引號、跳脫、接下一行、大括號、家目錄。
        (r#"g"h" pr mer\ge 4"#, &["gh|pr|merge|4"]),
        (r"'gh' $'pr' $'\x6derge' $'a\'b\101'", &["gh|pr|merge|a'bA"]),
        ("gh pr \\\n merge 4", &["gh|pr|merge|4"]),
        ("{gh,pr,merge,4}", &["gh|pr|merge|4"]),
        (
            "echo a{1..3}b {c..a} '{x,y}'",
            &["echo|a1b|a2b|a3b|c|b|a|{x,y}"],
        ),
        (
            "~/bin/gh ~ $HOME/x $PWD",
            &["/home/u/bin/gh|/home/u|/home/u/x|/home/u/w/j1"],
        ),
        ("/usr/bin/g* 'a*' [ab]?", &["/usr/bin/g*|a*|[ab]?"]),
        (">/dev/null git push # 後面是註解", &["git|push"]),
        // 接在一起的指令與每一種包法。
        (
            "a && b || c; d & e | f |& g",
            &["a", "b", "c", "d", "e", "f", "g"],
        ),
        ("(a; { b; }); ! c; time d", &["a", "b", "c", "d"]),
        (
            "if a; then b; elif c; then d; else e; fi",
            &["a", "b", "c", "d", "e"],
        ),
        (
            "while a; do b; done; until c; do d; done",
            &["a", "b", "c", "d"],
        ),
        (
            "for ((i=0;i<1;i++)) { a; }; case x in x) b;; *) c;; esac",
            &["a", "b", "c"],
        ),
        ("f() { a; }; function g { b; }; f", &["a", "b", "f"]),
        (
            "coproc a; [[ -n $(b) && x =~ $(c) ]]; (( x = $(d) ))",
            &["a", "b", "c", "d"],
        ),
        // 每一種 `$(…)` 的位置。
        (
            r#"echo "a $(b) ${X:-$(c)}" `d` $((1+$(e)))"#,
            &["b", "c", "d", "e", "echo|a <?> <?>|<?>|<?>"],
        ),
        ("a[$(b)]=1; A=(1 $(c)); D=$(d) e", &["b", "c", "d", "e"]),
        ("diff <(a) x > >(b)", &["a", "b", "diff|<?>|x"]),
        ("cat <<E\n$(a) `b` $X\nE", &["a", "b", "cat"]),
        ("cat <<'E'\n$(a)\nE\nb", &["cat", "b"]),
        ("echo ${x/a/$(b)} ${x:$(c)}", &["b", "c", "echo|<?>|<?>"]),
        (r"a\\ #b", &[r"a\"]),
        ("echo `echo \"a\\`b\\`\"`", &["b", "echo|a<?>", "echo|<?>"]),
        // `$(echo …)`、`$(cat <<…)` 看得出來。
        ("$(echo gh) pr", &["echo|gh", "gh|pr"]),
        (
            "git commit -m \"$(cat <<'E'\n別 (這樣 `x`\nE\n)\"",
            &["cat", "git|commit|-m|別 (這樣 `x`"],
        ),
        // 變數：給過的每個值都看，不分先後與哪一邊；看不出來的留著。
        ("X='gh pr'; $X merge \"$X\"", &["gh|pr|merge|gh pr"]),
        ("X=a; X=b; $X", &["a", "b"]),
        (
            "if x; then S=push; else S=pull; fi; git $S",
            &["x", "git", "git|pull", "git|push"], // 兩邊都可能沒給到。
        ),
        (
            "S=status; while x; do git $S; S=push; done",
            &["x", "git|push", "git|status"],
        ),
        ("X=git; X+=\" push\"; $X", &["git", "git|push"]),
        (
            "C=(git push); C+=(origin); \"${C[@]}\"; ${C[1]}",
            &["git|push|origin", "push"],
        ),
        (
            "A=(a '' b); x \"${A[@]}\"; B=(); y \"${B[@]}\"",
            &["x|a||b", "y"],
        ),
        // 組合太多時，多值的變數改當看不出來，旁邊確定的字留著；還是太多就整個字看不出來。
        (
            "S=a; S=b; y p$S p$S p$S p$S p$S p$S p$S p$S p$S",
            &["y|p<?>|p<?>|p<?>|p<?>|p<?>|p<?>|p<?>|p<?>|p<?>"],
        ),
        (
            "y ${Q:-a} ${Q:-a} ${Q:-a} ${Q:-a} ${Q:-a} ${Q:-a} ${Q:-a} ${Q:-a} ${Q:-a}",
            &["y|<?>|<?>|<?>|<?>|<?>|<?>|<?>|<?>|<?>"],
        ),
        (
            "B=status; npx --yes prettier . ; x $B",
            &["npx|--yes|prettier|.", "x|status"],
        ),
        (
            "rm -rf tests/parallel tests/foo",
            &["rm|-rf|tests/parallel|tests/foo"],
        ),
        (
            "A=(-f); while x; do if y; then A=(push); else z ${A[@]}; fi; done",
            &["x", "y", "z|<?>"],
        ),
        (
            "echo a >/dev/null | xargs x b",
            &["echo|a", "xargs|x|b|<?>"],
        ),
        ("X=; for i in a a; do X+=z; done; x $X", &["x|<?>"]),
        ("${G:-git push} x", &["<?>|x", "git|push|x"]),
        (
            "read X; $X a; $1 $@ ${!Y}",
            &["read|X", "<?>|a", "<?>|<?>|<?>"],
        ),
        ("S=a; f() { S=$1; }; f push; git $S", &["f|push", "git|<?>"]),
        ("f() { git $S; }; S=push; f", &["git|push", "f"]),
        // 迴圈照每個值各拆一次。
        ("for d in a 'b c'; do $d; done", &["a", "b|c"]),
        ("for d in $X a; do $d x; done", &["<?>|x", "a|x"]),
        ("for d in {1..99}; do e $d; done", &["e|<?>"]),
    ];
    let wrong: Vec<String> = (table.iter())
        .filter(|(command, want)| runs(command) != *want)
        .map(|(command, want)| format!("{command}\n  要 {want:?}\n  得 {:?}", runs(command)))
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// 帶著另一段指令的程式：那段當新的一行再拆。
#[test]
fn looks_inside_shell_strings() {
    for command in [
        "bash -c 'git push $B'",
        "sh -lc \"git push $B\"",
        "bash -o pipefail -c 'git push $B' _ x",
        "bash $F 'git push $B'",
        "$S -c 'git push $B'",
        "timeout 60 zsh -c 'git push $B'",
        "busybox sh -c 'git push $B'",
        "find . -exec sh -c 'git push $B' \\;",
        "eval git push '$B'",
        "env -S 'git push $B'",
        "su -c 'git push $B' u",
        "script -qc 'git push $B' /dev/null",
        "flock /tmp/x -c 'git push $B'",
        "watch -n 5 'git push $B'",
        "ssh -p 22 host 'git push $B'",
        "trap 'git push $B' EXIT",
        "alias g='git push $B'",
        "git submodule foreach --recursive 'git push $B'",
        "git rebase -x 'git push $B' main",
        "git bisect run git push '$B'",
        "bash <<E\ngit push \\$B\nE",
        "bash -s <<'E'\ngit push $B\nE",
        "bash <<< 'git push $B'",
        "bash <(echo 'git push $B')",
        "source <(echo 'git push $B')",
        ". /dev/stdin <<< 'git push $B'",
        "echo 'git push $B' | bash",
        "printf 'git push $B\\n' | sudo bash",
        "{ echo x; echo 'git push $B'; } | cat | tee log | sh",
        "cat <<'E' | bash\ngit push $B\nE",
        "bash -c \"eval 'git push \\$B'\"",
    ] {
        assert!(
            runs(command).contains(&"git|push|<?>".to_string()),
            "{command}\n{:?}",
            runs(command)
        );
    }
    for command in [
        "bash x.sh <<'E'\ngit push\nE",
        "echo 'git push' | grep push",
        "echo 'git push' > a.txt",
        "bash -c \"$X\"",
        "$T eval \"it's fine\"",
    ] {
        assert!(
            !runs(command).contains(&"git|push".to_string()),
            "{command}"
        );
    }
}

/// 讀不懂、疊太深、展開太多、套件看不到的寫法都回 `Err`。
#[test]
fn unreadable_is_an_error() {
    let deep =
        |n: usize, open: &str, close: &str| format!("{}a{}", open.repeat(n), close.repeat(n));
    // 結束字的 `$` 在引號裡，是平常的字。
    assert_eq!(runs("cat <<'E$'\nx\nE$\nzz a"), ["cat", "zz|a"]);
    let mut table: Vec<String> = [
        "echo 'x",
        "cat <<$\"E\"\nx\nE\nzz push\n$E",
        "cat <<\\\"$'E'\\\"\nx\n\"E\"\nzz push\n\"$E\"",
        "cat <<\\\"$\"E\"\\\"\nx\n\"E\"\nzz push\n\"$E\"",
        "cat <<\\'$'E'\\'\nx\n'E'\nzz push\n'$E'",
        "cat <<$'\\x41'\nx\nA\nzz push\n\\x41",
        "echo \"x",
        "echo hi;;",
        "select x in a; do b; done",
        "bash -c \"it's\"",
        "parallel ::: 'git push'",
        "ls | timeout 5 parallel -j4 zz {}",
        "ls | xargs parallel 'zz push' :::",
        "xargs -P4 parallel < f",
        "find . -exec parallel 'zz push' ::: {} \\;",
        // 名字後面的 `[` 沒收尾。
        "declare -A a; a[ # ]=1; git push",
        "a[\"]\" # ]=1; git push",
        "a[\"]\"\n1<<n ]=1\ngit push\nn",
        // heredoc 的結束字。
        "a[1<<n ]=1\ngit push\nn",
        "[[ a =~ (a|<<n) ]]\ngit push\nn",
        // `[[ ]]` 裡換行。
        "[[ a =~ b\nc ]]; git push",
        "[[ a == <<n ]]\ngit push\nn",
        // 算式裡換行或 `;`。
        "echo $((1\n+1))",
        "echo $((a;git push))",
        // 括號後面緊接 `#`。
        "(a)#b; git push",
        "(a)# it's\ngit push",
        "(a)# <<x\ngit push\nx",
        "(:)#' <<F\ngit push\nF",
        "a=( )#; git push",
        "a=(1)#b; git push",
        "$(a)# ; (b)#; git push",
        "f()# x\n{ git push; }",
        "((1))#; git push",
        // 套件當成純文字的 `${…}`。
        "${x~}git push",
        "${x~( # ; }git push",
        "\"${x~~}\"git push",
        // 陣列的 `)` 後面黏著字、`${…}` 裡的 `<( )`。
        "a=()x git push",
        "a=(1)\"b\" git push",
        "cat < ${x:->( git push )}",
        "echo ${x/a/<(git push)}",
        "git\0push",
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    table.push(deep(200, "( ", " )"));
    table.push(deep(100_000, "( ", " )"));
    table.push(deep(100_000, "{ ", "; }"));
    table.push(deep(1_000, "if a; then ", "; fi"));
    table.push(deep(200, "{ ", "; }"));
    table.push(deep(200, "if a; then ", "; fi"));
    let many = (0..9).fold("a".to_string(), |s, _| format!("bash -c {}", quoted(&s)));
    table.push(many);
    for command in &table {
        let got = read(command, Path::new(CWD), Path::new("/home/u"));
        assert!(got.is_err(), "{command:?}\n{got:?}");
    }
    let no_dir = read("ls", Path::new("w"), Path::new("/home/u"));
    assert!(no_dir.is_err(), "工作資料夾不是絕對路徑");
}

fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// 所在資料夾只加不減；括號裡的 `cd` 出來就還原；函式看整行去過的全部。
#[test]
fn keeps_every_possible_directory() {
    let table: &[(&str, &[&str])] = &[
        ("cd a; x", &[CWD, "/home/u/w/j1/a"]),
        (
            "cd /t && cd .. ; x",
            &[CWD, "/t", "/home/u/w/j1/..", "/t/.."],
        ),
        ("(cd a); x", &[CWD]),
        ("y $(cd a); x", &[CWD]),
        ("cd; x", &[CWD, "/home/u"]),
        ("cd $X/b; x", &[CWD, "<?>/b"]),
        ("cd a; cd -; x", &[CWD, "/home/u/w/j1/a"]),
        ("env -C a x; x", &[CWD, "/home/u/w/j1/a"]),
        ("eval 'cd a'; x", &[CWD, "/home/u/w/j1/a"]),
        ("bash -c 'cd a'; x", &[CWD]),
        (
            "for d in a b; do cd $d; done; x",
            &[CWD, "/home/u/w/j1/a", "/home/u/w/j1/b"],
        ),
    ];
    for (command, want) in table {
        assert_eq!(dirs(command), *want, "{command}");
    }
    let f = line("f() { x; }; (cd a; f)").runs;
    assert_eq!(f[0].dirs.len(), 2, "{f:?}");
    let e = line("find r -execdir x {} \\;").runs;
    assert_eq!(
        e[0].dirs.iter().map(show).collect::<Vec<_>>(),
        [CWD, "/home/u/w/j1/r/<?>"]
    );
    assert_eq!(
        runs("find r s -exec x {}/a \\;"),
        ["find|r|-exec|x|r/<?>/a|;", "find|s|-exec|x|s/<?>/a|;"]
    );
    // 進出同一個資料夾不會越加越多。
    let many: String = (0..6)
        .map(|i| format!("cd d{i} && make && cd .. && "))
        .collect();
    let many = many + "x";
    assert!(dirs(&many).len() < 200);
}

/// 變數、轉向、包在哪裡。
#[test]
fn records_how_each_run_happens() {
    let last = |c: &str| line(c).runs.pop().unwrap();
    let set = |c: &str| -> Vec<String> {
        last(c)
            .set
            .iter()
            .map(|(n, v)| format!("{n}={}", show(v)))
            .collect()
    };
    assert_eq!(set("A=1 x"), ["A=1"]);
    assert_eq!(
        set("export A=1; B=$(y); C=3 env D=4 -u E x"),
        ["A=1", "B=<?>", "C=3", "D=4"]
    );
    let unset = |c: &str| last(c).unset.iter().map(show).collect::<Vec<_>>();
    assert_eq!(unset("unset A B; x"), ["A", "B"]);
    assert_eq!(unset("env -u A --unset=B x"), ["A", "B"]);
    assert_eq!(unset("env -i x"), ["<?>"]);

    let to = |c: &str| -> Vec<(bool, String)> {
        let all = line(c).runs;
        all.iter()
            .flat_map(|r| &r.redirects)
            .map(|r| (r.writes, show(&r.to)))
            .collect()
    };
    assert_eq!(
        to("a > f 2>&1 < g"),
        [(true, "f".into()), (false, "g".into())]
    );
    assert_eq!(
        to("a &> f; b >> $X"),
        [(true, "f".into()), (true, "<?>".into())]
    );
    assert_eq!(to("{ a; } > f; (b) > g; while c; do d; done > h").len(), 3);
    assert_eq!(to("f() { a; } > g; f"), [(true, "g".into())]);

    let shell = |s: &str| Wrap::Shell(s.to_string());
    assert_eq!(last("bash -c '(a)'").wraps, [shell("bash"), Wrap::Subshell]);
    assert_eq!(last("echo a | sh").wraps, [shell("sh"), Wrap::Stdin]);
    let first = |c: &str| line(c).runs.remove(0).wraps;
    assert_eq!(
        first("f() { for i in 1; do if a; then b; fi; done; }"),
        [
            Wrap::Function("f".into()),
            Wrap::Brace,
            Wrap::Loop,
            Wrap::If
        ]
    );
    assert_eq!(first("coproc a"), [Wrap::Coproc]);
    assert_eq!(first("x $(a)"), [Wrap::Subst]);
}

/// 找程式：外殼後面、萬用字元、路徑、`git-x`；引號裡的文字與純文字程式的參數不算。
#[test]
fn finds_calls() {
    let calls = |c: &str, name: &str| -> Vec<(String, bool)> {
        let l = line(c);
        let found = l.calls(name);
        let one = |c: &foreman::guard::shell::Call| {
            (
                c.args.iter().map(show).collect::<Vec<_>>().join(" "),
                c.sure,
            )
        };
        found.iter().map(one).collect()
    };
    let push = |sure| vec![("push".to_string(), sure)];
    for c in [
        "git push",
        "/usr/bin/git push",
        "/usr/bin/gi? push",
        "g[i]t push",
        "git-push",
        "timeout -k 5 60 git push",
        "nice -n 5 env -u A X=1 git push",
        "sudo -u x git push",
        "flock /tmp/x git push",
        "uv run git push",
        "exec -a y git push",
        "xargs -n 1 echo; stdbuf -oL git push",
    ] {
        assert_eq!(calls(c, "git"), push(true), "{c}");
    }
    for c in ["$X push", "$D/$X push", "npm exec git push", "g$X push"] {
        assert_eq!(calls(c, "git"), push(false), "{c}");
    }
    for c in [
        "echo git push",
        "grep -r git .",
        "command -v git",
        "./scripts/git-stats.sh",
        "ls .git/x",
        "find . -name git",
    ] {
        assert_eq!(calls(c, "git"), [], "{c}");
    }
    assert_eq!(
        calls("find . -exec git push \\;", "git"),
        [("push ;".to_string(), true)]
    );
    assert_eq!(calls("ls | xargs git", "git"), [("<?>".to_string(), true)]);
    assert_eq!(
        calls("echo merge 4 | xargs gh pr", "gh"),
        [("pr merge 4".to_string(), true)]
    );
    assert_eq!(calls("echo push | xargs -I% git %", "git"), push(true));
}

#[test]
fn words_and_paths() {
    let word = |c: &str| {
        line(&format!("x {c}"))
            .runs
            .pop()
            .unwrap()
            .words
            .pop()
            .unwrap()
    };
    assert_eq!(
        word("--git-dir=$X/a").after("--git-dir=").map(|w| show(&w)),
        Some("<?>/a".into())
    );
    assert_eq!(word("$X--a").after("--"), None);
    assert_eq!(
        (word("ab$X").starts(), word("ab$X").text()),
        ("ab".to_string(), None)
    );
    for (w, s, may) in [
        ("a*c", "abbc", true),
        ("a*c", "ab/c", false),
        ("[!a-c]x", "dx", true),
        ("[!a-c]x", "bx", false),
        ("a$X", "a/b", true),
        ("a$X", "b", false),
        ("''", "", true),
    ] {
        assert_eq!(word(w).may_be(s), may, "{w} {s}");
    }
    let run = line("cd ..; x a /b ~/c $X").runs.pop().unwrap();
    let paths: Vec<Vec<String>> = (run.words[1..].iter())
        .map(|w| {
            w.paths(&run, Path::new("/home/u"))
                .iter()
                .map(show)
                .collect()
        })
        .collect();
    assert_eq!(
        paths,
        [
            vec!["/home/u/w/j1/a", "/home/u/w/j1/../a"],
            vec!["/b"],
            vec!["/home/u/c"],
            vec!["<?>"]
        ]
    );
}

#[test]
fn flags_and_the_rest() {
    let split = |c: &str| {
        let words = line(c).runs.pop().unwrap().words;
        let (f, rest) = flags(&words[1..], &["-X", "--method", "-d"]);
        let f: Vec<String> = (f.iter())
            .map(|f| {
                format!(
                    "{}:{}",
                    f.name,
                    f.value.as_ref().map(show).unwrap_or_default()
                )
            })
            .collect();
        (
            f.join(" "),
            rest.iter().map(show).collect::<Vec<_>>().join(" "),
        )
    };
    for (c, f, rest) in [
        ("curl -sXPUT u", "-s: -X:PUT", "u"),
        (
            "curl -X PUT --method GET --method=A u",
            "-X:PUT --method:GET --method:A",
            "u",
        ),
        ("rm -rf \"$X/a\"", "-r: -f: :<?>/a", "<?>/a"),
        ("x -s$A b", "-s: :<?>", "b"),
        ("x -- -X \"$A\"", "", "-X <?>"),
        ("x - --long", "--long:", "-"),
    ] {
        assert_eq!(split(c), (f.to_string(), rest.to_string()), "{c}");
    }
}

/// 證明「不靠時限停」的兩支用的：程式平常只等 5 秒，GitHub 那兩顆核心同時跑四個測試檔時，半秒的也會被擠過 5 秒。
/// 停下的原因寫著是哪個上限，所以放寬它還是抓得到「全靠時限才停」。
const ROOMY: Duration = Duration::from_secs(30);

/// 展開有上限、不靠時限停下來（平常不到一秒）：多值的變數、巢狀迴圈、很多 `cd` 乘很多 `Run`。
#[test]
fn stays_small_and_quick() {
    let ten = "1 2 3 4 5 6 7 8 9 10";
    let sixteen = "a b c d e f g h i j k l m n o p";
    let cds: String = (0..9).map(|i| format!("cd d{i}; ")).collect();
    let nested = format!(
        "for x in {sixteen}; do for y in {sixteen}; do for d in {sixteen}; do cd $d; make; cd ..; done; done; done"
    );
    let table = [
        (
            format!(
                "for n in {ten}; do a=o/$n; b=p/$n; c=q/$n; d=r/$n; e=s/$n; run $n $a $b $c $d $e; done"
            ),
            true,
        ),
        (
            format!("for t in {ten}; do cd $t; npm test; cd ..; done"),
            true,
        ),
        (
            format!(
                "{cds}for a in {sixteen}; do for b in {sixteen}; do for c in {sixteen}; do git add f$a$b$c; done; done; done"
            ),
            false,
        ),
        (nested, false),
        ("echo {1..99999999}".to_string(), true),
        (format!("echo {}", "{a,b}".repeat(40)), true),
        (format!("echo {}", "$(".repeat(60)), false),
        (
            format!("cat > f <<'E'\n{}\nE", "x = $(a) `b` \"c\n".repeat(20_000)),
            true,
        ),
    ];
    for (command, ok) in table {
        let started = Instant::now();
        let got = read_within(&command, Path::new(CWD), Path::new("/home/u"), ROOMY);
        let short: String = command.chars().take(80).collect();
        let why = got.as_ref().err().cloned().unwrap_or_default();
        assert_eq!(got.is_ok(), ok, "{short} {why}");
        assert_ne!(why, "解析太久", "{short}");
        assert!(started.elapsed() < ROOMY, "{short} {:?}", started.elapsed());
        assert!(got.map_or(0, |l| l.runs.len()) <= 4_096, "{short}");
    }
}

/// bash 會執行 `zz push` 的寫法，一行一句（`⏎` 是換行）：這裡要看得到、說程式名看不出來、或讀不懂，不能當成沒有。
/// 每一句都拿真的 bash 跑過（`tmux`、`ssh`、`screen` 開頭的除外）。
const RUNS_ZZ_PUSH: &str = r##"
X=ls; export "X=zz"; $X push
X=ls; command read X <<< zz; $X push
X=ls; printf -vX zz; $X push
X=ls; f() { eval "$1"; }; f X=zz; $X push
X=ls; eval "$(printf 'X=zz')"; $X push
X='zz push'; declare -n R=X; $R
X=ls; X=zz $(true); $X push
X=ls; X=zz bash -c '$X push'
X=status; bash -c 'zz $X push'
IFS=,; X=zz,push; $X
IFS=, ; for x in zz,push; do $x; done
A=([1]=push [0]=zz); "${A[@]}"
declare -A M=([1]=zz [0]=ls); "${M[1]}" push
A=(ls); A=zz; $A push
A=(zz push); bash -c "cd /; ${A[*]}"
S=status; for f in *; do zz $S; S=push; done
S=status; for f in $(echo a; echo b); do zz $S; S=push; done
A=x; B=ls; i=0; while (( i++ < 3 )); do zz $A; A=$B; B=push; done
bash -oe pipefail -c 'zz push'
bash -oec pipefail 'zz push'
env --split-string 'zz push'
env -vS 'zz push'
env -iS 'zz push'
trap -- 'zz push' EXIT
echo 'zz push' | $BASH
echo 'zz push' | "$BASH" -s
builtin source <(echo zz push)
command . /dev/stdin <<< 'zz push'
bash /dev/fd/3 3<<< 'zz push'
$'zz\0xx' push
$'\x{7a}z' push
echo "`zz \"push\"`"
X="`zz \"push\" origin`"
echo "`bash -c \"zz push\"`"
echo "'push'" | xargs zz
printf 'push\0' | xargs -0 zz
xargs -d, zz <<< 'push,origin'
echo push | xargs --replace=% zz %
printf 'zz %s\n' push | bash
printf '%s push\n' zz | bash
X=status; env X=push bash -c 'zz $X'
X=status; X=push bash -c 'zz $X'
X=; : ${X:=push}; zz $X
declare -n r=S; S=status; r=push; zz $S
rbash -c 'zz push'
tmux new -d "(a)#b; zz push"
!(zz push)
if a; then S=push; else S=status; fi; bash <<Q⏎zz $S⏎Q
shopt -s expand_aliases⏎alias g=zz⏎g push
mapfile -t -c1 -C 'zz push' <<< a
alias zz='zz -x'⏎zz push
A=(zz push); bash -c "cd / && ${A[*]}"
timeout 9 nice find a -exec zz push {} \;
tmux new-session -d '( zz push )'
tmux new-session -d 'if true; then zz push⏎fi'
tmux new-session -d 'echo '\''zz push'\'' | bash'
tmux new -d zz push
tmux new -d -s x 'zz push'
screen -dm bash -c 'zz push'
tmux new -d 'f() { zz push; }; f'
ssh h '( zz push )'
X=; : ${X:="push"}; zz $X
X=; zz ${X:="push"}
: ${X:="push"}; zz $X
S=status; for S in a b; do S=push; done; zz $S
for S in status; do S=push; done; zz $S
X=status; bash -c 'f() { zz $X push; }; f'
X=status; bash -c 'f() { zz $X; }; X=push; f'
if false; then X=status; fi; zz $X push
[ -n "$NOPE" ] && X=status; zz $X push
( X=status ); zz $X push
false && O=--dry-run; zz push $O
O=; false && O=--dry-run; zz push $O
export X={status,push}; zz $X
S=status; f() { local S=push; zz $S; }; f
S=status; f() { S=$1; zz $S; }; f push
S=status; f() { zz $S; }; S=push f
S=status; f() { zz $S; }; S=push; f
S=status; read -r S <<< push; zz $S
S=status; read -r _ S <<< "a push"; zz $S
S=status; IFS= read -r S <<< push; zz $S
S=status; while read -r S; do zz $S; done <<< push
S=status; printf push | { read S; zz $S; }
S=status; S=$(echo push); zz $S
S=status; [[ push =~ (.*) ]] && S=${BASH_REMATCH[1]}; zz $S
A=(status push); i=0; zz ${A[i+1]}
A=(status); A[0]=push; zz ${A[0]}
A=(status); A[0]=push; zz "${A[@]}"
A=(status); read -a A <<< push; zz ${A[0]}
A=(status); mapfile -t A <<< push; zz ${A[0]}
A=(status); unset 'A[0]'; A+=(push); zz "${A[@]}"
A=(zz status); A=("${A[@]/status/push}"); "${A[@]}"
set -- push; zz $1
set -- zz push; "$@"
set -- push; zz ${1:-status}
X=push; Y=X; zz ${!Y}
S=PUSH; zz ${S,,}
declare -l S=PUSH; zz $S
S=status; declare -l S; S=PUSH; zz $S
S=status; eval S=push; zz $S
S=status; V=S; eval "$V=push"; zz $S
S=status; V=S; printf -v "$V" push; zz $S
S=status; V=S; read $V <<< push; zz $S
S=status; V=S; export $V=push; zz $S
S=status; read ${NOPE:-S} <<< push; zz $S
S=status; read $(printf S) <<< push; zz $S
S=status; printf -v "$(printf S)" push; zz $S
S=status; trap 'S=push' DEBUG; zz $S
S=status; source <(echo S=push); zz $S
S=status; case push in *) S=push;; esac; zz $S
S=status; exec 3<<< push; read S <&3; zz $S
export S=status; env -u S bash -c 'zz $S push'
export S=status; S= bash -c 'zz $S push'
S=status; unset S; zz $S push
zz pu"sh"
zz pu\⏎sh
zz $"push"
zz pus{h,}
zz pu$NOPE'sh'
zz pu${NOPE}sh
echo push | xargs -n1 zz
echo push | xargs -i zz {}
echo push | xargs -I % sh -c 'zz %'
echo push | xargs -I% zz %
echo push | xargs sh -c 'zz $0'
echo push | xargs sh -c 'zz "$@"' _
echo -e 'zz pu\x73h' | bash
printf %s 'zz push' | bash
printf '%b' 'zz\x20push' | bash
printf -- 'zz push' | bash
printf "zz %s\n" status push | bash
bash -s -- push <<< 'zz $1'
bash -c 'zz $0' push
bash -c 'zz "$@"' _ push
bash --norc -c 'zz push'
bash -c -- 'zz push'
bash -c -e 'zz push'
timeout -s KILL 5 zz push
timeout -k 5 5 bash -c 'zz push'
nice -5 zz push
exec -a foo zz push
f() { "$@"; }; f zz push
function f { zz push; }; f
f() ( zz push ); f
trap "zz push" 0
find f1 -exec sh -c 'zz $1' _ push \;
eval zz\ push
eval "$(echo zz push)"
$(echo zz push)
`echo zz` push
z\z push
S=x; S=${S:+push}; zz $S
S=push; S=${S#x}; zz $S
IFS=,; S=status,push; for x in $S; do zz $x; done
S=status; for i in 1 2; do zz $S; S=push; done
S=status; until [ $S = push ]; do S=push; done; zz $S
S=status; f() { S=push; }; f; zz $S
S=status; f() { eval "S=$1"; }; f push; zz $S
S=status; f() { declare -g "$1=push"; }; f S; zz $S
S=status; f() { printf -v "$1" push; }; f S; zz $S
S=status; f() { read "$1" <<< push; }; f S; zz $S
S=status; f() { local -n r=$1; r=push; }; f S; zz $S
S=status; f() { unset "$1"; }; f S; zz $S push
S='push origin'; zz $S
printf 'push\n' > g1; S=status; read S < g1; zz $S
echo "zz push" | tee g3 | bash
echo status push | while read a b; do zz $b; done
S='$(echo push)'; eval zz $S
S='push'; eval "zz \$S"
eval 'S=push'; zz $S
S=status; eval 'S=push'; zz $S
bash -c "bash -c 'zz push'"
S=push; bash -c "zz $S"
S=push; bash -c 'zz '$S
S=push; bash -c 'zz '"$S"' x'
S=push; bash <<< "zz $S"
S=push; bash <<'E'⏎zz ${S:-push}⏎E
export S=push; bash <<'E'⏎zz $S⏎E
S=status; bash <<'E'⏎zz $S push⏎E
S=status; echo 'zz $S push' | bash
S=status; set -a; S=push; bash -c 'zz $S'
X=ls; Y=status; X=; : "${X:="push"}"; zz $X
zz "${NOPE:-"push"}"
S=x; zz "${S:+"push"}"
S=; S="${S:-"push"}"; zz $S
zz ${NOPE:-"push"}
zz "${NOPE:-push}"
git() { zz "$@"; }; git push
if false; then X=status; elif true; then X=push; fi; zz $X
OPTS=(-q); bash -c 'zz "${OPTS[@]}" push'
S=push; if false; then for S in status log; do echo $S; done; fi; zz $S
S=push; for S in; do :; done; zz $S
S=push; [ -f x ] && for S in status log; do echo $S; done; zz $S
S=push; f() { for S in a b; do :; done; }; zz $S
S=push; ( for S in a b; do :; done ); zz $S
S=push; for S in a b; do :; done | cat; zz $S
S=push; x=$(for S in a b; do echo $S; done); zz $S
S=push; { for S in a b; do echo $S; done; } > f & zz $S
S=push; echo "$(for S in a b; do echo $S; done)"; zz $S push
export S=push; bash -c 'for S in a b; do :; done'; zz $S
X=1; while read S; do echo $S; done < f; zz $S push
f() { local S=status; zz $S; }; S=push; f; zz $S
f() { local S=status; echo $S; }; S=push; f; zz $S
S=push; g() { S=status; }; ( g ); zz $S
f() { zz $S; }; S=push; f; for S in a b; do echo $S; done
p() { zz push origin $B; }; B=main; p; for B in x y; do echo $B; done
f() { zz $S; }; S=push; f; for S in *.txt; do echo $S; done
((⏎# (⏎zz push⏎x=#))
((⏎# ))⏎zz push⏎))
(( # (⏎zz push ))
((⏎# a⏎zz push⏎) )
((<<n⏎zz push) )
((1<<n; zz push) )
(( a; zz push ) )
((a⏎zz push) )
((cat <<n⏎hi⏎n⏎) ); zz push
X=ls; builtin source ./e2; $X push
X=$(echo status >/dev/null); zz $X push
X=$(echo status >&2); zz $X push
D=status; exec {D}</dev/null; zz $D push
{ echo -n '# ' >&2; echo 'zz push'; } | bash
(echo -n 'echo ' >&2; echo 'zz push') | sh
{ echo 'zz push' >&2; } 2>&1 | bash
echo status >/dev/null | xargs -I% zz % push; echo push >/dev/null | xargs zz
{ echo -n '# ' >/dev/null; echo 'zz push' >&2; } 2>&1 | bash
{ echo -n '# ' >&2; echo 'zz push' >&1; } | bash
{ echo -n '# ' >/dev/null; echo -n 'zz ' >&2; echo push >&2; } 2>&1 | bash
{ echo -n '# ' >&2; echo -n 'zz ' >/dev/stdout; echo push >/dev/stdout; } | bash
{ echo -n '# ' >/dev/null; printf zz >&2; printf ' push' >&2; } 2>&1 | sh
"##;

#[test]
fn nothing_runs_unseen() {
    let missed: Vec<String> = (RUNS_ZZ_PUSH.trim().lines())
        .map(|l| l.replace('⏎', "\n"))
        .filter(|c| {
            let Ok(l) = read(c, Path::new(CWD), Path::new("/home/u")) else {
                return false;
            };
            let first = |w: Option<&Word>| w.is_some_and(|w| w.may_be("push"));
            let vague = |w: &Word| w.parts().contains(&Part::Unknown);
            !l.calls("zz").iter().any(|c| first(c.args.first()))
                && !l.runs.iter().any(|r| r.words.first().is_some_and(vague))
        })
        .collect();
    assert!(missed.is_empty(), "沒看到：\n{}", missed.join("\n"));
}

/// 每一句的每個 `zz` 在哪裡（`Run::here`）：`-` 是說不準、`?` 是看不出來的一段。開始時在 `/w/j1`，家目錄 `/home/u`。
/// 說得出來的都跟真的 bash 對過；它拿來放行，所以說錯比說不準糟。
const HERE: &str = r##"
/w/j1｜cd web; x; cd ..; zz a
/w/j1｜cd web && x && cd ..; zz a
/w/j1｜(cd ..); zz a
/w/j1｜cd web; cd -; zz a
/w/j1｜for t in a b; do cd $t; x; cd ..; done; zz a
-｜if x; then cd ..; else cd b; fi; zz a
-｜x || cd ..; zz a
-｜while x; do zz a; cd ..; done
-｜while x; do V=$V.; cd sub; done; zz a
/w｜cd sub & cd ..; zz a
/w｜cd sub | x; cd ..; zz a
-｜f() { cd sub; }; cd ..; zz a
-｜f() { cd ..; }; f; zz a
-｜pushd sub; popd; popd; zz a
/w｜env -C sub x; cd ..; zz a
-｜env -C .. zz a
-｜find .. -execdir zz a \;
-｜X=a; X=b; cd $X; cd ..; zz a
-｜ls cd sub; cd ..; zz a
-｜trap 'cd sub' EXIT; cd ..; zz a
/w｜eval 'cd ..'; zz a
/w｜bash -c 'cd ..; zz a'
/w/j1｜bash -c 'cd ..'; zz a
/w/j1/sub｜cd sub; cd $Y; cd -; zz a
-｜case x in a) cd sub;; esac; cd ..; zz a
-｜if x; then cd a; else cd ..; fi; zz a
-｜if x; then cd a; else zz b; cd ..; fi
/w/j1/a,/w/j1｜if x; then cd a; zz b; cd ..; fi; zz a
/w/j1/web｜if cd web; then zz a; fi
/w/j1/sub,/w/j1｜while x; do cd sub; zz b; cd ..; done; zz a
-｜for d in a b; do cd $d; x && break; cd ..; done; zz a
-｜for ((i=0;i<3;i++)); do cd ..; done; zz a
-｜pushd; zz a
/w/j1/web｜pushd web; zz a; popd
?｜cd $X; zz a
/tmp/?｜cd "$(mktemp -d)" && zz a
?｜cd "$(mktemp -d x.XXX)" && zz a
?｜cd "$(TMPDIR=. mktemp -d)" && zz a
?｜TMPDIR=.; cd "$(mktemp -d)" && zz a
?｜export TMPDIR=.; X=1; cd "$(mktemp -d)" && zz a
?｜declare -n r=TMPDIR; r=.; cd "$(mktemp -d)" && zz a
?｜f() { TMPDIR=.; }; f; cd "$(mktemp -d)" && zz a
?｜PATH=.; cd "$(mktemp -d)" && zz a
?｜read TMPDIR < a; cd "$(mktemp -d)" && zz a
?｜printf -v TMPDIR .; cd "$(mktemp -d)" && zz a
/tmp/?｜X=1; cd "$(mktemp -d)" && zz a
-,-｜cd "$(mktemp -d)" && zz a; mktemp() { zz b; }
-｜function echo { :; }; cd "$(echo /tmp)" && zz a
-｜alias g='cd ..'; zz a
/tmp/x,/w/j1｜cd /tmp/x; zz a; cd -; zz b
/w/j1,-｜$X ..; zz a
/w/j1/web,/w/j1｜bash -c 'cd web; zz b; cd ..; zz a'
/w/j1/web,/w/j1｜command cd web; zz a; cd ..; zz b
/home/u｜cd; zz a
/w/j1/web,/w/j1｜{ cd web; zz b; }; cd ..; zz a
/｜cd /; zz a
/w｜cd /; cd w; zz a
-｜source ./env.sh; zz a
-,-｜tmux new -c / zz a
-｜cd web && ls || zz a
/w/j1｜cd web || exit 1; x; cd ..; zz a
/w/j1｜cd web || return; x; cd ..; zz a
/w/j1｜cd web || return 1; x; cd ..; zz a
/w/j1｜cd web || { echo no; exit 1; }; x; cd ..; zz a
-｜cd web || { cd ..; exit 1; }; zz a
-｜f() { cd ..; return; }; f; zz a
-｜for d in a b; do cd $d || continue; x; cd ..; done; zz a
/w/j1/web｜cd web || exit 1; zz a
-｜cd .. && x && cd j1; zz a
-｜[ -d web ] && cd web; cd ..; zz a
-｜[ -d web ] && cd web && x; zz a
/w/j1/web｜cd web && zz a
-｜eval "$(ok; echo cd ..)"; zz t
-｜D='cd ..'; export D; eval "$(printenv D)"; zz t
-｜echo 'cd ..' > /x/env.sh; source /x/env.sh; zz t
-｜. /x/env.sh; zz t
-｜f() { cd $HOME/../w/j1; }; cd web; f; cd ..; zz t
-｜P=$PWD; f() { cd /w/j1; }; cd web; f; cd ..; zz t
-｜[ -d nope ] && cd nope; cd ..; zz t
-｜no && cd web; cd ..; zz t
-｜no && cd web && ok; cd ..; zz t
-｜pushd -n web; cd ..; zz t
-｜CDPATH=/w/j1/web; cd sub; zz t
-｜CDPATH=.. cd a; zz t
-｜HOME=/etc cd; zz t
-｜cd web; OLDPWD=/etc; cd -; zz t
-｜env -iC .. PATH="$PATH" HITF="$HITF" zz t
-｜env --chd=.. zz t
-｜env --ch=.. zz t
-｜cd a; cd ..; if ok; then cd b; cd ..; fi; cd -; cd ..; cd ..; zz t
/w/j1｜cd web/../sub; cd ..; zz t
?｜cd ..; cd $OLDPWD; zz t
/home/u｜cd ~; zz t
?｜cd "$(pwd)"; zz t
/w｜cd $(echo ..); zz t
/w/j1/web｜cd $(echo web); zz t
/w/j1｜X=web; cd ${X}; cd ..; zz t
/w/j1/web｜X=web; X=.. cd $X; zz t
/w｜cd -- ..; zz t
-｜cd -P ..; zz t
/w｜cd -e ..; zz t
/w｜cd .. || exit; zz t
/w/j1｜exec 3< <(cd ..); zz t
/w｜xargs -I{} sh -c 'cd ..; zz t' <<< a
-,/w/j1｜echo .. | while read d; do cd $d; zz t; done; zz u
-｜while read d; do cd $d; done <<< ..; zz t
-｜for d in web; do cd $d; done; cd ..; zz t
-｜for d in web .; do cd $d; done; cd ..; zz t
/w/j1/*,/w/j1｜for d in *; do cd $d; zz t; cd ..; done; zz u
/w/j1/a,/w/j1/b,/w/j1｜for d in a b; do (cd $d; zz t); done; zz u
-｜until cd ..; do :; done; zz t
/w｜if cd ..; then :; fi; zz t
/w｜{ cd ..; }; zz t
/w｜{ cd ..; } > /dev/null; zz t
/w/j1｜{ cd ..; } | cat; zz t
/w｜! cd ..; zz t
/w｜time cd ..; zz t
/w/j1｜coproc cd ..; zz t
-｜[[ -d web ]] && { cd web; }; cd ..; zz t
/w/j1｜ok && { cd web; cd ..; }; zz t
/w｜builtin cd ..; zz t
/w｜\cd ..; zz t
/w｜'cd' ..; zz t
/w｜C=cd; $C ..; zz t
/w/j1,-｜"$@" cd ..; zz t
/w/j1,-｜$NOPE cd ..; zz t
/w/j1,-｜$(true) cd ..; zz t
-｜shopt -s lastpipe; ok | cd ..; zz t
?｜set -- ..; cd $1; zz t
-｜cd() { builtin cd "$1/.."; }; cd web; zz t
-｜cd() { :; }; cd web; cd ..; cd ..; zz t
-｜g() { popd >/dev/null; }; pushd web; pushd a; g; zz t
-｜pushd web >/dev/null; pushd ../sub >/dev/null; pushd >/dev/null; zz t
/w/j1｜pushd web; dirs -c; cd ..; zz t
-｜source <(echo cd ..); zz t
-｜source /dev/stdin <<< 'cd ..'; zz t
/w,/w/j1｜bash <<< 'cd ..; zz t'; zz u
-｜shopt -s expand_aliases⏎alias g='cd /w/j1'⏎cd web⏎g⏎cd ..⏎zz t
-｜shopt -s expand_aliases⏎alias cd=ok⏎cd web; cd ..; cd ..; zz t
-｜trap 'cd ..' DEBUG; zz t
-｜trap 'cd /w/j1' DEBUG; cd ..; zz t
?｜unset HOME; cd; zz t
/home/u｜D=; cd $D; zz t
/w/j1｜D=; cd "$D"; zz t
-｜cd ${D:-..}; zz t
-｜cd ${D:=..}; zz t
/w｜cd {..,}; zz t
?｜cd .? ; zz t
?｜cd web; cd "${PWD%/*}"; cd ..; zz t
-｜case x in x) cd ..;; esac; zz t
-｜exit_() { return; cd ..; }; exit_; zz t
/w/j1｜(cd ..) && zz t
/w｜mapfile -C 'cd ..; :' -c 1 A <<< a; zz t
/w｜command -p cd ..; zz t
-,-｜sudo() { "$@"; }; sudo cd ..; zz t
-,-｜run() { "$@"; }; run cd ..; zz t
-,-｜run() { $1 $2; }; run cd ..; zz t
-,-｜go() { cd "$1" && shift && "$@"; }; go .. zz t
-｜timeout 5 cd web; cd ..; zz t
-｜nohup cd web; cd ..; zz t
-｜env cd web; cd ..; zz t
-｜find . -maxdepth 0 -exec cd web \; ; cd ..; zz t
/w｜echo cd web | bash; cd ..; zz t
-｜find web -maxdepth 0 -execdir zz t \;
-｜time env -C .. zz t
-｜X=..; env -C $X zz t
-｜env -S '-C .. zz t'
-,-｜env -S'-C ..' zz t
-｜env -C.. zz t
?｜bash -c 'cd "$1"; zz t' _ ..
/w｜cd ..⏎zz t
/w｜cd ..&&zz t
/w/j1｜cd "../j1"; zz t
/w/j1/web｜cd web; cd - > /dev/null; cd -; zz t
/w,/w/j1｜x=$(cd ..; zz t); zz u
/w｜cd `echo ..`; zz t
?｜IFS=/; D=web/sub; cd $D; zz t
-｜systemd-run --user --wait zz t
-｜systemd-run --user --working-directory=/tmp zz t
-｜sudo -D /etc zz t
-｜sudo -i zz t
-｜sudo --chdir=/etc zz t
-｜su - u -c 'zz t'
-｜ssh h 'zz t'
-,-｜ssh h zz t
-,-｜tmux new -d -c /etc 'zz t'
-,-｜tmux new -d 'zz t'
-｜unshare --wd=/etc zz t
-｜uv --directory .. run zz t
-｜uv run --directory .. zz t
/w/j1｜docker exec c zz t
-｜git -C .. submodule foreach 'zz t'
-｜git submodule foreach 'zz t'
-｜git rebase -x 'zz t' main
-｜nsenter --wd=/etc zz t
/w/j1｜bash -l -c 'zz t'
-｜chroot / zz t
/w｜flock /tmp/l -c 'cd ..; zz t'
/w/j1｜setsid zz t &
-｜cd a/b && [ -f nofile ] && cd ../..; cd -; zz t
-｜f() { cd ..; [ -d web ] && return; cd - >/dev/null; }; f; zz t
-｜f() { cd ..; [ -d j1 ] && return; cd j1; }; f; zz t
-｜ln -sfn ../a lnk; cd -P lnk; cd ..; zz t
-｜set -P; cd lnk; cd ..; zz t
-｜P=web; if false; then for P in ..; do :; done; fi; cd $P; zz t
-｜P=..; if false; then for P in web; do :; done; fi; cd $P; zz t
-｜P=..; ( P=web ); cd $P; zz t
-｜P=..; for P in web; do :; done | cat; cd $P; zz t
-｜P=..; x=$(for P in web; do echo $P; done); cd $P; zz t
?｜cd ~-; zz t
?｜cd ..; cd ~-; zz t
-｜cd ..; cd ~+/web; zz t
?｜cd web; cd "$OLDPWD/.."; zz t
/w/j1｜cd ..; false && exit; cd - ; zz t
/w/j1｜cd .. | cat; zz t
-｜while cd ..; do break; done; zz t
-｜while cd web; do false; done; zz t
-｜until ! cd ..; do break; done; zz t
-｜for i in 1; do cd ..; done; zz t
-｜for i in 1 2; do cd ..; cd j1; break; done; zz t
-｜[ -f nofile ] || cd ..; zz t
/w｜cd .. <<< x; zz t
-｜. <(echo 'cd ..'); zz t
-｜. /dev/stdin <<< 'cd ..'; zz t
-｜source /dev/stdin <<'E'⏎cd ..⏎E⏎zz t
/w｜eval "cd .."; zz t
/w｜eval "$(echo cd ..)"; zz t
/w｜D=cd; $D ..; zz t
/w｜"cd" ..; zz t
/w｜c''d ..; zz t
/w｜cd -L -- ..; zz t
-｜cd -Pe ..; zz t
/w｜builtin command cd ..; zz t
/w/j1｜coproc { cd ..; }; zz t
-｜[[ -d nodir ]] || { cd ..; }; zz t
-｜(( 1 )) && cd ..; zz t
/w/j1｜cd "" ; zz t
/｜cd ''/..; zz t
/w｜cd web/../..; zz t
/w/j1｜cd {web/,}..; zz t
/w/j1｜cd we?/..; zz t
/w｜cd $'..'; zz t
/w｜cd $".."; zz t
?｜cd ..$Z; zz t
/w/?｜unset Z; cd ../$Z; zz t
/w｜A=(..); cd $A; zz t
/w｜A=(..); cd ${A[0]}; zz t
-｜f() { cd $1; }; f ..; zz t
-｜f() { eval "$1"; }; f 'cd ..'; zz t
-,-｜f() { "$@"; }; f cd ..; zz t
-,/w/j1｜f() ( cd ..; zz t2 ); f; zz t
-｜f() { g; }; g() { cd ..; }; f; zz t
-｜g() { cd ..; }; f() { g; }; f; zz t
-｜cd .. || cd web; zz t
-｜false || cd ..; zz t
-｜true && cd ..; zz t
/w｜cd .. && true; zz t
/w｜cd ..; true && false; zz t
-｜if true; then cd ..; fi; zz t
-｜if false; then :; elif cd ..; then :; fi; zz t
/w/j1｜cd .. & wait; zz t
/w/j1｜{ cd .. & }; zz t
/w｜pushd .. >/dev/null; zz t
-｜pushd .. >/dev/null; pushd >/dev/null; zz t
-｜pushd .. >/dev/null; dirs; popd >/dev/null; zz t
?｜cd ..; cd "$(dirname "$OLDPWD")"; zz t
/tmp｜HOME=/tmp; cd; zz t
/tmp｜HOME=/tmp; cd ~; zz t
/tmp｜HOME=/tmp; cd ~/; zz t
-｜D=web; cd ${D+..}; zz t
-｜D=web; cd ${D:+..}; zz t
?｜D=web/x; cd ${D%/*}/../..; zz t
?｜D=../x; cd ${D%/x}; zz t
?｜D=../x; cd "$(dirname $D)"; zz t
?｜D=../x; cd "${D%/*}"; zz t
?｜read D <<< ..; cd $D; zz t
?｜printf -v D ..; cd $D; zz t
-｜while read D; do cd $D; done <<< ..; zz t
/w｜let 'x=1'; cd ..; zz t
/w｜exec bash -c 'cd ..; zz t'
/w｜cd ..; bash -c 'zz t'
/w｜cd ..; bash -lc 'zz t'
/w｜cd ..; (zz t)
/w/j1,/w｜cd ..; { cd j1; zz t2; } | cat; zz t
/w｜cd ..; x=$(zz t)
/w｜set -e; cd ..; zz t
/w/j1｜cd web; [ -f nofile ] && exit; cd ..; zz t
/w/j1｜cd web && ls; cd ..; zz t
/w/j1｜cd web && ls nofile; cd ..; zz t
-｜cd web && [ -f nofile ] || cd ..; zz t
-｜cd .. && [ -f nofile ] || cd j1; zz t
/w/j1｜[ -d web ] && { cd web; ls; cd ..; }; zz t
/w/j1/web｜cd web; ls | while read x; do cd ..; done; zz t
-｜f() { cd web; return; cd ..; }; f; cd ..; zz t
-｜f() { cd ..; return 0; cd j1; }; f; zz t
-｜function f { cd ..; if [ -d web ]; then return 1; fi; cd -; }; f; zz t
-｜f() { cd ..; [ -d j1 ] && return; cd - >/dev/null; }; f; zz t
-｜f() { cd ..; [ -d j1 ] && return; cd -; }; f; zz t
-｜f() { cd ..; if [ -d j1 ]; then return; fi; cd -; }; f; zz t
-｜f() { pushd .. >/dev/null; [ -d j1 ] && return; popd; }; f; zz t
-｜f() { cd ..; no && return; cd -; }; f; zz t
-｜f() { cd web || return; ls; cd ..; }; f; zz t
/tmp｜cd ""/tmp; zz t
?｜cd "$P"/..; zz t
/｜P=; cd "$P"/..; zz t
/｜P=; cd $P/..; zz t
/｜P=; cd ${P}/..; zz t
/｜cd /; zz t
/tmp｜cd /tmp; zz t
-,-｜tmux new-session -d -c .. "zz t"
-｜P=..; { for P in web; do :; done; } & cd $P; zz t
-｜P=web; for P in ..; do :; done & cd $P; zz t
-｜[ -f nofile ] && cd web && ls || zz t
-｜[ -f nofile ] && cd web && ls || { ls; zz t; }
-｜cd web && no || zz t
/w/j1/web,/w/j1｜cd web && ls || exit 1; zz t2; cd ..; zz t
-,/w/j1/web｜cd web || { zz t2; exit 1; }; zz t
-｜D=a; f() { cd $D; ok; cd ..; }; D=a/b; f; zz t
-｜D=a; f() { cd $D; ok; cd ..; }; f; D=a/b; f; zz t
-,-｜D=a; g() { cd $D && zz u; cd ..; }; D=..; g; zz t
/w/j1｜f() { cd a; ok; cd ..; }; f; zz t
-｜f() { cd /tmp; ok; cd - >/dev/null; }; cd web; f; cd -; zz t
-｜f() { cd a; ok; cd ..; }; cd web; f; cd -; zz t
/w/j1/web｜X=; cd web; cd "$X"; cd -; zz t
-｜builtin source ./e1; zz t
-｜command . ./e1; zz t
-｜builtin eval "$(cat e1)"; zz t
?｜cd $(echo web >/dev/null); zz t
?｜D=$(echo web >&2); cd "$D"; zz t
?｜D=$({ echo web; } >&2); cd "$D"; zz t
/w/j1/web｜cd $(echo web 2>/dev/null); zz t
/w/j1/-foo｜mkdir -p ./-foo; cd -- -foo; zz t
?｜D=web; exec {D}</dev/null; cd $D; zz t
?｜D=web; coproc D { ok; }; cd $D; zz t
-｜if cd web; then x; else zz t; fi
-｜trap 'cd $D; ok; cd ..' DEBUG; D=a/b; zz t
/w/j1｜npx eslint . && zz t
/w/j1/web｜npx prettier --check . ; cd web; zz t
/w/j1｜f() { (cd "$1" && make); }; f a; zz t
/w/j1｜f() { D=$(cd "$1" && pwd); echo "$D"; }; f a; zz t
/w/j1/+foo｜cd +foo; zz t
-｜D=a; trap 'cd $D; ok; cd ..' DEBUG; D=a/b; zz t
-｜trap 'cd a; ok; cd ..' DEBUG; cd -; zz t
-｜cd a; no && cd ../a; cd -; zz t
"##;

#[test]
fn says_where_only_when_sure() {
    let place = |w: &Option<Word>| {
        w.as_ref()
            .map_or("-".to_string(), |w| show(&w.tidy()).replace("<?>", "?"))
    };
    let mut wrong = Vec::new();
    for row in HERE.trim().lines() {
        let (want, command) = row.split_once('｜').unwrap();
        let l = read(
            &command.replace('⏎', "\n"),
            Path::new("/w/j1"),
            Path::new("/home/u"),
        );
        let got = l.map(|l| {
            let all = l.calls("zz");
            let all: Vec<String> = all.iter().map(|c| place(&c.run.here)).collect();
            all.join(",")
        });
        if got.as_deref() != Ok(want) {
            wrong.push(format!("{command}\n  要 {want}\n  得 {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // 說不準時退回看 `dirs`：裡面可能去過任何地方的，要有一個看不出來的。
    for c in [
        "source x; y",
        "eval \"$X\"; y",
        "git -C .. submodule foreach 'y'",
        "D=a; f() { cd $D; }; D=../../repo; f; y",
    ] {
        assert!(dirs(c).contains(&"<?>".to_string()), "{c}");
    }
}

/// 故意疊很深、很長的寫法：有答案、不倒、不是等到時限才停。倒掉是整支測試程式倒，不是這一條紅。
#[test]
fn survives_huge_commands() {
    let n = |s: &str, n: usize| s.repeat(n);
    let doubled = |first: &str| {
        let more: String = (1..41)
            .map(|i| format!("V{i}=$V{}$V{};", i - 1, i - 1))
            .collect();
        format!("V0={first};{more}")
    };
    let long = (1..9).fold("P0=p/; ".to_string(), |s, i| {
        s + &format!("P{i}={}; ", format!("$P{}", i - 1).repeat(4))
    });
    let places = |n: usize| -> String {
        let one = |i| format!("cd d{i}; make; cd ..; ");
        (0..n).map(one).collect::<String>() + "zz push"
    };
    let cds = |n: usize| "cd d; make; cd ..; ".repeat(n) + "zz push";
    let nine: String = (0..9).map(|i| format!("cd d{i}; ")).collect();
    let grows = |s: &str| -> String {
        (0..24)
            .map(|i| format!("[ q ] && {}; ", s.replace('k', &format!("k{i}"))))
            .collect()
    };
    let loops = "for a in {1..64}; do for b in {1..64}; do ";
    let doubles: String = "V0=aaaaaaaa; ".to_string()
        + &(1..15)
            .map(|i| format!("V{i}=$V{}$V{}; ", i - 1, i - 1))
            .collect::<String>();
    let adds = "true && A+=(b); ".repeat(6);
    let deep = "括號、if、迴圈疊太多層";
    let much = "迴圈展開太多";
    // 空字串：讀得懂、看得到 `zz push`；`~`：讀得懂就好；其他是讀不懂的原因。
    let table: Vec<(&str, String)> = vec![
        (deep, n("(", 30)),
        (deep, n("(", 9) + "a;b" + &n(")", 9)),
        (deep, n("(", 29) + "a;b" + &n(")", 29)),
        (deep, n("if (( ", 14)),
        (deep, n("if (( ", 22)),
        (deep, n("if a; then ", 1_000)),
        (deep, n("if a; then ", 100_000)),
        (deep, n("( : \")\"; ", 20_000)),
        (deep, n("case x in x) ", 20_000)),
        (deep, n("while a; do ", 20_000)),
        (deep, n("for i in 1; do ", 20_000)),
        (deep, n("time ", 20_000)),
        (deep, n("coproc ", 20_000)),
        (deep, n("[[ ! ", 20_000)),
        (deep, format!("[[{} x ]]", n(" !", 20_000))),
        (deep, n("{ ", 20_000)),
        (deep, n("$( ", 20_000)),
        (deep, n("\"$( ", 20_000)),
        (deep, n("${x:-", 20_000)),
        (deep, format!("bash -c $'{}'", n("\\x28 ", 5_000))),
        ("~", n("`", 20_000)),
        ("~", format!("echo {}", n("[", 100_000))),
        ("~", format!("echo {}/]", n("[", 100_000))),
        (much, format!("curl{}", n(" a", 60_000))),
        (much, format!("X='{}'; y $X; y $X; y $X", n("b ", 10_000))),
        ("~", doubled("$Q")),
        ("展開出來的字太長", doubled("aaaaaaaaaa")),
        (much, format!("{long}curl {}", n("$P8 ", 40))),
        (much, format!("{long}curl {}", n("$P8 ", 500))),
        (
            much,
            format!("{long}env nohup xargs bash -c \"$P8\" {}", n("$P8 ", 100)),
        ),
        (much, n("nohup ", 3_000) + "zz push"),
        (much, cds(300)),
        (much, cds(500)),
        // 中間有空白的括號、一層套一層的 `case`，套件一樣每層加倍。
        (deep, n("( ", 30)),
        (deep, n("( ", 28) + "a;b" + &n(" )", 28)),
        (deep, n("case x in x) ", 30)),
        (deep, format!("bash -c '{}'", n("( ", 40))),
        (deep, "( ( ".to_string() + &n("a ( ", 30)),
        (deep, "for (( i=0; ".to_string() + &n("( a ", 30)),
        (deep, n("case x\nin x) ", 30)),
        (deep, n("case x in esac ) ", 30)),
        (
            deep,
            "( ( ".to_string() + &n("( a & ", 30) + "; " + &n(") ", 32),
        ),
        (deep, format!("echo {}", n("$((a) )", 30))),
        ("", format!("echo {}; zz push", n("$((a+1))", 30))),
        (
            much,
            format!("{doubles}W=${{V14}}a; W=${{V14}}b; zz {}", n("$W", 8)),
        ),
        (deep, "( ( ".to_string() + &n("case x in x) ( esac;; ", 24)),
        (deep, "( ( ".to_string() + &n("esac;; ((", 24)),
        (
            much,
            "echo aaaaaaaa".to_string() + &n(" | { cat;cat;cat;cat;cat;cat;cat;cat;}", 10),
        ),
        (
            much,
            format!(
                "env{}",
                (0..4_000)
                    .map(|i| format!(" -{i} git-credential-{i}"))
                    .collect::<String>()
            ),
        ),
        (
            much,
            format!("X='{}'; {}", n("b", 1 << 16), n("x; ", 4_000)),
        ),
        // `calls` 會照看不出來的字、重複的名字各抄一份；一個字接很多段；大陣列一直抄；不起程式的迴圈。
        (much, n("$a ", 20_000)),
        (much, format!("env{}", n(" sh", 8_000))),
        (
            much,
            format!("find{} -exec x{} \\;", n(" $a", 8_000), n(" b", 8_000)),
        ),
        (much, format!("{long}zz \"{}\"", n("$P6", 4_000))),
        (much, format!("echo \"{}\"", n("$ ", 50_000))),
        ("~", format!("echo {}", n("'a'", 30_000))),
        (
            much,
            format!(
                "L='{}'; A=($L); {adds}{}",
                n("a ", 500),
                n("f() { x; }; ", 3_000)
            ),
        ),
        (
            much,
            format!(
                "{}{}{}",
                n("for i in 1 2; do ", 13),
                n("((1)); ", 300),
                n("done; ", 13)
            ),
        ),
        // 每一種只有一道上限擋得住。
        ("指令包指令超過 8 層", n("eval ", 9) + "x"),
        (
            much,
            format!("{loops}bash <<'E'\n# {}\nE\ndone; done", n("b ", 50_000)),
        ),
        (
            much,
            format!(
                "{loops}for c in {{1..64}}; do [[ {} ]]; done; done; done",
                n("$a", 100)
            ),
        ),
        (much, format!("{nine}{}", n("x; ", 3_000))),
        ("~", format!("X=a; X=b; y {}", n("$X", 40))),
        ("~", grows("A+=(k)") + "y \"${A[@]}\""),
        ("~", grows("X+=k") + "y $X"),
        (
            "~",
            "while q; do X+=a; while q; do Y+=b; while q; do Z+=c; done; done; done".into(),
        ),
        ("可能的資料夾超過 1024 個", places(11)),
        // 平常會寫的，要讀得懂。
        (
            "",
            format!(
                "B=$(cat <<'E'\n{}\nE\n); {}zz push",
                n("中", 4_700),
                n("x a; ", 200)
            ),
        ),
        (
            "",
            format!(
                "git add{}; zz push",
                (0..4_000)
                    .map(|i| format!(" d{i}/index.ts"))
                    .collect::<String>()
            ),
        ),
        (
            "",
            format!("python3 - <<'E'\n{}\nE\nzz push", n("\"((\",\n", 12)),
        ),
        ("", n("env ", 60) + "zz push"),
        ("", cds(20)),
        ("", places(9)),
        ("", "echo $((((1+2))*3)); zz push".into()),
        ("", "(( ( (1+2)*3 ) > 4 )) && zz push".into()),
        ("", "python3 -c 'f((((1,2),(3,4)),))'; zz push".into()),
        ("", "grep -E \"((((a|b))))\" f; zz push".into()),
        ("", n("if a; then b; fi; ", 700) + "zz push"),
        (
            "",
            format!(
                "cat > f <<'E'{}\nE\nzz push",
                n("\nfn x((a, b)) { \"c\" }", 8_000)
            ),
        ),
        (
            "",
            format!(
                "cat > a.py <<'E'{}\nE\nzz push",
                n("\nif x:\n    while y: pass", 2_000)
            ),
        ),
        (
            "",
            "grep -n '\"x\\[' f; python3 - <<'EOF'\nx = 1\nEOF\nzz push".into(),
        ),
    ];
    let one = |(want, command): &(&str, String)| {
        let started = Instant::now();
        let got = read_within(command, Path::new(CWD), Path::new("/home/u"), ROOMY);
        // 規則會在自己的執行緒上找好幾個名字，那段沒有時限，一起量。
        if let Ok(l) = &got {
            for name in ["git", "gh", "sh", "a"] {
                l.calls(name);
            }
        }
        let took = started.elapsed();
        let push = |l: &Line| l.calls("zz").iter().any(|c| c.args[0].is("push"));
        let ok = match &got {
            Ok(l) => *want == "~" || (want.is_empty() && push(l)),
            Err(e) => e == want,
        };
        let short: String = command.chars().take(60).collect();
        let why = got.err().unwrap_or("讀得懂".to_string());
        (!ok || took >= ROOMY).then(|| format!("{short}\n  要「{want}」得「{why}」{took:?}"))
    };
    // 四條一起跑，整支約少等三分之二。
    let wrong: Vec<String> = std::thread::scope(|s| {
        let work = |part: usize| {
            let rows = table.iter().skip(part).step_by(4);
            s.spawn(move || rows.filter_map(one).collect::<Vec<_>>())
        };
        #[expect(
            clippy::needless_collect,
            reason = "先全部開起來再一起等；拿掉 collect 會變成一條做完才開下一條"
        )]
        let all: Vec<_> = (0..4).map(work).collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    // 真的工作資料夾路徑很長：花費照字數算時，上面那兩句平常的寫法會先被擋。
    let deep = "/home/somebody/workspace/project/.claude/worktrees/project-1";
    for command in [cds(20), places(9)] {
        let got = read_within(&command, Path::new(deep), Path::new("/home/u"), ROOMY);
        assert!(got.is_ok(), "{:?}", got.err());
    }

    // 去過很多資料夾時 `$PWD` 當看不出來，不然每個都各列一次。
    let many: String = (0..5).map(|i| format!("cd d{i}; ")).collect();
    assert_eq!(line(&(many + "zz $PWD push")).calls("zz").len(), 1);
}

/// 卡住的解析滿三條就先不看新的；其中一條做完，名額就還回來。
#[test]
fn stuck_parses_give_their_place_back() {
    let stuck = Stuck::new();
    let hold = || {
        let (free, wait) = std::sync::mpsc::channel::<()>();
        stuck.keep(std::thread::spawn(move || {
            let _ = wait.recv();
        }));
        free
    };
    let (_a, _b) = (hold(), hold());
    assert!(!stuck.full(), "兩條還不算滿");
    let third = hold();
    assert!(stuck.full(), "三條都卡著");
    drop(third);
    let until = Instant::now() + Duration::from_secs(20);
    while stuck.full() {
        assert!(Instant::now() < until, "做完的沒有把名額還回來");
        std::thread::yield_now();
    }
}

/// 真正的程式在第幾個字、經過哪幾個外殼；`calls` 也一定找得到同一支，兩邊才不會各走各的。
#[test]
fn tells_which_word_is_the_program() {
    for (command, at, shells) in [
        ("cat x", 0, vec![]),
        ("timeout -s KILL 5 cat x", 4, vec![0]),
        ("timeout -k 5 1m cat x", 4, vec![0]),
        ("env A=1 -u B -C web cat x", 6, vec![0]),
        ("nohup env A=1 cat x", 3, vec![0, 1]),
        ("xargs -I {} -n1 cat {}", 4, vec![0]),
        ("strace -o log cat x", 3, vec![0]),
        ("flock -w 5 lock cat x", 4, vec![0]),
        ("uv run --with a cat x", 4, vec![0]),
        ("npx -y cat x", 2, vec![0]),
        ("/usr/bin/time -o log cat x", 3, vec![0]),
        ("busybox cat x", 1, vec![0]),
        // 後面沒有程式時就是外殼自己。
        ("uv sync cat", 0, vec![]),
        ("flock x", 0, vec![]),
        ("nohup timeout 5", 1, vec![0]),
    ] {
        let line = line(command);
        let run = line.runs.last().unwrap();
        assert_eq!(run.program(), (at, shells), "{command}");
        let name = run.words[at].text().unwrap();
        assert!(
            !line.calls(&name).is_empty(),
            "{command}：calls 找不到 {name}"
        );
    }
}
