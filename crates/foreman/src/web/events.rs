//! 主動通知：控制程式的資料一變，就跟每個開著的網頁說一聲「有變了」（不帶內容），網頁自己再拿一次整包。
//!
//! 走法：寫入的執行緒 → `foreman-web-events` 這條執行緒（把 0.2 秒內的好幾則合成一則）→ 廣播 → 每條開著的通知線。
//! 因為不帶內容，這條線不用鑰匙。
//!
//! 刻意不處理：
//! - 斷線不記、不補送。瀏覽器自己會重連，連上時它會重拿一次整包，斷線期間的變動那時就看到了。
//! - 借用期限過了、晚點提醒到期這類「時間到了才變」的事沒有寫入，不會有通知；網頁自己每 2 分鐘補拿一次。

use crate::store::Changed;
use axum::response::sse::{Event, KeepAlive, Sse};
use std::convert::Infallible;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;
use tokio_stream::wrappers::BroadcastStream;
pub use tokio_stream::wrappers::errors::BroadcastStreamRecvError;
use tokio_stream::{Stream, StreamExt};

/// 第一則之後再收這麼久，併成一則送出。一個動作常常連寫好幾筆，各送一則網頁會連拿好幾次整包；
/// 再長人就感覺得到慢。
const GATHER: Duration = Duration::from_millis(200);

/// 沒有變動時多久送一行空的註解：中間有轉送的程式（遠端連線的埠轉送）時，太久沒字會被它切斷。
const KEEP: Duration = Duration::from_secs(30);

/// 一個網頁沒來得及收、最多替它留幾則。滿了也不會漏：`Lagged` 當成一則「有變了」。
const ROOM: usize = 16;

/// 廣播的內容：有變了，或控制程式要停、通知線請收掉。
#[derive(Debug, Clone, Copy)]
pub enum Msg {
    Changed,
    Stop,
}

pub type Sender = broadcast::Sender<Msg>;

pub fn channel() -> Sender {
    broadcast::channel(ROOM).0
}

/// 起那條合併的執行緒。它等在寫入那邊的通知上，寫入的執行緒結束時跟著結束，所以不必等它：
/// 網頁後端一定比寫入的執行緒先停，等它會互等。
pub fn relay(from: Receiver<Changed>, to: Sender) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("foreman-web-events".to_string())
        .spawn(move || {
            while from.recv().is_ok() {
                let until = Instant::now() + GATHER;
                let gone = loop {
                    let left = until.saturating_duration_since(Instant::now());
                    match from.recv_timeout(left) {
                        Ok(_) => {}
                        Err(RecvTimeoutError::Timeout) => break false,
                        Err(RecvTimeoutError::Disconnected) => break true,
                    }
                };
                // 沒有網頁開著時送不出去，正常。
                let _ = to.send(Msg::Changed);
                if gone {
                    break;
                }
            }
        })
        .map(drop)
}

/// 通知線收到一則廣播之後要不要接著開：真表示送一則「有變了」，假表示收線。
/// 來不及收、被擠掉幾則（`Lagged`）也算有變了，不收線：漏掉的只是「有變了」，網頁重拿整包就補齊。
pub fn keeps_open(got: &Result<Msg, BroadcastStreamRecvError>) -> bool {
    match got {
        Ok(Msg::Stop) => false,
        Ok(Msg::Changed) | Err(BroadcastStreamRecvError::Lagged(_)) => true,
    }
}

/// 一條通知線。`data` 一定要有字：瀏覽器收到空的 `data` 不會叫醒網頁程式。
pub fn stream(to: &Sender) -> Sse<impl Stream<Item = Result<Event, Infallible>> + use<>> {
    let lines = BroadcastStream::new(to.subscribe())
        .map_while(|got| keeps_open(&got).then(|| Ok(Event::default().event("changed").data("1"))));
    Sse::new(lines).keep_alive(KeepAlive::new().interval(KEEP))
}
