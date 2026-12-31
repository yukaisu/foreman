//! 檢查紀錄裡「留給 GitHub 跑的關名」（`checks.left_to`）怎麼讀回來。派工單的 `left`（`Reader::left_to_github`）與
//! 「這台只查過排版和語法，不能代替 GitHub」（`Reader::last_full_local` 的 `LocalPass.left`）都靠這兩個讀法：
//! 名單讀成空的，等檢查與合併兩格就不核對，沒人測過的也會合進去。
//!
//! 邊界：經由寫入程式真的寫進資料檔（`Said::Checks`，跟背景程式交回結果時同一條路），再用 `Reader` 讀。
//! 跑檢查那格怎麼從腳本回報記下名單在 `tests/run_checks.rs`（`the_names_left_to_github_are_kept`），名單怎麼經派工單帶進
//! 等檢查與合併兩格在 `tests/github_flow.rs`（`the_names_left_to_github_reach_the_two_checking_steps`），兩格怎麼用名單在 `tests/github_left.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::said::{CheckSaid, Said};
use foreman::store::{Act, Actor};
use foreman_core::decide::{Event, Status};
use store_common::{open_writer, send, started_walk_job, temp_dir};

/// 這台電腦一次整套檢查的紀錄：過了；`left` 是那次腳本留給 GitHub 的（`None` 是合併那格的重跑、舊資料）。
fn checked(head: &str, left: Option<&[&str]>) -> Said {
    Said::Checks(CheckSaid {
        place: "local",
        total: if left.is_some_and(|l| !l.is_empty()) {
            0
        } else {
            12
        },
        red: Vec::new(),
        skipped: Vec::new(),
        flaky: Vec::new(),
        first_red: None,
        head: Some(head.to_string()),
        full: Some(true),
        script_changed: Some(false),
        outcome: Some("passed".to_string()),
        left_to: left.map(|l| l.iter().map(|n| (*n).to_string()).collect()),
    })
}

/// （這一版、那一筆留了什麼、之後派工單讀到的名單）。
type Row<'a> = (&'a str, Option<&'a [&'a str]>, &'a [&'a str]);

#[test]
fn the_list_comes_from_the_latest_row_that_wrote_one() {
    let dir = temp_dir("store-left");
    let w = open_writer(&dir);
    let h = w.handle();
    let db = dir.join("foreman.db");
    let job = h.open_job(started_walk_job("留給 GitHub", true)).unwrap();
    let read = || Reader::open(&db).unwrap();
    let names = |l: &[&str]| -> Vec<String> { l.iter().map(|n| (*n).to_string()).collect() };
    assert_eq!(
        read().left_to_github(job).unwrap(),
        names(&[]),
        "還沒有紀錄"
    );

    // 每一輪：交回一筆紀錄（沒做完），接著下一輪（沒做完會自己重試一次；停下了就按重試）。
    let mut run = 1;
    let mut write = |said: Said| {
        let reason = "交回檢查紀錄".to_string();
        let mut status = (h.apply(Act {
            said: Some(said),
            ..Act::new(job, Event::Broken { run, reason }, Actor::Program)
        }))
        .unwrap()
        .job
        .status;
        if !matches!(status, Status::Running { .. }) {
            let run = status.run().unwrap();
            status = send(&h, job, Event::Retry { run }, Actor::Program)
                .unwrap()
                .job
                .status;
        }
        let Status::Running { run: next, .. } = status else {
            panic!("沒有重做：{status:?}");
        };
        run = next;
    };
    let rust = ["test", "rust (1)"];
    let rows: &[Row] = &[
        // 跑檢查那格只查了排版和語法：名單照寫。
        ("a1", Some(&rust), &rust),
        // 合併那格在這台重跑：不寫名單，讀到的還是跑檢查那格那份；這台整套的那一筆是它，沒有留東西。
        ("a2", None, &rust),
        // 新一次跑檢查什麼都沒留：寫 `[]`，蓋掉前面那份。
        ("a3", Some(&[]), &[]),
    ];
    for (head, left, want) in rows {
        write(checked(head, *left));
        let r = read();
        assert_eq!(
            r.left_to_github(job).unwrap(),
            names(want),
            "{head}：派工單的名單"
        );
        let (pass, red) = r.last_full_local(job).unwrap();
        let pass = pass.expect("最近一次整套是過的");
        assert_eq!((pass.head.as_str(), red), (*head, None), "{head}");
        let own: &[&str] = left.unwrap_or(&[]);
        assert_eq!(pass.left, names(own), "{head}：那一筆自己留了什麼");
    }
}
