//! 新首頁的按鈕對真的控制程式按：起 `foreman run --ai fake`，用走流程小表（`fixtures/web-flow/`）開工作，
//! 從網頁後端送按鈕，看工作真的往下走。
//!
//! - 方向確認 → 示意圖（送意見重畫一版後，按舊版的〔確認完成〕回畫面過期）→ 核准計畫（〔退回重寫〕那句進了下一次的題目）
//!   → 等你按開始 → 合併（測試塞假 PR，〔退回修改〕回到寫程式、沒被取消）。同一份內容同時送兩次只寫一次。
//! - 兩件標低的對照：一件在方向確認頁勾〔計畫完成後由我檢視〕，計畫寫好停在核准；另一件跳過核准。
//! - 兩件標高的對照：一件在方向確認頁改成低，計畫審過就往下走；另一件照樣停在核准。沒配對的改不了；
//!   兩個分頁先後按不同的，後到的回畫面過期；同一份改低送兩次只寫一次。
//! - 沒寫退回到哪一步的關卡：〔修改方向〕畫成按不動，直接送也不會取消工作。
//! - 改版報告上 5 秒內選做法甲、乙、再選甲（經防連按那一層）：資料檔記的是甲。這支在測試裡起網頁後端
//!   （`Web::start`），改版工作由 `web_store` 直接寫到停在先看那關。
//!
//! 配對：`foreman web pair` 刻意不給 AI 取碼，這裡在測試自己開的暫存資料檔直接寫一把鑰匙、打開按鈕。
//! 保護不到：瀏覽器畫面（`scripts/web-check.mjs --foreman`）；真的 GitHub PR（第 7 條）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_common;
mod job_code;
mod store_common;
mod web_store;

use foreman::worker::message::read_order;
use foreman::worker::run::prompt_text;
use http_common::{home, post, post_and_hang_up};
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use store_common::{open_writer, temp_dir};

const BIN: &str = env!("CARGO_BIN_EXE_foreman");
/// 網頁送出帶的鑰匙（64 個十六進位字）。資料檔只存它的指紋。
const KEY: &str = "5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed";
/// 等工作走到下一步最多多久（假 AI 每格幾十毫秒，巡查每 100 毫秒一輪；機器忙時放寬）。
const WAIT: Duration = Duration::from_secs(60);

struct Site {
    dir: PathBuf,
    db: PathBuf,
    table: PathBuf,
    child: Child,
    at: SocketAddr,
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// 把走流程小表複製到 `to`，題目裡的 `{{DIR}}` 換成那個資料夾。
fn copy_flow(to: &Path) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/web-flow");
    std::fs::create_dir_all(to.join("prompts")).unwrap();
    for name in ["table.toml", "phone.png", "desktop.png"] {
        std::fs::copy(from.join(name), to.join(name)).unwrap();
    }
    for e in std::fs::read_dir(from.join("prompts")).unwrap() {
        let p = e.unwrap().path();
        let text = std::fs::read_to_string(&p).unwrap();
        let text = text.replace("{{DIR}}", to.to_str().unwrap());
        std::fs::write(to.join("prompts").join(p.file_name().unwrap()), text).unwrap();
    }
}

impl Site {
    fn up(name: &str) -> Site {
        let dir = temp_dir(name);
        std::fs::create_dir_all(dir.join("t")).unwrap();
        let table = dir.join("flow");
        copy_flow(&table);
        drop(open_writer(&dir));
        let db = dir.join("foreman.db");
        let sha: String = Sha256::digest(KEY.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let c = Connection::open(&db).unwrap();
        c.execute("INSERT INTO pair_keys (sha, at) VALUES (?1, 1)", [sha])
            .unwrap();
        c.execute("INSERT INTO web_state VALUES (1, 1, 1, NULL)", [])
            .unwrap();
        drop(c);
        let out = dir.join("run.out");
        let file = std::fs::File::create(&out).unwrap();
        let child = Command::new(BIN)
            .args([
                "run",
                "--web-port",
                "0",
                "--every",
                "100",
                "--ai",
                "fake",
                "--ledger",
            ])
            .arg(dir.join("ledger"))
            .arg("--tables")
            .arg(dir.join("t"))
            .arg("--db")
            .arg(&db)
            .stdout(file.try_clone().unwrap())
            .stderr(file)
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let mut site = Site {
            dir,
            db,
            table,
            child,
            at: "127.0.0.1:1".parse().unwrap(),
        };
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let said = std::fs::read_to_string(&out).unwrap();
            let url = said.lines().find_map(|l| {
                l.strip_prefix("網頁：http://")
                    .and_then(|l| l.strip_suffix('/'))
            });
            if let Some(url) = url.filter(|_| said.ends_with('\n')) {
                site.at = url.parse().unwrap();
                return site;
            }
            assert!(Instant::now() < until, "沒等到「網頁」那行：{said}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn said(&self) -> String {
        std::fs::read_to_string(self.dir.join("run.out")).unwrap()
    }

    /// 用指令開一件、直接開始；回編號。
    fn open(&self, title: &str, risk: &str) -> i64 {
        self.open_with(title, risk, &[])
    }

    /// 同 `open`，多帶幾個參數（例如 `--depth`）。
    fn open_with(&self, title: &str, risk: &str, more: &[&str]) -> i64 {
        let mut c = Command::new(BIN);
        c.args(["job", "new"])
            .arg(self.table.join("table.toml"))
            .args(["--project", "shop", "--title", title, "--now"])
            .args(["--given", &format!("risk={risk}")])
            .args(more)
            .args(["--risk-why", "只改購物車頁的排法，不動結帳與付款"])
            .arg("--db")
            .arg(&self.db);
        let out = c.output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(
            out.status.success(),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        job_code::opened(&text, &self.db)
    }

    fn job(&self, id: i64) -> Value {
        let h = home(self.at, Some(KEY));
        let jobs = h["jobs"].as_array().unwrap();
        jobs.iter().find(|j| j["id"] == id).unwrap().clone()
    }

    /// 等到這件符合 `ok`；回那時的樣子。
    fn wait(&self, id: i64, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + WAIT;
        loop {
            let job = self.job(id);
            if ok(&job) {
                return job;
            }
            // 失敗了就不會自己好：當場紅，不等到時間到。
            assert!(
                job["state"] != "failed",
                "工作 {id} 等{what}時失敗了：{job}\n控制程式印的：{}",
                self.said()
            );
            assert!(
                Instant::now() < until,
                "工作 {id} 等不到{what}：{job}\n控制程式印的：{}",
                self.said()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn wait_kind(&self, id: i64, kind: &str) -> Value {
        self.wait(id, &format!("停在 {kind}"), |j| j["you"]["kind"] == kind)
    }

    /// 照網頁現在畫的樣子送一顆：版本號、`check` 都抄整包裡的。
    fn press(&self, id: i64, button: &str, action: &str, input: Value) -> Value {
        let job = self.job(id);
        let check = job["buttons"][button]["check"].clone();
        self.send(&body(&job, button, action, check, input))
    }

    fn send(&self, body: &Value) -> Value {
        let r = post(self.at, "/api/press", Some(KEY), body);
        assert_eq!(r.code, 200, "{}", String::from_utf8_lossy(&r.body));
        r.json()
    }

    fn sql(&self) -> Connection {
        Connection::open(&self.db).unwrap()
    }

    /// 這件第 `run` 次執行交給 AI 的題目全文（讀派工單，照工人起 AI 時的組法組）；沒這一次是空的。
    fn prompt(&self, id: i64, run: u64) -> String {
        let dir = self
            .dir
            .join("foreman.db-runs")
            .join(format!("j{id}-r{run}"));
        match read_order(&dir) {
            Ok(Some(order)) => prompt_text(&order),
            _ => String::new(),
        }
    }
}

fn body(job: &Value, button: &str, action: &str, check: Value, input: Value) -> Value {
    json!({
        "format": 4, "button": button, "action": action, "job": job["id"], "version": job["version"],
        "check": check, "input": input,
    })
}

fn ok(reply: &Value, what: &str) {
    assert_eq!(reply["ok"], true, "{what}：{reply}");
}

/// 從方向確認按到計畫審過：回停在核准計畫、或跳過它停在等你按開始時的樣子。
fn past_plan(s: &Site, id: i64) -> Value {
    ok(&s.press(id, "B57", "direction_ok", Value::Null), "方向對");
    s.wait_kind(id, "mockup");
    ok(
        &s.press(id, "B17", "mockup_accept", Value::Null),
        "示意圖可以",
    );
    s.wait(id, "停下或往下", |j| {
        j["you"]["kind"] == "approve_plan" || j["approved_waiting_start"] == true
    })
}

/// 一件標高的從方向確認走到合併，每一步都從網頁送。
#[test]
fn a_job_walks_from_direction_to_merge_by_web_buttons() {
    let s = Site::up("web-press-http-walk");
    let id = s.open("購物車改排法", "high");
    let job = s.wait_kind(id, "confirm_direction");
    assert_eq!(job["buttons"]["B57"]["can"], true, "{job}");
    assert_eq!(
        job["buttons"]["B76"],
        json!({"can": true, "check": {"risk": "high"}}),
        "標高的也列，沒標是空框"
    );

    // 同一份內容同時送兩次：只寫一次，兩次回一樣。
    let b = body(
        &job,
        "B57",
        "direction_ok",
        job["buttons"]["B57"]["check"].clone(),
        Value::Null,
    );
    let replies: Vec<Value> = std::thread::scope(|sc| {
        let a = sc.spawn(|| s.send(&b));
        let c = sc.spawn(|| s.send(&b));
        vec![a.join().unwrap(), c.join().unwrap()]
    });
    ok(&replies[0], "方向對");
    assert_eq!(replies[0], replies[1], "同一次按兩下回一樣");
    let approves: i64 = s
        .sql()
        .query_row(
            "SELECT count(DISTINCT version) FROM history WHERE job_id = ?1 AND actor = 'web'",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(approves, 1, "同一次按兩下只寫一次");
    // 5 秒內同一件被寫過（AI 交了示意圖、版本號變新）：同一份內容再送要重新判斷，回畫面過期，不回上次的成功。
    s.wait_kind(id, "mockup");
    let again = s.send(&b);
    assert_eq!(again["error"], "stale", "工作往下走了再送同一份：{again}");

    // 示意圖：送意見 → AI 重畫第 2 版 → 照第 1 版按〔確認完成〕回畫面過期。
    let v1 = s.wait_kind(id, "mockup");
    let old = v1["buttons"]["B17"]["check"].clone();
    assert_eq!(old["mockup"].as_str().unwrap().split(':').next(), Some("1"));
    ok(
        &s.press(id, "B18", "mockup_comment", json!({"text": "字再大一點"})),
        "送意見",
    );
    let v2 = s.wait(id, "第 2 版示意圖", |j| {
        j["you"]["kind"] == "mockup" && j["buttons"]["B17"]["check"] != old
    });
    let stale = s.send(&body(&v2, "B17", "mockup_accept", old, Value::Null));
    assert_eq!(stale["error"], "stale", "照第 1 版按〔確認完成〕：{stale}");
    assert_eq!(s.job(id)["version"], v2["version"], "被擋的不能寫");
    ok(
        &s.press(id, "B17", "mockup_accept", Value::Null),
        "示意圖可以",
    );

    // 核准計畫：〔退回重寫〕帶一句，下一次寫計畫的題目接著那句。
    let plan = s.wait_kind(id, "approve_plan");
    assert_eq!(plan["buttons"]["B70"]["can"], true, "{plan}");
    let empty = s.press(id, "B70", "plan_return", json!({"reason": "  "}));
    assert_eq!(empty["reason"], "failed", "沒寫原因不送：{empty}");
    ok(
        &s.press(
            id,
            "B70",
            "plan_return",
            json!({"reason": "測試也要涵蓋空的購物車"}),
        ),
        "退回重寫",
    );
    let again = s.wait(id, "重寫完再停在核准", |j| {
        j["you"]["kind"] == "approve_plan" && j["version"] != plan["version"]
    });
    let runs: Vec<u64> = (1..40).filter(|r| !s.prompt(id, *r).is_empty()).collect();
    let back = runs
        .iter()
        .map(|r| s.prompt(id, *r))
        .find(|o| o.starts_with("寫計畫。") && o.contains("上次被退回的原因"))
        .unwrap_or_else(|| panic!("寫計畫的題目裡沒有退回的原因（看了第 {runs:?} 次）"));
    assert!(
        back.contains("上次被退回的原因：\n- 測試也要涵蓋空的購物車"),
        "{back}"
    );
    ok(&s.press(id, "B14", "plan_approve", Value::Null), "核准");
    assert_eq!(again["buttons"]["B14"]["can"], true);

    // 等你按開始 → 寫程式 → 合併。
    let start = s.wait(id, "等你按開始", |j| {
        j["approved_waiting_start"] == true
    });
    assert_eq!(start["buttons"]["B63"]["can"], true, "{start}");
    ok(&s.press(id, "B63", "job_start", Value::Null), "開始寫程式");
    let merge = s.wait_kind(id, "merge");
    assert!(merge["buttons"].get("B24").is_none() || merge["buttons"]["B24"]["can"] == false);
    assert_eq!(
        merge["buttons"]["B26"]["can"], false,
        "沒有 PR 不能退回去修"
    );
    s.sql()
        .execute(
            "INSERT INTO prs (job_id, number, url, head, state, updated_at) VALUES (?1, 7, 'https://github.com/example/shop/pull/7', 'c0ffee', 'mergeable', 1)",
            [id],
        )
        .unwrap();
    let with_pr = s.wait(id, "有 PR", |j| j["buttons"]["B26"]["can"] == true);
    assert_eq!(with_pr["buttons"]["B24"]["can"], true, "{with_pr}");
    ok(
        &s.press(
            id,
            "B26",
            "pr_return",
            json!({"reason": "空購物車時標題跑版"}),
        ),
        "退回去修",
    );
    let fixed = s.wait_kind(id, "merge");
    assert_ne!(fixed["version"], with_pr["version"]);
    let cancelled: i64 = s
        .sql()
        .query_row(
            "SELECT count(*) FROM jobs WHERE id = ?1 AND json_extract(state, '$.status.kind') = 'cancelled'",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cancelled, 0, "退回去修不能取消整件");
}

/// 兩件標低：勾了〔計畫完成後由我檢視〕的停在核准計畫，沒勾的跳過、停在等你按開始。
#[test]
fn raising_risk_at_the_direction_gate_makes_the_plan_stop() {
    let s = Site::up("web-press-http-risk");
    let raised = s.open("購物車改排法（勾了）", "low");
    let skipped = s.open("購物車改排法（沒勾）", "low");
    for id in [raised, skipped] {
        let job = s.wait_kind(id, "confirm_direction");
        assert_eq!(
            job["buttons"]["B76"],
            json!({"can": true, "check": {"risk": "low"}})
        );
    }
    ok(
        &s.press(raised, "B76", "risk_raise", json!({"on": true})),
        "勾",
    );
    let job = s.job(raised);
    assert_eq!(
        job["buttons"]["B76"]["check"],
        json!({"risk": "high", "off": "low"}),
        "勾了之後再按是取消勾"
    );
    let panel = http_common::get(s.at, &format!("/api/panel?job={raised}")).json();
    assert_eq!(panel["panel"]["risk"]["will_stop"], true, "{panel}");
    assert_eq!(panel["panel"]["risk"]["by_you"], true, "{panel}");
    let look = json!({"who": "you", "why": null, "review_why": null, "late": false, "off": "low", "by": null});
    assert_eq!(
        (&job["look"], &s.job(skipped)["look"]),
        (&look, &Value::Null)
    );
    let (stopped, went) = (past_plan(&s, raised), past_plan(&s, skipped));
    assert_eq!(
        stopped["you"]["kind"], "approve_plan",
        "勾了要停在核准計畫：{stopped}"
    );
    assert_eq!(
        went["approved_waiting_start"], true,
        "沒勾的跳過核准：{went}"
    );
}

/// 標「抓重點」的：卡上拿到 `label_pass`，〔確認方向〕帶 `plan_pass` 就照標籤勾上、計畫審過不停；沒帶照停。
/// 標「懂透」的硬送 `plan_pass`：整次不收，方向還停在那裡。
#[test]
fn a_light_label_passes_the_plan_only_when_the_card_sends_the_mark() {
    let s = Site::up("web-press-http-label");
    // 標籤只在審計畫的題目問過「要不要先給使用者看」時算數：這個站的題目改成問、假 AI 答「不用」。
    let review = s.table.join("prompts/review.md");
    let text = std::fs::read_to_string(&review).unwrap();
    let text = text
        .replacen("審計畫。", "審計畫，交 `look_first`。", 1)
        .replacen(
            r#""review_note":"#,
            r#""look_first":"不用","review_note":"#,
            1,
        );
    std::fs::write(&review, text).unwrap();
    let gist = ["--know", "full", "--depth", "gist"];
    let sent = s.open_with("購物車改排法（帶了）", "high", &gist);
    let unsent = s.open_with("購物車改排法（沒帶）", "high", &gist);
    let deep = s.open_with(
        "購物車改排法（懂透）",
        "high",
        &["--know", "full", "--depth", "deep"],
    );
    for id in [sent, unsent, deep] {
        s.wait_kind(id, "confirm_direction");
    }
    assert_eq!(s.job(sent)["label_pass"], "gist");
    assert_eq!(s.job(deep)["label_pass"], Value::Null);
    let forced = s.press(deep, "B57", "direction_ok", json!({"plan_pass": true}));
    assert_eq!(forced["ok"], false, "懂透硬送要退回：{forced}");
    assert_eq!(
        s.job(deep)["you"]["kind"],
        "confirm_direction",
        "硬送不能核准方向"
    );
    let pass = |id: i64, input: Value| {
        ok(&s.press(id, "B57", "direction_ok", input), "方向對");
        s.wait_kind(id, "mockup");
        ok(
            &s.press(id, "B17", "mockup_accept", Value::Null),
            "示意圖可以",
        );
        s.wait(id, "停下或往下", |j| {
            j["you"]["kind"] == "approve_plan" || j["approved_waiting_start"] == true
        })
    };
    let went = pass(sent, json!({"plan_pass": true}));
    assert_eq!(
        went["approved_waiting_start"], true,
        "帶了記號計畫審過不停：{went}"
    );
    assert_eq!(went["grants"]["plan"], true, "{went}");
    let stopped = pass(unsent, Value::Null);
    assert_eq!(
        stopped["you"]["kind"], "approve_plan",
        "沒帶照停：{stopped}"
    );
}

/// 先勾〔計畫完成後由我檢視〕再開〔做到好〕：計畫審過照樣停在核准計畫，卡上那顆還在；拿掉就當場往下走，停到合併才停。
/// 沒勾的同一件，開了〔做到好〕計畫審過就往下做。
#[test]
fn a_marked_plan_stops_even_going_all_the_way_until_you_untick_it() {
    let s = Site::up("web-press-http-look");
    let marked = s.open("購物車改排法（勾了）", "high");
    let plain = s.open("購物車改排法（沒勾）", "high");
    let on = json!({"on": true});
    for id in [marked, plain] {
        s.wait_kind(id, "confirm_direction");
        if id == marked {
            ok(&s.press(id, "B76", "risk_raise", on.clone()), "勾");
        }
        ok(&s.press(id, "B83", "job_through", on.clone()), "做到好");
        ok(&s.press(id, "B57", "direction_ok", Value::Null), "方向對");
    }
    let stops = |id: i64| s.wait(id, "停下", |j| !j["you"].is_null());
    assert_eq!(stops(plain)["you"]["kind"], "merge", "沒標的不停在計畫");
    let job = stops(marked);
    assert_eq!(job["you"]["kind"], "approve_plan", "{job}");
    assert_eq!(job["look"]["off"], "go", "{job}");
    assert!(
        job["buttons"].get("B15").is_none(),
        "勾了也沒用的不列：{job}"
    );
    let off = s.press(marked, "B76", "risk_raise", json!({"on": false}));
    ok(&off, "拿掉");
    let job = stops(marked);
    assert_eq!(
        (&job["you"]["kind"], &job["look"]),
        (&json!("merge"), &Value::Null)
    );
}

/// 兩件標高：在網頁改成低的，計畫審過就往下走、停在等你按開始；沒改的照樣停在核准計畫。
/// 沒配對的送不進去（拿掉 `web/mod.rs` 認鑰匙那道門會紅）。
#[test]
fn lowering_risk_at_the_direction_gate_skips_the_plan_stop() {
    let s = Site::up("web-press-http-lower");
    let lowered = s.open("結帳頁改排法（改低）", "high");
    let kept = s.open("結帳頁改排法（沒改）", "high");
    for id in [lowered, kept] {
        s.wait_kind(id, "confirm_direction");
    }
    let risk = || {
        let panel = http_common::get(s.at, &format!("/api/panel?job={lowered}")).json();
        panel["panel"]["risk"].clone()
    };
    let origin = |r: &Value| (r["value"].clone(), r["first"].clone(), r["by_you"].clone());
    assert_eq!(
        origin(&risk()),
        (json!("high"), json!("high"), json!(false))
    );

    // 沒帶鑰匙。
    let before = s.job(lowered);
    let check = before["buttons"]["B76"]["check"].clone();
    let lower = body(&before, "B76", "risk_raise", check, json!({"on": false}));
    let refused = post(s.at, "/api/press", None, &lower).json();
    assert_eq!(refused["error"], "not_paired", "{refused}");
    let after = s.job(lowered);
    assert_eq!(after["version"], before["version"]);
    assert_eq!(after["buttons"]["B76"]["check"], json!({"risk": "high"}));

    // 兩邊都送同一份改低：都回成功，只寫一次。
    ok(&s.send(&lower), "改低");
    ok(&s.send(&lower), "同一份再送");
    let v = before["version"].as_i64().unwrap();
    assert_eq!(s.job(lowered)["version"], v + 1, "只寫一次");
    let sets: i64 = s
        .sql()
        .query_row(
            "SELECT count(*) FROM history WHERE job_id = ?1 AND kind = 'risk_set' AND actor = 'web'",
            [lowered],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sets, 1);
    // 另一個分頁照改低之前的畫面按〔確認方向〕：過期，還停在同一關。
    let check = before["buttons"]["B57"]["check"].clone();
    let old = s.send(&body(&before, "B57", "direction_ok", check, Value::Null));
    assert_eq!(old["error"], "stale", "{old}");
    assert_eq!(s.job(lowered)["you"]["kind"], "confirm_direction");
    let now = risk();
    assert_eq!(origin(&now), (json!("low"), json!("high"), json!(true)));
    assert_eq!(now["will_stop"], false, "{now}");
    assert_eq!(now["why"], "只改購物車頁的排法，不動結帳與付款", "{now}");

    let (went, stopped) = (past_plan(&s, lowered), past_plan(&s, kept));
    assert_eq!(
        went["approved_waiting_start"], true,
        "改低的跳過核准：{went}"
    );
    assert_eq!(
        stopped["you"]["kind"], "approve_plan",
        "沒改的要停在核准計畫：{stopped}"
    );
}

/// 反過來：先按〔確認方向〕，照舊畫面送的改低回畫面過期，風險還是高。
#[test]
fn lowering_after_the_direction_was_accepted_is_stale() {
    let s = Site::up("web-press-http-lower-late");
    let id = s.open("結帳頁改排法", "high");
    let before = s.wait_kind(id, "confirm_direction");
    ok(&s.press(id, "B57", "direction_ok", Value::Null), "方向對");
    let check = before["buttons"]["B76"]["check"].clone();
    let late = s.send(&body(
        &before,
        "B76",
        "risk_raise",
        check,
        json!({"on": false}),
    ));
    assert_eq!(late["error"], "stale", "{late}");
    let job = s.wait_kind(id, "mockup");
    assert!(
        job["buttons"].get("B76").is_none(),
        "過了方向確認就不畫：{job}"
    );
    let risk: String = s
        .sql()
        .query_row(
            "SELECT json_extract(state, '$.facts.risk') FROM jobs WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(risk.contains("high"), "{risk}");
}

/// 〔做到好〕從網頁按：方向還是問一次，之後示意圖、計畫、〔開始實作〕都不停，走到合併；
/// 帶舊的版本號回畫面過期、不寫；〔停止〕之後那欄是空的，按鈕變回〔做到好〕。
#[test]
fn through_pressed_on_the_page_skips_the_gates_in_between() {
    let s = Site::up("web-press-http-through");
    let id = s.open("購物車改排法", "high");
    let job = s.wait_kind(id, "confirm_direction");
    assert_eq!(
        job["buttons"]["B83"],
        json!({"can": true, "ahead": ["confirm_direction", "mockup", "approve_plan"]})
    );
    let on = json!({"on": true});
    let mut old = body(&job, "B83", "job_through", Value::Null, on.clone());
    old["version"] = json!(job["version"].as_i64().unwrap() - 1);
    assert_eq!(s.send(&old)["error"], "stale");
    ok(&s.press(id, "B83", "job_through", on.clone()), "做到好");
    let job = s.job(id);
    assert_eq!(job["you"]["kind"], "confirm_direction", "方向照樣問");
    assert!(job["through"]["at"].is_i64() && job["through"]["stopped"].is_null());
    ok(
        &s.press(id, "B83", "job_through", json!({"on": false})),
        "停",
    );
    assert_eq!(s.job(id)["through"], Value::Null);
    ok(&s.press(id, "B83", "job_through", on), "再開");
    ok(&s.press(id, "B57", "direction_ok", Value::Null), "方向對");
    let job = s.wait(id, "停下", |j| {
        !j["you"].is_null() || j["approved_waiting_start"] == true
    });
    let kind = job["you"]["kind"].as_str();
    assert!(matches!(kind, Some("merge")), "方向之後只能停在合併：{job}");
    assert!(job["through"]["stopped"]["why"].is_string(), "{job}");
}

/// 停在沒寫退回到哪一步的關卡：〔修改方向〕畫成按不動，直接送回不能按，工作不會被取消。
#[test]
fn reject_without_a_place_to_go_back_is_not_offered() {
    let s = Site::up("web-press-http-no-back");
    let demo =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables/next/demo-gates.toml");
    let mut c = Command::new(BIN);
    c.args(["job", "new"])
        .arg(&demo)
        .args([
            "--project",
            "demo",
            "--title",
            "先看一下",
            "--now",
            "--given",
            "extra=false",
            "--db",
        ])
        .arg(&s.db);
    let out = c.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let id = 1;
    let job = s.wait_kind(id, "confirm_direction");
    assert_eq!(
        job["buttons"]["B58"],
        json!({"can": false, "why": "not_now"}),
        "{job}"
    );
    let reply = s.send(&body(
        &job,
        "B58",
        "direction_change",
        json!({"direction": null}),
        json!({"text": "換個方向"}),
    ));
    assert_eq!(reply["reason"], "not_now", "{reply}");
    assert_eq!(s.job(id)["version"], job["version"], "沒被取消、沒寫");
}

/// 改版報告上 5 秒內選甲、乙、再選甲：第三下不能回第一下記下的成功（那樣資料檔會停在乙）。
/// 網頁後端的時鐘固定，三下都在防連按記住的 5 秒裡。
#[test]
fn picking_a_b_a_on_a_revision_report_within_five_seconds_ends_on_a() {
    let mut w = web_store::World::empty("web-press-pick-aba");
    w.upgrading();
    let (up, job) = (w.ids["upgrade"], w.ids["upgrade_unsure"]);
    let sha: String = Sha256::digest(KEY.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    w.sql
        .execute("INSERT INTO pair_keys (sha, at) VALUES (?1, 1)", [sha])
        .unwrap();
    w.sql
        .execute("INSERT INTO web_state VALUES (1, 1, 1, NULL)", [])
        .unwrap();
    let (listener, at) = foreman::web::bind(0).unwrap();
    let setup = foreman::web::Setup {
        db: w.db.clone(),
        source: Box::new(foreman::web::source::Live {
            gate: foreman::worker::gate::Gate::new(true),
            places: None,
        }),
        pairing: std::sync::Arc::new(foreman::web::pair::Pairing::new(Ok(foreman::web::url(at)))),
        clock: || store_common::NOW,
    };
    let running = foreman::web::Web::start(listener, w.writer(), setup).unwrap();
    let picked = || -> Option<String> {
        w.sql
            .query_row(
                "SELECT picked FROM upgrade_items WHERE upgrade = ?1 AND target = ?2",
                [up, job],
                |r| r.get(0),
            )
            .unwrap()
    };
    let version: i64 = w
        .sql
        .query_row("SELECT version FROM jobs WHERE id = ?1", [up], |r| r.get(0))
        .unwrap();
    for choice in ["again", "old", "again"] {
        let body = json!({"format": 4, "button": "B67", "action": "upgrade_pick", "job": null,
            "version": null, "check": {"revision": up, "version": version},
            "input": {"job": job, "choice": choice}});
        let got = post(at, "/api/press", Some(KEY), &body).json();
        assert_eq!(got["ok"], true, "{choice}：{got}");
        assert_eq!(picked().as_deref(), Some(choice), "選 {choice} 之後");
    }
    drop(running);
}

/// 新工作那排〔併入…〕：按下整包 `held` 有一筆在等、版本號不動；按〔復原〕清掉，那件原封不動。
/// 到時送出用假時鐘驗（`store_held.rs`、`engine_crash.rs`），這裡不真的等 10 秒。
#[test]
fn merge_into_waits_and_undo_takes_it_back() {
    let s = Site::up("web-press-http-merge");
    let mut ids = Vec::new();
    for title in ["書單頁加上分享鈕", "書單頁改版"] {
        let mut c = Command::new(BIN);
        c.args(["job", "new"])
            .arg(s.table.join("table.toml"))
            .args(["--project", "shop", "--title", title])
            .args(["--given", "risk=low"])
            .args(["--risk-why", "只加一顆按鈕"])
            .arg("--db")
            .arg(&s.db);
        let out = c.output().unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        ids.push(ids.len() as i64 + 1);
    }
    let (job, into) = (ids[0], ids[1]);
    let before = s.job(job);
    assert_eq!(before["place"], "undecided", "{before}");
    let input = json!({"into": into, "know": "some", "depth": "gist"});
    ok(&s.press(job, "B31", "job_merge_into", input), "併進");
    let waiting = s.job(job);
    assert_eq!(waiting["version"], before["version"], "按下不讓版本號加一");
    let held = waiting["held"].as_array().unwrap();
    assert_eq!(held.len(), 1, "{waiting}");
    assert_eq!(held[0]["action"], "job_merge_into");
    assert_eq!(held[0]["input"]["into"], into);
    assert_eq!(waiting["buttons"]["B66"], json!({"can": true}), "{waiting}");
    ok(&s.press(job, "B66", "job_merge_undo", Value::Null), "復原");
    let back = s.job(job);
    assert_eq!(back["held"], json!([]), "{back}");
    assert_eq!(back["place"], "undecided");
    assert_eq!(back["merged_into"], Value::Null);
    assert!(
        back["buttons"].get("B66").is_none(),
        "沒在等就不畫〔復原〕：{back}"
    );
}

/// 開兩件、把第 1 件〔併入〕第 2 件（跟答題共用等 10 秒與防連按那兩層）；回送出的內容與對應的〔復原〕。
fn merge_waiting(s: &Site) -> (Value, Value) {
    for title in ["書單頁加上分享鈕", "書單頁改版"] {
        let out = Command::new(BIN)
            .args(["job", "new"])
            .arg(s.table.join("table.toml"))
            .args(["--project", "shop", "--title", title])
            .args(["--given", "risk=low", "--risk-why", "只加一顆按鈕"])
            .arg("--db")
            .arg(&s.db)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    let input = json!({"into": 2, "know": "some", "depth": "gist"});
    let choose = body(&s.job(1), "B31", "job_merge_into", Value::Null, input);
    ok(&s.send(&choose), "併進");
    let undo = body(&s.job(1), "B66", "job_merge_undo", Value::Null, Value::Null);
    (choose, undo)
}

/// 〔復原〕還沒做完就再選同一個：最後要留著一筆新的在等，不是回舊的成功、然後什麼都不剩。
/// 測試先占住資料檔，讓〔復原〕停在寫入那步；先後靠各等 0.5 秒，固定順序的由 `web_press_dedupe.rs` 守。
#[test]
fn choosing_again_while_undo_is_still_running_keeps_the_new_choice() {
    let s = Site::up("web-press-http-again");
    let (choose, undo) = merge_waiting(&s);
    let old = s.job(1)["held"][0]["id"].clone();
    let lock = s.sql();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    std::thread::scope(|t| {
        let undone = t.spawn(|| s.send(&undo));
        std::thread::sleep(Duration::from_millis(500));
        let again = t.spawn(|| s.send(&choose));
        std::thread::sleep(Duration::from_millis(500));
        lock.execute_batch("ROLLBACK").unwrap();
        ok(&undone.join().unwrap(), "復原");
        ok(&again.join().unwrap(), "再選一次");
    });
    let held = s.job(1)["held"].clone();
    assert_eq!(held.as_array().unwrap().len(), 1, "新選的要在等：{held}");
    assert_ne!(held[0]["id"], old, "是新的一筆，不是復原掉的那筆");
}

/// 〔復原〕送出後瀏覽器馬上重新整理（連線斷了、寫入照樣生效），再選同一個也要留著一筆新的。
/// 把交結果那步搬回連線那層，這支會紅。
#[test]
fn choosing_again_after_undo_lost_its_connection_keeps_the_new_choice() {
    let s = Site::up("web-press-http-hang-up");
    let (choose, undo) = merge_waiting(&s);
    let lock = s.sql();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    post_and_hang_up(s.at, "/api/press", KEY, &undo, Duration::from_millis(300));
    // 讓控制程式發現斷線，再放開資料檔。
    std::thread::sleep(Duration::from_millis(200));
    lock.execute_batch("ROLLBACK").unwrap();
    s.wait(1, "復原生效", |j| j["held"] == json!([]));
    ok(&s.send(&choose), "再選一次");
    let held = s.job(1)["held"].clone();
    assert_eq!(held.as_array().unwrap().len(), 1, "新選的要在等：{held}");
}

/// 控制程式自己停下（程式格子沒做完）、表裡寫了退回到哪：〔送回修正〕帶的那句進了 AI 下一輪的題目。
#[test]
fn send_back_carries_the_note_to_the_next_prompt() {
    let s = Site::up("web-press-http-send-back");
    let dir = s.dir.join("back");
    std::fs::create_dir_all(dir.join("prompts")).unwrap();
    std::fs::write(
        dir.join("prompts/implement.md"),
        "照計畫寫程式。\nfake: form {\"summary\":{\"did\":\"寫好了\"}}\n",
    )
    .unwrap();
    // 讀不懂的腳本：檢查那格每次都「沒做完」，停下等你。
    std::fs::write(dir.join("broken.json"), "{ 不是 JSON").unwrap();
    std::fs::write(
        dir.join("table.toml"),
        r#"title = "寫程式再檢查"
name = "send-back"
format = 4

[[step]]
id = "implement"
kind = "ai"
prompt = "prompts/implement.md"

[[step]]
id = "checks"
kind = "program"
action = "fake-facts"
script = "broken.json"
on_fail = { back_to = "implement", max = 2 }
"#,
    )
    .unwrap();
    let mut c = Command::new(BIN);
    c.args(["job", "new"])
        .arg(dir.join("table.toml"))
        .args([
            "--project",
            "shop",
            "--title",
            "書單匯出加上排序",
            "--now",
            "--db",
        ])
        .arg(&s.db);
    let out = c.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let id = 1;
    let until = Instant::now() + WAIT;
    let job = loop {
        let j = s.job(id);
        if j["you"]["kind"] == "failed" {
            break j;
        }
        assert!(Instant::now() < until, "等不到停下：{j}\n{}", s.said());
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(
        job["you"]["detail"]["send_back_to"], "第 1 格 implement",
        "{job}"
    );
    assert_eq!(job["buttons"]["B77"], json!({"can": true}), "{job}");
    let note = "去背那支測試改成等圖片載完再比";
    ok(
        &s.press(id, "B77", "job_send_back", json!({"text": note})),
        "送回去修",
    );
    // 退回後寫程式那格是新的一次執行（編號跳過停下等你那幾次），找第一個有派工單的。
    let until = Instant::now() + WAIT;
    loop {
        let p = (3..10)
            .map(|run| s.prompt(id, run))
            .find(|p| !p.is_empty())
            .unwrap_or_default();
        if !p.is_empty() {
            assert!(p.contains("上次被退回的原因：\n"), "{p}");
            assert!(p.contains(note), "{p}");
            break;
        }
        assert!(Instant::now() < until, "等不到退回後那次執行：{}", s.said());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// 〔還沒開成工作的事〕那三顆（B01 記一句、B48 劃掉與拿回來，`job` 是 null）從網頁送：資料檔記著是網頁按的、
/// 劃掉寫固定那句原因；整包的 `notes`、`notes_dropped` 跟著變。5 秒內同一句送兩次只多一筆（經防連按那一層）。
#[test]
fn notes_are_added_dropped_and_restored_from_the_page() {
    let w = web_store::World::empty("web-press-notes");
    let project = foreman::store::Project {
        name: "shop".to_string(),
        path: "/work/shop".to_string(),
        remote: None,
        branch: "main".to_string(),
        checks: None,
        ui_paths: None,
        lessons: None,
        pick: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    };
    w.h.set_project(project, foreman::store::By::Cli).unwrap();
    let sha: String = Sha256::digest(KEY.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    w.sql
        .execute("INSERT INTO pair_keys (sha, at) VALUES (?1, 1)", [sha])
        .unwrap();
    w.sql
        .execute("INSERT INTO web_state VALUES (1, 1, 1, NULL)", [])
        .unwrap();
    let (listener, at) = foreman::web::bind(0).unwrap();
    let setup = foreman::web::Setup {
        db: w.db.clone(),
        source: Box::new(foreman::web::source::Live {
            gate: foreman::worker::gate::Gate::new(true),
            places: None,
        }),
        pairing: std::sync::Arc::new(foreman::web::pair::Pairing::new(Ok(foreman::web::url(at)))),
        clock: || store_common::NOW,
    };
    let running = foreman::web::Web::start(listener, w.writer(), setup).unwrap();
    let send = |button: &str, action: &str, input: Value| {
        let body = json!({"format": 4, "button": button, "action": action, "job": null,
            "version": null, "check": null, "input": input});
        post(at, "/api/press", Some(KEY), &body).json()
    };
    let count = || -> i64 {
        w.sql
            .query_row("SELECT count(*) FROM notes", [], |r| r.get(0))
            .unwrap()
    };
    ok(
        &send(
            "B01",
            "note_add",
            json!({"text": "入口的條碼貼紙磨損了", "project": "shop"}),
        ),
        "記一句",
    );
    ok(
        &send(
            "B01",
            "note_add",
            json!({"text": "入口的條碼貼紙磨損了", "project": "shop"}),
        ),
        "5 秒內再送同一句",
    );
    assert_eq!(count(), 1, "5 秒內同一句只該記一筆");
    let refused = send(
        "B01",
        "note_add",
        json!({"text": "一句", "project": "nope"}),
    );
    assert_eq!(
        (&refused["ok"], &refused["reason"]),
        (&json!(false), &json!("failed")),
        "{refused}"
    );
    assert_eq!(refused["raw"], "foreman 未登記此專案，未記錄");
    let page = home(at, Some(KEY));
    let id = page["notes"][0]["id"].as_i64().unwrap();
    assert_eq!(
        (
            &page["notes"][0]["text"],
            &page["notes"][0]["project"],
            &page["buttons"]["B01"]["can"]
        ),
        (&json!("入口的條碼貼紙磨損了"), &json!("shop"), &json!(true))
    );
    ok(&send("B48", "note_delete", json!({"note": id})), "劃掉");
    let (state, actor, by, why): (String, String, String, String) = w
        .sql
        .query_row(
            "SELECT state, actor, closed_by, closed_why FROM notes WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        (state.as_str(), actor.as_str(), by.as_str(), why.as_str()),
        (
            "dropped",
            "web",
            "web",
            foreman::store::notes::DROPPED_ON_WEB
        )
    );
    let page = home(at, Some(KEY));
    assert_eq!(page["notes"], json!([]));
    assert_eq!(page["notes_dropped"][0]["id"], id);
    ok(&send("B48", "note_restore", json!({"note": id})), "拿回來");
    let page = home(at, Some(KEY));
    assert_eq!(
        (&page["notes"][0]["id"], &page["notes_dropped"]),
        (&json!(id), &json!([]))
    );
    let gone = send("B48", "note_delete", json!({"note": id + 100}));
    assert_eq!(gone["raw"], "找不到此項目", "{gone}");
    drop(running);
}
