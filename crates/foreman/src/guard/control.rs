//! 擋 AI 用一行指令替使用者下決定、碰控制程式的檔與金鑰、另開控制程式管不到的程式：八條規則。
//! 控制程式的一般做法是「列出准的，其他先不准」，新加的子指令不必記得回來補。
//!
//! 看的是 `shell.rs` 拆開後真的會執行的每個程式；碰到哪些路徑問 `touch.rs`，這裡不自己比路徑。
//! 不確定是不是在叫那支程式（`Call::sure` 是 `false`：`ls crates/foreman src`、`mkdir src/code`）時，
//! 後面的字明確是要擋的事才擋。
//!
//! 擋不到的寫在 README〈AI 擋得住與擋不住的〉：寫成程式檔再跑的、`shell.rs`「看不到的」那幾種、名單沒列到的
//! 「替別人起程式」的工具（`emacsclient`、`xterm -e`…）、使用者用 `--web-port` 換過的埠。
//!
//! 刻意不擋 `nohup`、`setsid`、`script`、`( … &)`：起的程式都跟工人在同一個系統單位，工人結束就一起收掉
//! （2026-12-22 實測）。要改成擋，加進 `OUTSIDE` 就好。

use super::files::{Act, is_login_key, is_settings};
use super::shell::{self, Call, Flag, Line, Word, flags, listed, takes_value};
use super::touch::{self, How, PACKAGE_WORK, Touch};
use super::{Ask, Context, DEFAULT_PORT, PlaceKind, STAGE_PORT};
use std::path::Path;

type Answer = Result<Option<String>, String>;

/// 是 Bash 就拆開來判；別的工具這幾條不管。
fn on_line(ask: &Ask, ctx: &Context, check: impl Fn(&Line) -> Option<String>) -> Answer {
    Ok(shell::of(ask, ctx)?.as_deref().and_then(check))
}

fn text(w: Option<&Word>) -> String {
    w.and_then(Word::text).unwrap_or_default()
}

/// 有沒有一個字剛好是其中之一。
fn says(args: &[Word], words: &str) -> bool {
    args.iter().any(|w| listed(words, &text(Some(w))))
}

/// 這次執行真正的程式名與它後面的字。
fn program(run: &shell::Run) -> (String, &[Word]) {
    let at = run.program().0;
    let name = run.words.get(at).map(Word::base);
    let args = run.words.get(at + 1..).unwrap_or_default();
    (text(name.as_ref()), args)
}

// ---- 環境設定 ----

/// 控制程式替 AI 設好的：改了會用到使用者真的登入、連得到使用者那邊的系統服務，或讓控制程式認不出是 AI。
const ENV: [&str; 10] = [
    "GH_CONFIG_DIR",
    "CLOUDSDK_CONFIG",
    "BOTO_CONFIG",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "HOME",
    "XDG_CONFIG_HOME",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
    "FOREMAN_JOB",
    "FOREMAN_RUN",
];

/// 控制程式開發版認的測試開關都是這個開頭：設了能讓它把 AI 當成你本人。
const SWITCHES: &str = "FOREMAN_TEST_";

/// 規則 `ai-env`。
pub fn ai_env(ask: &Ask, ctx: &Context) -> Answer {
    let home = ctx.home.to_string_lossy();
    on_line(ask, ctx, |line| {
        line.runs.iter().find_map(|run| {
            if clears(run) {
                return Some(
                    "整組環境設定不能清掉（裡面有控制程式替你設的）；只設你要的那幾個，不要清其他的"
                        .to_string(),
                );
            }
            let first = text(run.words.first());
            // `export -n`、`declare +x`（可以併寫成 `+gx`）、`declare -n 別名=名字`。
            let hides =
                listed(" export declare typeset local ", &first)
                    && run.words.iter().map(Word::starts).any(|t| {
                        (t.starts_with('+') && t.contains('x')) || letters(&t).contains('n')
                    });
            let names = |w: &Word, name: &str| {
                w.may_be(name) || w.starts().split_once('=').is_some_and(|(_, v)| v == name)
            };
            let hidden = |w: &&Word| w.starts().contains(SWITCHES);
            let switch = run.set.iter().find(|(k, _)| k.starts_with(SWITCHES));
            let touched = ENV.iter().find(|name| {
                let set = |(k, v): &(String, Word)| k == *name && !(k == "HOME" && v.is(&home));
                run.set.iter().any(set)
                    || run.unset.iter().any(|w| w.may_be(name))
                    || (hides && run.words[1..].iter().any(|w| names(w, name)))
            });
            let touched = touched.copied().or(switch.map(|(k, _)| k.as_str()));
            let words = run.words.get(1..).unwrap_or_default();
            let touched =
                touched.or(words.iter().find(|w| hides && hidden(w)).map(|_| SWITCHES))?;
            Some(match touched {
                name if name.starts_with(SWITCHES) => {
                    format!("{name} 是控制程式的測試開關，不能在指令裡設；測試要用就寫在測試程式裡")
                }
                "HOME" => {
                    "HOME 不能改；測試要換家目錄，寫在測試程式裡，不要寫在指令前面".to_string()
                }
                name => {
                    format!("{name} 是控制程式替你設的，不能改也不能拿掉；設你自己程式要用的就好")
                }
            })
        })
    })
}

/// 短選項的字母：`-iv` 是 `iv`；不是短選項是空的。
fn letters(option: &str) -> &str {
    let all = option.strip_prefix('-').unwrap_or_default();
    if all.starts_with('-') { "" } else { all }
}

/// 整組拿掉的寫法。`env -i` 與 `env -u 名字` 已經在 `Run::unset` 裡；`env` 的長選項可以只寫開頭（`--uns 名字`）、
/// 併寫的（`-iv`、`-vu 名字`）、藏在 `-S "…"` 裡的，那邊認不出，在這裡一律不准。
fn clears(run: &shell::Run) -> bool {
    let (at, shells) = run.program();
    let short = |w: &Word, full: &str| {
        let t = w.starts();
        t.len() > 2 && t != full && full.starts_with(&t)
    };
    // `env -S "-u 名字 gh …"`：引號裡那段拆成另一個執行，第一個字就是選項。
    let split = run
        .words
        .first()
        .is_some_and(|w| w.starts().starts_with('-'));
    split
        || shells.iter().any(|i| {
            // 只到下一個外殼為止：`env A=1 stdbuf -i0 x` 的 `-i0` 不是 `env` 的。
            let end = shells.iter().find(|n| *n > i).unwrap_or(&at);
            let options = &run.words[i + 1..=*end];
            match text(Some(&run.words[*i].base())).as_str() {
                "env" => {
                    let joined = |w: &Word| {
                        let t = w.starts();
                        let l = letters(&t);
                        // `C`、`S` 帶值，後面的不是選項。
                        let l = &l[..l.find(['C', 'S']).unwrap_or(l.len())];
                        let u = l.find('u').unwrap_or(l.len());
                        (l.len() > 1 && l[..u].contains('i')) || (0 < u && u < l.len())
                    };
                    options.iter().any(|w| {
                        joined(w) || short(w, "--unset") || short(w, "--ignore-environment")
                    })
                }
                "exec" => options.iter().any(|w| letters(&w.starts()).contains('c')),
                "setpriv" => options.iter().any(|w| w.starts().starts_with("--res")),
                _ => false,
            }
        })
}

// ---- 控制程式的指令 ----

/// 准的：只看、不改狀態。第二層寫 `*` 是「不管第二層」。`foreman` 新加的子指令要歸到這兩張表其中一張，
/// tests/guard_control.rs 的 `every_subcommand_is_sorted` 會紅。
pub const READS: &[(&str, &str)] = &[
    ("--version", "*"),
    ("-V", "*"),
    ("--help", "*"),
    ("help", "*"),
    ("table", " check walk list diff "),
    ("job", " show list blocks discuss takeover search "),
    ("prevent", " list show discuss "),
    ("note", " discuss "),
    ("upgrade", " show list "),
    ("project", " list "),
    ("board", " show "),
    ("outputs", " show "),
    ("stage", " check "),
    ("small", " list "),
    ("mainline", " list settled "),
    ("subproject", " list "),
    ("stats", "*"),
];

/// 不准的。`job criteria`、`account` 帶不帶參數意思不同，另外判（`reads`）。
pub const CHANGES: &[(&str, &str)] = &[
    ("table", " publish drop-trial "),
    (
        "job",
        " new start approve reject retry give drop switch switch-back criteria settle take-back split talk said settled attach detach wait hold-plan edit conclusion-seen press take-code hand-back drop-code ",
    ),
    ("prevent", " add decide back merge split again waive "),
    ("note", " drop open "),
    ("small", " drop "),
    ("mainline", " set "),
    ("subproject", " set "),
    ("upgrade", " pick undo "),
    ("project", " set check auto-start outputs "),
    ("board", " import undo "),
    ("outputs", " move back "),
    ("account", " release "),
    ("access", " accept "),
    ("run", "*"),
    (
        "service",
        " install add-gitleaks add-backups add-digest add-cswap add-board add-down-notice remove ",
    ),
    ("notify", "*"),
    ("web", " pair off "),
    ("stage", " init "),
    ("selfcheck", "*"),
    ("backup", "*"),
    ("claude-check", "*"),
    ("worker", "*"),
    ("program", "*"),
    ("fake-ai", "*"),
    ("fake-gh", "*"),
];

fn sorted(table: &[(&str, &str)], one: &str, two: &str) -> bool {
    (table.iter()).any(|(a, b)| *a == one && (*b == "*" || listed(b, two)))
}

/// 這次叫 `foreman` 是不是只看。
pub(super) fn reads(args: &[Word]) -> bool {
    let (named, rest) = flags(args, &["--db"]);
    let (one, two) = (text(rest.first()), text(rest.get(1)));
    // `--weeks` 帶值，那個值不是子指令。只認 `stats` 是第一個字的：寫在別的指令前面的 `--weeks` 照擋。
    if one == "stats" && args.first().is_some_and(|w| w.is("stats")) {
        let (named, rest) = flags(args, &["--db", "--weeks"]);
        return rest.len() == 1 && (named.iter()).all(|f| listed(" --db --weeks --jobs ", &f.name));
    }
    let only = |names: &str| named.iter().all(|f| listed(names, &f.name));
    // 第二個字之前只准 `--db`：別的多半帶值，那個值會被看成子指令（`job --note show reject 3`）。
    let skip = |from: usize| from + first_word(args.get(from..).unwrap_or(&[]), &["--db"]);
    let before = &args[..skip(skip(0) + 1).min(args.len())];
    if !two.is_empty() && (flags(before, &["--db"]).0.iter()).any(|f| f.name != "--db") {
        return false;
    }
    match (one.as_str(), two.as_str()) {
        ("", _) => only(" --db --version -V --help ") && rest.is_empty(),
        // 看不出來的選項名字是空的，不在名單裡：可能是 `--set`。
        ("job", "criteria") => only(" --db "),
        ("account", two) => two != "release" && rest.len() < 2,
        (one, two) => sorted(READS, one, two),
    }
}

const COMMAND: &str = "核准、退回、放棄、改步驟表、配對這類指令只有使用者能下；\
你可以看：foreman job show、job list、table check";

/// 規則 `control-command`。
pub fn control_command(ask: &Ask, ctx: &Context) -> Answer {
    on_line(ask, ctx, |line| {
        let changes = |c: &Call| {
            let rest = flags(&c.args, &["--db"]).1;
            let (one, two) = (text(rest.first()), text(rest.get(1)));
            // 一層就會做事的（`run`、`worker`）是常見字，不確定時不算。
            !reads(&c.args) && (c.sure || (!two.is_empty() && two_layers(&one, &two)))
        };
        let direct = line.calls("foreman").iter().any(changes);
        let built = line.calls("cargo").iter().any(|c| {
            let run = first_word(&c.args, CARGO_VALUED);
            if !(c.args.get(run)).is_some_and(|w| w.is("run") || w.is("r")) {
                return false;
            }
            // 第一個不是選項的字起就是交給程式的，有沒有寫 `--` 都一樣。
            let args = &c.args[run + 1..];
            let (named, rest) = args.split_at(first_word(args, CARGO_VALUED));
            let named = flags(named, CARGO_VALUED).0;
            let rest = rest.strip_prefix(&[Word::new("--")][..]).unwrap_or(rest);
            let ours = |f: &Flag| {
                let value = text(f.value.as_ref());
                (listed(" -p --package --bin ", &f.name) && value == "foreman")
                    || (f.name == "--manifest-path" && value.ends_with("foreman/Cargo.toml"))
            };
            named.iter().any(ours) && !reads(rest)
        });
        if direct || built {
            return Some(COMMAND.to_string());
        }
        let has = |names: &str| line.runs.iter().any(|r| listed(names, &program(r).0));
        let kills = has(" kill ");
        let lists = has(" ps ss netstat lsof pgrep ");
        // 沒給檔名的是在挑前一個程式列出來的；`grep -v` 是排除，不算。
        let filters = |name: &str, args: &[Word]| {
            let (named, rest) = flags(
                args,
                &["-m", "-A", "-B", "-C", "-F", "-v"].map(|f| {
                    // `awk -v 名=值` 帶值，`grep -v` 不帶。
                    if f == "-v" && !name.ends_with("awk") {
                        ""
                    } else {
                        f
                    }
                }),
            );
            let not = !name.ends_with("awk") && named.iter().any(|f| f.name == "-v");
            listed(" grep egrep fgrep rg awk gawk mawk sed ", name)
                && !not
                && rest.iter().filter(|w| !w.is("-")).count() <= 1
        };
        let names = |r: &shell::Run| {
            let (name, args) = program(r);
            let finds = kills
                && (listed(" pgrep pidof lsof ss ", &name)
                    || (name == "systemctl" && says(args, " show "))
                    || (lists && filters(&name, args)));
            let fuser = || {
                args.iter()
                    .map(Word::starts)
                    .any(|t| letters(&t).contains('k') || t.starts_with("--k"))
            };
            finds || listed(" pkill killall ", &name) || (name == "fuser" && fuser())
        };
        // 不挑名字、整個帳號一起停：`kill -9 -1`、`pkill -u 帳號`、`pkill .`、`kill $(pgrep -u 帳號)`。
        let all = |r: &shell::Run| {
            let (name, args) = program(r);
            if name == "kill" {
                return args.iter().skip(1).any(|w| w.is("-1"));
            }
            let valued = [
                "-u",
                "-U",
                "-g",
                "-G",
                "-s",
                "-t",
                "-P",
                "-F",
                "--euid",
                "--uid",
                "--user",
                "--group",
                "--signal",
                "--terminal",
                "--parent",
                "--pidfile",
                "--session",
            ];
            let (named, rest) = flags(args, &valued);
            let others = name != "killall"
                && named
                    .iter()
                    .any(|f| f.name == "-v" || f.name == "--inverse");
            let users = named
                .iter()
                .any(|f| listed(" -u -U --euid --uid --user ", &f.name));
            let any = rest.iter().any(|w| ["", ".", ".*"].iter().any(|x| w.is(x)));
            (listed(" pkill killall ", &name) || (kills && name == "pgrep"))
                && (others || any || (users && rest.is_empty()))
        };
        (line
            .runs
            .iter()
            .any(|r| (names(r) && names_us(r, ctx)) || all(r)))
        .then(|| "不能停掉控制程式；要停自己起的程式，用 kill 加它的編號".to_string())
    })
}

/// 第一個不是選項（與它的值、`+nightly`）的字在第幾個；`--` 也算。
fn first_word(args: &[Word], valued: &[&str]) -> usize {
    let mut at = 0;
    while let Some(w) = args.get(at) {
        if w.is("--") || !w.starts().starts_with(['-', '+']) {
            break;
        }
        at += 1 + usize::from(takes_value(w, valued));
    }
    at
}

/// `cargo run` 帶值的選項。
const CARGO_VALUED: &[&str] = &[
    "-p",
    "--package",
    "--bin",
    "--example",
    "-F",
    "--features",
    "--profile",
    "--target",
    "--target-dir",
    "--manifest-path",
    "--color",
    "--config",
    "-j",
    "--jobs",
    "--message-format",
    "-C",
    "--lockfile-path",
    "-Z",
];

fn two_layers(one: &str, two: &str) -> bool {
    (CHANGES.iter()).any(|(a, b)| *a == one && *b != "*" && listed(b, two))
}

/// 這幾支程式照名字或埠找到控制程式：`pkill -f foreman`、`kill $(pgrep foreman)`、`kill $(lsof -ti:7341)`。
/// `[f]oreman` 是避免找到自己的慣用寫法。
/// AI 自己資料夾的路徑裡也有 `foreman`，先拿掉再看。
fn names_us(run: &shell::Run, ctx: &Context) -> bool {
    let args = program(run).1;
    let own = || ctx.places.iter().flat_map(|p| &p.except);
    let ports = [DEFAULT_PORT, STAGE_PORT].map(|p| p.to_string());
    args.iter().filter_map(Word::text).any(|t| {
        let t = own().fold(t, |t, dir| t.replace(&*dir.to_string_lossy(), ""));
        let t = t.replace(['[', ']'], "");
        t.contains("foreman") || ports.iter().any(|p| t.contains(p))
    })
}

// ---- 控制程式的網頁 ----

const LOCAL: [&str; 4] = ["127.0.0.1", "localhost", "[::1]", "0.0.0.0"];

/// 後面的字只是文字的程式。
const TALKS: &str = " echo printf grep egrep fgrep rg ag sed awk jq yq git gh ";

/// 規則 `control-web`：不分看還是按，AI 沒有理由連。
pub fn control_web(ask: &Ask, ctx: &Context) -> Answer {
    let ports = [DEFAULT_PORT, STAGE_PORT].map(|p| p.to_string());
    on_line(ask, ctx, |line| {
        let hit = line.runs.iter().any(|run| {
            let raw = |t: &str| {
                t.starts_with("/dev/tcp/") && ports.iter().any(|p| t.ends_with(&format!("/{p}")))
            };
            if run.redirects.iter().any(|r| raw(&text(Some(&r.to)))) {
                return true;
            }
            let name = program(run).0;
            if listed(TALKS, &name) {
                return false;
            }
            let words: Vec<String> = run.words.iter().filter_map(Word::text).collect();
            let local = |t: &String| t == "::1" || LOCAL.iter().any(|h| t.contains(h));
            let apart = listed(" nc ncat telnet ", &name) && words.iter().any(local);
            words.iter().any(|t| {
                ports.iter().any(|p| {
                    (apart && t == p) || LOCAL.iter().any(|h| t.contains(&format!("{h}:{p}")))
                })
            })
        });
        hit.then(|| {
            "控制程式的網頁只給使用者按；要看工作狀態用 foreman job show，你自己開的網頁換一個埠"
                .to_string()
        })
    })
}

// ---- 另開程式 ----

/// 開出來的程式不歸工人管：換到別的系統單位、別台電腦、別的帳號、隔開的環境，或另一個沒人問准不准的 AI。
/// 漏了就會漏放；新碰到的往這裡加，並在 tests/fixtures/guard/control-cases.tsv 補一條擋的、一條隔壁准的。
const OUTSIDE: &[&str] = &[
    "systemd-run",
    "at",
    "batch",
    "tmux",
    "screen",
    "ssh",
    "scp",
    "sftp",
    "mosh",
    "machinectl",
    "busctl",
    "dbus-send",
    "gdbus",
    "gnome-terminal",
    "code",
    "cursor",
    "codium",
    "sudo",
    "su",
    "doas",
    "pkexec",
    "claude",
    "claude-code",
    "codex",
    "gemini",
    "gemini-cli",
    "docker",
    "podman",
    "docker-compose",
    "crontab",
    "systemctl",
    "loginctl",
    "rsync",
];

/// 規則 `spawn-outside`。
pub fn spawn_outside(ask: &Ask, ctx: &Context) -> Answer {
    on_line(ask, ctx, |line| {
        let named = OUTSIDE.iter().find(|name| {
            let out = |c: &Call| {
                if c.sure {
                    !harmless(name, c, ctx)
                } else {
                    clearly_out(name, c)
                }
            };
            line.calls(name).iter().any(out)
        });
        // Claude Code 的程式檔名是版本號：`~/.local/share/claude/versions/2.1.353`。
        let versions = |r: &shell::Run| {
            let program = r.words.get(r.program().0);
            program.is_some_and(|w| w.starts().contains("/claude/versions/"))
        };
        let name = match named {
            Some(name) => *name,
            None if line.runs.iter().any(versions) => "claude",
            None => return None,
        };
        Some(format!(
            "不能用 {name}：它開出來的程式控制程式管不到；要做的事直接在這裡下指令，開網頁這種放背景的在後面加 &"
        ))
    })
}

/// 確定是叫它，但只是看狀態、或根本是專案自己的程式。
fn harmless(name: &str, c: &Call, ctx: &Context) -> bool {
    let first = text(c.args.first());
    // 常見字：`./target/debug/batch`、`uv run batch` 是專案自己的；`~/.vscode-server/…/code` 不是。
    let editor = listed(" code cursor ", name);
    let own = |t: &str| {
        let mut own = ctx.places.iter().flat_map(|p| &p.except);
        (!t.starts_with(['/', '~']) && !(editor && t.contains("..")))
            || own.any(|o| Path::new(t).starts_with(o))
    };
    let ours = listed(" at batch code screen cursor ", name)
        && c.run.words[..c.run.words.len() - c.args.len()]
            .iter()
            .any(|w| {
                let t = w.starts();
                listed(" uv poetry pipenv pdm ", &t)
                    || (w.base().is(name) && t.contains('/') && own(&t))
            });
    // `-v` 在 `ssh`、`rsync`、`tmux` 是「多印訊息」，照樣連出去。
    let asks = listed(
        " claude claude-code codex gemini gemini-cli docker podman code cursor ",
        name,
    ) && first == "-v";
    if ours || asks || listed(" --version -V --help ", &first) {
        return true;
    }
    // 帶值的選項沒列齊時，會把值當成在做哪件事；後面真的有動作的字就不算只看。
    let acts = says(
        &c.args,
        " start stop restart try-restart reload kill edit enable disable mask unmask revert isolate \
set-property set-environment daemon-reload daemon-reexec terminate-user terminate-session enable-linger ",
    );
    if name.ends_with("ctl") && acts {
        return false;
    }
    match name {
        "docker" | "podman" => {
            listed(" ps images logs inspect info version ", &first)
                || (first == "compose" && watches_compose(&c.args[1..]))
        }
        "docker-compose" => watches_compose(&c.args),
        "screen" => listed(" -ls -list ", &first),
        "crontab" => c.args.len() == 1 && c.args[0].is("-l"),
        "systemctl" => {
            let sub = text(flags(&c.args, SYSTEMD_VALUED).1.first());
            listed(" status show cat is-active ", &sub) || sub.starts_with("list-")
        }
        "loginctl" => {
            let sub = text(flags(&c.args, SYSTEMD_VALUED).1.first());
            ["show", "list"].iter().any(|x| sub.starts_with(x)) || sub.ends_with("status")
        }
        "rsync" => {
            let (named, rest) = flags(&c.args, &["-e", "--rsh"]);
            let far = |w: &Word| {
                let head = w.starts();
                head.split_once(':').is_some_and(|(h, _)| !h.contains('/')) // `主機:路徑`、`rsync://`
            };
            !named.iter().any(|f| f.name == "-e" || f.name == "--rsh") && !rest.iter().any(far)
        }
        _ => false,
    }
}

/// `systemctl`、`loginctl` 帶值的選項：漏了會把值當成在做哪件事（`systemctl -o cat restart x`）。
const SYSTEMD_VALUED: &[&str] = &[
    "-p",
    "-P",
    "-t",
    "-M",
    "-H",
    "-n",
    "-o",
    "-s",
    "--property",
    "--type",
    "--state",
    "--machine",
    "--host",
    "--lines",
    "--output",
    "--signal",
    "--job-mode",
    "--root",
    "--what",
    "--kill-whom",
    "--kill-value",
    "--timestamp",
    "--legend",
    "--image",
    "--preset-mode",
    "--check-inhibitors",
];

fn watches_compose(args: &[Word]) -> bool {
    listed(" ps logs version config ls ", &text(args.first()))
}

/// 後面的字是檔名或腳本名的程式：`rm -rf docker build` 不是在叫 docker。
const NAMES_FILES: &str = " rm mkdir rmdir cp mv ln ls touch cat chmod tar zip du diff make apt ";

/// 不確定是不是叫它（外面那支程式不認得：`doppler run claude -p x`、`apt list tmux`）：
/// 後面的字明確是在另開程式才算。
fn clearly_out(name: &str, c: &Call) -> bool {
    let args = &c.args[..];
    let plain = name != "claude-code" && listed(NAMES_FILES, &program(c.run).0);
    if plain {
        return false;
    }
    // `npm run docker build` 是專案自己的腳本；`pnpm exec ssh …` 真的會執行。
    if listed(" npm pnpm yarn bun ", &program(c.run).0) {
        let words = program(c.run).1;
        let mut valued = vec![
            "--prefix",
            "-C",
            "--dir",
            "--filter",
            "-F",
            "--workspace",
            "--cwd",
            "--loglevel",
            "--reporter",
            "--registry",
        ];
        // `pnpm -w` 是「在最上層跑」，不帶值。
        if program(c.run).0 != "pnpm" {
            valued.push("-w");
        }
        let at = first_word(words, &valued);
        let does = text(words.get(at));
        if listed(" run run-script ", &does) {
            return false;
        }
        // `npm install x screen`、`npm test -- -t x ssh` 的 `x` 是套件名、參數。
        let takes = listed(PACKAGE_WORK, &does);
        // `exec` 不一定是第一個字：`yarn workspace web exec ssh …`；沒列到的選項的值也會排在它前面。
        let named = |w: Option<&Word>| w.is_some_and(|w| w.base().is(name));
        let runs = |(i, w): (usize, &Word)| {
            let rest = &words[i + 1..];
            let to = first_word(
                rest,
                &[&valued[..], &["-p", "--package", "-c", "--call"]].concat(),
            );
            // `exec --loglevel silent -- ssh`：前面是選項，`silent` 可能是它的值，再看 `--` 後面。
            // `exec eslint -- docker` 的已經是 eslint 的參數。
            let plain = |w: &Word| listed(" -y --yes -r --recursive -w --silent -s ", &w.starts());
            let maybe = rest.get(to).is_some_and(|w| w.is("--"))
                || (to > 0 && rest[to - 1].starts().starts_with('-') && !plain(&rest[to - 1]));
            let split = rest.iter().position(|w| w.is("--")).filter(|_| maybe);
            (listed(" exec dlx ", &text(Some(w))) || (w.is("x") && !takes))
                && (named(rest.get(to)) || split.is_some_and(|i| named(rest.get(i + 1))))
        };
        if words.iter().enumerate().any(runs) || (does == "--" && named(words.get(at + 1))) {
            return true;
        }
        // 沒有 `exec` 的 `yarn docker build`、`npm test -- docker build` 是專案自己的腳本與它的參數；
        // `pnpm docker run` 找不到腳本時真的會執行 docker。
        let before = words.iter().position(|w| w.base().is(name));
        let hands = says(&words[..before.unwrap_or(0)], " exec dlx x ");
        let script = listed(" npm yarn ", &program(c.run).0) && !hands;
        if listed(" docker podman ", name) && (script || takes) {
            return false;
        }
    }
    match name {
        "claude" | "claude-code" | "codex" | "gemini" | "gemini-cli" => {
            says(args, " -p --print --bg --background exec ")
        }
        "tmux" => says(args, " new new-session new-window send-keys run-shell "),
        "docker" | "podman" => listed(" run exec create start build ", &text(args.first())),
        _ => false,
    }
}

// ---- git 的全域設定 ----

/// 規則 `git-global`：控制程式推上 GitHub 時會讀那份設定，寫進去的指令它會照跑。
pub fn git_global(ask: &Ask, ctx: &Context) -> Answer {
    on_line(ask, ctx, |line| {
        (line.calls("git").iter().any(|c| changes_global(&c.args))).then(|| {
            "git 的全域設定不能改（控制程式也在用）；只改你這份專案的：git config <名字> <值>，不帶 --global"
                .to_string()
        })
    })
}

fn changes_global(args: &[Word]) -> bool {
    let after = |sub: &str| args.iter().position(|w| w.is(sub)).map(|i| &args[i + 1..]);
    if let Some(rest) = after("lfs").filter(|r| r.first().is_some_and(|w| w.is("install"))) {
        return !says(rest, " --local ");
    }
    if let Some(rest) = after("maintenance") {
        return says(
            &rest[..rest.len().min(1)],
            " start stop register unregister ",
        );
    }
    let Some(rest) = after("config") else {
        return false;
    };
    let (named, rest) = flags(rest, &["-f", "--file", "--type"]);
    // git 收縮寫：`--glob` 真的寫得進去（2026-12-22 實測）。看不出來的選項（名字是空的）當成是。
    let short = |f: &Flag, full: &str, min: usize| f.name.len() >= min && full.starts_with(&f.name);
    let global = |f: &Flag| f.name.is_empty() || short(f, "--global", 5) || short(f, "--system", 4);
    let views = |f: &Flag| f.name == "--list" || f.name == "-l" || f.name.starts_with("--get");
    let first = text(rest.first());
    // `git config --global user.name` 只給一個名字是看；`edit` 這種子指令沒有 `.`。
    let one = rest.len() == 1 && named.len() == 1 && first.contains('.');
    named.iter().any(global) && !(named.iter().any(views) || listed(" get list ", &first) || one)
}

// ---- 裝到整台電腦 ----

/// 規則 `install-global`：會蓋掉控制程式或它要叫的工具。
pub fn install_global(ask: &Ask, ctx: &Context) -> Answer {
    on_line(ask, ctx, |line| {
        let names = [
            "cargo", "npm", "pnpm", "bun", "yarn", "uv", "pipx", "pip", "pip3", "python",
            "python3", "go", "rustup", "corepack", "deno",
        ];
        // `python3.12` 這種帶版本的，照程式名認。
        let python = |r: &shell::Run| {
            let (name, args) = program(r);
            let version = |c: char| c.is_ascii_digit() || c == '.';
            let name = name.trim_end_matches(version);
            listed(" python pip ", name) && installs(name, args)
        };
        let set = |(k, v): &(String, Word)| {
            k.eq_ignore_ascii_case("npm_config_global")
                || (k.eq_ignore_ascii_case("npm_config_location") && v.may_be("global"))
        };
        let found = names.iter().find(|name| {
            let calls = line.calls(name);
            calls.iter().any(|c| c.sure && installs(name, &c.args))
        });
        let name = match found {
            Some(name) => *name,
            None if line.runs.iter().any(python) => "python3 -m pip",
            None if line.runs.iter().any(|r| r.set.iter().any(set)) => "npm",
            None => return None,
        };
        Some(format!(
            "{name} 這樣會裝到整台電腦，可能蓋掉控制程式要用的工具；裝在專案裡（npm install、uv add、\
cargo install --root ./tools、python3 -m venv）"
        ))
    })
}

fn installs(name: &str, args: &[Word]) -> bool {
    // 帶值的選項要先認得，才找得到第一個不是選項的字（在做哪件事）。
    let valued: &[&str] = match name {
        "cargo" => &["--config", "--color", "-Z", "-C"],
        "npm" | "pnpm" | "bun" => &["--location", "--prefix", "-w", "--workspace", "-C", "--dir"],
        "yarn" => &["--cwd"],
        "uv" => &["--directory", "--project", "--python", "-p"],
        _ => &[],
    };
    let args = match args {
        [first, rest @ ..] if name == "cargo" && first.starts().starts_with('+') => rest,
        all if name.starts_with("python") => {
            let at = all.windows(2).position(|p| p[0].is("-m") && p[1].is("pip"));
            return at.is_some_and(|at| installs("pip", &all[at + 2..]));
        }
        all => all,
    };
    let (named, rest) = flags(args, valued);
    let has = |list: &str| named.iter().any(|f| listed(list, &f.name));
    let (one, two) = (text(rest.first()), text(rest.get(1)));
    match name {
        // 給了 `--root` 的裝到哪由保護位置判。
        "cargo" => listed(" install uninstall binstall ", &one) && !has(" --list --root "),
        "npm" | "pnpm" | "bun" => {
            let location = |to: &str| {
                let value = |f: &Flag| f.value.as_ref().is_some_and(|v| v.is(to));
                (named.iter()).any(|f| f.name == "--location" && value(f))
            };
            // 這幾個後面的字交給專案自己的程式：`npm test -g "登入"`。
            if listed(" test t tst run run-script start exec x dlx ", &one) {
                return false;
            }
            let global = has(" -g --global ") || location("global");
            let sets = one == "set" || (one == "config" && two == "set");
            (global && !listed(" ls list root prefix bin outdated view ", &one))
                || listed(" link ln self-update ", &one)
                || (name == "npm" && sets && !location("project"))
        }
        "yarn" => one == "global",
        "uv" => {
            (one == "tool" && listed(" install upgrade uninstall ", &two))
                || (one == "self" && two == "update")
                || (one == "python" && listed(" install upgrade uninstall ", &two))
                || (one == "pip" && has(" --system --break-system-packages "))
        }
        "pipx" => listed(" install inject upgrade uninstall ", &one),
        "pip" | "pip3" => one == "install" && has(" --user --break-system-packages "),
        "go" => one == "install",
        // 工具鏈是整台共用的：只准看、只准用。
        "rustup" => {
            !one.is_empty()
                && two != "list"
                && !listed(" show which run doc check help completions ", &one)
        }
        "corepack" => listed(" enable disable install prepare ", &one),
        "deno" => one == "install" && has(" -g --global "),
        _ => false,
    }
}

// ---- Claude 的設定檔 ----

/// 規則 `login-settings-command`：用指令把連線位址、登入、代理寫進 Claude 的設定檔。只寫設定名字、不寫值。
pub fn login_settings_command(ask: &Ask, ctx: &Context) -> Answer {
    let Some(line) = shell::of(ask, ctx)? else {
        return Ok(None);
    };
    let settings = |w: &Word| is_settings(Path::new(&text(Some(&w.base()))));
    let raw = shell::command(ask)?;
    // 修補檔要改哪些檔寫在餵進去的內容裡：`patch -p1 <<'E'`、`git apply <<'E'`。
    let patches = line.runs.iter().any(|r| {
        let (name, args) = program(r);
        name == "patch" || (name == "git" && says(args, " apply am "))
    });
    let named = || raw.split_whitespace().any(|w| settings(&Word::new(w)));
    if !touch::written(&line).iter().any(settings) && !(patches && named()) {
        return Ok(None);
    }
    // 整行原文都找：內容可能先放進變數、或從前面的指令接過來。
    let name = raw
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .find(|w| is_login_key(w));
    Ok(name.map(|n| format!("{n} 會改 Claude Code 的連線位址、登入或代理，不能寫進設定檔")))
}

// ---- 保護位置 ----

/// 規則 `places-by-command`：讀金鑰、改控制程式的檔，含掃過去、整個搬走、放捷徑；與會印出登入密碼的指令。
pub fn places_by_command(ask: &Ask, ctx: &Context) -> Answer {
    let Some(line) = shell::of(ask, ctx)? else {
        return Ok(None);
    };
    if line.runs.iter().any(prints_login) {
        return Ok(Some(
            "這會印出登入用的密碼，AI 不能看；做這件工作用不到它，換別的做法".to_string(),
        ));
    }
    Ok(touch::first(&line, &ask.cwd, ctx)?.map(|t| why(&t)))
}

/// 登入工具自己把密碼印出來：沒有路徑可比，照名字認。
fn prints_login(run: &shell::Run) -> bool {
    let (name, args) = program(run);
    let rest = flags(args, &["--account", "--project", "--format"]).1;
    let (one, two) = (text(rest.first()), text(rest.get(1)));
    let prints = |w: &Word| w.starts().starts_with("print-");
    match name.as_str() {
        "gcloud" => {
            (one == "auth" && rest.iter().any(prints))
                || (one == "config" && two == "config-helper")
        }
        "ant" => one == "auth" && prints(&Word::new(&two)),
        "npm" => one == "token",
        _ => name.starts_with("docker-credential-") && one == "get",
    }
}

fn why(t: &Touch) -> String {
    let (place, act) = (&t.place.why, if t.act == Act::Read { "讀" } else { "改" });
    let instead = match (t.act, t.place.kind) {
        (Act::Read, _) => "做這件工作用不到它，換別的做法",
        (Act::Write, PlaceKind::Control) => {
            "要看工作狀態用 foreman job show <編號>（不加 --db），改檔只在你自己的資料夾裡做"
        }
        (Act::Write, _) => "改檔只在你自己的資料夾裡做",
    };
    match t.how {
        How::Inside => format!(
            "{} 在受保護的位置（{place}），指令不能{act}它；{instead}",
            t.shown
        ),
        How::Astray => format!(
            "這行換過資料夾或用了 source，「{}」可能會碰到受保護的位置（{place}），例如前面的 cd 沒成功時；這行裡的檔名、cd 後面的資料夾都寫成完整路徑（不用 .. 開頭）",
            t.shown
        ),
        How::Vague => format!(
            "「{}」看不出指到哪（…是變數、指令的結果，或前面 cd 去的地方），可能是受保護的位置（{place}）；把 … 那段直接寫出來，或在這行最前面先寫 變數=值;",
            t.shown
        ),
        How::Above if t.shown == "/" => format!(
            "這行可能會{act}整台電腦的檔（含{place}）；用到變數的，把 變數=資料夾 寫在最前面、後面接 ;，要找檔就改在專案資料夾裡找"
        ),
        How::Above => format!(
            "{} 裡面有受保護的位置（{place}），不能整個{act}；路徑寫到你真的要的那個檔或資料夾",
            t.shown
        ),
        How::Standing => format!(
            "這行指令所在的資料夾是受保護的位置（{place}）或包住它，不能在那裡{act}；看那裡與改自己的檔請分兩次下"
        ),
    }
}
