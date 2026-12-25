//! 網頁後端：新首頁在瀏覽器裡打開的那一頁、它要的資料、它送來的按鈕，都由這裡收發。跑在控制程式（`foreman run`）裡面，
//! 自己一條執行緒，不佔巡查的時間；掛了或起不來，巡查照跑。
//!
//! | 網址 | 做什麼 | 要鑰匙嗎 |
//! |---|---|---|
//! | `GET /`、`/css/…`、`/js/…`、`/assets/…` | 編進執行檔的網頁檔（`files.rs`） | 不用 |
//! | `GET api/home` | 整包首頁資料（`source.rs` 接到 `data/`），蓋上這裡才知道的六欄 | 不用；帶了會寫「配過了」 |
//! | `GET api/events` | 有變動就說一聲（`events.rs`） | 不用 |
//! | `GET api/panel`、`GET api/file` | 一件工作的面板、產出的檔 | 不用 |
//! | `GET healthz` | 控制程式好不好，一句純文字，給這台電腦上的小檢查用（`healthz`） | 不用 |
//! | `POST api/pair` | 拿配對碼換鑰匙（`pair.rs`） | 用碼換 |
//! | `POST api/press` | 按鈕送出。這裡只有門，過得了交給 `press/`（按鈕處理表、防連按、回應） | 要 |
//!
//! 每個請求先過這幾道（`guard`）：
//! - 網址的主機名要是 `127.0.0.1` 或 `localhost`。只綁在本機還不夠：別的網站可以把自己的網域指到 127.0.0.1，
//!   讓你的瀏覽器替它讀這裡的資料，那時主機名會是它的網域。埠號不比：遠端連線轉送時你那台的埠可能不一樣。
//! - `POST` 要是 `application/json`。別的網站要你的瀏覽器跨站送 JSON，瀏覽器會先來問准不准，這裡不答，就送不出來。
//! - `POST` 帶了來源（`Origin`，瀏覽器自己加、網頁改不了）的，要剛好是這一頁自己的網址（`same_origin`）。跟主機名那欄比、
//!   不跟自己的埠比：遠端轉送時埠可能不一樣，瀏覽器的這兩欄一定同一個埠。沒帶的（不是瀏覽器）照收，照舊要鑰匙。
//!
//! 每個回應（含找不到、出錯）都帶 `web/security-headers.json` 那幾個標頭，開發用的假後端讀同一份。
//!
//! 刻意不處理：埠被佔不重試（重試也是被佔），印一行、巡查照跑；讀資料檔出錯不重試，照格式回 503 或 `server`。

pub mod data;
pub mod events;
pub mod files;
pub mod pair;
pub mod press;
pub mod source;

use crate::cmd_job;
use crate::cmd_table::say;
use crate::store::read::Reader;
use crate::store::writer::{Handle, Writer};
use crate::store::{Changed, Millis, StoreError};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Query, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use events::Msg;
use files::{FileAsk, Got, PanelAsk};
use pair::{Pairing, Redeem};
use serde_json::{Value, json};
use source::{FORMAT, Miss, Source};
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::sync::oneshot;

/// 沒給 `--web-port` 時用的埠。舊的看板網頁用 7331，兩個同時開互不干擾。
pub const DEFAULT_PORT: u16 = 7341;

/// 測試環境那套的埠。正本在 `scripts/stage.sh` 的 `WEB_PORT`（tests/guard_control.rs 比著）。
pub const STAGE_PORT: u16 = 7345;

/// 送來的內容最多多大；開發用的假後端一樣。按鈕送出最長的是使用者打的一段字。
const MAX_BODY: usize = 64 * 1024;

/// 停的時候最多等做到一半的請求多久。為什麼 2 秒：正常的請求（讀資料檔、等寫入回覆）幾毫秒就完，
/// 等滿上限的只有送到一半就沒下文的連線；停控制程式（換新版、Ctrl-C）多等的就是這段，再長人會覺得卡住。
/// 常看到正常的請求停的時候被切斷（畫面寫連不上、按鈕沒送到）才放寬；收緊不必，這是上限不是固定要等。
const STOP_WAIT: Duration = Duration::from_secs(2);

/// 帶鑰匙的標頭（格式說明「配對」定的）。
const KEY: &str = "x-now-key";

/// 按鈕關著時畫面寫的原因。
pub const OFF_RAW: &str = "在你自己的終端機下 foreman web pair，會打開按鈕並給你配對碼。";

/// 先綁好埠（只綁本機）。在起執行緒之前做，綁不上當場就知道。給 0 隨便挑一個空的。
pub fn bind(port: u16) -> Result<(TcpListener, SocketAddr), String> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .and_then(|l| {
            l.set_nonblocking(true)?;
            let at = l.local_addr()?;
            Ok((l, at))
        })
        .map_err(|e| format!("綁不上 127.0.0.1:{port}：{e}"))
}

pub fn url(at: SocketAddr) -> String {
    format!("http://{at}/")
}

/// 起網頁後端要的東西。
pub struct Setup {
    pub db: PathBuf,
    pub source: Box<dyn Source>,
    pub pairing: Arc<Pairing>,
    pub clock: fn() -> Millis,
}

struct App {
    db: PathBuf,
    /// 沒給 `--db` 時會用的資料檔。
    usual_db: Option<PathBuf>,
    handle: Handle,
    source: Box<dyn Source>,
    pairing: Arc<Pairing>,
    clock: fn() -> Millis,
    boot: String,
    events: events::Sender,
    headers: Vec<(HeaderName, HeaderValue)>,
    dedupe: Arc<press::dedupe::Dedupe>,
}

/// 跑著的網頁後端。丟掉時停下：先收掉通知線、不再收新的，做到一半的最多等 2 秒。
/// 借著 `Writer`，一定比它先丟：反過來的話，做到一半的配對會寫不進去。
pub struct Web<'w> {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
    _writer: PhantomData<&'w Writer>,
}

impl<'w> Web<'w> {
    /// 失敗回給人看的一句話。
    pub fn start(
        listener: TcpListener,
        writer: &'w Writer,
        setup: Setup,
    ) -> Result<Web<'w>, String> {
        let handle = writer.handle();
        let to = events::channel();
        let changes = handle.subscribe().map_err(|e| e.to_string())?;
        events::relay(changes, to.clone()).map_err(|e| format!("起不了通知的執行緒：{e}"))?;
        // 防連按記下的成功：這件變成更新的版本就清掉（`press/dedupe.rs`）。寫入的執行緒停了，通知線收掉，這條跟著結束。
        let dedupe = Arc::new(press::dedupe::Dedupe::new());
        let clears = handle.subscribe().map_err(|e| e.to_string())?;
        let d = Arc::clone(&dedupe);
        std::thread::Builder::new()
            .name("foreman-web-dedupe".to_string())
            .spawn(move || {
                for c in clears {
                    if let Changed::Job { job, version } = c {
                        d.changed(job, version);
                    }
                }
            })
            .map_err(|e| format!("起不了防連按的執行緒：{e}"))?;
        if let Some(more) = setup.source.changes() {
            events::relay(more, to.clone()).map_err(|e| format!("起不了通知的執行緒：{e}"))?;
        }
        let app = Arc::new(App {
            db: setup.db,
            usual_db: cmd_job::db_path(
                None,
                std::env::var_os("XDG_DATA_HOME"),
                std::env::var_os("HOME"),
            ),
            handle,
            source: setup.source,
            pairing: setup.pairing,
            clock: setup.clock,
            boot: pair::boot_id((setup.clock)()).map_err(|e| e.to_string())?,
            events: to.clone(),
            headers: security_headers()?,
            dedupe,
        });
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .map_err(|e| format!("起不了網頁後端：{e}"))?;
        let listener = {
            let _inside = rt.enter();
            tokio::net::TcpListener::from_std(listener)
                .map_err(|e| format!("起不了網頁後端：{e}"))?
        };
        let (stop, stopped) = oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("foreman-web".to_string())
            .spawn(move || {
                rt.block_on(serve(listener, router(app), to, stopped));
                // 還在等寫入回覆的那幾個：寫入的執行緒比這裡晚停，很快就回來。
                rt.shutdown_timeout(STOP_WAIT);
            })
            .map_err(|e| format!("起不了網頁後端的執行緒：{e}"))?;
        Ok(Web {
            stop: Some(stop),
            thread: Some(thread),
            _writer: PhantomData,
        })
    }
}

impl Drop for Web<'_> {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

async fn serve(
    listener: tokio::net::TcpListener,
    router: Router,
    to: events::Sender,
    stopped: oneshot::Receiver<()>,
) {
    let (tell, told) = oneshot::channel::<()>();
    let serving = axum::serve(listener, router).with_graceful_shutdown(async move {
        let _ = told.await;
    });
    let task = tokio::spawn(serving.into_future());
    // `stop` 被丟掉（`Err`）就是叫停。
    let _ = stopped.await;
    // 通知線一直開著，不先收掉的話每次停都要等滿 2 秒。
    let _ = to.send(Msg::Stop);
    let _ = tell.send(());
    let _ = tokio::time::timeout(STOP_WAIT, task).await;
}

fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/api/home", get(home))
        .route("/api/events", get(watch))
        .route("/api/panel", get(panel))
        .route("/api/file", get(file))
        .route("/healthz", get(healthz))
        .route("/api/pair", post(redeem))
        .route("/api/press", post(press))
        .fallback(page)
        // 最外層：上面每一種回應（含找不到、方法不對）都會經過。
        .layer(middleware::from_fn_with_state(Arc::clone(&app), guard))
        .with_state(app)
}

/// 好的回 200 `ok`；巡查停住回 503 `stalled <停了幾秒>`；同一件事一直做不成回 503 `trouble`。兩個都有時寫停住。
/// 不開資料檔、不寫是哪件工作。
async fn healthz(State(app): State<Arc<App>>) -> Response {
    let now = (app.clock)();
    let gate = app.source.gate();
    if let Some(since) = gate.as_ref().and_then(|g| g.stalled_since(now)) {
        let text = format!("stalled {}", (now - since) / 1_000);
        return (StatusCode::SERVICE_UNAVAILABLE, text).into_response();
    }
    if gate.is_some_and(|g| g.trouble().is_some()) {
        return (StatusCode::SERVICE_UNAVAILABLE, "trouble").into_response();
    }
    "ok".into_response()
}

fn security_headers() -> Result<Vec<(HeaderName, HeaderValue)>, String> {
    let all: BTreeMap<String, String> =
        serde_json::from_str(files::HEADERS).map_err(|e| format!("安全標頭那份設定讀不懂：{e}"))?;
    all.iter()
        .map(|(k, v)| {
            let name = HeaderName::from_bytes(k.as_bytes()).map_err(|e| format!("{k}：{e}"))?;
            let value = HeaderValue::from_str(v).map_err(|e| format!("{k}：{e}"))?;
            Ok((name, value))
        })
        .collect()
}

/// 主機名去掉埠號後是不是本機。沒帶、帶兩個都不算。
fn local(headers: &HeaderMap) -> bool {
    let mut all = headers.get_all(header::HOST).iter();
    let (Some(host), None) = (all.next(), all.next()) else {
        return false;
    };
    let Ok(host) = host.to_str() else {
        return false;
    };
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")
}

/// 沒帶來源，或剛好帶一個、等於 `http://` 加主機名那欄。別的網址、別的埠、`null`、帶兩個都不算。
/// 拿掉 tests/web_server.rs「別的網頁送的進不來」會紅。
fn same_origin(headers: &HeaderMap) -> bool {
    let mut all = headers.get_all(header::ORIGIN).iter();
    let (one, more) = (all.next(), all.next());
    let Some(origin) = one else {
        return true;
    };
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
    match (origin.to_str(), host, more) {
        (Ok(origin), Some(host), None) => origin.eq_ignore_ascii_case(&format!("http://{host}")),
        _ => false,
    }
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
}

/// 每個請求的門，與每個回應的標頭。
async fn guard(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    let posting = req.method() == Method::POST;
    let mut res = if !local(req.headers()) {
        if posting {
            say("網頁：送出被擋（網址的主機名不是本機）");
        }
        (StatusCode::FORBIDDEN, "只收從本機網址打開的網頁").into_response()
    } else if posting && !same_origin(req.headers()) {
        say("網頁：送出被擋（從別的網頁送的）");
        (StatusCode::FORBIDDEN, "只收這一頁送出的").into_response()
    } else if posting && !is_json(req.headers()) {
        reply(StatusCode::BAD_REQUEST, server("只收 JSON"))
    } else {
        next.run(req).await
    };
    for (name, value) in &app.headers {
        res.headers_mut().insert(name.clone(), value.clone());
    }
    res
}

fn reply(code: StatusCode, body: Value) -> Response {
    (
        code,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        body.to_string(),
    )
        .into_response()
}

fn server(raw: impl std::fmt::Display) -> Value {
    json!({"format": FORMAT, "ok": false, "error": "server", "raw": raw.to_string()})
}

fn refused(reason: &str, raw: &str) -> Value {
    json!({"format": FORMAT, "ok": false, "error": "refused", "reason": reason, "raw": raw})
}

fn missed(miss: Miss) -> Response {
    match miss {
        Miss::NotFound(raw) => reply(
            StatusCode::NOT_FOUND,
            json!({"format": FORMAT, "ok": false, "error": "not_found", "raw": raw}),
        ),
        Miss::Server(raw) => reply(StatusCode::INTERNAL_SERVER_ERROR, server(raw)),
    }
}

fn key_of(headers: &HeaderMap) -> Option<String> {
    headers.get(KEY)?.to_str().ok().map(str::to_string)
}

/// 讀資料檔、等寫入回覆都會擋住，放到旁邊的執行緒做，這條才能繼續收別的請求。每次開一條只讀的連線（幾毫秒）。
async fn aside<T: Send + 'static>(
    app: &Arc<App>,
    work: impl FnOnce(&App, &Reader) -> Result<T, StoreError> + Send + 'static,
) -> Result<T, String> {
    let app = Arc::clone(app);
    tokio::task::spawn_blocking(move || {
        let reader = Reader::open(&app.db)?;
        work(&app, &reader)
    })
    .await
    .map_err(|e| format!("做到一半當掉了：{e}"))?
    .map_err(|e| e.to_string())
}

async fn page(req: Request) -> Response {
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return (StatusCode::METHOD_NOT_ALLOWED, "只收 GET").into_response();
    }
    let path = req.uri().path();
    match files::find(path) {
        Some((kind, body)) => ([(header::CONTENT_TYPE, kind)], body).into_response(),
        None if path.starts_with("/api/") => missed(Miss::NotFound("沒有這個網址".to_string())),
        None => (StatusCode::NOT_FOUND, "找不到").into_response(),
    }
}

/// 〔帶我討論〕複製的那句要的兩個位置：這支程式，與資料檔。資料檔就是平常那個時給 null，那句不必帶 `--db`。
/// 給完整路徑：貼到的新對話開在別的資料夾，相對路徑會指到別處。
pub fn discuss(db: &Path, usual: Option<&Path>) -> Value {
    let db = std::path::absolute(db).unwrap_or_else(|_| db.to_path_buf());
    let other = usual != Some(db.as_path());
    json!({"exe": cmd_job::discuss::exe(), "db": other.then(|| db.to_string_lossy())})
}

async fn home(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let key = key_of(&headers);
    let got = aside(&app, move |app, reader| {
        let mut all = app.source.home(reader, (app.clock)())?;
        let open = reader.web_state()?.buttons_open;
        all["boot"] = json!(app.boot);
        all["paired"] = json!(pair::valid(reader, key.as_deref())?);
        all["buttons_open"] = json!(open);
        all["buttons_off_raw"] = json!((!open).then_some(OFF_RAW));
        all["web_version"] = json!(files::version());
        all["discuss"] = discuss(&app.db, app.usual_db.as_deref());
        Ok(all)
    })
    .await;
    match got {
        Ok(all) => reply(StatusCode::OK, all),
        Err(why) => reply(StatusCode::SERVICE_UNAVAILABLE, server(why)),
    }
}

async fn watch(State(app): State<Arc<App>>) -> Response {
    events::stream(&app.events).into_response()
}

async fn panel(
    State(app): State<Arc<App>>,
    ask: Result<Query<PanelAsk>, axum::extract::rejection::QueryRejection>,
) -> Response {
    let Some(ask) = ask.ok().and_then(|Query(q)| q.pick()) else {
        return missed(Miss::NotFound(
            "沒說要哪件工作、哪份改版報告、哪則回報、哪天的每日整理或哪份早會稿".to_string(),
        ));
    };
    let got = aside(&app, move |app, reader| {
        Ok(app.source.panel(reader, ask, (app.clock)()))
    })
    .await;
    match got.unwrap_or_else(|why| Err(Miss::Server(why))) {
        Ok(all) => reply(StatusCode::OK, all),
        Err(miss) => missed(miss),
    }
}

async fn file(
    State(app): State<Arc<App>>,
    ask: Result<Query<FileAsk>, axum::extract::rejection::QueryRejection>,
) -> Response {
    let Ok(Query(ask)) = ask else {
        return missed(Miss::NotFound("沒說要哪件工作的哪個檔".to_string()));
    };
    let got = aside(&app, move |app, reader| {
        Ok(files::read(app.source.as_ref(), reader, &ask))
    })
    .await;
    match got.unwrap_or_else(|why| Err(Miss::Server(why))) {
        Ok(Got::Json(all)) => reply(StatusCode::OK, all),
        Ok(Got::Image(kind, body)) => ([(header::CONTENT_TYPE, kind)], body).into_response(),
        Err(miss) => missed(miss),
    }
}

/// 送來的內容讀成一個物件。
async fn sent(body: Body) -> Result<Value, Response> {
    let bad = |why: &str| reply(StatusCode::BAD_REQUEST, server(why));
    let body = to_bytes(body, MAX_BODY)
        .await
        .map_err(|_| bad("送出內容太大或沒送完"))?;
    let all: Value = serde_json::from_slice(&body).map_err(|_| bad("送出內容不是 JSON"))?;
    if all.is_object() {
        Ok(all)
    } else {
        Err(bad("送出內容不是物件"))
    }
}

async fn redeem(State(app): State<Arc<App>>, body: Body) -> Response {
    let all = match sent(body).await {
        Ok(all) => all,
        Err(res) => return res,
    };
    let code = all["code"].as_str().unwrap_or_default().to_string();
    let got = aside(&app, move |app, reader| {
        app.pairing.redeem(&app.handle, reader, &code)
    })
    .await;
    let no = |error: &str| json!({"format": FORMAT, "ok": false, "error": error});
    let body = match got {
        Ok(Redeem::Paired(key)) => {
            say("網頁：配好一個瀏覽器");
            json!({"format": FORMAT, "ok": true, "key": key, "boot": app.boot})
        }
        Ok(Redeem::ButtonsOff) => no("buttons_off"),
        Ok(Redeem::Locked) => no("locked"),
        Ok(Redeem::CodeUsed) => no("code_used"),
        Ok(Redeem::BadCode(n)) => {
            say(&format!("網頁：配對碼不對（第 {n} 次）"));
            if n >= pair::MAX_FAILS {
                say(&format!("網頁：猜錯 {n} 次，先不收新的配對"));
            }
            no("bad_code")
        }
        Err(why) => return reply(StatusCode::INTERNAL_SERVER_ERROR, server(why)),
    };
    reply(StatusCode::OK, body)
}

/// 按鈕送出。順序：（主機名、JSON 在 `guard`）→ 內容讀得懂 → 鑰匙有效 → 按鈕開著 → 交給 `press::handle`。
async fn press(State(app): State<Arc<App>>, headers: HeaderMap, body: Body) -> Response {
    let all = match sent(body).await {
        Ok(all) => all,
        Err(res) => return res,
    };
    let key = key_of(&headers);
    let gate = aside(&app, move |_, reader| {
        Ok((
            reader.web_state()?.buttons_open,
            pair::valid(reader, key.as_deref())?,
        ))
    })
    .await;
    let said = |why: &str| say(&format!("網頁：按鈕送出被擋（{why}）"));
    let body = if all["format"] != json!(FORMAT) {
        refused("failed", "這一頁是舊版的，重新整理再按")
    } else if !all["button"].is_string() || !all["action"].is_string() {
        refused("failed", "送出的內容沒寫是哪顆按鈕、哪個動作")
    } else {
        match gate {
            Err(why) => return reply(StatusCode::INTERNAL_SERVER_ERROR, server(why)),
            Ok((_, false)) => {
                said("沒配對");
                json!({"format": FORMAT, "ok": false, "error": "not_paired"})
            }
            // 關按鈕時鑰匙一起作廢，所以平常走不到；留著，不讓「鑰匙有效」等於「按鈕開著」只靠別處沒寫錯。
            Ok((false, true)) => {
                said("按鈕沒開");
                refused("buttons_off", OFF_RAW)
            }
            Ok((true, true)) => return press::handle(&app, all).await,
        }
    };
    reply(StatusCode::OK, body)
}
