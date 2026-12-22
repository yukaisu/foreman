//! 一行指令裡用 `curl`、`wget`、`http`、`https`、`xh` 送出去的要求：對哪台主機、哪個埠、是不是寫入（`requests`）。
//! 不知道哪台主機該擋，那由用它的規則決定（`github.rs`）。純函式。
//!
//! 看不出來的：參數寫在設定檔裡（`curl -K`）、用 `--connect-to` 或 `Host:` 改去別台、`httpie` 從標準輸入讀內容。

use super::shell::{Call, Flag, Line, Part, Word, flags};

/// 一次要求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// 網址裡的主機，不含帳號與埠；一次給好幾個網址就有好幾台。
    pub hosts: Vec<Word>,
    /// 網址裡寫的埠（給好幾個網址時是第一個有寫的）。
    pub port: Option<Word>,
    /// 會改東西：方法不是 GET／HEAD，或帶了要送出的內容；可能是也算。
    pub writes: bool,
}

/// `curl` 帶值的旗標：漏了長的只會把它的值也當成網址。
const CURL_VALUED: &[&str] = &[
    "-A",
    "-b",
    "-c",
    "-C",
    "-d",
    "-D",
    "-e",
    "-E",
    "-F",
    "-H",
    "-K",
    "-m",
    "-o",
    "-P",
    "-Q",
    "-r",
    "-t",
    "-T",
    "-u",
    "-U",
    "-w",
    "-x",
    "-X",
    "-y",
    "-Y",
    "-z",
    "--cacert",
    "--cert",
    "--config",
    "--connect-timeout",
    "--cookie",
    "--cookie-jar",
    "--data",
    "--data-ascii",
    "--data-binary",
    "--data-raw",
    "--data-urlencode",
    "--form",
    "--form-string",
    "--header",
    "--json",
    "--key",
    "--max-time",
    "--output",
    "--proxy",
    "--referer",
    "--request",
    "--resolve",
    "--retry",
    "--upload-file",
    "--url",
    "--user",
    "--user-agent",
    "--write-out",
];
const WGET_VALUED: &[&str] = &[
    "-a",
    "-A",
    "-B",
    "-D",
    "-e",
    "-i",
    "-I",
    "-l",
    "-o",
    "-O",
    "-P",
    "-Q",
    "-R",
    "-t",
    "-T",
    "-U",
    "-w",
    "-X",
    "--body-data",
    "--body-file",
    "--header",
    "--method",
    "--output-document",
    "--password",
    "--post-data",
    "--post-file",
    "--referer",
    "--user",
    "--user-agent",
];
const HTTP_VALUED: &[&str] = &[
    "-a",
    "-A",
    "-o",
    "-p",
    "-s",
    "--auth",
    "--auth-type",
    "--output",
    "--print",
    "--proxy",
    "--raw",
    "--session",
    "--timeout",
    "--verify",
];

pub fn requests(line: &Line) -> Vec<Request> {
    let mut out = Vec::new();
    for call in line.calls("curl") {
        out.push(curl(&call));
    }
    for call in line.calls("wget") {
        out.push(wget(&call));
    }
    // 這幾個只看確定的：`$X 甲 網址` 照它們的讀法「甲」就是方法，什麼都會變成寫入。
    for name in ["http", "https", "xh", "xhs"] {
        let sure = line.calls(name).into_iter().filter(|c| c.sure);
        out.extend(sure.map(|c| http(&c.args)));
    }
    out
}

fn curl(call: &Call) -> Request {
    let (list, mut urls) = flags(&call.args, CURL_VALUED);
    let get = list.iter().any(|f| f.name == "-G" || f.name == "--get");
    let writes = list.iter().any(|f| match f.name.as_str() {
        "-X" | "--request" => !reads(f.value.as_ref()),
        "-d" => !get,
        "-F" | "-T" | "-K" => true,
        name if name.starts_with("--data") || short_for(name, "--data") => !get,
        name => {
            name.starts_with("--form")
                || ["--request", "--json", "--form", "--upload-file", "--config"]
                    .iter()
                    .any(|full| short_for(name, full))
        }
    });
    let writes = writes || (call.sure && hidden_flag(&list, &urls));
    let url = list.iter().filter(|f| short_for(&f.name, "--url"));
    urls.extend(url.filter_map(|f| f.value.clone()));
    request(&urls, writes)
}

fn wget(call: &Call) -> Request {
    let (list, urls) = flags(&call.args, WGET_VALUED);
    let writes = list.iter().any(|f| {
        f.name.starts_with("--post")
            || f.name.starts_with("--body")
            || (short_for(&f.name, "--method") && !reads(f.value.as_ref()))
    });
    request(&urls, writes || (call.sure && hidden_flag(&list, &urls)))
}

/// `http [方法] 網址 [項目…]`；項目 `鍵=值`、`鍵:=值`、`鍵@檔` 是要送出的內容，`鍵==值`（查詢）、`鍵:值`（標頭）不是。
fn http(args: &[Word]) -> Request {
    let (list, mut rest) = flags(args, HTTP_VALUED);
    let method = rest.first().filter(|_| rest.len() > 1).cloned();
    let method = method.filter(|w| match w.text() {
        Some(t) => t.chars().all(|c| c.is_ascii_alphabetic()),
        None => w.starts().is_empty(),
    });
    if method.is_some() {
        rest.remove(0);
    }
    let sends = |w: &Word| {
        let text = w.starts();
        let at = text.find([':', '=', '@']).unwrap_or(text.len());
        let mark = &text[at..];
        mark.starts_with(":=")
            || mark.starts_with('@')
            || (mark.starts_with('=') && !mark.starts_with("=="))
    };
    let writes = list.iter().any(|f| f.name == "--raw")
        || method.is_some_and(|m| !reads(Some(&m)))
        || rest.iter().skip(1).any(sends);
    rest.truncate(1);
    request(&rest, writes)
}

/// 方法確定是 GET 或 HEAD。
pub fn reads(method: Option<&Word>) -> bool {
    let text = method.and_then(Word::text).unwrap_or_default();
    ["GET", "HEAD"].iter().any(|m| text.eq_ignore_ascii_case(m))
}

/// 除了網址還有一個看不出來的字：可能是 `-XPUT`。只有一個時當它是網址。
pub fn hidden_flag(list: &[Flag], rest: &[Word]) -> bool {
    rest.len() > 1 && list.iter().any(|f| f.name.is_empty())
}

/// `name` 是 `full` 或它的縮寫（`--req`）；這幾支程式與 git 都收長旗標的縮寫。
pub fn short_for(name: &str, full: &str) -> bool {
    name == full || (name.len() > 3 && name.starts_with("--") && full.starts_with(name))
}

fn request(urls: &[Word], writes: bool) -> Request {
    let list: Vec<(Word, Option<Word>)> = urls.iter().map(place).collect();
    Request {
        port: list.iter().find_map(|(_, port)| port.clone()),
        hosts: list.into_iter().map(|(host, _)| host).collect(),
        writes,
    }
}

/// 網址 → 主機、埠。`http` 的 `:3000/x` 是本機。
fn place(url: &Word) -> (Word, Option<Word>) {
    let mut chars: Vec<Part> = Vec::new();
    for p in url.parts() {
        match p {
            // 網址裡的 `[::1]`、`?a=b` 對不到檔名，shell 會原樣留著。
            Part::Text(t) | Part::Glob(t) => {
                chars.extend(t.chars().map(|c| Part::Text(c.to_string())));
            }
            Part::Unknown => chars.push(Part::Unknown),
        }
    }
    let is = |p: &Part, set: &str| matches!(p, Part::Text(t) if set.contains(t.as_str()));
    let slash = chars.iter().position(|p| is(p, "/"));
    if let Some(i) = slash.filter(|i| *i > 0 && is(&chars[i - 1], ":"))
        && chars.get(i + 1).is_some_and(|p| is(p, "/"))
    {
        chars.drain(..i + 2);
    }
    let end = chars.iter().position(|p| is(p, "/?#\\"));
    chars.truncate(end.unwrap_or(chars.len()));
    if let Some(i) = chars.iter().rposition(|p| is(p, "@")) {
        chars.drain(..=i);
    }
    let colon = chars.iter().rposition(|p| is(p, ":"));
    let inside = chars.iter().rposition(|p| is(p, "]"));
    let port = colon.filter(|i| inside.is_none_or(|end| *i > end));
    let port = port.map(|i| Word::from_parts(chars.drain(i..).skip(1)));
    if chars.is_empty() && port.is_some() {
        return (Word::new("localhost"), port);
    }
    (Word::from_parts(chars), port)
}
