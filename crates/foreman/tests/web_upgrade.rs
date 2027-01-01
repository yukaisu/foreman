//! 改版報告經網頁按鈕那條路走完：百件改版那份資料（`upgrade_common`）停在先看那關，
//! 經網頁後端按鈕那一層（`press::once`，跟 HTTP 收到後同一個函式）選做法（B67）、挑一件〔判定有誤，退回〕（B61）、
//! 〔套用新版〕（B62）；原本那件換完開的補判都判得出來，不停。全部走到做完後對答案表：
//! 被退回的那件照舊版走完，選了照舊的那幾件留在舊版，其餘每件跟直接按的那支（`upgrade_hundred.rs`）一樣。
//!
//! 另查：還有拿不準沒選時〔套用新版〕畫成按不動、按了不收；帶舊的修改次數回畫面過期、資料檔沒變；
//! 改版工作不在先看那關時按回「現在的狀態不收」；停在先看那關時整包只有改版報告、沒有那件改版工作。
//!
//! 保護不到：防連按與 HTTP 那一層（`web_press_dedupe.rs`、`web_press_http.rs`）；面板與整包的完整格式
//! （`web_fixtures_shape.rs`、`web/tests/panels.test.mjs` 查從真的資料檔組出來的 from-store 情境）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;
mod upgrade_common;

use engine_common::at;
use foreman::store::read::Reader;
use foreman::store::{By, JobId, PickAct};
use foreman::web::data;
use foreman::web::press;
use foreman::web::source::Ask;
use serde_json::{Value, json};
use upgrade_common::{How, Hundred, Rig, Spot, Want};

/// 經網頁後端按一顆改版報告的按鈕（`job`、`version` 是 null，報告編號與修改次數在 `check`）。
fn press(r: &Rig, button: &str, action: &str, up: JobId, version: i64, input: Value) -> Value {
    let all = json!({
        "format": 4, "button": button, "action": action, "job": null, "version": null,
        "check": {"revision": up, "version": version}, "input": input,
    });
    press::once(&r.db, &r.h, &all, at(r.round)).0
}

/// 改版報告面板。
fn panel(r: &Rig, up: JobId) -> Value {
    let reader = Reader::open(&r.db).unwrap();
    let mut p = data::panel(&reader, Ask::Revision(up), at(r.round)).unwrap();
    p["revision_panel"].take()
}

fn ok(reply: &Value) {
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["job"], Value::Null, "{reply}");
}

fn refused(reply: &Value, reason: &str) {
    assert_eq!(
        (&reply["error"], &reply["reason"]),
        (&json!("refused"), &json!(reason)),
        "{reply}"
    );
}

/// 每件在改版紀錄裡的（選的做法, 你留下了沒）。
fn marks(r: &Rig, up: JobId) -> Vec<(JobId, Option<String>, bool)> {
    r.items(up)
        .into_values()
        .map(|i| (i.target, i.picked, i.kept_by_you))
        .collect()
}

/// 這件拿不準時「照舊版做完」那個做法的 key（程式改成拿不準時也會補這個做法）。
fn keep_old_key(r: &Rig, up: JobId, job: JobId) -> String {
    let choices: Vec<Value> =
        serde_json::from_str(r.items(up)[&job].choices.as_deref().unwrap()).unwrap();
    let keep = choices.iter().find(|c| c["verdict"] == "keep_old").unwrap();
    keep["key"].as_str().unwrap().to_string()
}

/// 按〔套用新版〕：照面板的修改次數送，成功。
fn apply(r: &Rig, up: JobId) {
    let p = panel(r, up);
    assert_eq!(p["buttons"]["B62"]["can"], true, "{}", p["buttons"]);
    let v = p["version"].as_i64().unwrap();
    ok(&press(r, "B62", "upgrade_apply", up, v, json!(null)));
}

#[test]
fn a_hundred_old_jobs_go_through_the_revision_report_buttons() {
    let mut x = Hundred::to_look("web-upgrade");
    let up = x.up;

    // 停在先看那關：整包只有改版報告，總表沒有那件改版工作。
    let home = data::home(&Reader::open(&x.r.db).unwrap(), at(x.r.round)).unwrap();
    let revs: Vec<&Value> = home["revisions"].as_array().unwrap().iter().collect();
    assert_eq!(revs.len(), 1);
    assert_eq!(revs[0]["id"], up);
    assert!(
        !home["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|j| j["id"] == up)
    );

    let count_before = revs[0]["count"].as_i64().unwrap();
    // 還有拿不準的沒選：〔套用新版〕畫成按不動，按了不收。
    let p = panel(&x.r, up);
    let v = p["version"].as_i64().unwrap();
    assert_eq!(p["buttons"]["B62"], json!({"can": false, "why": "not_now"}));
    refused(
        &press(&x.r, "B62", "upgrade_apply", up, v, json!(null)),
        "not_now",
    );

    // 帶舊的修改次數：回畫面過期，資料檔沒變。
    let before = marks(&x.r, up);
    let a = x.with(How::UnsureA)[0];
    let stale = press(
        &x.r,
        "B67",
        "upgrade_pick",
        up,
        v - 1,
        json!({"job": a, "choice": "a"}),
    );
    assert_eq!(
        (&stale["error"], &stale["current_version"]),
        (&json!("stale"), &json!(v)),
        "{stale}"
    );
    let kept = x
        .of(Spot::Look)
        .into_iter()
        .find(|j| x.case(*j).1 == How::On)
        .unwrap();
    let stale = press(
        &x.r,
        "B61",
        "upgrade_keep_old",
        up,
        v + 1,
        json!({"job": kept}),
    );
    assert_eq!(stale["error"], "stale", "{stale}");
    assert_eq!(marks(&x.r, up), before, "畫面過期時資料檔不動");

    // 編輯器裡的 AI 代選過的，那張卡寫得出來；你改選之後就不寫了（下面你會改選成別的）。
    let said = |r: &Rig| {
        let p = panel(r, up);
        let mut items = p["items"].as_array().unwrap().iter();
        let card = items.find(|i| i["job"] == a).unwrap();
        card["ai"].as_str().unwrap().to_string()
    };
    let by_editor = "編輯器裡的 AI 替你選了「照舊版做完」";
    assert!(!said(&x.r).contains("替你選了"), "{}", said(&x.r));
    let pick = PickAct {
        upgrade: up,
        job: a,
        choice: "b".to_string(),
        seen: v,
        by: By::Cli,
        editor: true,
    };
    x.r.h.pick_upgrade(pick).unwrap();
    assert!(said(&x.r).ends_with(by_editor), "{}", said(&x.r));

    // 逐件選做法：拿不準的你都要選（網頁上不讓你漏選就換）；沒選過的兩種選照舊版做完。
    let mut picks: Vec<(JobId, String)> = Vec::new();
    for (how, key) in [
        (How::UnsureA, "a"),
        (How::UnsureB, "b"),
        (How::UnsureNone, "b"),
    ] {
        picks.extend(x.with(how).into_iter().map(|j| (j, key.to_string())));
    }
    for j in x.with(How::BadTwice) {
        picks.push((j, keep_old_key(&x.r, up, j)));
    }
    for (j, key) in &picks {
        ok(&press(
            &x.r,
            "B67",
            "upgrade_pick",
            up,
            v,
            json!({"job": j, "choice": key}),
        ));
    }
    assert!(!said(&x.r).contains("替你選了"), "{}", said(&x.r));
    // 挑一件 AI 判換新版的〔判定有誤，退回〕：留在舊版，不加修改次數。
    ok(&press(
        &x.r,
        "B61",
        "upgrade_keep_old",
        up,
        v,
        json!({"job": kept}),
    ));
    let p = panel(&x.r, up);
    assert_eq!(p["version"], v, "選做法、留在舊版都不加修改次數");
    let item = |job: JobId| {
        p["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["job"] == job)
            .unwrap()
            .clone()
    };
    for (j, key) in &picks {
        assert_eq!(
            item(*j)["picked"],
            json!(key),
            "工作 {j} 關掉面板再打開，選的還在"
        );
    }
    assert_eq!(item(kept)["kept_old"], true);
    assert_eq!(item(kept)["buttons"], json!({}), "留下的不再有按鈕");
    // 列上「N 件要換過去」：選了照舊版那個做法的、你退回的那件都不算。
    let picked_old = picks
        .iter()
        .filter(|(j, key)| {
            item(*j)["choices"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["key"] == json!(key) && c["verdict"] == "keep_old")
        })
        .count();
    assert!(picked_old > 0, "要有選照舊版的件，才量得到這條");
    let home = data::home(&Reader::open(&x.r.db).unwrap(), at(x.r.round)).unwrap();
    assert_eq!(
        home["revisions"][0]["count"].as_i64().unwrap(),
        count_before - i64::try_from(picked_old).unwrap() - 1,
        "要換過去的件數扣掉選照舊版的 {picked_old} 件與退回的 1 件"
    );
    // 留下的那件再選做法、再留一次都不收。
    refused(
        &press(&x.r, "B61", "upgrade_keep_old", up, v, json!({"job": kept})),
        "failed",
    );

    // 按過 Moved 那幾件的 look，再〔套用新版〕。
    x.move_some();
    apply(&x.r, up);
    // 換的時候改版工作已經不在先看那關：照現在的修改次數按也不收。
    let now = panel(&x.r, up)["version"].as_i64().unwrap();
    assert!(now > v);
    refused(
        &press(
            &x.r,
            "B67",
            "upgrade_pick",
            up,
            now,
            json!({"job": a, "choice": "b"}),
        ),
        "not_now",
    );
    assert_eq!(
        panel(&x.r, up)["buttons"],
        json!({}),
        "不在先看那關，面板沒有按鈕"
    );

    let up2 = x.finish();

    // 對答案：被退回的那件照舊版走完；選照舊的那幾件留在舊版。
    let keep_old: Vec<JobId> = x
        .with(How::UnsureNone)
        .into_iter()
        .chain(x.with(How::BadTwice))
        .collect();
    x.check(up2, &|j, w: Want| {
        if j == kept {
            (w.0, w.1, w.2, 1, "look check", 0, "kept", "")
        } else if keep_old.contains(&j) {
            (w.0, w.1, w.2, w.3, w.4, w.5, "kept", w.7)
        } else {
            w
        }
    });
    println!(
        "經網頁按：選做法 {} 件、退回 1 件、照這樣換 2 次；巡了 {} 輪，{:.1} 秒",
        picks.len(),
        x.r.round,
        x.started.elapsed().as_secs_f64()
    );
}
