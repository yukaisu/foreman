//! 假的 Google Chat 收件端：測試自己在 127.0.0.1 開，記下收到的每一則字。`cli_notify`、`service_install` 用。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 只防卡死：機器忙時起程式要幾秒。
pub const LIMIT: Duration = Duration::from_secs(40);

/// 假收件端：收下每一則的字，回現在設定的碼；設成 0 時收了不回。
pub struct Chat {
    at: SocketAddr,
    pub code: Arc<AtomicU16>,
    got: Arc<Mutex<Vec<String>>>,
}

impl Chat {
    pub fn open() -> Chat {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let chat = Chat {
            at: listener.local_addr().unwrap(),
            code: Arc::new(AtomicU16::new(200)),
            got: Arc::default(),
        };
        let (code, got) = (Arc::clone(&chat.code), Arc::clone(&chat.got));
        std::thread::spawn(move || {
            let mut silent = Vec::new();
            for s in listener.incoming() {
                let mut s = s.unwrap();
                let Some(body) = body_of(&mut s) else {
                    continue;
                };
                let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let code = code.load(Ordering::SeqCst);
                if code == 0 {
                    silent.push(s);
                } else {
                    let _ = write!(
                        s,
                        "HTTP/1.1 {code} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                }
                let text = body["text"].as_str().unwrap().to_string();
                got.lock().unwrap().push(text);
            }
        });
        chat
    }

    pub fn url(&self, room: &str, token: &str) -> String {
        format!(
            "http://{}/v1/spaces/{room}/messages?key=k&token={token}",
            self.at
        )
    }

    pub fn got(&self) -> Vec<String> {
        self.got.lock().unwrap().clone()
    }

    pub fn wait(&self, n: usize, what: &str) -> Vec<String> {
        until(
            what,
            || self.got().len() >= n,
            || format!("{:#?}", self.got()),
        );
        self.got()
    }
}

/// 一個請求的內文：照 `Content-Length` 收滿。連上又斷掉（送的那支被砍）回 `None`。
fn body_of(s: &mut std::net::TcpStream) -> Option<Vec<u8>> {
    let (mut all, mut buf) = (Vec::new(), [0; 4096]);
    loop {
        let n = s.read(&mut buf).ok().filter(|n| *n > 0)?;
        all.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&all);
        let Some(end) = text.find("\r\n\r\n") else {
            continue;
        };
        let len: usize = text[..end]
            .lines()
            .find_map(|l| l.strip_prefix("Content-Length: "))
            .and_then(|v| v.trim().parse().ok())
            .unwrap();
        if all.len() >= end + 4 + len {
            return Some(all.split_off(end + 4));
        }
    }
}

pub fn until(what: &str, mut ok: impl FnMut() -> bool, why: impl Fn() -> String) {
    let end = Instant::now() + LIMIT;
    while !ok() {
        assert!(Instant::now() < end, "等不到{what}：{}", why());
        std::thread::sleep(Duration::from_millis(20));
    }
}
