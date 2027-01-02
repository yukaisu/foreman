//! 合併只收網頁按：停在合併那關、有 PR 的工作，用指令核准一律不收、什麼都不寫；「先同意」類的授權只有網頁有。
//!
//! - `apply_in` 的 `unseen_merge` 拿掉，「指令核准不收」「從資料檔那層直接送」兩支會紅。
//! - 指令自己寫（控制程式沒開）與從通道交給控制程式寫各一次：兩條都不收、資料檔一個字沒變。
//! - 沒有 PR 的合併關卡照收：沒有東西可合，擋了反而沒路走。
//! - 通道收得到的要求種類寫死一份名單：有人加了先同意類的要求就紅。
//!
//! 邊界：真的編好的執行檔與真的控制程式；PR 那一列直接寫進資料檔，不連 GitHub（合起來那段見 `github_flow.rs`）。
//! 下指令的一律當成你本人（開發版的「當成誰」開關，見 `who_default.rs`）：這裡擋的是你本人的指令，擋 AI 的在 `who`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::inbox::serve::sock_path;
use foreman::inbox::wire::{self, Ask};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Act, Actor, Check, JobId, NewJob, Opening, StoreError};
use foreman_core::decide::{Event, Status, Why};
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use store_common::{clock, dump, new_job, readable, snapshot_of, temp_dir};

/// 一開始就停在合併那關，核准了再停在下一關。
const TABLE: &str = r#"title = "合併那關"
name = "merge-gate"
format = 2

[[step]]
id = "approve-merge"
kind = "gate"
title = "合併"
ask = "merge"

[[step]]
id = "after"
kind = "gate"
title = "合併後看一下"
"#;

const HEAD: &str = "a1b2c3";

struct Site {
    dir: PathBuf,
    db: PathBuf,
}

impl Site {
    /// 開一件停在合併那關的；`pr` 有給就記一張可以合併的 PR。
    fn new(name: &str, pr: Option<i64>) -> (Site, JobId) {
        let dir = temp_dir(&format!("mw-{name}"));
        std::fs::create_dir_all(dir.join("t")).unwrap();
        let db = dir.join("f.db");
        let s = Site { dir, db };
        let job = s.write(|h| {
            h.open_job(NewJob {
                snapshot: snapshot_of(TABLE, ""),
                given: BTreeMap::new(),
                opening: Opening::StartNow,
                ..new_job("合併試試")
            })
            .unwrap()
        });
        if let Some(n) = pr {
            Connection::open(&s.db)
                .unwrap()
                .execute(
                    "INSERT INTO prs (job_id, number, url, head, state, updated_at)
                     VALUES (?1, ?2, 'https://github.com/example/shop/pull/12', ?3, 'mergeable', 1)",
                    rusqlite::params![job, n, HEAD],
                )
                .unwrap();
        }
        assert_eq!(s.at(job).0, 0, "該停在合併那關");
        (s, job)
    }

    /// 拿寫入權做完就放。
    fn write<T>(&self, f: impl FnOnce(&Handle) -> T) -> T {
        let w = Writer::open(&self.db, clock()).unwrap();
        f(&w.handle())
    }

    /// 停在第幾格的關卡、那次的執行編號、第幾版。
    fn at(&self, job: JobId) -> (usize, u64, i64) {
        let r = readable(Reader::open(&self.db).unwrap().job(job).unwrap().unwrap());
        match r.row.job.status {
            Status::WaitingYou {
                step,
                run,
                why: Why::Gate,
            } => (step, run, r.row.version),
            other => panic!("該停在關卡：{other:?}"),
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
        cmd.args(args)
            .arg("--db")
            .arg(&self.db)
            .env("HOME", &self.dir)
            .env("XDG_DATA_HOME", &self.dir);
        cmd
    }

    fn approve(&self, job: JobId, seen: i64) -> (Option<i32>, String) {
        let o = self
            .command(&[
                "job",
                "approve",
                &job.to_string(),
                "--seen",
                &seen.to_string(),
            ])
            .output()
            .unwrap();
        (
            o.status.code(),
            format!(
                "{}{}",
                String::from_utf8(o.stdout).unwrap(),
                String::from_utf8(o.stderr).unwrap()
            ),
        )
    }

    /// 起控制程式，等通道開好、備份的提醒寫進去。沒給 --backups，它起來後會自己寫一則「沒設定備份放哪」：
    /// 不等的話，比前後有沒有變的測試會把那一則算成要求改的。
    fn daemon(&self) -> Daemon {
        let err = self.dir.join("run.err");
        let child = self
            .command(&["run", "--web-port", "0", "--every", "100"])
            .arg("--ledger")
            .arg(self.dir.join("ledger"))
            .arg("--tables")
            .arg(self.dir.join("t"))
            .stdout(Stdio::null())
            .stderr(Stdio::from(std::fs::File::create(&err).unwrap()))
            .spawn()
            .unwrap();
        let d = Daemon(child);
        let until = Instant::now() + Duration::from_secs(10);
        while UnixStream::connect(sock_path(&self.db)).is_err() {
            assert!(
                Instant::now() < until,
                "10 秒內通道沒開：{}",
                std::fs::read_to_string(&err).unwrap()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        // 30 秒：平常 0.1 秒內就寫好，整套同時跑時會慢。什麼時候調：真的只是慢而等滿時才加長。
        let until = Instant::now() + Duration::from_secs(30);
        while !dump(&self.db).contains("沒設定備份放哪") {
            assert!(
                Instant::now() < until,
                "30 秒還沒寫進備份的提醒：{}",
                std::fs::read_to_string(&err).unwrap()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        d
    }
}

/// 起好的控制程式；測試中途失敗也一定收掉。
struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn send_line(sock: &Path, line: &str) -> String {
    let mut s = UnixStream::connect(sock).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(line.as_bytes()).unwrap();
    let mut back = String::new();
    BufReader::new(&s).read_line(&mut back).unwrap();
    back
}

/// 不收：結束碼 1、講清楚去哪按、資料檔一個字沒變。
fn refused(s: &Site, job: JobId, when: &str) {
    let before = dump(&s.db);
    let (code, said) = s.approve(job, s.at(job).2);
    assert_eq!(code, Some(1), "{when}：{said}");
    for want in [
        "沒有照做：合併只在網頁收",
        "按〔合併〕（PR #12）",
        "資料檔沒有改",
    ] {
        assert!(said.contains(want), "{when}：少了「{want}」：{said}");
    }
    assert_eq!(before, dump(&s.db), "{when}：不收就什麼都不寫");
}

#[test]
fn a_command_cannot_approve_the_merge_gate_whether_or_not_the_control_program_runs() {
    let (s, job) = Site::new("cmd", Some(12));
    refused(&s, job, "控制程式沒開");
    let _d = s.daemon();
    refused(&s, job, "控制程式開著");
}

#[test]
fn a_merge_gate_without_a_pr_still_takes_the_command() {
    let (s, job) = Site::new("nopr", None);
    let (code, said) = s.approve(job, s.at(job).2);
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(s.at(job).0, 1, "該走到下一關");

    let (s, job) = Site::new("nopr-on", None);
    let _d = s.daemon();
    let (code, said) = s.approve(job, s.at(job).2);
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(s.at(job).0, 1, "該走到下一關");
}

/// 擋的是沒帶「看到哪一版」，不是從哪裡來：不管誰送、帶了別的比對值都一樣；帶了就收、記下那一版。
#[test]
fn whoever_sends_it_must_say_which_version_they_saw() {
    let (s, job) = Site::new("store", Some(12));
    let (_, run, version) = s.at(job);
    s.write(|h| {
        let send = |actor, check| {
            h.apply(Act {
                check,
                ..Act::new(job, Event::Approve { run }, actor)
            })
        };
        let pr = |head: Option<&str>, approve| {
            Some(Check::Pr {
                number: 12,
                head: head.map(str::to_string),
                approve,
            })
        };
        let web = Actor::Web { seen: version };
        for (what, actor, check) in [
            ("指令", Actor::Cli { seen: version }, None),
            ("網頁沒帶", web, None),
            ("程式送的", Actor::Program, None),
            ("只帶 PR 號", web, pr(None, true)),
            ("帶了那一版、沒說是核准它", web, pr(Some(HEAD), false)),
        ] {
            let got = send(actor, check);
            assert!(
                matches!(got, Err(StoreError::MergeOnWeb { pr: 12, .. })),
                "{what}：{got:?}"
            );
        }
        // 版本號對不上時照舊先叫他重新整理。
        let old = send(Actor::Cli { seen: version - 1 }, None);
        assert!(matches!(old, Err(StoreError::Stale { .. })), "{old:?}");
        send(web, pr(Some(HEAD), true)).unwrap();
    });
    assert_eq!(s.at(job).0, 1);
    let approved: Option<String> = Connection::open(&s.db)
        .unwrap()
        .query_row("SELECT approved_head FROM prs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(approved.as_deref(), Some(HEAD));
}

/// 退回不是合併：指令照收（這張表沒寫退回哪一步，所以整件取消）。
#[test]
fn rejecting_at_the_merge_gate_by_command_still_works() {
    let (s, job) = Site::new("reject", Some(12));
    let seen = s.at(job).2.to_string();
    let o = s
        .command(&[
            "job",
            "reject",
            &job.to_string(),
            "--seen",
            &seen,
            "--note",
            "先不要",
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{o:?}");
}

/// 通道收得到的要求只有這幾種。**先同意類的授權（〔檢查過了就自己合〕〔計畫審過就直接做〕）不准加進通道**：
/// 那是你先點頭，只有網頁收；加了這支會紅，不要只把名單補長。
#[test]
fn the_inbox_has_no_way_to_agree_ahead() {
    let e = serde_json::from_str::<Ask>(r#"{"no_such_ask":{}}"#)
        .unwrap_err()
        .to_string();
    let listed = e.split_once("expected one of ").expect(&e).1;
    let names: Vec<&str> = listed.split('`').skip(1).step_by(2).collect();
    assert_eq!(
        names,
        [
            "open_job",
            "move",
            "approve",
            "reject",
            "retry",
            "send_back",
            "give",
            "edit",
            "publish_table",
            "drop_trial",
            "switch_table",
            "switch_back",
            // 從統籌工作底下拿出來：不碰任何一種同意。
            "rearrange",
            // 計畫要使用者本人看：標上是多停一次；拿掉只收你本人，也不給任何授權（要先在網頁勾過才會往下走）。
            "hold_plan",
            // 換目標、說明：不碰任何一種同意，計畫、完成條件、停在哪都不動。
            "edit_brief",
            // 改截止日：只記哪天要好，不碰任何一種同意，版本號、停在哪都不動。
            "set_due",
            "pick_upgrade",
            "undo_upgrade",
            "set_criteria",
            "set_project",
            "web_pair",
            "web_pair_stage",
            "web_off",
            "release_account",
            "settle",
            "take_back",
            "block",
            "prevent",
            "job_talk",
            // 記下結論給他看過了：不算同意，收掉那一下照樣由他在網頁按。
            "conclusion_seen",
            "sorted",
            // 交代談定的事去了哪裡：只寫主線查得到的紀錄，不碰任何一種同意。
            "settled_to",
            "small_drop",
            // 避免再犯：做成檢查只是開一件工作，照樣停在〔開始〕等你按；代你記的要附你的原話。
            // 只能把「不用等你按〔開始〕」關掉，不帶開或關：是收回同意，不是先同意。
            "auto_start_off",
            // 設產出放哪：改設定，不是替之後的核准、合併先點頭。
            "project_outputs",
            // 改一件工作的產出資料夾位置：搬檔案，不是替之後的核准、合併先點頭。
            "outputs_move",
            // 登記主線與它有哪些專案：不動任何工作，不碰任何一種同意。
            "set_mainline",
            // 登記子專案怎麼分：不動任何工作，不碰任何一種同意。
            "set_subproject",
            // 他在編輯器親口說了才替他按一次：只收 `store::spoken::BUTTONS` 那幾顆當下的核准、退回、合併、放棄，
            // 要求裡沒有授權欄位，帶不了〔檢查過了就自己合〕〔計畫審過就直接做〕這類先同意。
            "press",
            "loan",
            // 記下的事劃掉、記成開成哪件：不動任何工作的核准與合併，不碰任何一種同意。
            "note",
        ],
        "通道收的要求種類變了：先同意類的不准加"
    );
}

/// 硬送先同意的要求（以你本人的身分）：不收、授權表是空的、資料檔沒變。
#[test]
fn agreeing_ahead_sent_straight_to_the_inbox_is_refused() {
    let (s, job) = Site::new("ahead", Some(12));
    let _d = s.daemon();
    let before = dump(&s.db);
    for ask in [
        format!(r#"{{"grant":{{"job":{job},"what":"merge","given":true,"seen":1}}}}"#),
        format!(r#"{{"plan_pass":{{"job":{job},"seen":1}}}}"#),
        format!(r#"{{"pr_merge_agree":{{"job":{job},"seen":1}}}}"#),
        // 不用等你按〔開始〕：硬送打開的兩種寫法。
        r#"{"auto_start":{"project":"demo","on":true}}"#.to_string(),
        r#"{"auto_start_off":{"project":"demo","on":true}}"#.to_string(),
        // 〔工具自己合〕總開關：只有網頁那顆（B103），通道沒有這種要求。
        r#"{"own_switch":{"on":true}}"#.to_string(),
        r#"{"own_merge":{"on":true}}"#.to_string(),
    ] {
        let line = format!(
            "{{\"format\":{},\"schema\":{},\"ask\":{ask}}}\n",
            wire::FORMAT,
            wire::schema()
        );
        let back = send_line(&sock_path(&s.db), &line);
        assert!(
            back.starts_with(r#"{"refused":"讀不懂這個要求"#),
            "{ask} → {back}"
        );
    }
    let grants: i64 = Connection::open(&s.db)
        .unwrap()
        .query_row("SELECT count(*) FROM grants", [], |r| r.get(0))
        .unwrap();
    assert_eq!(grants, 0);
    assert_eq!(before, dump(&s.db));
}
