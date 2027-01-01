//! README「誰下的指令收不收」那張表，跟程式的歸欄（`Ask::kind`）與收不收（`who::allowed`）對得上：
//! 表是第二份，正本在程式。每列第一欄每個反引號包住的指令，拿它送的要求（照通道格式寫的樣本）算出三種人收不收，
//! 要跟後三欄一樣；指令那邊有的都要在表裡，表裡的都要認得。
//!
//! 邊界：`job criteria --set` 那兩列看第一欄有沒有「核准之後」分鎖了沒；`web pair` 那列有「測試環境」就是測試環境取碼。
//! `selfcheck` 交的試跑結果不是 `Ask`（另一種要求，`serve_note`、`send_note` 照開工作那欄判），這裡照開工作那欄算；
//! `backup`、`backup put-back` 不送要求、自己寫檔，指令那頭照開工作那欄判（`cmd_backup.rs`）。
//! 保護不到：只有網頁送的要求（改去處、併進別件、改標題主線）不在表裡；`prevent` 那幾個編輯器裡的 AI 要附原話（`cli_prevent.rs` 守）；表下面那幾段說明寫得對不對（靠審查）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod web_common;

use foreman::inbox::wire::{Ask, Request};
use foreman::who::{Asker, Kind, allowed};
use web_common::{repo, section, table, ticked};

const HEADER: &str = "| 指令 | 你本人 | 編輯器裡的 AI | 工作裡的 AI |";

/// 指令 → 它送的要求（`tests/inbox_wire.rs` 逐字樣本裡的同一種）。`None` 是 `selfcheck`、`backup`、`backup put-back`。
fn sample(command: &str) -> Option<Option<&'static str>> {
    Some(Some(match command {
        "job new" => {
            r#"{"open_job":{"project":"foreman","title":"試","snapshot":{"fingerprint":"ab","body":"{}"},"given":{},"after":[],"not_before":null,"moved_from":null,"opening":"undecided","stream":null,"brief":{"purpose":null,"about":null,"risk_why":null}}}"#
        }
        "job start" => r#"{"move":{"job":1,"mv":"start","seen":2}}"#,
        "job retry" => r#"{"retry":{"job":1,"run":4,"seen":2}}"#,
        "job retry --send-back" => r#"{"send_back":{"job":1,"run":4,"note":"修","seen":2}}"#,
        "job give" => r#"{"give":{"job":1,"run":4,"fact":"size","value":5,"seen":2}}"#,
        "project set" => {
            r#"{"set_project":{"name":"demo","path":"/work/demo","remote":null,"branch":"main","checks":null}}"#
        }
        // 查專案就是替那個專案開一件工作。
        "project check" => return sample("job new"),
        // 搬舊看板就是開好幾件工作，退掉就是放棄好幾件。
        "board import" => return sample("job new"),
        "board undo" => return sample("job drop"),
        // 不送要求、自己寫檔；照核准那欄判（`cmd_access.rs`）。
        "access accept" => return sample("job drop"),
        "account release" => r#"{"release_account":{"account":"a@x.com"}}"#,
        "job settle" => r#"{"settle":{"item":31,"how":{"done":{"how":"換好了"}},"said":null}}"#,
        "project auto-start --off" => r#"{"auto_start_off":{"project":"demo"}}"#,
        "project outputs" => r#"{"project_outputs":{"project":"demo","dir":"/work/out"}}"#,
        "outputs move" => {
            r#"{"outputs_move":{"job":3,"from":"/work/out/3-a","to":"/work/p/lines/C1-a","was":"/work/out/3-a"}}"#
        }
        "outputs back" => {
            r#"{"outputs_move":{"job":3,"from":"/work/p/lines/C1-a","to":"/work/out/3-a","was":null}}"#
        }
        "mainline set" => r#"{"set_mainline":{"name":"x","projects":[],"olds":[]}}"#,
        "subproject set" => {
            r#"{"set_subproject":{"project":"p","name":"x","scopes":[],"projects":[],"rest":null}}"#
        }
        "job take-back" => r#"{"take_back":{"item":33,"why":"劃錯了"}}"#,
        "job split" => r#"{"block":{"split":{"item":31}}}"#,
        "job attach" => {
            r#"{"rearrange":{"job":21,"how":{"attach":{"under":30}},"why":"同一件事","seen":4}}"#
        }
        "job detach" => r#"{"rearrange":{"job":21,"how":"detach","why":"無關","seen":4}}"#,
        "job wait" => {
            r#"{"rearrange":{"job":22,"how":{"wait":{"after":[23],"not_after":[]}},"why":"先做 23","seen":1}}"#
        }
        "small drop" => r#"{"small_drop":{"chore":7,"why":"不用做"}}"#,
        "job talk" => r#"{"block":{"talk":{"block":5,"note":"x"}}}"#,
        "job talk --job" => r#"{"job_talk":{"job":1,"note":"x","seen":0}}"#,
        "job press" => {
            r#"{"press":{"job":1,"action":"plan_approve","said":"可以","ticket":null,"note":null}}"#
        }
        "job conclusion-seen" => r#"{"conclusion_seen":{"job":1,"n":1,"said":"可以"}}"#,
        "job take-code" => r#"{"loan":{"take":{"job":1,"switch":false}}}"#,
        "job hand-back" => r#"{"loan":{"hand_back":{"job":1,"note":"改好了"}}}"#,
        // 不改了送兩次：先 `drop_begin`、還原完 `drop_end`；兩種歸同一欄。
        "job drop-code" => r#"{"loan":{"drop_begin":{"job":1}}}"#,
        "job said --file" => {
            r#"{"sorted":{"job":1,"lines":[{"line":1,"quote":"x","kind":"casual","on":null,"gist":null}]}}"#
        }
        "job settled --file" => {
            r#"{"settled_to":{"job":1,"lines":[{"line":1,"said":[1],"to":{"here":{"why":"x"}}}]}}"#
        }
        "table publish" => {
            r#"{"publish_table":{"snapshot":{"fingerprint":"cd","body":"{}"},"trial":true,"why":"試"}}"#
        }
        "table drop-trial" => r#"{"drop_trial":{"name":"demo","why":"不試了"}}"#,
        "web off" => r#""web_off""#,
        "job criteria --set" => {
            r#"{"set_criteria":{"job":1,"items":["甲"],"why":"寫清楚","seen":4}}"#
        }
        "job approve" => r#"{"approve":{"job":1,"run":4,"seen":2}}"#,
        "job reject" => r#"{"reject":{"job":1,"run":4,"note":"再看","seen":2}}"#,
        "job drop" => r#"{"move":{"job":1,"mv":{"drop":{"reason":"不要了"}},"seen":2}}"#,
        "job hold-plan" => r#"{"hold_plan":{"job":21,"on":true,"why":"會用到正式帳號","seen":3}}"#,
        "job hold-plan --off" => r#"{"hold_plan":{"job":21,"on":false,"why":null,"seen":4}}"#,
        "job edit" => {
            r#"{"edit_brief":{"job":21,"purpose":"x","about":null,"clash":null,"why":"改了主意","seen":4}}"#
        }
        "job switch" => {
            r#"{"switch_table":{"job":1,"to":2,"how":"move_on","why":"照新版","seen":2}}"#
        }
        "job switch-back" => r#"{"switch_back":{"job":1,"why":"判錯了","seen":3}}"#,
        "upgrade pick" => r#"{"pick_upgrade":{"upgrade":4,"job":3,"choice":"a","seen":4}}"#,
        "upgrade undo" => r#"{"undo_upgrade":{"upgrade":4,"job":2,"why":"不用","seen":5}}"#,
        "web pair" => r#""web_pair""#,
        "prevent add" => r#"{"prevent":{"what":{"add":{"seen":[]}},"said":null}}"#,
        "prevent decide" => {
            r#"{"prevent":{"what":{"check":{"item":3,"rev":null,"project":null}},"said":null}}"#
        }
        "prevent back" => r#"{"prevent":{"what":{"back":{"item":3,"rev":null}},"said":null}}"#,
        "prevent merge" => r#"{"prevent":{"what":{"merge":{"from":4,"into":3}},"said":null}}"#,
        "prevent split" => r#"{"prevent":{"what":{"split":{"seen":9}},"said":null}}"#,
        "prevent again" => r#"{"prevent":{"what":{"again":{"job":12}},"said":null}}"#,
        "prevent waive" => r#"{"prevent":{"what":{"waive":{"job":12}},"said":null}}"#,
        "note drop" => r#"{"note":{"drop":{"note":3,"why":"已經做掉了"}}}"#,
        "note open" => r#"{"note":{"open":{"note":3,"job":12}}}"#,
        "selfcheck" | "backup" | "backup put-back" => return Some(None),
        _ => return None,
    }))
}

const COMMANDS: [&str; 60] = [
    "job new",
    "job start",
    "job retry",
    "job retry --send-back",
    "job give",
    "project set",
    "project check",
    "project auto-start --off",
    "project outputs",
    "mainline set",
    "subproject set",
    "job settle",
    "job take-back",
    "job split",
    "job talk",
    "job talk --job",
    "job said --file",
    "job settled --file",
    "small drop",
    "job attach",
    "job detach",
    "job wait",
    "job hold-plan",
    "job edit",
    "job hold-plan --off",
    "job conclusion-seen",
    "job press",
    "job take-code",
    "job hand-back",
    "job drop-code",
    "account release",
    "table publish",
    "table drop-trial",
    "web off",
    "job criteria --set",
    "job approve",
    "job reject",
    "job drop",
    "job switch",
    "job switch-back",
    "upgrade pick",
    "upgrade undo",
    "web pair",
    "selfcheck",
    "backup",
    "backup put-back",
    "board import",
    "board undo",
    "outputs move",
    "outputs back",
    "access accept",
    "prevent add",
    "prevent decide",
    "prevent back",
    "prevent merge",
    "prevent split",
    "prevent again",
    "prevent waive",
    "note drop",
    "note open",
];

fn ask(json: &str) -> Ask {
    let line = format!(
        r#"{{"format":{},"schema":{},"ask":{json}}}"#,
        foreman::inbox::wire::FORMAT,
        foreman::inbox::wire::schema()
    );
    let req: Request = foreman::inbox::wire::read_request(line.as_bytes()).unwrap();
    req.ask
}

fn cell(yes: bool) -> &'static str {
    if yes { "收" } else { "不收" }
}

/// 對不上的地方，一處一句。
fn problems(readme: &str) -> Vec<String> {
    let t = table(&section(readme, "### 誰下的指令收不收"), HEADER);
    let mut found = Vec::new();
    let mut seen = Vec::new();
    let people = [
        Asker::Person,
        Asker::EditorAi { why: String::new() },
        Asker::JobAi { why: String::new() },
    ];
    for row in &t.rows {
        let names = ticked(&row[0]);
        if names.is_empty() {
            found.push(format!("這列第一欄沒有指令：{}", row[0]));
        }
        for name in names {
            let Some(json) = sample(&name) else {
                found.push(format!("表裡的 `{name}` 認不得"));
                continue;
            };
            seen.push(name.clone());
            let kind = match json {
                None => Kind::Open,
                Some(json) => {
                    let mut a = ask(json);
                    if name == "web pair" && row[0].contains("測試環境") {
                        a = Ask::WebPairStage;
                    }
                    a.kind().with(only_you(&row[0]))
                }
            };
            for (k, who) in people.iter().enumerate() {
                let want = cell(allowed(kind, who).is_ok());
                if row[k + 1] != want {
                    found.push(format!(
                        "`{name}`（{}）{}那欄寫「{}」，程式是「{want}」",
                        row[0],
                        t.head[k + 1],
                        row[k + 1]
                    ));
                }
            }
        }
    }
    for c in COMMANDS {
        if !seen.iter().any(|s| s == c) {
            found.push(format!("表裡沒有 `{c}`"));
        }
    }
    found
}

/// 要看工作現況的那幾種，這一列寫的是不是「只收你本人」那種情況：改完成條件看是不是核准之後；
/// 核准、退回看是不是改版工作停在「先看 AI 怎麼判」那關以外。
fn only_you(first: &str) -> bool {
    if first.contains("criteria") {
        first.contains("核准之後")
    } else {
        !first.contains("改版工作停在")
    }
}

#[test]
fn the_readme_table_matches_the_code() {
    let readme = std::fs::read_to_string(repo().join("README.md")).unwrap();
    let found = problems(&readme);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// 比對認得出寫錯欄、少寫、多寫。
#[test]
fn the_check_catches_each_mistake() {
    let good = "### 誰下的指令收不收\n\n| 指令 | 你本人 | 編輯器裡的 AI | 工作裡的 AI |\n|---|---|---|---|\n";
    let all_open = "| `job new`、`job start`、`job retry`、`job retry --send-back`、`job give`、`project set`、`project check`、`job settle`、`job take-back`、`job split`、`job talk`、`job talk --job`、`job said --file`、`job settled --file`、`small drop`、`job attach`、`job detach`、`job wait`、`job hold-plan`、`job conclusion-seen`、`job edit`、`project auto-start --off`、`project outputs`、`mainline set`、`subproject set`、`account release`、`table publish`、`table drop-trial`、`web off`、`selfcheck`、`backup`、`backup put-back`、`board import`、`outputs move`、`outputs back`、`prevent add`、`prevent decide`、`prevent back`、`prevent merge`、`prevent split`、`prevent again`、`prevent waive`、`note drop`、`note open` | 收 | 收 | 不收 |\n";
    let draft = "| `job criteria --set`（草稿） | 收 | 收 | 不收 |\n";
    let only_you = "| `job approve`、`job reject`、`job drop`、`job switch`、`job switch-back`、`job hold-plan --off`、`upgrade undo`、`web pair`、`board undo`、`access accept` | 收 | 不收 | 不收 |\n";
    let look =
        "| `upgrade pick`、`job approve`、`job reject`（改版工作停在那關時） | 收 | 收 | 不收 |\n";
    let locked = "| `job criteria --set`（核准之後） | 收 | 不收 | 不收 |\n";
    let stage = "| `web pair`（測試環境） | 收 | 收 | 不收 |\n";
    let press = "| `job press`、`job take-code`、`job hand-back` | 不收 | 收 | 不收 |\n";
    let drop = "| `job drop-code` | 收 | 收 | 不收 |\n";
    let ok = format!("{good}{all_open}{draft}{look}{only_you}{locked}{stage}{press}{drop}");
    assert_eq!(problems(&ok), Vec::<String>::new());
    // 核准寫成編輯器裡的 AI 也收。
    let wrong = ok.replacen("| 收 | 不收 | 不收 |", "| 收 | 收 | 不收 |", 1);
    assert!(
        problems(&wrong).iter().any(|p| p.contains("`job approve`")),
        "{wrong}"
    );
    // 少寫一個。
    let less = ok.replace("、`web off`", "");
    assert_eq!(problems(&less), vec!["表裡沒有 `web off`".to_string()]);
    // 多寫一個認不得的。
    let more = ok.replace("`web off`", "`web off`、`web open`");
    assert_eq!(
        problems(&more),
        vec!["表裡的 `web open` 認不得".to_string()]
    );
    // 鎖住之後那列沒寫「核准之後」：當成草稿算，編輯器裡的 AI 那欄對不上。
    let unlabeled = ok.replace("（核准之後）", "（鎖了）");
    assert!(!problems(&unlabeled).is_empty());
}
