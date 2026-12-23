//! 網頁後端的測試共用：自己用連線送 HTTP，不為測試多加套件。只懂測試用得到的：一次一個請求、`Connection: close`。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// 送出等回覆最多多久。卡住時當場紅，不讓整套測試等。
const WAIT: Duration = Duration::from_secs(10);

pub struct Resp {
    pub code: u16,
    /// 名字一律小寫。
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Resp {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("不是 JSON：{e}：{}", String::from_utf8_lossy(&self.body)))
    }
}

/// 送一個請求。`headers` 沒帶 `Host` 就補本機的。
pub fn send(
    at: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Resp {
    let mut s = connect(at, method, path, headers, body);
    let mut all = Vec::new();
    s.read_to_end(&mut all).unwrap();
    let cut = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8(all[..cut].to_vec()).unwrap();
    let mut lines = head.lines();
    let code = lines.next().unwrap().split(' ').nth(1).unwrap();
    Resp {
        code: code.parse().unwrap(),
        headers: lines
            .map(|l| l.split_once(": ").unwrap())
            .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
            .collect(),
        body: all[cut + 4..].to_vec(),
    }
}

fn connect(
    at: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> TcpStream {
    let mut s = TcpStream::connect(at).unwrap();
    s.set_read_timeout(Some(WAIT)).unwrap();
    let mut head = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
    if !headers.iter().any(|(k, _)| *k == "Host") {
        head.push_str(&format!("Host: {at}\r\n"));
    }
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body.is_empty() {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes()).unwrap();
    s.write_all(body).unwrap();
    s
}

pub fn get(at: SocketAddr, path: &str) -> Resp {
    send(at, "GET", path, &[], b"")
}

/// 送 JSON，過 `after` 就掛斷、不等回覆（像瀏覽器送出後馬上重新整理）。
pub fn post_and_hang_up(at: SocketAddr, path: &str, key: &str, body: &Value, after: Duration) {
    let headers = [("Content-Type", "application/json"), ("X-Now-Key", key)];
    let s = connect(at, "POST", path, &headers, body.to_string().as_bytes());
    std::thread::sleep(after);
    drop(s);
}

/// 送 JSON；`key` 是配對拿到的鑰匙。
pub fn post(at: SocketAddr, path: &str, key: Option<&str>, body: &Value) -> Resp {
    let mut headers = vec![("Content-Type", "application/json")];
    headers.extend(key.map(|k| ("X-Now-Key", k)));
    send(at, "POST", path, &headers, body.to_string().as_bytes())
}

pub fn home(at: SocketAddr, key: Option<&str>) -> Value {
    let headers: Vec<(&str, &str)> = key.map(|k| ("X-Now-Key", k)).into_iter().collect();
    let res = send(at, "GET", "/api/home", &headers, b"");
    assert_eq!(res.code, 200, "{}", String::from_utf8_lossy(&res.body));
    res.json()
}

/// 一條開著的通知線。
pub struct Line(BufReader<TcpStream>);

impl Line {
    /// 開好才回：等到回應的標頭都收完，這時後端一定已經訂閱了。
    pub fn open(at: SocketAddr) -> Line {
        let mut r = BufReader::new(connect(at, "GET", "/api/events", &[], b""));
        let mut line = String::new();
        while line != "\r\n" {
            line.clear();
            assert!(r.read_line(&mut line).unwrap() > 0, "通知線還沒開好就斷了");
        }
        Line(r)
    }

    /// `within` 之內收到一則「有變了」花了多久；沒收到回 `None`。
    pub fn changed(&mut self, within: Duration) -> Option<Duration> {
        let began = Instant::now();
        loop {
            let left = within.checked_sub(began.elapsed())?;
            let left = left.max(Duration::from_millis(1));
            self.0.get_ref().set_read_timeout(Some(left)).unwrap();
            let mut line = String::new();
            match self.0.read_line(&mut line) {
                Ok(0) | Err(_) => return None,
                Ok(_) if line.trim_end() == "event: changed" => return Some(began.elapsed()),
                Ok(_) => {}
            }
        }
    }

    /// 那一頭收掉這條線了。
    pub fn closed(mut self) -> bool {
        self.0.get_ref().set_read_timeout(Some(WAIT)).unwrap();
        self.0.read_to_end(&mut Vec::new()).is_ok()
    }
}
