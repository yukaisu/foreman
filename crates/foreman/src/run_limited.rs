//! 叫外面的程式、收它印的，一定在時限內回來。巡查那條執行緒叫任何外面的程式都走這裡：
//! 有一個不回來，後面的工作全部跟著停（`tests/only_listed_files_start_programs.rs` 守有哪些檔會起程式）。
//!
//! 送輸入、收標準輸出、收標準錯誤各一條執行緒：同一條先寫完再讀，兩邊的管線都滿時會互等。
//! 時限到就砍，交給另一條執行緒等它結束，這裡馬上回：連強制砍都砍不掉的（卡在磁碟、網路磁碟）也不會拖住叫的一方。

use std::io::{self, Read, Write};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

/// 輸出都收完之後，隔多久看一次它結束了沒：從 1 毫秒起、每次加倍到這麼久。多半第一次就結束了。
const LAST_POLL: Duration = Duration::from_millis(20);

/// 叫完的結果。
#[derive(Debug)]
pub enum Ran {
    /// 結束了、輸出也收完了。
    Done(Output),
    /// 時限到了。`exited`：它自己結束了沒；`stdout`：已經收到結尾才有，收到一半的不給。
    TooLong {
        exited: Option<ExitStatus>,
        stdout: Option<Vec<u8>>,
    },
}

/// 叫 `cmd`、把 `input` 送進標準輸入（沒有就接空的）。標準輸出一定收；標準錯誤由叫的一方先設，設成 piped 才收。
/// `limit` 是 `None` 時等到它結束為止（只給不擋巡查的地方用）。起不來、讀不到回錯誤。
pub fn run(cmd: Command, input: Option<Vec<u8>>, limit: Option<Duration>) -> io::Result<Ran> {
    let kill = |child: &mut Child| {
        let _ = child.kill();
    };
    run_with(cmd, input, limit, kill, ())
}

/// 同 `run`，但標準輸出最多收 `max` 個位元組再多一個：收滿就關掉那條管線，它再寫就寫不進去、自己結束。
/// 叫的一方看長度超過 `max` 就是太大；它寫不進去卻不結束的，到時限照樣砍，收到的那些在 `TooLong` 裡。
pub fn run_capped(cmd: Command, limit: Duration, max: usize) -> io::Result<Ran> {
    let kill = |child: &mut Child| {
        let _ = child.kill();
    };
    start(cmd, None, Some(limit), kill, (), Some(max))
}

/// `kill`：測試換成什麼都不做，演砍不死的。`hold`：那支程式真的結束、輸出也關了才全部丟掉（拿來數還沒結束的有幾支）；
/// 執行緒開不起來時也會丟掉，數字不會卡在高的。
pub fn run_with<T: Clone + Send + 'static>(
    cmd: Command,
    input: Option<Vec<u8>>,
    limit: Option<Duration>,
    kill: fn(&mut Child),
    hold: T,
) -> io::Result<Ran> {
    start(cmd, input, limit, kill, hold, None)
}

/// `max`：標準輸出最多收幾個位元組（見 `run_capped`）；`limit` 是 `None` 時不看它。
fn start<T: Clone + Send + 'static>(
    mut cmd: Command,
    input: Option<Vec<u8>>,
    limit: Option<Duration>,
    kill: fn(&mut Child),
    hold: T,
    max: Option<usize>,
) -> io::Result<Ran> {
    cmd.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped());
    let began = Instant::now();
    let mut child = cmd.spawn()?;
    if let Err(e) = send(&mut child, input) {
        give_up(child, kill, hold);
        return Err(e);
    }
    let Some(limit) = limit else {
        return child.wait_with_output().map(Ran::Done);
    };
    let mut got = Got::default();
    match collect(&mut child, began + limit, &mut got, &hold, max) {
        Ok(Some(status)) => Ok(Ran::Done(Output {
            status,
            stdout: got.stdout.unwrap_or_default(),
            stderr: got.stderr.unwrap_or_default(),
        })),
        Ok(None) => {
            let exited = child.try_wait().ok().flatten();
            if exited.is_none() {
                give_up(child, kill, hold);
            }
            Ok(Ran::TooLong {
                exited,
                stdout: got.stdout,
            })
        }
        Err(e) => {
            give_up(child, kill, hold);
            Err(e)
        }
    }
}

/// 收到結尾的輸出；還沒收到結尾是 `None`。
#[derive(Default)]
struct Got {
    stdout: Option<Vec<u8>>,
    stderr: Option<Vec<u8>>,
}

/// 哪一條輸出。
#[derive(Clone, Copy)]
enum Pipe {
    Stdout,
    Stderr,
}

type Piece = (Pipe, io::Result<Vec<u8>>);

/// 另一條執行緒送輸入，送完關掉。寫不進去（它提早結束）不算錯，看它的結束碼。
fn send(child: &mut Child, input: Option<Vec<u8>>) -> io::Result<()> {
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        thread::Builder::new().spawn(move || {
            let _ = stdin.write_all(&input);
        })?;
    }
    Ok(())
}

/// 收輸出、等它結束，到 `deadline` 為止。時限到回 `None`，`got` 裡是已經收到結尾的那幾條。
fn collect<T: Clone + Send + 'static>(
    child: &mut Child,
    deadline: Instant,
    got: &mut Got,
    hold: &T,
    max: Option<usize>,
) -> io::Result<Option<ExitStatus>> {
    let (tx, rx) = mpsc::channel();
    let mut open = 0;
    if let Some(from) = child.stdout.take() {
        let most = max.map_or(u64::MAX, |m| m as u64 + 1);
        read_all(Pipe::Stdout, from.take(most), tx.clone(), hold.clone())?;
        open += 1;
    }
    if let Some(from) = child.stderr.take() {
        read_all(Pipe::Stderr, from, tx.clone(), hold.clone())?;
        open += 1;
    }
    drop(tx);
    for _ in 0..open {
        let Some((pipe, bytes)) = next(&rx, deadline)? else {
            return Ok(None);
        };
        match pipe {
            Pipe::Stdout => got.stdout = Some(bytes?),
            Pipe::Stderr => got.stderr = Some(bytes?),
        }
    }
    let mut pause = Duration::from_millis(1);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(None);
        }
        thread::sleep(pause.min(left));
        pause = (pause * 2).min(LAST_POLL);
    }
}

/// 等下一條輸出收完；時限到回 `None`。
fn next(rx: &Receiver<Piece>, deadline: Instant) -> io::Result<Option<Piece>> {
    match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(piece) => Ok(Some(piece)),
        Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err(io::Error::other("收輸出的那條執行緒不見了"))
        }
    }
}

/// 另一條執行緒把一條輸出收到結尾。先丟掉 `hold` 再交出去：叫的一方拿到結果時，數字已經減回來了。
fn read_all<T: Send + 'static>(
    pipe: Pipe,
    mut from: impl Read + Send + 'static,
    tx: Sender<Piece>,
    hold: T,
) -> io::Result<()> {
    thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        let read = from.read_to_end(&mut bytes);
        drop(from);
        drop(hold);
        let _ = tx.send((pipe, read.map(|_| bytes)));
    })?;
    Ok(())
}

/// 砍掉，交給另一條執行緒等它結束，不在這裡等。那條開不起來就不等了（留一個殭屍程序，比停住好）。
fn give_up<T: Send + 'static>(mut child: Child, kill: fn(&mut Child), hold: T) {
    kill(&mut child);
    let _ = thread::Builder::new().spawn(move || {
        let _ = child.wait();
        drop(hold);
    });
}
