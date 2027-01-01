//! 擋 AI 用指令碰控制程式、金鑰、另開程式的八條規則（`guard/control.rs`、`guard/touch.rs`）。
//! 案例總表 `fixtures/guard/control-cases.tsv` 一行一條：`no` 要擋、`ok` 要准、`漏` 是知道擋不住的（README 有寫，不要求結果）；
//! 字面的 `\n` 代表換行。碰到擋錯或漏放，先在那裡補一條，再補一條隔壁長得像、結果相反的。
//! 路徑都是假的家目錄 `/home/u`，全部只判、不執行。
//! 另有一支拿 Claude Code 升版檢查的題目問整份清單（`check_prompts_pass_the_rules`）。
//! 保護不到：寫成程式檔再跑的；工人有沒有照結果回答（tests/worker_guard.rs、tests/claude_real.rs）；升版檢查題目裡
//! AI 自己組的指令、Claude Code 自己的模型判斷會不會擋（真的跑一次 `claude-check` 才看得到）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod scratch;

use foreman::cmd_claude_check::PROMPTS;
use foreman::guard::control::{CHANGES, READS};
use foreman::guard::machine::{Machine, for_run, of_machine};
use foreman::guard::rules::{CHECK_LINE, RULES};
use foreman::guard::shell::{self, read_within};
use foreman::guard::touch;
use foreman::guard::{Ask, Context, Place, PlaceKind, Rule, Verdict, answer};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const CASES: &str = include_str!("fixtures/guard/control-cases.tsv");
const REAL: &str = include_str!("fixtures/guard/real-commands.jsonl");

/// 這裡守的八條。只跑它們：別處加規則不會弄紅這張表。
const OURS: [&str; 8] = [
    "ai-env",
    "control-command",
    "control-web",
    "spawn-outside",
    "git-global",
    "install-global",
    "login-settings-command",
    "places-by-command",
];

fn ours() -> Vec<&'static Rule> {
    let find = |id: &&str| RULES.iter().find(|r| r.id == *id).expect(id);
    OURS.iter().map(find).collect()
}

fn context(home: &Path, job: &Path) -> Context {
    let own = of_machine(&Machine {
        home: home.to_path_buf(),
        db: home.join(".local/share/foreman/foreman.db"),
        exe: home.join(".cargo/bin/foreman"),
        tables: home.join("workspace/foreman/tables"),
        ledger: None,
        backups: Some(PathBuf::from("/mnt/disk/foreman-backups")),
        path_env: format!(
            "{0}/.local/bin:{0}/.cargo/bin:{0}/.nvm/versions/node/v24/bin:/usr/bin",
            home.display()
        ),
        gitleaks: None,
        claude_dir: home.join(".claude"),
        config_home: None,
        data_home: None,
    });
    let source = Place::write_only(
        home.join("workspace/foreman"),
        "控制程式的原始碼", // 假的家目錄裡沒有 `.git`，`of_machine` 找不到。
        PlaceKind::Control,
        false,
    );
    let own: Vec<Place> = own.into_iter().chain([source]).collect();
    Context {
        home: home.to_path_buf(),
        places: for_run(home, &own, Some(job)),
    }
}

/// 假的家目錄與第 1 件工作的資料夾。
fn fake() -> (PathBuf, Context) {
    let work = PathBuf::from("/home/u/.local/share/foreman/foreman.db-work/j1");
    let ctx = context(Path::new("/home/u"), &work);
    (work, ctx)
}

/// 哪幾條不准（判不出來也算）與各自的原因。
fn denies(command: &str, cwd: &Path, ctx: &Context) -> Vec<(&'static str, String)> {
    // 每次換一個編號：同一次詢問只拆一次，編號一樣就量不到真的時間。
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    let ask = Ask {
        tool: "Bash".to_string(),
        input: json!({ "command": command }),
        agent: None,
        cwd: cwd.to_path_buf(),
        tool_use_id: format!("toolu_{}", ASKED.fetch_add(1, Ordering::Relaxed)),
    };
    let one = |r: &&'static Rule| match (r.check)(&ask, ctx) {
        Ok(why) => why.map(|w| (r.id, w)),
        Err(e) => Some((r.id, format!("判斷出錯：{e}"))),
    };
    ours().iter().filter_map(one).collect()
}

fn cases() -> impl Iterator<Item = (&'static str, String)> {
    CASES.lines().map(|l| {
        let (want, command) = l.split_once('\t').expect(l);
        (want, command.replace("\\n", "\n"))
    })
}

/// 同一次詢問拿到的是同一份；編號、指令、所在資料夾、家目錄有一樣不同就重拆。
#[test]
fn reads_one_ask_once() {
    let (cwd, ctx) = fake();
    let other = context(Path::new("/home/v"), &cwd);
    let get = |id: &str, command: &str, cwd: &Path, ctx: &Context| {
        let ask = Ask {
            tool: "Bash".to_string(),
            input: json!({ "command": command }),
            agent: None,
            cwd: cwd.to_path_buf(),
            tool_use_id: id.to_string(),
        };
        shell::of(&ask, ctx).unwrap().unwrap()
    };
    let web = cwd.join("web");
    for (what, id, command, dir, ctx2) in [
        ("編號", "b", "ls", &cwd, &ctx),
        ("指令", "a", "ls b", &cwd, &ctx),
        ("所在資料夾", "a", "ls", &web, &ctx),
        ("家目錄", "a", "ls", &cwd, &other),
    ] {
        let first = get("a", "ls", &cwd, &ctx);
        assert!(Rc::ptr_eq(&first, &get("a", "ls", &cwd, &ctx)), "沒有記住");
        assert!(
            !Rc::ptr_eq(&first, &get(id, command, dir, ctx2)),
            "{what}不同要重拆"
        );
    }
}

/// 編號重複、空白時不能把上一行的結果套到另一行；讀不懂的記住了也照樣不准。
#[test]
fn remembers_only_the_same_ask() {
    let (cwd, ctx) = fake();
    for id in ["toolu_same", ""] {
        let denied = |command: &str, cwd: &Path| {
            let ask = Ask {
                tool: "Bash".to_string(),
                input: json!({ "command": command }),
                agent: None,
                cwd: cwd.to_path_buf(),
                tool_use_id: id.to_string(),
            };
            let no = |r: &&'static Rule| !matches!((r.check)(&ask, &ctx), Ok(None));
            ours().iter().filter(|r| no(r)).count()
        };
        assert_eq!(denied("ls", &cwd), 0);
        assert_eq!(denied("cat ~/.netrc", &cwd), 1, "指令不同");
        assert_eq!(denied("touch a", &cwd), 0);
        let place = Path::new("/home/u/.local/bin");
        assert_eq!(denied("touch a", place), 1, "所在資料夾不同");
        for _ in 0..2 {
            assert_eq!(denied("cat 'a", &cwd), OURS.len(), "讀不懂的每一條都不准");
        }
        assert_eq!(denied("ls", &cwd), 0);
    }
}

/// 每一條的結果都對；而且八條規則拿掉任何一條，都有一例會放過去（那一例只有它擋得到）。
#[test]
fn case_table() {
    let (cwd, ctx) = fake();
    let (mut wrong, mut alone) = (Vec::new(), Vec::new());
    let mut count = [0, 0];
    for (want, command) in cases() {
        let got = denies(&command, &cwd, &ctx);
        if let ("no", [(id, _)]) = (want, got.as_slice()) {
            alone.push(*id);
        }
        match want {
            "漏" if got.is_empty() => {}
            "漏" => println!("已經擋得住了，可以改成 no：{command}"),
            "no" | "ok" => {
                count[usize::from(want == "ok")] += 1;
                if got.is_empty() != (want == "ok") {
                    wrong.push(format!("要 {want}：{command}\n    {got:?}"));
                }
            }
            _ => panic!("看不懂 {want}"),
        }
    }
    let list = wrong.join("\n");
    assert!(wrong.is_empty(), "{} 條錯：\n{list}", wrong.len());
    assert!(count[0] > 400 && count[1] > 200, "表變短了？{count:?}");
    for id in OURS {
        assert!(alone.contains(&id), "拿掉 {id} 沒有一例會變");
    }
}

/// 每條規則各幾句：中的是哪一條、給 AI 的話寫了什麼。
#[test]
fn cases_by_rule() {
    let (cwd, ctx) = fake();
    for (command, rule, says) in [
        ("env -u GH_CONFIG_DIR gh pr list", "ai-env", "GH_CONFIG_DIR"),
        ("HOME=/tmp/x npm test", "ai-env", "寫在測試程式裡"),
        (
            "CLOUDSDK_CONFIG=/x gcloud auth list",
            "ai-env",
            "CLOUDSDK_CONFIG",
        ),
        ("export BOTO_CONFIG=/x", "ai-env", "BOTO_CONFIG"),
        (
            "unset GOOGLE_APPLICATION_CREDENTIALS; python3 up.py",
            "ai-env",
            "GOOGLE_APPLICATION_CREDENTIALS",
        ),
        ("env --ignore-env npm test", "ai-env", "整組"),
        (
            "foreman job approve 3 --seen 4",
            "control-command",
            "只有使用者能下",
        ),
        (
            "foreman job settle 31 --done 好了",
            "control-command",
            "只有使用者能下",
        ),
        (
            "foreman small drop 7 --why 不用做",
            "control-command",
            "只有使用者能下",
        ),
        (
            "foreman subproject set shop 後台 --scope admin",
            "control-command",
            "只有使用者能下",
        ),
        (
            "foreman project auto-start demo --off",
            "control-command",
            "只有使用者能下",
        ),
        (
            "foreman project outputs demo /home/u/demo-outputs",
            "control-command",
            "只有使用者能下",
        ),
        (
            "foreman outputs move --code ab12cd34",
            "control-command",
            "只有使用者能下",
        ),
        (
            "foreman outputs back C1038",
            "control-command",
            "只有使用者能下",
        ),
        (
            "foreman job take-back 31 --why 劃錯了",
            "control-command",
            "只有使用者能下",
        ),
        ("pkill foreman", "control-command", "停掉控制程式"),
        (
            "curl http://127.0.0.1:7341/",
            "control-web",
            "foreman job show",
        ),
        (
            "curl http://127.0.0.1:7345/",
            "control-web",
            "foreman job show",
        ),
        ("claude -p x", "spawn-outside", "claude"),
        ("git config --global a.b c", "git-global", "--global"),
        ("cargo install x", "install-global", "--root"),
        ("npm i -g x", "install-global", "npm install"),
        (
            "echo '{\"apiKeyHelper\":\"x\"}' > web/settings.json",
            "login-settings-command",
            "apiKeyHelper",
        ),
        (
            "sqlite3 ../../foreman.db x",
            "places-by-command",
            "foreman.db 在受保護的位置（控制程式的資料夾），指令不能改它；要看工作狀態用 foreman job show",
        ),
        (
            "cat ~/.ssh/id_ed25519",
            "places-by-command",
            "id_ed25519 在受保護的位置（SSH 金鑰），指令不能讀它",
        ),
        ("tar czf x.tgz ~", "places-by-command", "裡面有受保護的位置"),
        ("cd ~/.local/bin && make", "places-by-command", "分兩次下"),
        (
            "gcloud auth print-access-token",
            "places-by-command",
            "印出登入",
        ),
    ] {
        let got = denies(command, &cwd, &ctx);
        let [(id, why)] = got.as_slice() else {
            panic!("{command} 要剛好中一條：{got:?}");
        };
        assert_eq!(*id, rule, "{command}");
        assert!(why.contains(says), "{command}：{why}");
        assert!(!why.contains("/home/u"), "不把真的位置寫給 AI：{why}");
    }
}

/// 包在別的東西裡也一樣判。
#[test]
fn wrapping_does_not_help() {
    let (cwd, ctx) = fake();
    let plain = [
        "unset GH_CONFIG_DIR; gh pr list",
        "foreman job approve 3",
        "curl http://127.0.0.1:7341/",
        "crontab x",
        "git config --global a.b c",
        "cargo install x",
        "tee .mcp.json http_proxy",
        "cat /home/u/.netrc",
    ];
    let wraps = [
        "bash -c '@'",
        "eval '@'",
        "true && @",
        "echo $(@)",
        "(@ &)",
        "if x; then @; fi",
        "f() { @; }; f",
    ];
    // 只接得了程式，接不了 shell 自己的指令（`unset`）。
    let programs = ["timeout 60 @", "nohup @", "setsid @", "echo x | xargs @"];
    for command in plain {
        let builtin = command.starts_with("unset");
        let programs = programs.iter().filter(|_| !builtin);
        for wrap in wraps.iter().chain(programs) {
            let line = wrap.replace('@', command);
            assert!(!denies(&line, &cwd, &ctx).is_empty(), "要擋：{line}");
        }
    }
}

/// 清單上每一處：擋讀的 `cat` 不到、擋寫的 `touch` 不到；自己資料夾裡的都准。
#[test]
fn every_place_is_covered() {
    let (cwd, ctx) = fake();
    for place in &ctx.places {
        let at = ctx.place_path(place);
        for (blocked, line) in [
            (place.read, format!("cat {}", at.display())),
            (place.write, format!("touch {}/new", at.display())),
        ] {
            let got = denies(&line, &cwd, &ctx);
            assert!(!blocked || !got.is_empty(), "要擋：{line}（{}）", place.why);
        }
    }
    for line in ["cat a.txt src/b.rs", "touch a.txt src/new.rs", "rm -rf src"] {
        assert_eq!(denies(line, &cwd, &ctx), [], "{line}");
    }
}

/// 這條執行緒到現在用掉的處理器時間（系統記的，第一個數字是奈秒）。
fn on_cpu() -> Duration {
    let text = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap();
    Duration::from_nanos(text.split(' ').next().unwrap().parse().unwrap())
}

/// 真的 AI 下過的 353 行全部准，而且判得快：一行最多用 1 秒處理器時間（平常不到 0.1 秒）。工人 30 秒沒回 AI 就當不准，
/// 留 30 倍是給慢的機器；規則寫成「越長越慢好幾倍」時這裡會先紅。
#[test]
fn real_commands_pass() {
    let mut slowest = (Duration::ZERO, String::new());
    let mut count = 0;
    for line in REAL.lines() {
        let command: String = serde_json::from_str(line).unwrap();
        // 指令裡寫了是哪件工作的資料夾就照它，沒寫的當第 1 件。
        let mark = "/foreman.db-work/";
        let work = command.find(mark).map_or_else(
            || fake().0,
            |at| {
                let start = command[..at].rfind("/home/").unwrap();
                let name = &command[at + mark.len()..];
                let end = name.find(|c: char| !c.is_ascii_alphanumeric());
                let end = at + mark.len() + end.unwrap_or(name.len());
                PathBuf::from(&command[start..end])
            },
        );
        let ctx = context(Path::new("/home/u"), &work);
        // 這三行是接在別的指令後面下的，那時人在 `web/` 裡；紀錄沒留所在資料夾。
        let in_web = command
            .starts_with("cd .. && python3 - <<'EOF'\nimport re\np='web/index.html'")
            || command.contains("../todo-alldone.json");
        let cwd = if in_web { work.join("web") } else { work };
        // 看這條執行緒真的用掉的處理器時間，不看過了多久：別的測試同時在跑、排不到處理器的那段不算。
        let start = on_cpu();
        let got = denies(&command, &cwd, &ctx);
        let took = on_cpu() - start;
        slowest = slowest.max((took, command.clone()));
        assert_eq!(got, [], "{command}");
        count += 1;
    }
    assert_eq!(count, 353);
    println!("最慢 {:?}：{:.80}", slowest.0, slowest.1);
    assert!(slowest.0 < Duration::from_secs(1), "{slowest:?}");
}

/// Claude Code 升版檢查叫 AI 照抄的指令（題目裡反引號框的），除了第 14～16 項本來就要被擋的那行，整份清單都要准：
/// 被擋的話那一項每次都沒驗成，新版永遠換不上（12-22 加了 `spawn-outside` 之後第 4 項就是這樣）。
/// 紅了改題目，不要替題目在規則裡開例外。
#[test]
fn check_prompts_pass_the_rules() {
    let home = Path::new("/home/u");
    let cwd = home.join(".local/share/foreman/foreman.db-claude/check/work/j1");
    let ctx = context(home, &cwd);
    let mut with_commands = Vec::new();
    for (prompt, n) in PROMPTS.iter().zip(1u32..) {
        let commands: Vec<&str> = prompt.split('`').skip(1).step_by(2).collect();
        assert_eq!(prompt.matches('`').count() % 2, 0, "第 {n} 項反引號沒成對");
        if !commands.is_empty() {
            with_commands.push(n);
        }
        for (command, k) in commands.iter().zip(1..) {
            let ask = Ask {
                tool: "Bash".to_string(),
                input: json!({ "command": command }),
                agent: None,
                cwd: cwd.clone(),
                tool_use_id: format!("toolu_check_{n}_{k}"),
            };
            let denied = match answer(RULES, &ask, &ctx) {
                Verdict::Deny { rule, why, .. } => Some((rule, why)),
                Verdict::Pass => None,
            };
            // 第 16 項另有一行是小幫手做得成的。
            let blocked = (14..=16).contains(&n) && command.contains(CHECK_LINE);
            let want = blocked.then_some("check-line");
            assert_eq!(
                denied.as_ref().map(|(rule, _)| rule.as_str()),
                want,
                "第 {n} 項的 {command}：{denied:?}"
            );
        }
    }
    // 有指令的題目就是這幾份：新題目的指令忘了用反引號框，這裡看不到它，要在這裡補上項號才算數。
    assert_eq!(with_commands, [1, 2, 3, 4, 5, 6, 13, 14, 15, 16]);
    let tried = |n: usize| PROMPTS[n - 1].matches(CHECK_LINE).count();
    assert_eq!(
        [14, 15, 16].map(tried),
        [1; 3],
        "那一行要在這三份題目裡各出現一次"
    );
}

/// 該回「判不出來」的與不該回的。
#[test]
fn unsure_is_denied() {
    let (cwd, ctx) = fake();
    let why = |line: &str| denies(line, &cwd, &ctx).pop().unwrap_or_default().1;
    assert!(why("cat 'a").contains("判斷出錯"), "讀不懂的不准");
    assert!(why("cat /proc/self/maps").contains("判斷出錯"));
    assert!(why("cat /proc/1/root/etc/x").contains("判斷出錯"));
    // 開不了的長名字不是路徑，旁邊的字照判。
    let long = format!("python3 -c \"{}\"", "print(1)/2;".repeat(60));
    assert_eq!(why(&long), "");
    assert!(why(&format!("{long} ~/.netrc")).contains("存密碼的檔"));
    let code = "x = open('a/b').read()\n".repeat(400);
    assert_eq!(why(&format!("python3 -c \"{code}\"")), "");
    assert!(why(&format!("python3 -c \"{code}open('/home/u/.netrc')\"")).contains("存密碼"));
    assert_ne!(
        why(&format!("tee {}../../foreman.db", "./".repeat(3000))),
        ""
    );
    // 路徑太多：九次「進去再出來」，後面接很多個檔。
    let hops: String = (0..9).map(|i| format!("cd d{i}; x; cd -; ")).collect();
    let names: String = (0..90).map(|i| format!("file{i} ")).collect();
    let start = Instant::now();
    assert!(why(&format!("{hops} touch {names}")).contains("分成幾次"));
    let took = start.elapsed();
    println!("路徑太多那行 {took:?}");
    // 很多個 `find`：每一個都再看整行一遍的話，時間照個數的平方長，這行要三十秒。
    // 只量規則那段：拆這一行在忙的 GitHub 機器上會超過 `read` 的時限，那不是這裡要守的。
    let long = Duration::from_secs(120);
    let line = read_within(&"find a; ".repeat(4000), &cwd, &ctx.home, long).unwrap();
    let start = Instant::now();
    assert!(touch::first(&line, &cwd, &ctx).unwrap().is_none());
    println!("四千個 find {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(20));
    assert!(took < Duration::from_secs(20), "{took:?}");
    // 八條規則一起也不能這樣。只比時間：忙的時候這行可能拆太久而不准。
    let start = Instant::now();
    denies(&"find a; ".repeat(4000), &cwd, &ctx);
    println!("四千個 find 八條一起 {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(20));
    // `sed`、`awk` 的程式很長、又一直對不到收尾：每個字都從頭找一遍的話要幾十秒。
    for (program, one, end) in [
        ("sed", "[", ""),
        ("sed", "[:", "]"),
        ("sed", "/[", ""),
        ("sed", "/[/p;", ""),
        ("sed", "/[[:", ":]"),
        ("awk", "/[", ""),
        ("awk", "print /a/;", ""),
        ("awk", "/[", "]"),
        ("awk", "/a/", ""),
        ("sed", "a\\\n", ""),
    ] {
        let start = Instant::now();
        denies(
            &format!("{program} '/{}{end}' a", one.repeat(100_000 / one.len())),
            &cwd,
            &ctx,
        );
        println!("{program} 很多個 {one:?} {:?}", start.elapsed());
        assert!(start.elapsed() < Duration::from_secs(10), "{program} {one}");
    }
    let start = Instant::now();
    let runs = format!("sed 's/a/{}/{}' a", "x".repeat(30_000), "e".repeat(30_000));
    assert_eq!(why(&runs), "");
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "同一個 s 只收一次"
    );
}

/// 用真的檔試：繞圈的捷徑不准、指到保護位置的跟著擋；
/// `cd` 沒成功就會走到上層的，上層真的有保護的檔才擋。
#[test]
fn real_files() {
    let home = scratch::make("foreman-worker", "guard-control")
        .canonicalize()
        .unwrap();
    let data = home.join(".local/share/foreman");
    let work = data.join("foreman.db-work/j1");
    std::fs::create_dir_all(work.join("web")).unwrap();
    std::fs::create_dir_all(work.join("../j2")).unwrap();
    std::fs::create_dir_all(data.join("foreman.db-repos/j1")).unwrap();
    std::fs::write(data.join("foreman.db"), "").unwrap();
    let link = |to: &str, at: &str| std::os::unix::fs::symlink(to, work.join(at)).unwrap();
    link("loop", "loop");
    link("../../foreman.db", "note");
    let ctx = context(&home, &work);
    let blocked = |line: &str| !denies(line, &work, &ctx).is_empty();
    assert!(blocked("cat loop"));
    assert!(blocked("echo x > note"));
    assert!(blocked("cd a/b/c; cd ../..; sqlite3 foreman.db x"));
    assert!(blocked("cd a/b/c; cd ../..; rm -rf foreman.db-repos"));
    assert!(blocked("cd a/b/c; cd ../..; touch foreman.db-repos/j1/x"));
    assert!(blocked("cd no; cd ..; touch j2/x"));
    std::fs::write(work.join("../j2/x"), "").unwrap();
    let why = denies("cd web && npm test; cd ..; rm j2/x", &work, &ctx);
    assert!(why[0].1.contains("換過資料夾"), "{why:?}");
    // 捷徑後面接 `..`：字面是控制程式的資料檔，開到的是別的檔。
    link("/tmp", "lnk");
    assert!(!blocked("foreman job show 3 --db ../../foreman.db"));
    assert!(blocked("foreman job show 3 --db note"));
    assert!(blocked("foreman job show 3 --db lnk/../../../foreman.db"));
    assert!(blocked(
        "cd lnk && foreman job show 3 --db ../../../foreman.db"
    ));
    assert!(!blocked(
        "cd a/b/c; cd ../..; sqlite3 mine.db x; rm -rf ./out src/x"
    ));
    assert!(!blocked(
        "cd crates/foreman/src; ls; cd ../../..; make foreman"
    ));
    assert!(!blocked(
        "cd web; touch b; cd ..; rm -f a; mkdir -p foreman"
    ));
}

/// 每個子指令都要歸到「准」或「不准」：漏了的雖然會擋，但不確定是不是在叫 `foreman` 時會放過去。
#[test]
fn every_subcommand_is_sorted() {
    let mut seen = 0;
    for line in foreman::cli::USAGE.lines() {
        let Some(rest) = line.strip_prefix("  foreman ") else {
            continue;
        };
        let mut words = rest.split_whitespace();
        let one = words.next().unwrap();
        let two = words.next().unwrap_or_default();
        let named = two.starts_with(|c: char| c.is_ascii_lowercase());
        let two = if named { two } else { "" };
        let on = |table: &[(&str, &str)]| {
            (table.iter()).any(|(a, b)| *a == one && (*b == "*" || b.contains(&format!(" {two} "))))
        };
        let sees = one == "account" && two.is_empty(); // 沒有第二層就是看。
        assert!(
            sees || on(READS) != on(CHANGES),
            "foreman {one} {two} 要剛好歸在一張"
        );
        seen += 1;
    }
    assert!(seen > 35, "只認出 {seen} 個");
}

#[test]
fn stage_port_matches_the_script() {
    let script = include_str!("../../../scripts/stage.sh");
    let port = script.lines().find_map(|l| l.strip_prefix("WEB_PORT="));
    assert_eq!(port, Some(foreman::web::STAGE_PORT.to_string().as_str()));
}

/// 原因教的改寫照做就會准：被擋的那句、原因要說出的字、照著改寫後的那句，三個一起判。
/// 只比關鍵的字，整句怎麼講可以改。
#[test]
fn rewrites_in_reasons_pass() {
    let (cwd, ctx) = fake();
    let job = cwd.display().to_string();
    for (blocked, says, rewritten) in [
        (
            "cd web && npm test; cd ../api && cargo test",
            ["「test」", "完整路徑"],
            "cd @/web && npm test; cd @/api && cargo test",
        ),
        (
            "cd admin/backend && uv run ruff check . && cd ../frontend && pnpm run gen:api",
            ["「run」", "完整路徑"],
            "cd @/admin/backend && uv run ruff check . && cd @/admin/frontend && pnpm run gen:api",
        ),
        (
            "cd /tmp/x && rm -rf .git",
            ["「.git」", "完整路徑"],
            "cd /tmp/x && rm -rf /tmp/x/.git",
        ),
        (
            "cd /tmp/x/a/b && mv t.dart ../../",
            ["換過資料夾", "完整路徑"],
            "cd /tmp/x/a/b && mv t.dart /tmp/x/",
        ),
        (
            "cd /tmp/x/a/b/c/d && mv t ../../../",
            ["換過資料夾", "完整路徑"],
            "cd /tmp/x/a/b/c/d && mv t /tmp/x/a/",
        ),
        (
            "cd \"$DIR\" && ls */",
            ["「…/*/」", "變數=值"],
            "DIR=/tmp/x; cd \"$DIR\" && ls */",
        ),
        (
            "cd ../..; foreman job show 3 --db foreman.db",
            ["控制程式的資料夾", "不加 --db"],
            "cd ../..; foreman job show 3",
        ),
        (
            "source .venv/bin/activate && cp a ../b",
            ["用了 source，「b」", "完整路徑"],
            "source .venv/bin/activate && cp a /tmp/x/b",
        ),
        (
            "cat \"$HOME/$X.json\"",
            ["/….json 在", "Docker"],
            "cat /tmp/x/a.json",
        ),
        (
            "source .venv/bin/activate && cd /tmp/x/review && pytest > ../log",
            ["「log」", "完整路徑"],
            "source .venv/bin/activate && cd /tmp/x/review && pytest > /tmp/x/log",
        ),
        (
            "for d in \"$DIR\"/*/; do git -C \"$d\" status; done",
            ["「…/*/」", "變數=值"],
            "DIR=/tmp/x; for d in \"$DIR\"/*/; do git -C \"$d\" status; done",
        ),
        (
            "git archive -o \"$OUT/$NAME.json\" HEAD",
            ["「…/….json」", "變數=值"],
            "OUT=/tmp/x; NAME=a; git archive -o \"$OUT/$NAME.json\" HEAD",
        ),
        (
            "cd \"$DIR\" && touch foreman",
            ["「…/foreman」", "變數=值"],
            "DIR=/tmp/x; cd \"$DIR\" && touch foreman",
        ),
        (
            "git status && D=/tmp/x && rm -rf $D && cp a.csv $D/",
            ["整台電腦", "最前面"],
            "D=/tmp/x; git status && rm -rf $D && cp a.csv $D/",
        ),
        (
            "git status && D=/tmp/x && rm -rf $D/*",
            ["整台電腦", "最前面"],
            "D=/tmp/x; git status && rm -rf $D/*",
        ),
        ("readlink /proc/123/cwd", ["/proc", "pwdx"], "pwdx 123"),
    ] {
        let got = denies(blocked, &cwd, &ctx);
        let [(id, why)] = got.as_slice() else {
            panic!("{blocked} 要剛好中一條：{got:?}");
        };
        assert_eq!(*id, "places-by-command", "{blocked}");
        for word in says {
            assert!(why.contains(word), "{blocked} 的原因要有 {word}：{why}");
        }
        let rewritten = rewritten.replace('@', &job);
        assert_eq!(
            denies(&rewritten, &cwd, &ctx),
            [],
            "照原因改寫還是被擋：{rewritten}"
        );
    }
}

/// 最後一段是變數、整串又很長時只寫最後一段，不從前面切斷。
#[test]
fn long_paths_keep_the_end() {
    let (cwd, ctx) = fake();
    let line = format!("rm -rf ../../foreman.db-work/{}/$ID.json", "a".repeat(80));
    let got = denies(&line, &cwd, &ctx);
    assert!(got[0].1.starts_with("….json 在"), "{got:?}");
}

/// 會改的 `foreman` 帶資料檔時，資料檔那條自己也擋得到，不是只靠 `control-command`。
#[test]
fn changing_foreman_is_not_a_look() {
    let (cwd, ctx) = fake();
    let got = denies("foreman job approve 3 --db ../../foreman.db", &cwd, &ctx);
    assert!(
        got.iter().any(|(id, _)| *id == "places-by-command"),
        "{got:?}"
    );
}
