//! 拆指令（`guard/shell.rs`）：一行 shell 指令會執行哪些程式、各帶什麼字、在哪個資料夾。
//! 升 `brush-parser` 的版本時這裡紅就不升：它讀錯一種寫法，擋合併與推送就漏一種。
//! 保護不到：還沒找到的讀錯寫法；規則拿拆開的結果怎麼判（tests/guard_github.rs 守）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::guard::shell::{Line, Part, Word, Wrap, flags, read};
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
            &["x", "git|pull", "git|push"],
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
        "parallel ::: 'git push $B'",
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
    let mut table: Vec<String> = [
        "echo 'x",
        "echo \"x",
        "echo hi;;",
        "select x in a; do b; done",
        "bash -c \"it's\"",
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

/// 變數、轉向、背景、包在哪裡。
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

    let back = |c: &str| {
        line(c)
            .runs
            .iter()
            .map(|r| r.background)
            .collect::<Vec<_>>()
    };
    assert_eq!(back("(a; b) & c"), [true, true, false]);
    assert_eq!(back("bash -c 'a' & b"), [true, true, false]);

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

    let place = Path::new("/home/u/d.db-repos");
    for (w, inside) in [
        ("/home/u/d.db-repos", true),
        ("/home/u/d.db-repos/j1/x", true),
        ("/home/u/w/j1/../../d.db-repos/j1", true),
        ("/home/u/*-repos/j1", true),
        ("/home/u/*", true),
        ("$X/d.db-repos/j1", true),
        ("$X/../d.db-repos", true),
        ("/home/u/w/$X/../../../d.db-repos", true),
        ("/home/u/d.db$X", true),
        ("/home/u/d.db-repos$X", true),
        ("/home/u", false),
        ("/home/u/d.db-reposx/a", false),
        ("/home/u/d.db-repos/..", false),
        ("$X", false),
        ("/home/u/$X", false),
        ("$X/src", false),
        ("/tmp/d.db-repos", false),
    ] {
        assert_eq!(word(w).may_be_inside(place), inside, "{w}");
    }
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

/// 展開有上限、很快做完（平常不到一秒；上限寫 5 秒是留給機器忙的時候）：多值的變數、巢狀迴圈、很多 `cd` 乘很多 `Run`。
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
        let got = read(&command, Path::new(CWD), Path::new("/home/u"));
        let short: String = command.chars().take(80).collect();
        assert_eq!(got.is_ok(), ok, "{short} {:?}", got.err());
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{short} {:?}",
            started.elapsed()
        );
        assert!(got.map_or(0, |l| l.runs.len()) <= 4_096, "{short}");
    }
}
