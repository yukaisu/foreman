//! 網頁後端：送得出網頁檔、每個回應都帶安全標頭、只收本機、整包由這裡蓋上六欄、有寫入就通知、產出的檔怎麼給。
//! 配對與按鈕的門：從外面真的起 `foreman run`、取碼、配對、送按鈕的在 `web_pair.rs`；門裡平常走不到的那幾個條件
//! （鑰匙有效但按鈕關著、關按鈕後的舊碼、通知線被擠掉、網頁起不來時取碼）在這支，直接改資料檔或直接叫函式做出來。
//!
//! 資料來源大多用測試自己的（`Stage`）：整包的 `jobs` 只列工作編號與版本號、其他欄位照 `Live` 給的，產出的檔放暫存資料夾；
//! `real_data_reaches_the_page_word_for_word` 直接接 `Live`，從資料檔拿真的工作。
//! 保護不到：瀏覽器實際照不照標頭做、畫面對不對（`scripts/web-check.mjs` 用真瀏覽器看）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_common;
mod store_common;

use foreman::inbox::serve::Inbox;
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Actor, Changed, JobId, Ledger, LedgerAct, Millis, Move, Read, Shelf, StoreError,
};
use foreman::web::pair::Pairing;
use foreman::web::source::{Ask, FORMAT, FileKind, Live, Miss, Source};
use foreman::web::{self, Setup, Web};
use foreman::worker::gate::Gate;
use http_common::{Line, get, home, post, send};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use store_common::{NOW, clock, move_to, new_job, open_writer, started_walk_job, temp_dir};

fn live(gate: Gate) -> Live {
    Live { gate, places: None }
}

/// 測試的資料來源：整包列每件的編號與版本號；產出在 `dir`，副檔名決定種類。
struct Stage(PathBuf);

impl Source for Stage {
    fn home(&self, reader: &Reader, now: Millis) -> Result<Value, StoreError> {
        let mut all = live(Gate::new(true)).home(reader, now)?;
        all["jobs"] = reader
            .jobs()?
            .iter()
            .map(|j| match j {
                Read::Ok(r) => json!({"id": r.row.id, "version": r.row.version}),
                Read::Unreadable(u) => json!({"id": u.id}),
            })
            .collect();
        Ok(all)
    }
    fn panel(&self, _: &Reader, ask: Ask, _: Millis) -> Result<Value, Miss> {
        match ask {
            Ask::Job(404) => Err(Miss::NotFound("沒有這件".to_string())),
            Ask::Job(500) => Err(Miss::Server("壞了".to_string())),
            ask => Ok(json!({"format": FORMAT, "ok": true, "asked": format!("{ask:?}")})),
        }
    }
    fn output(&self, _: &Reader, _: JobId, name: &str) -> Result<(PathBuf, FileKind), Miss> {
        let kind = match name.rsplit_once('.').map_or("", |(_, e)| e) {
            "md" => FileKind::Text,
            "csv" => FileKind::Table,
            "png" => FileKind::Image,
            _ => FileKind::Other,
        };
        Ok((self.0.join(name), kind))
    }
    fn mockup_image(&self, _: &Reader, _: JobId, n: i64, name: &str) -> Result<PathBuf, Miss> {
        Ok(self.0.join(format!("{n}-{name}")))
    }
}

/// 暫存資料檔加跑著的網頁後端，給閉包用；用完照順序停。
fn with_web(name: &str, test: impl FnOnce(SocketAddr, &Writer, &Path)) {
    with_pairing(name, |at, writer, dir, _| test(at, writer, dir));
}

/// 同 `with_web`，另外給網頁後端用的那份配對，測試能自己取碼、關按鈕。
fn with_pairing(name: &str, test: impl FnOnce(SocketAddr, &Writer, &Path, &Pairing)) {
    let dir = temp_dir(name);
    let writer = open_writer(&dir);
    let (listener, at) = web::bind(0).unwrap();
    let pairing = Arc::new(Pairing::new(Ok(web::url(at))));
    let setup = Setup {
        db: dir.join("foreman.db"),
        source: Box::new(Stage(dir.clone())),
        pairing: Arc::clone(&pairing),
        clock: || NOW,
    };
    let running = Web::start(listener, &writer, setup).unwrap();
    test(at, &writer, &dir, &pairing);
    drop(running);
}

fn web_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web")
}

#[test]
fn every_kind_of_answer_carries_every_security_header() {
    with_web("web-headers", |at, _, _| {
        let want: BTreeMap<String, String> = serde_json::from_str(
            &std::fs::read_to_string(web_dir().join("security-headers.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(want.len(), 4, "標頭那份少了或多了：{want:?}");
        let json = [("Content-Type", "application/json")];
        let answers = [
            ("首頁", get(at, "/"), 200),
            ("找不到的檔", get(at, "/nope.js"), 404),
            ("整包", get(at, "/api/home"), 200),
            ("面板", get(at, "/api/panel?job=1"), 200),
            ("面板找不到", get(at, "/api/panel?job=404"), 404),
            ("面板出錯", get(at, "/api/panel?job=500"), 500),
            ("沒有的網址", get(at, "/api/nope"), 404),
            ("方法不對", send(at, "POST", "/api/home", &json, b"{}"), 405),
            ("網頁檔只收 GET", send(at, "PUT", "/", &json, b"{}"), 405),
            (
                "不是本機",
                send(at, "GET", "/", &[("Host", "evil.example")], b""),
                403,
            ),
            ("不是 JSON", send(at, "POST", "/api/pair", &[], b"x"), 400),
            (
                "配對",
                post(at, "/api/pair", None, &json!({"code": "1"})),
                200,
            ),
        ];
        for (what, res, code) in answers {
            assert_eq!(res.code, code, "{what}");
            for (k, v) in &want {
                assert_eq!(
                    res.header(&k.to_ascii_lowercase()),
                    Some(v.as_str()),
                    "{what} 的 {k}"
                );
            }
            // 這三個是開發用假後端才有的；真的送了，畫面會把真資料當假的疊。
            assert!(
                res.headers.iter().all(|(k, _)| !k.starts_with("x-fake")),
                "{what} 送了假後端的標頭"
            );
        }
    });
}

#[test]
fn only_local_host_names_and_json_posts_get_in() {
    with_web("web-gate", |at, _, _| {
        for (host, code) in [
            ("127.0.0.1:7341", 200),
            ("127.0.0.1", 200),
            ("localhost:9999", 200),
            ("LocalHost", 200),
            ("evil.example", 403),
            ("evil.example:7341", 403),
            ("127.0.0.1.evil.example", 403),
            ("localhost:evil.example", 403),
            ("", 403),
        ] {
            let res = send(at, "GET", "/api/home", &[("Host", host)], b"");
            assert_eq!(res.code, code, "主機名 {host:?}");
        }
        let two = [("Host", "127.0.0.1"), ("Host", "evil.example")];
        assert_ne!(send(at, "GET", "/api/home", &two, b"").code, 200);
        for (kind, code) in [
            ("application/json", 200),
            ("Application/JSON; charset=utf-8", 200),
            ("text/plain", 400),
            ("text/plain; application/json", 400),
            ("application/jsonx", 400),
            ("application/x-www-form-urlencoded", 400),
        ] {
            let res = send(at, "POST", "/api/pair", &[("Content-Type", kind)], b"{}");
            assert_eq!(res.code, code, "型別 {kind}");
        }
        for (what, body) in [
            ("不是 JSON", "{".to_string()),
            ("不是物件", "[]".to_string()),
            ("太大", json!({"code": "x".repeat(64 * 1024)}).to_string()),
        ] {
            let json = [("Content-Type", "application/json")];
            let res = send(at, "POST", "/api/pair", &json, body.as_bytes());
            assert_eq!(res.code, 400, "{what}");
            assert_eq!(res.json()["error"], "server", "{what}");
        }
    });
}

/// 別的網頁送的進不來：帶了來源就要剛好是這一頁自己的網址；沒帶的照收。擋在鑰匙、配對碼之前，什麼都不寫。
#[test]
fn posts_from_another_page_do_not_get_in() {
    with_pairing("web-origin", |at, writer, dir, pairing| {
        let code = pairing.issue(&writer.handle()).unwrap().code;
        let before = store_common::dump(&dir.join("foreman.db"));
        let body = json!({ "code": code }).to_string();
        let pair = |host: &str, origins: &[&str]| {
            let mut headers = vec![("Host", host), ("Content-Type", "application/json")];
            headers.extend(origins.iter().map(|o| ("Origin", *o)));
            send(at, "POST", "/api/pair", &headers, body.as_bytes())
        };
        let here = "127.0.0.1:7341";
        for origins in [
            &["http://evil.example"][..],
            &["http://127.0.0.1:9999"],
            &["http://127.0.0.1"],
            &["http://localhost:7341"],
            &["https://127.0.0.1:7341"],
            &["http://127.0.0.1:7341.evil.example"],
            &["null"],
            &[""],
            &["http://127.0.0.1:7341", "http://evil.example"],
            &["http://127.0.0.1:7341", "http://127.0.0.1:7341"],
        ] {
            assert_eq!(pair(here, origins).code, 403, "來源 {origins:?}");
        }
        assert_eq!(
            before,
            store_common::dump(&dir.join("foreman.db")),
            "被擋的什麼都不寫"
        );
        // 讀資料不看來源。
        let get = [("Host", here), ("Origin", "http://evil.example")];
        assert_eq!(send(at, "GET", "/api/home", &get, b"").code, 200);
        // 這一頁自己送的（大小寫不管、兩個主機名、轉送後的埠）與沒帶來源的都進得來。
        for (host, origins) in [
            (here, &["http://127.0.0.1:7341"][..]),
            ("localhost:18000", &["http://localhost:18000"]),
            ("LocalHost:7341", &["HTTP://localhost:7341"]),
            (here, &[]),
        ] {
            assert_eq!(pair(host, origins).code, 200, "{host} 來源 {origins:?}");
        }
    });
}

/// `web/` 底下每個該送的檔都拿得到、內容一樣；假資料、測試、格式說明、標頭設定拿不到。
#[test]
fn the_binary_serves_exactly_what_is_in_web() {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.push(p);
            }
        }
    }
    with_web("web-files", |at, _, _| {
        let root = web_dir();
        let mut all = Vec::new();
        walk(&root, &mut all);
        let mut served = 0;
        for file in &all {
            let rel = file.strip_prefix(&root).unwrap().to_str().unwrap();
            let hidden = ["fixtures/", "tests/", "format/", "security-headers.json"]
                .iter()
                .any(|h| rel.starts_with(h));
            let res = get(at, &format!("/{rel}"));
            assert_eq!(res.code, if hidden { 404 } else { 200 }, "{rel}");
            if !hidden {
                served += 1;
                assert_eq!(res.body, std::fs::read(file).unwrap(), "{rel} 的內容不一樣");
            }
        }
        assert!(served > 15, "只送了 {served} 個檔");
        assert_eq!(get(at, "/").body, get(at, "/work.html").body);
        assert_ne!(get(at, "/").body, get(at, "/index.html").body);
        assert_eq!(get(at, "/../Cargo.toml").code, 404);
        assert_eq!(get(at, "/%2e%2e/Cargo.toml").code, 404);
        let kind = |p: &str| get(at, p).header("content-type").unwrap().to_string();
        assert!(kind("/js/main.js").starts_with("text/javascript"));
        assert!(kind("/css/now.css").starts_with("text/css"));
        assert_eq!(kind("/assets/icons.svg"), "image/svg+xml");
    });
}

#[test]
fn the_format_number_is_the_one_in_the_format_doc() {
    let doc = std::fs::read_to_string(web_dir().join("format/README.md")).unwrap();
    let first = doc.lines().next().unwrap();
    assert!(
        first.contains(&format!("（版本 {FORMAT}）")),
        "程式送的是第 {FORMAT} 版，說明第一行寫：{first}"
    );
}

#[test]
fn the_package_gets_the_fields_only_the_server_knows() {
    with_web("web-home", |at, writer, dir| {
        let all = home(at, None);
        assert_eq!(all["paired"], false);
        assert_eq!(all["buttons_open"], false);
        assert_eq!(all["buttons_off_raw"], web::OFF_RAW);
        assert_eq!(all["at"], NOW);
        assert_eq!(all["web_version"].as_str().unwrap().len(), 12);
        assert!(all["boot"].as_str().unwrap().starts_with("b-"));
        // 測試的資料檔不在平常那個位置：〔引導討論〕複製的那句要指到它，不然新對話讀到的是平常那份。
        let exe = std::env::current_exe().unwrap();
        let db = dir.join("foreman.db");
        assert_eq!(all["discuss"], json!({"exe": exe, "db": db}));
        assert_eq!(home(at, None)["boot"], all["boot"], "同一次起來編號要一樣");
        writer.handle().web_open().unwrap();
        let all = home(at, None);
        assert_eq!(all["buttons_open"], true);
        assert_eq!(all["buttons_off_raw"], Value::Null);
    });
}

/// 〔引導討論〕那句要的位置：平常那個資料檔不寫，別的給完整路徑；換版後舊程式還在跑，指到現在那一份。
#[test]
fn the_sentence_to_copy_points_at_this_program_and_this_data_file() {
    let here = std::env::current_dir().unwrap();
    let db = |db: &Path, usual: Option<&Path>| web::discuss(db, usual)["db"].clone();
    let usual = here.join("a/foreman.db");
    assert_eq!(db(&usual, Some(&usual)), Value::Null);
    assert_eq!(db(Path::new("a/foreman.db"), Some(&usual)), Value::Null);
    assert_eq!(
        db(Path::new("b.db"), Some(&usual)),
        json!(here.join("b.db"))
    );
    assert_eq!(db(&usual, None), json!(usual));
    let now = foreman::cmd_job::discuss::in_place;
    assert_eq!(now("/opt/foreman (deleted)"), "/opt/foreman");
    assert_eq!(now("/opt/foreman"), "/opt/foreman");
}

/// 接真的資料（`Live`）：資料檔裡標題、計畫全文帶 `<script>`，整包與面板從網址拿回來都是原字，
/// 送的是 JSON、不是網頁。畫面照字顯示、不變成程式，由 `scripts/web-check.mjs` 的 `from-store` 情境在真瀏覽器看。
#[test]
fn real_data_reaches_the_page_word_for_word() {
    let raw = "<script>alert(1)</script>";
    let title = format!("書名是 {raw}");
    let plan = format!("# 計畫\n\n測試資料裡有一筆書名是 {raw}，要照原字顯示。\n");
    let dir = temp_dir("web-live");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let id = writer.handle().open_job(new_job(&title)).unwrap();
    drop(writer);
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute(
            "INSERT INTO texts (job_id, run, kind, step, entry, body, sha, at, words) \
             VALUES (?1, 1, 'plan', 'plan', 1, ?2, ?3, ?4, 'passed')",
            rusqlite::params![id, plan, "0".repeat(64), NOW],
        )
        .unwrap();
    let writer = open_writer(&dir);
    let (listener, at) = web::bind(0).unwrap();
    let setup = Setup {
        db,
        source: Box::new(live(Gate::new(true))),
        pairing: Arc::new(Pairing::new(Ok(web::url(at)))),
        clock: || NOW,
    };
    let running = Web::start(listener, &writer, setup).unwrap();

    let all = home(at, None);
    let jobs = all["jobs"].as_array().unwrap();
    let job = jobs.iter().find(|j| j["id"] == id).unwrap();
    assert_eq!(job["title"], title);
    let res = get(at, &format!("/api/panel?job={id}"));
    assert_eq!(res.code, 200);
    assert!(
        res.header("content-type")
            .unwrap()
            .starts_with("application/json")
    );
    let panel = res.json();
    assert_eq!(panel["panel"]["plan"]["text"], plan);
    drop(running);
}

/// 資料檔整個讀不了：回 503，畫面照「連不上」；不是回一包空的讓人以為沒有工作。
#[test]
fn an_unreadable_data_file_is_503_not_an_empty_package() {
    with_web("web-503", |at, _, dir| {
        assert_eq!(get(at, "/api/home").code, 200);
        std::fs::rename(dir.join("foreman.db"), dir.join("gone")).unwrap();
        let res = get(at, "/api/home");
        assert_eq!(res.code, 503);
        assert_eq!(res.json()["error"], "server");
        std::fs::rename(dir.join("gone"), dir.join("foreman.db")).unwrap();
    });
}

/// 用指令核准一件：開著的通知線一秒內收到一則，再拿整包看得到新版本號。
#[test]
fn approving_from_the_terminal_reaches_the_open_page_within_a_second() {
    with_web("web-approve", |at, writer, dir| {
        let db = dir.join("foreman.db");
        let pairing = Arc::new(Pairing::new(Err("測試".to_string())));
        let _inbox = Inbox::open(&db, writer, pairing, Gate::new(true)).unwrap();
        let h = writer.handle();
        let job = h.open_job(started_walk_job("等你核准", true)).unwrap();
        store_common::send(
            &h,
            job,
            store_common::passed(1, Some(vec![store_common::child("子")])),
            Actor::Program,
        )
        .unwrap();
        let before = home(at, None)["jobs"][0]["version"].as_i64().unwrap();
        let mut line = Line::open(at);
        let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["job", "approve", &job.to_string(), "--seen"])
            .arg(before.to_string())
            .arg("--db")
            .arg(&db)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(
            line.changed(Duration::from_secs(1)).is_some(),
            "一秒內沒收到通知"
        );
        let after = home(at, None)["jobs"][0]["version"].as_i64().unwrap();
        assert!(after > before, "{before} → {after}");
    });
}

#[test]
fn close_writes_become_one_notice_and_every_open_line_gets_it() {
    with_web("web-merge", |at, writer, _| {
        let mut lines: Vec<Line> = (0..100).map(|_| Line::open(at)).collect();
        // 從第一次寫入之前量到最後一次寫完：少算的話，下面准的則數會太少。
        let began = std::time::Instant::now();
        for n in 1..=20 {
            writer
                .handle()
                .open_job(new_job(&format!("第 {n} 件")))
                .unwrap();
        }
        let took = began.elapsed();
        for (i, line) in lines.iter_mut().enumerate() {
            assert!(
                line.changed(Duration::from_secs(30)).is_some(),
                "第 {i} 條沒收到"
            );
        }
        // 每則至少隔 0.2 秒，所以最多這麼多則；不合併的話會有 20 則。電腦忙、寫得慢時多出幾則是對的。
        let most = 1 + took.as_millis() / 200;
        let mut got = 1;
        while lines[0].changed(Duration::from_millis(400)).is_some() {
            got += 1;
        }
        println!("{took:?} 內寫 20 次，出了 {got} 則，最多 {most} 則");
        assert!(
            got <= most,
            "{took:?} 內寫 20 次，出了 {got} 則，最多該 {most} 則"
        );
    });
}

/// 停的時候通知線由這一頭收掉，不讓停要等滿上限。
#[test]
fn stopping_closes_open_lines_right_away() {
    let mut held = None;
    let mut began = None;
    with_web("web-stop", |at, _, _| {
        held = Some(Line::open(at));
        began = Some(std::time::Instant::now());
    });
    assert!(began.unwrap().elapsed() < Duration::from_secs(1), "停太久");
    assert!(held.unwrap().closed());
}

/// 改到整包內容的寫入，每一種都要發通知；畫面看不到的記帳不發。
#[test]
fn every_write_that_changes_the_page_is_told() {
    let dir = temp_dir("web-told");
    let writer = open_writer(&dir);
    let h = writer.handle();
    let rx = h.subscribe().unwrap();
    let told = |what: &str, want: &[Changed]| {
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), want, "{what}");
    };
    let page = [Changed::Page];
    h.web_open().unwrap();
    told("開按鈕", &page);
    assert!(h.add_key("a".repeat(64)).unwrap());
    told("配對", &page);
    assert_eq!(h.web_off().unwrap(), 1);
    told("關按鈕", &page);
    // 按鈕關著時不能多一把有效的鑰匙，也就沒有東西要通知。
    assert!(!h.add_key("b".repeat(64)).unwrap());
    told("關著時配對", &[]);
    let reader = Reader::open(&dir.join("foreman.db")).unwrap();
    assert!(!reader.key_valid(&"a".repeat(64)).unwrap());
    assert!(!reader.key_valid(&"b".repeat(64)).unwrap());

    let id = h.open_job(new_job("新的")).unwrap();
    let job = |job, version| Changed::Job { job, version };
    told("開工作", &[job(id, 1)]);
    let done = move_to(&h, id, Move::To(Shelf::ThisWeek), Actor::Program).unwrap();
    told("改去處", &[job(id, done.version)]);

    let run = h.open_job(started_walk_job("在跑", true)).unwrap();
    let version = match reader.job(run).unwrap().unwrap() {
        Read::Ok(r) => r.row.version,
        Read::Unreadable(u) => panic!("{}", u.error),
    };
    rx.try_iter().for_each(drop);
    let book = |write| LedgerAct {
        job: run,
        run: 1,
        write,
    };
    let renew = || Ledger::Renew {
        lease_until: NOW + 120_000,
        last_output_at: Some(NOW),
        retry: None,
    };
    let lend = Ledger::Lend {
        worker: "w".to_string(),
        lease_until: NOW + 60_000,
        proc: None,
    };
    assert!(h.ledger(book(lend)).unwrap());
    told("AI 變成在", &[job(run, version)]);
    assert!(h.ledger(book(renew())).unwrap());
    told("只續期", &[]);
    let account = Ledger::Account {
        account: "甲".to_string(),
    };
    assert_eq!(
        h.ledger_many(vec![book(renew()), book(account), book(Ledger::Gone)])
            .unwrap(),
        [true, true, true]
    );
    told("一包裡有一筆變成不在", &[job(run, version)]);
}

#[test]
fn opening_and_closing_buttons_keeps_when_everything_was_seen() {
    let dir = temp_dir("web-seen-all");
    let writer = open_writer(&dir);
    let h: Handle = writer.handle();
    h.web_open().unwrap();
    let db = dir.join("foreman.db");
    drop(writer);
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute("UPDATE web_state SET seen_all_at = 42", [])
        .unwrap();
    let writer = Writer::open(&db, clock()).unwrap();
    let reader = Reader::open(&db).unwrap();
    for open in [false, true] {
        if open {
            writer.handle().web_open().unwrap();
        } else {
            writer.handle().web_off().unwrap();
        }
        let now = reader.web_state().unwrap();
        assert_eq!((now.buttons_open, now.seen_all_at), (open, Some(42)));
    }
}

#[test]
fn panels_take_the_first_thing_asked_and_say_what_is_missing() {
    with_web("web-panel", |at, _, _| {
        for (q, want) in [
            ("job=3", "Job(3)"),
            ("standup=2&revision=5", "Revision(5)"),
            ("report=7", "Report(7)"),
            ("digest=2026-12-17", "Digest(\"2026-12-17\")"),
            ("standup=2&f=normal", "Standup(2)"),
        ] {
            let res = get(at, &format!("/api/panel?{q}"));
            assert_eq!(res.json()["asked"], want, "{q}");
        }
        for (q, code, error, raw) in [
            ("job=404", 404, "not_found", "沒有這件"),
            ("job=500", 500, "server", "壞了"),
            ("", 404, "not_found", "未指定"),
            ("job=abc", 404, "not_found", "未指定"),
        ] {
            let res = get(at, &format!("/api/panel?{q}"));
            let all = res.json();
            assert_eq!((res.code, &all["error"]), (code, &json!(error)), "{q}");
            assert!(all["raw"].as_str().unwrap().contains(raw), "{q}：{all}");
        }
    });
}

#[test]
fn output_files_are_cut_on_a_whole_character_and_images_come_as_bytes() {
    with_web("web-output", |at, _, dir| {
        let read = |name: &str| get(at, &format!("/api/file?job=1&name={name}"));
        // 204,800 剛好切在「字」（3 個位元組）中間的三種位置：都要退到完整的字之後。
        for pad in 0..3 {
            let body = format!("{}{}", "a".repeat(pad), "字".repeat(80_000));
            std::fs::write(dir.join("long.md"), &body).unwrap();
            let all = read("long.md").json();
            let text = all["text"].as_str().unwrap();
            assert_eq!((&all["kind"], &all["cut"]), (&json!("text"), &json!(true)));
            assert!(body.starts_with(text), "切壞了一個字（前面墊 {pad} 個）");
            assert!((204_798..=204_800).contains(&text.len()), "{}", text.len());
        }
        std::fs::write(dir.join("exact.csv"), "a".repeat(204_800)).unwrap();
        let all = read("exact.csv").json();
        assert_eq!(
            (all["text"].as_str().unwrap().len(), &all["cut"]),
            (204_800, &json!(false))
        );
        // 圖：先給網址（檔名要編碼），照那個網址拿得到原本的位元組。
        let name = "圖 &#1.png";
        std::fs::write(dir.join(name), b"\x89PNG\0\xff").unwrap();
        let all = read("%E5%9C%96%20%26%231.png").json();
        assert_eq!(all["kind"], "image");
        let url = all["url"].as_str().unwrap();
        assert!(url.starts_with("api/file?job=1&name="), "{url}");
        let res = get(at, &format!("/{url}"));
        assert_eq!(res.header("content-type"), Some("image/png"));
        assert_eq!(res.body, b"\x89PNG\0\xff");
        std::fs::write(dir.join("2-m.png"), b"mock").unwrap();
        let res = get(at, "/api/file?job=1&mockup=2&name=m.png&raw=1");
        assert_eq!(res.body, b"mock");
        for (q, code, raw) in [
            ("job=1&name=a.zip", 404, "不支援在網頁開啟"),
            ("job=1", 404, "未指定"),
            ("name=a.md", 404, "未指定"),
            ("job=1&name=gone.md", 500, "無法讀取"),
        ] {
            let res = get(at, &format!("/api/file?{q}"));
            assert_eq!(res.code, code, "{q}");
            assert!(res.json()["raw"].as_str().unwrap().contains(raw), "{q}");
        }
    });
}

/// 測試起控制程式都要自己挑埠：漏了會搶 7341，你開著的新首頁會接到測試的假資料。
/// 認法：參數列裡 `"run"` 的下一個要是 `--web-port`（字串清單與 `.arg("run")` 兩種寫法）。
/// 保護不到：參數從別處組出來的（`cli_run.rs` 照 README 跑的那支自己補上）。
#[test]
fn tests_never_take_the_real_port() {
    fn rs(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                rs(&p, out);
            } else if p.extension().is_some_and(|e| e == "rs") {
                out.push(p);
            }
        }
    }
    /// 這個檔裡漏帶的有幾處、總共幾處。
    fn count(text: &str) -> (usize, usize) {
        let tight: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let (mut bad, mut all) = (0, 0);
        for (i, _) in tight.match_indices("\"run\"") {
            let rest = &tight[i + 5..];
            let starts = rest.starts_with(",\"--") || rest.starts_with(").arg");
            all += usize::from(starts);
            let fine =
                rest.starts_with(",\"--web-port\"") || rest.starts_with(").args([\"--web-port\"");
            bad += usize::from(starts && !fine);
        }
        (bad, all)
    }
    let bare = ["[\"run\",", " \"--every\"]", ".arg(\"run\")", ".arg(\"x\")"].concat();
    assert_eq!(count(&bare), (2, 2), "抓不到漏帶的");
    let mut files = Vec::new();
    rs(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests"),
        &mut files,
    );
    let mut total = 0;
    for f in files {
        let (bad, all) = count(&std::fs::read_to_string(&f).unwrap());
        assert_eq!(
            bad,
            0,
            "{} 有 {bad} 處起控制程式沒帶 --web-port 0",
            f.display()
        );
        total += all;
    }
    assert!(total > 12, "只認出 {total} 處，認法可能壞了");
}

fn press(at: SocketAddr, key: Option<&str>) -> Value {
    let body = json!({"format": FORMAT, "button": "B14", "action": "plan_approve", "job": 1,
        "version": 1, "check": null, "input": null});
    post(at, "/api/press", key, &body).json()
}

/// 鑰匙有效但按鈕關著，送按鈕照樣不收。關按鈕時鑰匙一起作廢，所以這種狀態只有直接改資料檔做得出來；
/// 守的是「鑰匙有效」不等於「按鈕開著」，不靠關按鈕那邊沒寫錯。
#[test]
fn a_valid_key_still_cannot_press_while_buttons_are_off() {
    with_pairing("web-press-off", |at, writer, dir, pairing| {
        let code = pairing.issue(&writer.handle()).unwrap().code;
        let got = post(at, "/api/pair", None, &json!({"code": code})).json();
        let key = got["key"].as_str().unwrap().to_string();
        // 過了門：交給按鈕處理那一層（這個資料檔沒有工作 1）。
        assert_eq!(press(at, Some(&key))["raw"], "工作 1 不存在");
        rusqlite::Connection::open(dir.join("foreman.db"))
            .unwrap()
            .execute("UPDATE web_state SET buttons_open = 0", [])
            .unwrap();
        let got = press(at, Some(&key));
        assert_eq!(
            (&got["error"], &got["reason"]),
            (&json!("refused"), &json!("buttons_off")),
            "{got}"
        );
    });
}

/// 關掉按鈕時手上的碼一起作廢：之後別的路把按鈕打開，舊碼也配不了。
#[test]
fn turning_buttons_off_also_throws_away_the_code_in_hand() {
    with_pairing("web-off-code", |at, writer, _, pairing| {
        let h = writer.handle();
        let code = pairing.issue(&h).unwrap().code;
        pairing.off(&h).unwrap();
        h.web_open().unwrap();
        let got = post(at, "/api/pair", None, &json!({"code": code})).json();
        assert_eq!(got["error"], "code_used", "{got}");
    });
}

/// 開著的網頁來不及收、被擠掉幾則時，通知線照樣開著、算一則「有變了」；只有控制程式要停才收線。
#[test]
fn a_line_that_fell_behind_is_told_not_closed() {
    use foreman::web::events::{BroadcastStreamRecvError, Msg, keeps_open};
    assert!(keeps_open(&Err(BroadcastStreamRecvError::Lagged(3))));
    assert!(keeps_open(&Ok(Msg::Changed)));
    assert!(!keeps_open(&Ok(Msg::Stop)));
}

/// 埠綁到了、網頁後端卻起不來：之後取碼照實說，不給一個沒人回的網址。
#[test]
fn a_web_that_never_came_up_gives_no_code() {
    let dir = temp_dir("web-went-down");
    let writer = open_writer(&dir);
    let pairing = Pairing::new(Ok("http://127.0.0.1:1/".to_string()));
    pairing.went_down("起不了網頁後端的執行緒".to_string());
    match pairing.issue(&writer.handle()) {
        Err(StoreError::Inbox(why)) => assert!(why.contains("起不了網頁後端的執行緒"), "{why}"),
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("網頁沒起來還給了碼"),
    }
    let reader = Reader::open(&dir.join("foreman.db")).unwrap();
    assert!(
        !reader.web_state().unwrap().buttons_open,
        "沒給碼卻打開了按鈕"
    );
}

#[test]
fn healthz_says_ok_stalled_or_trouble_to_this_machine_only() {
    let dir = temp_dir("web-healthz");
    let writer = open_writer(&dir);
    let (listener, at) = web::bind(0).unwrap();
    let gate = Gate::new(true);
    let setup = Setup {
        db: dir.join("foreman.db"),
        source: Box::new(live(gate.clone())),
        pairing: Arc::new(Pairing::new(Ok(web::url(at)))),
        clock: || NOW,
    };
    let running = Web::start(listener, &writer, setup).unwrap();
    let said = || {
        let res = get(at, "/healthz");
        (res.code, String::from_utf8(res.body).unwrap())
    };
    gate.round_done(NOW - 1_000);
    assert_eq!(said(), (200, "ok".to_string()));
    gate.set_trouble(Some(("甲".to_string(), NOW - 200_000)));
    assert_eq!(said(), (503, "trouble".to_string()));
    gate.round_done(NOW - 733_000);
    assert_eq!(said(), (503, "stalled 733".to_string()), "兩個都有時寫停住");
    let other = send(at, "GET", "/healthz", &[("Host", "evil.example")], b"");
    assert_eq!(other.code, 403);
    drop(running);
}
