//! 一行指令裡用 `curl`、`wget`、`http`、`https`、`xh` 送出去的要求：對哪台主機、哪個埠、是不是寫入（`requests`）。
//! 不知道哪台主機該擋，那由用它的規則決定（`github.rs`）。純函式。
//!
//! 看不出來的：參數寫在設定檔裡（`curl -K`）、用 `--connect-to` 或 `Host:` 改去別台、`httpie` 從標準輸入讀內容。

use super::shell::{Call, Line, Part, Word, flags};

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

/// `curl` 8.5 常用的帶值旗標。漏了的，它的值會被當成多一個網址：值看不出來時多擋一次，不會漏放。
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
    "--connect-to",
    "--cert-type",
    "--capath",
    "--continue-at",
    "--dump-header",
    "--interface",
    "--limit-rate",
    "--max-filesize",
    "--max-redirs",
    "--netrc-file",
    "--noproxy",
    "--output-dir",
    "--proxy-header",
    "--proxy-user",
    "--range",
    "--retry-delay",
    "--retry-max-time",
    "--speed-limit",
    "--speed-time",
    "--unix-socket",
    "--variable",
    "--expand-request",
    "--etag-compare",
    "--etag-save",
    "--oauth2-bearer",
    "--proto",
    "--stderr",
    "--trace",
    "--trace-ascii",
    "--url-query",
];
/// `wget` 1.21 常用的帶值旗標。決定方法、內容的（`--execute`、`--method`、`--post-*`、`--body-*`）漏了會漏放，其他的只會多擋。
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
    "--execute",
    "--directory-prefix",
    "--timeout",
    "--tries",
    "--wait",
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
/// `httpie` 與 `xh` 常用的帶值旗標（照文件，沒實際跑過）。漏了的，它的值會被當成網址、真的網址就沒看到，會漏放：
/// 遇到新的要加進來。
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
    let writes = list
        .iter()
        .any(|f| match f.name.replace("--expand-", "--").as_str() {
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
    let url = list.iter().filter(|f| short_for(&f.name, "--url"));
    urls.extend(url.filter_map(|f| f.value.clone()));
    let writes = writes || (call.sure && hidden_flag(&call.args, CURL_VALUED, urls.len()));
    request(&urls, writes)
}

fn wget(call: &Call) -> Request {
    let args = spelled(&call.args, &["--execute"]);
    let (list, urls) = flags(&args, WGET_VALUED);
    let writes = list.iter().any(|f| {
        f.name.starts_with("--post")
            || f.name.starts_with("--body")
            || (short_for(&f.name, "--method") && !reads(f.value.as_ref()))
            || ((f.name == "-e" || f.name == "--execute") && sets_body(f.value.as_ref()))
    });
    request(
        &urls,
        writes || (call.sure && hidden_flag(&call.args, WGET_VALUED, urls.len())),
    )
}

/// `wget -e 設定`：`post_data=…`、`body_file=…`、`method=…`（wget 不管大小寫、`_` 與 `-`）；整個看不出來也算。
fn sets_body(setting: Option<&Word>) -> bool {
    let text = setting.map(Word::starts).unwrap_or_default();
    let text = text.to_ascii_lowercase().replace(['_', '-', ' '], "");
    let get = ["method=get", "method=head"].contains(&text.as_str());
    text.is_empty()
        || (!get
            && ["post", "body", "method"]
                .iter()
                .any(|k| text.starts_with(k)))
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

/// 有一個看不出來、可能是 `-XPUT` 的旗標：開頭是 `-` 的（`-$A`、`--$A`）一定是旗標；
/// 整個看不出來的，除了它還有別的參數才算（`others` 是旗標以外的參數共幾個），只有一個時當它是網址。
pub fn hidden_flag(args: &[Word], valued: &[&str], others: usize) -> bool {
    let end = args.iter().position(|w| w.is("--")).unwrap_or(args.len());
    let (list, rest) = flags(&args[..end], valued);
    let unknown = list.iter().filter(|f| f.name.is_empty()).count();
    let whole = (rest.iter()).filter(|w| w.parts().first() == Some(&Part::Unknown));
    let dashed = unknown > whole.count() || list.iter().any(|f| f.name == "--");
    dashed || (unknown > 0 && others > 1)
}

/// 長選項的縮寫換成全名（`--fil x` → `--file x`），後面的值才接得上。
pub fn spelled(args: &[Word], longs: &[&str]) -> Vec<Word> {
    let one = |w: &Word| {
        let head = w.starts();
        let name = head.split('=').next().unwrap_or_default();
        let full = longs.iter().find(|full| short_for(name, full));
        match full.filter(|_| !longs.contains(&name)) {
            Some(full) => Word::new(full).join("", &w.after(name).unwrap_or_default()),
            None => w.clone(),
        }
    };
    args.iter().map(one).collect()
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
    if let Some(i) = chars
        .iter()
        .position(|p| is(p, ":/"))
        .filter(|i| is(&chars[*i], ":"))
    {
        let slashes = chars[i + 1..].iter().take_while(|p| is(p, "/")).count();
        let scheme = Word::from_parts(chars[..i].iter().cloned()).text();
        let web =
            scheme.is_some_and(|t| ["http", "https"].contains(&t.to_ascii_lowercase().as_str()));
        // `https:/主機`、`https:///主機` curl 都收。
        if slashes > 1 || (web && slashes == 1) {
            chars.drain(..=i + slashes);
        }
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
