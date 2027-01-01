//! `foreman board show／import／undo` 整支跑起來：印什麼、結束碼是幾、資料檔裡寫了什麼、看板有沒有被動到、誰下的收不收，
//! 控制程式開著與關著結果一樣，搬到一半斷掉再下一次會補完。
//!
//! 邊界：真的起編好的執行檔；看板是這支測試在暫存資料夾寫的，代號用 9 開頭的假代號、標題全是編的（真的看板是私人資料）。
//! 步驟表也自己寫、自己發布。「斷在兩次寫入中間」用 `Writer` 直接擺出開好還沒移的樣子，不真的砍程式。
//! 保護不到：真看板與正式的步驟表（標可合併前人工跑一次）；每一種留下、每一種放法的細節（`tests/board_plan.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{
    Actor, Brief, By, Edit, EditAct, JobId, JobRow, MarkAct, Move, MoveAct, NewJob, Opening,
    Project, Shelf, Words, is_ours,
};
use foreman_core::place::Place;
use foreman_core::table::Value;
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};
use store_common::{clock, dump, readable, temp_dir};

const FAR: &str = "2099-01-20T10:00:00+08:00";

struct Out {
    code: Option<i32>,
    out: String,
    err: String,
}

struct Site {
    dir: PathBuf,
    db: PathBuf,
    board: PathBuf,
}

/// 一格關卡的表；會改程式的那兩張第一格開資料夾，`code-change` 另要兩筆資料。
fn table(name: &str) -> String {
    let code = "[[step]]\nid = \"open\"\nkind = \"program\"\naction = \"open-workspace\"\n";
    let facts = "[facts.risk]\ntype = \"string\"\ngiven = true\n[facts.touches_ui]\ntype = \"bool\"\ngiven = true\n";
    let (facts, first) = match name {
        "code-change" => (facts, code),
        "small-fix" => ("", code),
        _ => ("", ""),
    };
    format!(
        "title = \"試\"\nname = \"{name}\"\nformat = 9\n{facts}\n{first}\n[[step]]\nid = \"ok\"\nkind = \"gate\"\ntitle = \"看一下\"\n"
    )
}

/// 編的看板：會搬四條、不搬四條，加一條做完的與一個不是線的資料夾。
fn lines() -> Vec<Json> {
    vec![
        json!({"id": "P900", "kind": "plan", "state": "active", "stream": "shop", "title": "chore(shop): 商店主線"}),
        json!({"id": "T902", "kind": "topic", "state": "active", "parent": "P900", "title": "plan(shop): 選一套報表工具"}),
        json!({"id": "C903", "kind": "code", "state": "planned", "repo": "shop", "parent": "P900", "blocked_by": ["T902", "C906"], "title": "feat(web): 首頁多一個搜尋框"}),
        json!({"id": "M904", "kind": "measure", "state": "parked", "repo": "shop", "resume_at": FAR, "title": "measure(web): 改版一個月後重量速度"}),
        json!({"id": "P905", "kind": "plan", "state": "parked", "resume_condition": "等設備到貨", "title": "docs(shop): 寫安裝說明",
               "said": [{"kind": "settled", "gist": "先寫安卓的"}]}),
        json!({"id": "C906", "kind": "code", "state": "active", "repo": "shop", "branch": "feat/x", "pr": 12, "title": "feat(pay): 結帳頁改版"}),
        json!({"id": "T907", "kind": "topic", "state": "active", "owner": {"session_id": "s"}, "title": "plan(help): 客服流程怎麼改"}),
        json!({"id": "C908", "kind": "code", "state": "idea", "repo": "api", "title": "feat(api): 加一個查詢介面"}),
        json!({"id": "T909", "kind": "topic", "state": "done", "title": "plan(shop): 做完的"}),
    ]
}

fn site(name: &str) -> Site {
    let dir = temp_dir(&format!("cb-{name}")).canonicalize().unwrap();
    let s = Site {
        db: dir.join("f.db"),
        board: dir.join("old"),
        dir,
    };
    for l in lines() {
        s.line(&l);
    }
    std::fs::write(s.board.join("T902/notes.md"), "筆記\n").unwrap();
    std::fs::create_dir_all(s.board.join("archive")).unwrap();
    std::fs::write(s.board.join("log.jsonl"), "{}\n").unwrap();
    std::fs::create_dir_all(s.dir.join("t")).unwrap();
    for name in ["topic", "report", "code-change", "small-fix"] {
        let at = s.dir.join(format!("t/{name}.toml"));
        std::fs::write(&at, table(name)).unwrap();
        let o = s.run(&["table", "publish", at.to_str().unwrap(), "--why", "試"]);
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    }
    let w = Writer::open(&s.db, clock()).unwrap();
    let shop = Project {
        name: "shop".to_string(),
        path: "/work/shop".to_string(),
        remote: None,
        branch: "main".to_string(),
        checks: None,
        pick: None,
        ui_paths: Some(vec!["web/".to_string()]),
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    };
    w.handle().set_project(shop, By::Cli).unwrap();
    drop(w);
    store_common::mark_checked(&s.db, "shop");
    s
}

impl Site {
    /// 寫（或蓋掉）看板上的一條。
    fn line(&self, l: &Json) {
        let home = self.board.join(l["id"].as_str().unwrap());
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("item.json"), l.to_string()).unwrap();
    }

    fn command(&self, args: &[&str], who: &str) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
        cmd.args(args)
            .arg("--db")
            .arg(&self.db)
            .env("HOME", &self.dir)
            .env("XDG_DATA_HOME", &self.dir)
            .env("FOREMAN_TEST_AS", who)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    fn run_as(&self, args: &[&str], who: &str) -> Out {
        let o = self.command(args, who).output().unwrap();
        let here = self.dir.to_str().unwrap();
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap().replace(here, "<場地>");
        Out {
            code: o.status.code(),
            out: text(o.stdout),
            err: text(o.stderr),
        }
    }

    fn run(&self, args: &[&str]) -> Out {
        self.run_as(args, "person")
    }

    fn board(&self, sub: &str, more: &[&str]) -> Out {
        let mut args = vec!["board", sub];
        args.extend([self.board.to_str().unwrap(), "--no-repo", "不分專案"]);
        args.extend(more);
        self.run(&args)
    }

    /// 現在那張表的碼：從印出來照抄的那行拿。
    fn code(&self) -> String {
        code_in(&self.board("show", &[]).out)
    }

    fn import(&self) -> Out {
        let o = self.board("import", &["--code", &self.code()]);
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
        o
    }

    fn undo(&self) -> Out {
        let seen = self.run(&["board", "undo"]);
        self.run(&["board", "undo", "--code", &code_in(&seen.out)])
    }

    fn with<T>(&self, f: impl FnOnce(&Writer) -> T) -> T {
        let w = Writer::open(&self.db, clock()).unwrap();
        let got = f(&w);
        drop(w);
        got
    }

    fn press(&self, job: JobId, mv: Move, actor: Actor) {
        let act = MoveAct {
            job,
            mv,
            actor,
            grasp: None,
        };
        self.with(|w| w.handle().move_job(act).unwrap());
    }

    fn rows(&self) -> Vec<JobRow> {
        let all = Reader::open(&self.db).unwrap().jobs().unwrap();
        all.into_iter().map(|r| readable(r).row).collect()
    }

    /// 還沒被放棄的：舊代號 → 那件。
    fn live(&self) -> BTreeMap<String, JobRow> {
        let live = self
            .rows()
            .into_iter()
            .filter(|r| r.place != Place::Dropped);
        live.map(|r| (r.moved_from.clone().unwrap(), r)).collect()
    }

    fn daemon(&self) -> Daemon {
        let out = self.dir.join("run.out");
        let tables = self.dir.join("t");
        let ledger = self.dir.join("ledger");
        let args = ["run", "--web-port", "0", "--every", "100"];
        let mut cmd = self.command(&args, "person");
        cmd.arg("--tables")
            .arg(tables)
            .arg("--ledger")
            .arg(ledger)
            .stdout(Stdio::from(std::fs::File::create(&out).unwrap()))
            .stderr(Stdio::null());
        let d = Daemon(cmd.spawn().unwrap());
        let until = Instant::now() + Duration::from_secs(20);
        while !std::fs::read_to_string(&out)
            .unwrap()
            .contains("指令通道：")
        {
            assert!(Instant::now() < until, "控制程式 20 秒還沒開好通道");
            std::thread::sleep(Duration::from_millis(20));
        }
        d
    }
}

/// 起好的控制程式；測試中途失敗也收掉。
struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn code_in(out: &str) -> String {
    let at = out
        .find("--code ")
        .unwrap_or_else(|| panic!("沒印碼：{out}"));
    out[at + 7..].chars().take(8).collect()
}

/// 資料夾裡每個檔的路徑、內容與修改時間。
fn files(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let at = e.unwrap().path();
        let changed = at.metadata().unwrap().modified().unwrap();
        let bytes = if at.is_dir() {
            out.extend(files(&at));
            Vec::new()
        } else {
            std::fs::read(&at).unwrap()
        };
        out.insert(at, (bytes, changed));
    }
    out
}

const SHOW: &str = "會搬 4 件：
  T902  討論  不分專案  商店主線  本週，還沒開始                                 plan(shop): 選一套報表工具
  C903  程式  shop      商店主線  以後；等 T902 做完；還在等 C906（留在舊看板）  feat(web): 首頁多一個搜尋框
  M904  量測  shop      沒有主線  1/20 10:00 自己開始                            measure(web): 改版一個月後重量速度
  P905  文件  不分專案  沒有主線  暫停：等設備到貨                               docs(shop): 寫安裝說明
不搬 4 件：
  P900  主線，變成標籤「商店主線」                 chore(shop): 商店主線
  C906  做到一半（有分支、PR 12），留在舊流程做完  feat(pay): 結帳頁改版
  T907  有人正在做，放掉之後再跑一次就會搬         plan(help): 客服流程怎麼改
  C908  專案 api 還沒登記：foreman project set api --path <repo> --db <場地>/f.db  feat(api): 加一個查詢介面
看過沒問題，照這張表搬：
  foreman board import <場地>/old --no-repo '不分專案' --code <碼> --db <場地>/f.db
";

const MOVED: &str = "T902 → 工作 1\nC903 → 工作 2\nM904 → 工作 3\nP905 → 工作 4\n";

#[test]
fn show_prints_the_table_and_writes_nothing() {
    let s = site("show");
    let (before, db) = (files(&s.board), dump(&s.db));
    let o = s.board("show", &[]);
    assert_eq!(o.code, Some(0), "{}", o.err);
    assert_eq!(o.out.replace(&code_in(&o.out), "<碼>"), SHOW);
    // 工作裡的 AI 也看得了。
    let mut args = vec!["board", "show", s.board.to_str().unwrap()];
    args.extend(["--no-repo", "不分專案"]);
    assert_eq!(s.run_as(&args, "job").out, o.out);
    assert_eq!(dump(&s.db), db);
    assert!(files(&s.board) == before, "看板被動過");
}

/// 欄位逐一對看板；控制程式開著、關著各一次，結果要一樣。
#[test]
fn import_writes_every_field_the_same_with_the_daemon_on_or_off() {
    let mut seen = Vec::new();
    for on in [false, true] {
        let s = site(if on { "on" } else { "off" });
        let before = files(&s.board);
        let daemon = on.then(|| s.daemon());
        let o = s.import();
        // 控制程式多巡幾輪，也沒有一件自己開始。
        if on {
            std::thread::sleep(Duration::from_millis(400));
        }
        drop(daemon);
        assert_eq!(
            o.out,
            format!(
                "{MOVED}搬好了 4 件，沒有一件現在就開始。整批退掉：foreman board undo --db <場地>/f.db\n"
            )
        );
        assert!(files(&s.board) == before, "看板被動過");
        let reader = Reader::open(&s.db).unwrap();
        let all = s.live();
        let what = |r: &JobRow| {
            let table = reader.frozen(&r.fingerprint).unwrap().table.name;
            (table, r.project.clone(), r.stream.clone(), r.place)
        };
        let expect = [
            (
                "T902",
                "topic",
                "不分專案",
                Some("商店主線"),
                Place::ThisWeek,
            ),
            (
                "C903",
                "code-change",
                "shop",
                Some("商店主線"),
                Place::Later,
            ),
            ("M904", "report", "shop", None, Place::ThisWeek),
            ("P905", "report", "不分專案", None, Place::Paused),
        ];
        assert_eq!(all.len(), expect.len());
        for (id, table, project, stream, place) in expect {
            let r = &all[id];
            let want = (
                table.into(),
                project.into(),
                stream.map(String::from),
                place,
            );
            assert_eq!(what(r), want, "{id}");
            let title = lines().into_iter().find(|l| l["id"] == id).unwrap();
            assert_eq!(r.title, title["title"].as_str().unwrap());
            assert!(is_ours(Some(id), r.about.as_deref()), "{:?}", r.about);
            assert_eq!(reader.runs(r.id).unwrap(), [], "{id} 不該跑起來");
            // 只有寫了日期的記成按過開始。
            assert_eq!(r.started, id == "M904", "{id}");
        }
        assert_eq!(all["C903"].waits, [all["T902"].id]);
        assert_eq!(all["M904"].not_before, Some(4_072_557_600_000));
        assert_eq!(all["C903"].job.facts["risk"], Value::Str("high".into()));
        assert_eq!(all["C903"].job.facts["touches_ui"], Value::Bool(true));
        assert!(all["C903"].risk_why.is_some() && all["T902"].risk_why.is_none());
        // 量測與文件共用一張表，類型照舊看板的種類；這份測試自己寫的表沒標類型，其他兩件是空的。
        let kinds = ["M904", "P905", "T902", "C903"].map(|id| all[id].work_type.as_deref());
        assert_eq!(kinds, [Some("measure"), Some("document"), None, None]);
        let here = s.dir.to_str().unwrap();
        let about = |id: &str| all[id].about.clone().unwrap().replace(here, "<場地>");
        assert!(
            about("T902")
                .contains("以前的筆記在 <場地>/old/T902/，用 cat 看，開工先讀：notes.md。")
        );
        assert!(about("C903").contains("還在等（留在舊看板）：C906"));
        assert!(
            about("P905").contains("擱著的原因：等設備到貨")
                && about("P905").contains("- 定了：先寫安卓的")
        );
        // 編號、版本、內容整份比；時間與資料夾名字本來就不同。
        let plain = |r: &JobRow| {
            let about = r.about.clone().unwrap().replace(here, "<場地>");
            let about = about.replace("cb-on", "cb").replace("cb-off", "cb");
            (
                r.id,
                r.version,
                r.title.clone(),
                about,
                r.waits.clone(),
                r.place,
                r.started,
            )
        };
        seen.push(all.values().map(plain).collect::<Vec<_>>());
    }
    assert_eq!(seen[0], seen[1]);
}

/// 登記過主線：最上層那條的舊代號登記過就掛它，不然看專案，再不然看最上層那條的名字或舊名字；看不出來的列在「不搬」寫怎麼補、其他照搬，補好再跑一次接著搬。
#[test]
fn import_needs_a_mainline_for_each_line() {
    let s = site("line");
    let set = |args: &[&str]| {
        let o = s.run(&[&["mainline", "set"], args].concat());
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    };
    set(&["工具線", "--project", "shop"]);
    let o = s.board("show", &[]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    for want in [
        "  C903  程式  shop  工具線",
        "  P900  主線，還沒登記",
        "  T902  舊看板主線 P900「商店主線」還沒登記：先 foreman mainline set <主線> --old 'P900=商店主線' --db <場地>/f.db 併進現有的一條，再跑一次",
        "  P905  不分專案又沒掛主線：先在舊看板替它掛一條主線，再跑一次",
    ] {
        assert!(o.out.contains(want), "少了「{want}」：{}", o.out);
    }
    assert!(!o.out.contains("--project 不分專案"), "{}", o.out);
    let import = || {
        let o = s.board("import", &["--code", &s.code()]);
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    };
    import();
    assert_eq!(s.rows().len(), 2);

    // 只照名字登記（沒有 --old）：最上層那條的名字對得上就掛它。
    set(&["商店主線"]);
    import();
    assert_eq!(s.live()["T902"].stream.as_deref(), Some("商店主線"));
    // 舊名字登記在別的代號底下，照名字也認得；標題空白的不印照抄會被擋的 `--old P800=`。
    s.line(&json!({"id": "P800", "kind": "plan", "state": "active", "stream": "x", "title": "chore: 舊名主線"}));
    s.line(&json!({"id": "T912", "kind": "topic", "state": "idea", "parent": "P800", "title": "plan(x): 舊名底下的"}));
    s.line(&json!({"id": "P700", "kind": "plan", "state": "active", "stream": "x", "title": ""}));
    s.line(&json!({"id": "T913", "kind": "topic", "state": "idea", "parent": "P700", "title": "plan(x): 空白底下的"}));
    s.line(&json!({"id": "T914", "kind": "topic", "state": "idea", "parent": "P700", "repo": "api", "title": "plan(x): 空白底下有專案的"}));
    let o = s.board("show", &[]);
    let old =
        "foreman mainline set <主線> --old 'P700=<替它取的名字>' --db <場地>/f.db 併進現有的一條";
    let blank = format!("  T913  舊看板主線 P700 的標題空白：先 {old}，再跑一次");
    assert!(o.out.contains(&blank), "{}", o.out);
    let with = format!(
        "  T914  舊看板主線 P700 的標題空白：先 {old}；或 foreman mainline set <主線> --project api --db <場地>/f.db，再跑一次"
    );
    assert!(o.out.contains(&with), "{}", o.out);
    set(&["新名主線", "--old", "P1=舊名主線"]);
    import();
    assert_eq!(s.live()["T912"].stream.as_deref(), Some("新名主線"));
    // 只有舊代號對得上（標題空白、名字也是隨便取的）：照代號掛。
    set(&["工具線", "--old", "P700=隨便取的"]);
    import();
    let live = s.live();
    assert_eq!(live["T913"].stream.as_deref(), Some("工具線"));
    assert_eq!(live["T914"].stream.as_deref(), Some("工具線"));

    set(&["商店主線", "--old", "P900=商店主線"]);
    let o = s.board("show", &[]);
    assert!(
        o.out.contains("  P900  主線，登記成「商店主線」"),
        "{}",
        o.out
    );
    let live = s.live();
    let streams = ["T902", "C903", "M904"].map(|id| live[id].stream.as_deref());
    assert_eq!(streams, [Some("商店主線"), Some("工具線"), Some("工具線")]);
    assert!(!live.contains_key("P905"));
}

/// 搬來的小修沒寫類型：照標題判，編號仍是原號。
#[test]
fn a_moved_docs_line_is_a_document_and_keeps_its_number() {
    let s = site("docs");
    let at = s.dir.join("t/small-fix.toml");
    let text = table("small-fix").replace("format = 9", "format = 16\nwork_type = \"fix\"");
    std::fs::write(&at, text).unwrap();
    let o = s.run(&["table", "publish", at.to_str().unwrap(), "--why", "試"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    s.line(&json!({"id": "C910", "kind": "code", "state": "planned", "trivial": true, "repo": "shop", "title": "docs(shop): 改說明"}));
    s.import();
    std::fs::write(s.board.join(".board.lock"), "").unwrap();
    s.with(|w| w.handle().number_jobs(Some(s.board.clone())).unwrap());
    let row = &s.live()["C910"];
    assert_eq!(row.work_type.as_deref(), Some("document"));
    assert_eq!(row.code.as_deref(), Some("C910"));
}

/// 看板上寫了 GitHub 工作單的：會開 PR 的才帶著號碼搬，合併後那張單自動關。
#[test]
fn an_issue_number_comes_along_only_when_there_will_be_a_pr() {
    let s = site("issue");
    let more = ["open-branch", "push-branch", "open-pr"]
        .map(|a| format!("[[step]]\nid = \"{a}\"\nkind = \"program\"\naction = \"{a}\"\n"));
    let opens = "action = \"open-workspace\"\n";
    let at = s.dir.join("t/code-change.toml");
    let text = table("code-change").replace(opens, &format!("{opens}{}", more.concat()));
    std::fs::write(&at, text).unwrap();
    let o = s.run(&["table", "publish", at.to_str().unwrap(), "--why", "會開 PR"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let w = Writer::open(&s.db, clock()).unwrap();
    let mut shop = Reader::open(&s.db)
        .unwrap()
        .project("shop")
        .unwrap()
        .unwrap();
    shop.remote = Some("https://github.com/o/shop.git".to_string());
    let local = Project {
        name: "local".to_string(),
        remote: None,
        ..shop.clone()
    };
    for p in [shop, local] {
        let name = p.name.clone();
        w.handle().set_project(p, By::Cli).unwrap();
        store_common::mark_checked(&s.db, &name);
    }
    drop(w);
    for mut l in lines() {
        let n = match l["id"].as_str().unwrap() {
            "C903" => 41,
            "M904" => 42,
            _ => continue,
        };
        l["issue"] = json!(n);
        s.line(&l);
    }
    s.line(&json!({"id": "C910", "kind": "code", "state": "planned", "repo": "shop", "issue": 0, "title": "feat(web): 頁尾"}));
    // 只用本機的專案不會有 PR；沒寫專案的不知道是誰的單。
    s.line(&json!({"id": "C911", "kind": "code", "state": "planned", "repo": "local", "issue": 43, "title": "feat(web): 側欄"}));
    s.line(&json!({"id": "C912", "kind": "code", "state": "planned", "issue": 44, "title": "feat(web): 頁首"}));
    // 標題寫了會關別張單的字：自己那張（寫專案全名也算）照關，別張的插「工作單」；沒有 PR 的不動。
    let closing = "Fix o/shop#45、closes #99 的說明";
    for (id, repo) in [("C913", "shop"), ("C914", "local")] {
        s.line(&json!({"id": id, "kind": "code", "state": "planned", "repo": repo, "issue": 45, "title": closing}));
    }
    let show = s.run(&[
        "board",
        "show",
        s.board.to_str().unwrap(),
        "--no-repo",
        "shop",
    ]);
    let code = code_in(&show.out);
    let o = s.run(&[
        "board",
        "import",
        s.board.to_str().unwrap(),
        "--no-repo",
        "shop",
        "--code",
        &code,
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let all = s.live();
    let got = ["C903", "M904", "C910", "C911", "C912"].map(|id| all[id].issue);
    assert_eq!(got, [Some(41), None, None, None, None]);
    let titles = ["C913", "C914"].map(|id| all[id].title.as_str());
    assert_eq!(titles, ["Fix o/shop#45、closes 工作單 #99 的說明", closing]);
}

#[test]
fn nothing_is_written_without_the_right_code() {
    let s = site("code");
    let code = s.code();
    let db = dump(&s.db);
    let o = s.board("import", &[]);
    assert_eq!(o.code, Some(1));
    assert!(
        o.out
            .ends_with("沒有搬：先看過上面這張表，再帶它的碼下一次。\n"),
        "{}",
        o.out
    );
    assert_eq!(code_in(&o.out), code);
    assert_eq!(s.board("import", &["--code", "00000000"]).code, Some(1));
    // 看過之後看板變了。
    let mut l = lines()[1].clone();
    l["title"] = json!("plan(shop): 改了標題");
    s.line(&l);
    let o = s.board("import", &["--code", &code]);
    assert_eq!(o.code, Some(1));
    assert!(
        o.out.contains("對不上") && o.out.contains("改了標題"),
        "{}",
        o.out
    );
    assert_ne!(code_in(&o.out), code);
    assert_eq!(dump(&s.db), db);
}

#[test]
fn again_opens_nothing_new_and_a_half_done_import_is_finished() {
    // 斷在三個地方：剛開好第一件還沒移、搬好第一件、搬到剩最後一件。
    for (at, name) in [(0, "h0"), (1, "h1"), (3, "h3")] {
        let s = site(name);
        let code = s.code();
        let full = site(&format!("{name}-full"));
        full.import();
        let mut want = full.rows();
        want.sort_by_key(|r| r.id);
        half(&s, &want[..=at], at != 1);
        let o = s.board("import", &["--code", &code]);
        assert_eq!(o.code, Some(0), "{name}：{}{}", o.out, o.err);
        assert!(o.out.starts_with(MOVED), "印的是整份：{}", o.out);
        let got = s.rows();
        assert_eq!(got.len(), 4, "{name}");
        for (a, b) in got.iter().zip(&want) {
            assert_eq!(
                (a.id, &a.moved_from, a.place, a.started, &a.waits),
                (b.id, &b.moved_from, b.place, b.started, &b.waits),
                "{name}"
            );
        }
        // 再下一次：什麼都不寫，照樣印整份。
        let db = dump(&s.db);
        let o = s.board("import", &["--code", &code]);
        assert_eq!(
            (o.code, o.out),
            (Some(0), format!("沒有新的要搬：4 件之前搬過了\n{MOVED}"))
        );
        assert_eq!(dump(&s.db), db);
        let show = s.board("show", &[]).out;
        assert!(show.starts_with("沒有要搬的\n不搬 4 件：\n"), "{show}");
        assert!(
            show.ends_with(&format!("之前搬過 4 件：\n{MOVED}")),
            "{show}"
        );
    }
}

/// 照 `rows` 擺出搬到一半的樣子：前面的搬好，`last_is_half` 時最後一件只開好、還沒移到該放的地方。
fn half(s: &Site, rows: &[JobRow], last_is_half: bool) {
    for (i, r) in rows.iter().enumerate() {
        let table = match r.moved_from.as_deref() {
            Some("T902") => "topic",
            Some("C903") => "code-change",
            _ => "report",
        };
        let reader = Reader::open(&s.db).unwrap();
        let snapshot = reader.published(table, false).unwrap().unwrap().0;
        drop(reader);
        // 說明裡的路徑換成這個場地的（擺樣子用的那份在 `<名字>-full`）。
        let about = r.about.clone().unwrap().replace("-full", "");
        let new = NewJob {
            project: r.project.clone(),
            title: r.title.clone(),
            snapshot,
            given: r.job.facts.clone(),
            after: r.waits.clone(),
            not_before: r.not_before,
            moved_from: r.moved_from.as_deref().and_then(Words::new),
            opening: if r.not_before.is_some() {
                Opening::StartNow
            } else {
                Opening::Undecided
            },
            stream: r.stream.as_deref().and_then(Words::new),
            by: By::Cli,
            brief: Brief {
                purpose: None,
                about: Words::new(&about),
                risk_why: r.risk_why.as_deref().and_then(Words::new),
                issue: None,
                know: None,
                depth: None,
                work_type: r.work_type.clone(),
                came_from: None,
                sub: None,
                due: None,
            },
        };
        let job = s.with(|w| w.handle().open_job(new).unwrap());
        let shelf = match r.place {
            Place::ThisWeek => Shelf::ThisWeek,
            Place::Later => Shelf::Later,
            _ => Shelf::Paused,
        };
        let last = i + 1 == rows.len();
        if r.not_before.is_none() && !(last && last_is_half) {
            s.press(job, Move::To(shelf), Actor::Cli { seen: 1 });
        }
    }
}

#[test]
fn undo_takes_back_only_what_nobody_touched() {
    let s = site("undo");
    let before = files(&s.board);
    // 自己用 job new 開的：同一個舊代號，不是這支程式搬的。
    let topic = s.dir.join("t/topic.toml");
    let mine = [
        "job",
        "new",
        topic.to_str().unwrap(),
        "--project",
        "x",
        "--title",
        "自己開的",
        "--moved-from",
        "T950",
    ];
    assert_eq!(s.run(&mine).code, Some(0));
    s.line(
        &json!({"id": "T950", "kind": "topic", "state": "idea", "title": "plan(x): 自己開過的"}),
    );
    s.line(&json!({"id": "T951", "kind": "topic", "state": "idea", "title": "plan(x): 改標題"}));
    s.line(&json!({"id": "T952", "kind": "topic", "state": "idea", "title": "plan(x): 留過話"}));
    s.line(
        &json!({"id": "T953", "kind": "topic", "state": "active", "title": "plan(x): 按過開始"}),
    );
    let show = s.board("show", &[]).out;
    assert!(show.contains("T950  你自己開過了：工作 1"), "{show}");
    s.import();
    let all = s.live();
    let id = |old: &str| all[old].id;
    assert_eq!(all["T950"].place, Place::Undecided, "自己開的不替他移");
    s.with(|w| {
        let edit = Edit::Title(Words::new("換了").unwrap());
        let actor = Actor::Web { seen: 2 };
        let job = id("T951");
        w.handle().edit_job(EditAct::new(job, edit, actor)).unwrap();
        let say = MarkAct::Say {
            job: id("T952"),
            text: "先等等".to_string(),
            now: 1,
        };
        w.handle().mark(say).unwrap();
    });
    s.press(id("T953"), Move::Start, Actor::Cli { seen: 2 });
    // C903 動過、又在等會被退掉的 T902。
    s.press(id("C903"), Move::To(Shelf::Paused), Actor::Web { seen: 2 });

    // 沒帶碼、碼不對：只印。
    let db = dump(&s.db);
    let seen = s.run(&["board", "undo"]);
    assert_eq!(seen.code, Some(1));
    let expect = format!(
        "會退 3 件：工作 {}、{}、{}\n不退 4 件：\n  工作 {}（搬進來之後動過）\n",
        id("T902"),
        id("M904"),
        id("P905"),
        id("C903")
    );
    assert!(seen.out.starts_with(&expect), "{}", seen.out);
    let left = format!(
        "工作 {} 在等工作 {}：退掉後它會停下問你\n",
        id("C903"),
        id("T902")
    );
    assert!(seen.out.contains(&left), "{}", seen.out);
    let code = code_in(&seen.out);
    assert_eq!(
        s.run(&["board", "undo", "--code", "00000000"]).code,
        Some(1)
    );
    // 編輯器裡的 AI 看得到、退不了；工作裡的 AI 兩個都不收。
    assert_eq!(s.run_as(&["board", "undo"], "editor").out, seen.out);
    for (args, who) in [
        (vec!["board", "undo", "--code", &code], "editor"),
        (vec!["board", "undo", "--code", &code], "job"),
        (vec!["board", "undo"], "job"),
    ] {
        let o = s.run_as(&args, who);
        assert_eq!((o.code, o.out.as_str()), (Some(2), ""), "{who} {args:?}");
        assert!(o.err.starts_with("不收："), "{}", o.err);
    }
    assert_eq!(dump(&s.db), db);

    let o = s.run(&["board", "undo", "--code", &code]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let left: Vec<String> = s.live().into_keys().collect();
    assert_eq!(left, ["C903", "T950", "T951", "T952", "T953"]);
    let reason = |r: &JobRow| r.dropped_reason.clone();
    let gone: Vec<_> = s.rows().iter().filter_map(reason).collect();
    assert_eq!(gone, ["整批退回舊看板"; 3]);
    assert!(files(&s.board) == before_plus(&s, before), "看板被動過");

    // 退掉的再搬會重新開；印的整份裡沒有退掉的那幾件。
    let o = s.import();
    let again = s.live();
    assert_eq!(again.len(), 8);
    assert!(again["T902"].id > id("P905"));
    assert!(
        !o.out.contains(&format!("工作 {}\n", id("T902"))),
        "{}",
        o.out
    );
    assert!(
        o.out.contains(&format!("T951 → 工作 {}\n", id("T951"))),
        "{}",
        o.out
    );
    assert!(!o.out.contains("T950"), "自己開的不在對照裡：{}", o.out);
}

/// 測試自己後來加的那幾條，用現在的樣子補進「之前」。
fn before_plus(
    s: &Site,
    mut before: BTreeMap<PathBuf, (Vec<u8>, SystemTime)>,
) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    for (at, now) in files(&s.board) {
        if at.to_str().unwrap().contains("/T95") {
            before.insert(at, now);
        }
    }
    before
}

/// 開好、還沒移到該放的地方就斷掉，使用者自己在網頁移走：版本號剛好跟搬完的一樣，也算動過。
#[test]
fn a_half_moved_job_the_user_placed_is_not_taken_back() {
    let s = site("placed");
    let full = site("placed-full");
    full.import();
    let want = full.rows();
    half(&s, &want[..1], true);
    s.press(1, Move::To(Shelf::Later), Actor::Web { seen: 1 });
    let o = s.run(&["board", "undo"]);
    assert_eq!(
        (o.code, o.out.as_str()),
        (
            Some(0),
            "沒有可以退的\n不退 1 件：\n  工作 1（搬進來之後動過）\n"
        )
    );
    // 只開好、沒人碰的那種退得掉。
    let s = site("half");
    half(&s, &want[..1], true);
    let o = s.undo();
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(s.rows()[0].place, Place::Dropped);
}

/// 使用者自己放棄的（原因不是整批退掉）算搬過：再搬不會又開出來。
#[test]
fn a_job_the_user_dropped_is_not_opened_again() {
    let s = site("dropped");
    let code = s.code();
    s.import();
    let reason = Words::new("不要了").unwrap();
    s.press(4, Move::Drop { reason }, Actor::Cli { seen: 2 });
    let o = s.board("import", &["--code", &code]);
    assert!(
        o.out.starts_with("沒有新的要搬：4 件之前搬過了\n"),
        "{}",
        o.out
    );
    assert_eq!(s.rows().len(), 4);
    // 也不會再退它一次。
    assert!(s.undo().out.starts_with("退掉了 3 件：工作 1、2、3。"));
}

#[test]
fn a_broken_line_a_kept_line_and_a_bad_folder() {
    let s = site("odd");
    std::fs::write(s.board.join("T902/item.json"), "{\"id\": \"T9").unwrap();
    std::fs::create_dir_all(s.board.join("T960")).unwrap();
    std::fs::write(s.board.join("T960/item.json"), "{\"id\": \"T961\"}").unwrap();
    let o = s.board("show", &["--keep", "P905"]);
    assert_eq!(o.code, Some(0), "{}", o.err);
    assert!(o.out.contains("會搬 2 件："), "{}", o.out);
    assert!(o.out.contains("  T902  item.json 讀不懂："), "{}", o.out);
    assert!(
        o.out
            .contains("  T960  item.json 裡的代號跟資料夾名字不一樣"),
        "{}",
        o.out
    );
    assert!(o.out.contains("  P905  你點名留下"), "{}", o.out);
    // 照抄的那行帶著點名的，碼也不同。
    assert!(o.out.contains("--keep P905 --code"), "{}", o.out);
    assert_ne!(code_in(&o.out), s.code());
    let code = code_in(&o.out);
    let done = s.board("import", &["--keep", "P905", "--code", &code]);
    assert_eq!(done.code, Some(0), "{}{}", done.out, done.err);
    let moved: Vec<String> = s.live().into_keys().collect();
    assert_eq!(moved, ["C903", "M904"]);

    for (args, say) in [
        (vec!["--keep", "T999"], "看板上沒有 T999"),
        (vec!["--keep", "C903"], "C903 已經搬過了"),
        (vec!["--keep"], "--keep 後面要接一個值"),
        (vec!["--code", "x"], "board show 不收 --code"),
    ] {
        let o = s.board("show", &args);
        assert_eq!((o.code, o.out.as_str()), (Some(2), ""), "{args:?}");
        assert!(o.err.contains(say), "{}", o.err);
    }
    let old = s.board.to_str().unwrap();
    let o = s.run(&["board", "show", old]);
    assert!(
        o.code == Some(2) && o.err.contains("--no-repo"),
        "{}",
        o.err
    );
    let empty = s.board.join("archive");
    let o = s.run(&["board", "show", empty.to_str().unwrap()]);
    assert!(
        o.code == Some(2) && o.err.contains("沒有任何一條線"),
        "{}",
        o.err
    );
}

/// 誰能搬：編輯器裡的 AI 可以，工作裡的 AI 連資料檔都不建。
#[test]
fn an_ai_inside_a_job_cannot_import() {
    let s = site("who");
    let code = s.code();
    let old = s.board.to_str().unwrap();
    let args = [
        "board",
        "import",
        old,
        "--no-repo",
        "不分專案",
        "--code",
        &code,
    ];
    let db = dump(&s.db);
    let o = s.run_as(&args, "job");
    assert_eq!((o.code, o.out.as_str()), (Some(2), ""));
    assert!(o.err.starts_with("不收："), "{}", o.err);
    assert_eq!(dump(&s.db), db);
    assert_eq!(s.run_as(&args, "editor").code, Some(0));
    assert_eq!(s.rows().len(), 4);
}

/// 兩支同時搬：後面那支不做。控制程式開著時沒有這道鎖，每條會各開一件。
#[test]
fn two_imports_at_once_do_not_open_everything_twice() {
    let s = site("two");
    let (code, db) = (s.code(), dump(&s.db));
    let lock = std::fs::File::create(s.dir.join("f.db.board-lock")).unwrap();
    lock.lock().unwrap();
    let o = s.board("import", &["--code", &code]);
    assert_eq!((o.code, o.out.as_str()), (Some(3), ""), "{}", o.err);
    assert!(o.err.contains("正在跑"), "{}", o.err);
    assert_eq!(dump(&s.db), db);
    // 只關檔不夠：別條測試剛起的子程序可能還拿著同一把鎖，兩支就都說「正在跑」。
    lock.unlock().unwrap();
    drop(lock);
    let _daemon = s.daemon();
    let old = s.board.to_str().unwrap();
    let args = [
        "board",
        "import",
        old,
        "--no-repo",
        "不分專案",
        "--code",
        &code,
    ];
    let both: Vec<Child> = (0..2)
        .map(|_| s.command(&args, "person").spawn().unwrap())
        .collect();
    let mut said = String::new();
    for c in both {
        let o = c.wait_with_output().unwrap();
        let (code, err) = (o.status.code(), String::from_utf8_lossy(&o.stderr));
        said += &format!("結束碼 {code:?}：{err}\n");
        assert!(matches!(code, Some(0 | 3)), "{said}");
    }
    assert_eq!(s.rows().len(), 4, "{said}");
}

/// 中途有一件寫不進去：停下、說停在哪、印已經搬的；好了再下同一句會補完。
#[test]
fn an_error_in_the_middle_stops_and_says_where() {
    let s = site("stop");
    let code = s.code();
    let sql = |text: &str| {
        let conn = rusqlite::Connection::open(&s.db).unwrap();
        conn.execute_batch(text).unwrap();
    };
    sql(
        "CREATE TRIGGER t_stop BEFORE INSERT ON jobs WHEN NEW.moved_from = 'M904' BEGIN SELECT RAISE(ABORT, 'x'); END",
    );
    let o = s.board("import", &["--code", &code]);
    assert_eq!(o.code, Some(2), "{}{}", o.out, o.err);
    assert!(o.err.starts_with("出錯："), "{}", o.err);
    let said = "停在 M904（measure(web): 改版一個月後重量速度），這次搬好 2 件。再下一次會接著搬：";
    assert!(o.out.starts_with(said), "{}", o.out);
    assert!(
        o.out.ends_with("T902 → 工作 1\nC903 → 工作 2\n"),
        "{}",
        o.out
    );
    sql("DROP TRIGGER t_stop");
    assert_eq!(s.board("import", &["--code", &code]).code, Some(0));
    assert_eq!(s.live().len(), 4);
}

/// 用指令改的（不是網頁按的）也算動過：只靠版本號認得出來。有日期的那種搬完是第 1 版。
#[test]
fn a_change_from_the_command_line_counts_as_touched() {
    let s = site("cli");
    s.import();
    for (job, seen) in [(1, 2), (3, 1)] {
        let edit = Edit::Title(Words::new("換了").unwrap());
        let actor = Actor::Cli { seen };
        s.with(|w| w.handle().edit_job(EditAct::new(job, edit, actor)).unwrap());
    }
    // 使用者自己開的在等會被退掉的那件，也要說。
    let topic = s.dir.join("t/topic.toml");
    let mine = [
        "job",
        "new",
        topic.to_str().unwrap(),
        "--project",
        "x",
        "--title",
        "自己開的",
        "--after",
        "4",
    ];
    assert_eq!(s.run(&mine).code, Some(0));
    let o = s.run(&["board", "undo"]).out;
    assert!(o.starts_with("會退 2 件：工作 2、4\n不退 2 件：\n  工作 1（搬進來之後動過）\n  工作 3（搬進來之後動過）\n工作 5 在等工作 4："), "{o}");
}

#[test]
fn a_folder_that_cannot_be_entered_is_listed_and_an_empty_keep_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let s = site("closed");
    let mode = |m| std::fs::set_permissions(s.board.join("T902"), PermissionsExt::from_mode(m));
    mode(0o000).unwrap();
    let o = s.board("show", &[]);
    mode(0o755).unwrap();
    assert!(o.out.contains("  T902  item.json 讀不到："), "{}", o.out);
    let o = s.board("show", &["--keep", ","]);
    assert_eq!(o.code, Some(2), "{}", o.out);
    assert!(o.err.contains("--keep 後面要接一個值"), "{}", o.err);
}

/// 搬來的那件換說明（`job edit`）：開頭那句拿掉的不收；留著的換得了，再搬一次不會多一件，整批退掉時算動過、留下。
#[test]
fn a_moved_job_can_be_rewritten_and_is_still_known() {
    let s = site("rewritten");
    let code = s.code();
    s.import();
    let file = s.dir.join("about.md");
    let edit = |body: &str| {
        std::fs::write(&file, body).unwrap();
        let about = file.to_str().unwrap();
        let why = ["--why", "他說的", "--seen", "2"];
        s.run(&[&["job", "edit", "4", "--about-file", about], &why[..]].concat())
    };
    let old = s.rows().pop().unwrap().about.unwrap();
    let before = dump(&s.db);
    let o = edit("只剩新的說明");
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(o.out.contains("說明的開頭要留著"), "{}", o.out);
    assert_eq!(dump(&s.db), before);
    let (head, _) = old.split_once('。').unwrap();
    let o = edit(&format!("{head}。新的說明"));
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let o = s.board("import", &["--code", &code]);
    assert!(
        o.out.starts_with("沒有新的要搬：4 件之前搬過了\n"),
        "{}",
        o.out
    );
    assert_eq!(s.rows().len(), 4);
    let o = s.undo();
    assert!(
        o.out.starts_with("退掉了 3 件：工作 1、2、3。"),
        "{}",
        o.out
    );
}
