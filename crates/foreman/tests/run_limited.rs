//! 叫外面的程式一定在時限內回來（`src/run_limited.rs`）：不結束的、砍不死的、結束了卻還有別的程式接著它的輸出的。
//!
//! 邊界：外面的程式是真的 `sh`、`sleep`、`cat`。「砍不死」用一個什麼都不做的砍法演，不是真的卡在磁碟。
//! 時間只分得出「有時限」與「沒時限」：時限 1 秒、對方睡 60 秒，上限放到 10 秒，忙的機器也不會誤紅。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::run_limited::{Ran, run, run_with};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(1);
/// 比這久就是沒有時限。
const LONG: Duration = Duration::from_secs(10);

fn sh(script: &str) -> Command {
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", script]).stderr(Stdio::null());
    cmd
}

/// 要逾時、而且準時回來；回（自己結束了沒、收到結尾的輸出）。
fn too_long(cmd: Command) -> (Option<i32>, Option<Vec<u8>>) {
    let began = Instant::now();
    let ran = run(cmd, None, Some(LIMIT)).unwrap();
    let took = began.elapsed();
    assert!(took >= LIMIT && took < LONG, "花了 {took:?}");
    match ran {
        Ran::TooLong { exited, stdout } => (exited.and_then(|s| s.code()), stdout),
        Ran::Done(out) => panic!("應該逾時：{out:?}"),
    }
}

#[test]
fn a_program_that_ends_gives_its_output_and_code() {
    let mut cmd = sh("echo 出; echo 錯 >&2; exit 3");
    cmd.stderr(Stdio::piped());
    let Ran::Done(out) = run(cmd, None, Some(Duration::from_secs(60))).unwrap() else {
        panic!("不該逾時");
    };
    assert_eq!(out.status.code(), Some(3));
    assert_eq!(out.stdout, "出\n".as_bytes());
    assert_eq!(out.stderr, "錯\n".as_bytes());
}

#[test]
fn a_program_that_never_ends_is_killed_and_half_its_output_is_dropped() {
    // 印了一行再卡住：收到一半的不給，叫的一方才不會拿半份名單判斷。
    assert_eq!(too_long(sh("echo 一半; exec sleep 60")), (None, None));
    // 輸出自己關掉了（收到結尾），只是不結束：給。
    assert_eq!(
        too_long(sh("echo 全部; exec sleep 60 >&-")),
        (None, Some("全部\n".as_bytes().to_vec()))
    );
}

#[test]
fn a_program_whose_child_keeps_the_output_open_still_returns_in_time() {
    // 它自己結束了，留下的 sleep 還握著輸出。
    assert_eq!(
        too_long(sh("echo 一半; sleep 15 & exit 0")),
        (Some(0), None)
    );
}

#[test]
fn one_that_cannot_be_killed_is_left_behind_and_counted_until_it_ends() {
    let hold = Arc::new(());
    let mut cmd = sh("exec sleep 4");
    cmd.stderr(Stdio::piped());
    let began = Instant::now();
    let nothing = |_: &mut Child| {};
    let ran = run_with(cmd, None, Some(LIMIT), nothing, Arc::clone(&hold)).unwrap();
    let took = began.elapsed();
    assert!(matches!(ran, Ran::TooLong { exited: None, .. }), "{ran:?}");
    assert!(
        took < Duration::from_secs(3),
        "砍不死的照樣要準時回來：{took:?}"
    );
    assert!(Arc::strong_count(&hold) > 1, "還沒結束的要數得到");
    while Arc::strong_count(&hold) > 1 {
        assert!(
            began.elapsed() < Duration::from_secs(30),
            "結束了還一直算著"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // 準時結束的：回來時就已經不算了。
    run_with(sh("exit 0"), None, Some(LONG), nothing, Arc::clone(&hold)).unwrap();
    assert_eq!(Arc::strong_count(&hold), 1);
}

/// 砍掉的要有人收屍：長期開著，每次逾時留一個殭屍程序會越積越多。
#[test]
fn a_killed_program_does_not_stay_as_a_zombie() {
    static PID: AtomicU32 = AtomicU32::new(0);
    let kill = |child: &mut Child| {
        PID.store(child.id(), Ordering::SeqCst);
        child.kill().unwrap();
    };
    let ran = run_with(sh("exec sleep 60"), None, Some(LIMIT), kill, ()).unwrap();
    assert!(matches!(ran, Ran::TooLong { exited: None, .. }), "{ran:?}");
    let proc = format!("/proc/{}", PID.load(Ordering::SeqCst));
    let began = Instant::now();
    while Path::new(&proc).exists() {
        assert!(began.elapsed() < LONG, "砍掉之後還留著：{proc}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn big_input_and_big_output_do_not_wait_for_each_other() {
    // 兩邊都比管線（64 KB）大很多：先寫完才讀的話，`cat` 等我們讀、我們等它讀。
    let input = vec![b'x'; 4 << 20];
    for limit in [None, Some(Duration::from_secs(60))] {
        let (tx, rx) = std::sync::mpsc::channel();
        let input_too = input.clone();
        std::thread::spawn(move || {
            let _ = tx.send(run(Command::new("cat"), Some(input_too), limit));
        });
        let ran = rx.recv_timeout(Duration::from_secs(30));
        let Ran::Done(out) = ran.expect("兩邊互等").unwrap() else {
            panic!("不該逾時");
        };
        assert!(out.stdout == input, "收到 {} 位元組", out.stdout.len());
    }
}

#[test]
fn a_missing_program_is_an_error() {
    let err = run(Command::new("/沒有這支"), None, Some(LIMIT)).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
}
