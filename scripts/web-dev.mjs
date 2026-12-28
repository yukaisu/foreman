#!/usr/bin/env node
// 新首頁的本機開發伺服器：只送 web/ 底下的檔，每個回應都帶 web/security-headers.json 的標頭。
// 用法：node scripts/web-dev.mjs [--port 7340]（--port 0 是隨便挑一個空的；7340 被佔用就換 7342，7341 是控制程式的）
// 安全標頭各條為什麼這樣設（標頭本身在 web/security-headers.json，JSON 不能寫註解）：
//   default-src 'none'：沒列的一律不准，新加一種資源要明寫。
//   script-src、style-src 'self'：只跑自家檔；不准行內程式與樣式，被塞進畫面的字就算長得像程式也不會跑。
//   img-src 'self' data:：目前只有自家的圖示檔；data: 現在沒用到，是照舊看板的教訓先留著（之前 CSP 沒寫 img-src，圖全被擋），之後要內嵌小圖時用得到，確定用不到可以拿掉。
//   connect-src 'self'：只向自家後端拿資料與送按鈕。
//   font-src 'none'：用系統字，不載字型檔（交付規格第 3 節）。
//   base-uri、form-action、frame-ancestors 'none'：不准改相對網址的基準、不准表單送到別處、不准被別的網頁嵌進去。
//   nosniff：瀏覽器照標頭的類型讀檔，不自己猜；no-referrer：網址不外流；no-store：資料不留在快取。
// 假後端：照格式說明的六個網址回答，資料取自 ?f= 那份情境（只在開發時用，不改任何真資料）：
//   GET  api/home   整包：那份情境的 snapshot；沒有這份情境回 404、error 是 missing。另帶真的控制程式從不送的標頭：
//                   X-Fake-Backend: 1（畫面看到才把按過的結果疊上去）、X-Fake-Now（那份假資料的「現在」）、
//                   X-Fake-Transport: down（那份演連不上）。
//   GET  api/events 有變動的通知：假資料不會變，開著不送。
//   POST api/press  按鈕送出：先找假資料 replies 裡送出內容整筆一樣的，再找按鈕、工作、動作一樣的，
//                   都沒有就回「後端出錯：假資料沒準備這顆的結果」（不假裝完成：試用的人會以為真的改了）。
//                   回之前停 250 毫秒，「處理中…」才看得到。
//   POST api/pair   配對：碼固定 00000000（起伺服器時印在終端機），對了回一把固定的鑰匙與那份情境的開機編號，錯了回 bad_code；
//                   另有三組固定的碼演沒成功：11111111 回「這組用過了」、22222222 回「猜錯太多次」、33333333 回「按鈕沒開」。
//                   刻意不做的：不檢查之後送來的鑰匙、不真的記次數——開發用，伺服器只聽本機，真的擋由接上控制程式的後端做。
//   GET  api/panel  ?job=、?revision=、?report=、?digest=<日期>、?standup=、?prevent=1：從 web/fixtures/panels/<情境>.json 拿面板。
//   GET  api/file   ?job=&name=：同一份的 files；檔名帶 / 或 .. 的一律找不到。
import { createServer } from 'node:http';
import { readFile, readdir, stat } from 'node:fs/promises';
import { dirname, extname, join, normalize, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

export const WEB_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', 'web');

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
};

export async function securityHeaders(root = WEB_ROOT) {
  return JSON.parse(await readFile(join(root, 'security-headers.json'), 'utf8'));
}

export async function fixtureNames(root = WEB_ROOT) {
  const files = await readdir(join(root, 'fixtures'));
  return files
    .filter((f) => f.endsWith('.json') && f !== 'index.json')
    .map((f) => f.slice(0, -'.json'.length))
    .sort();
}

// 把網址路徑換成 web/ 底下的檔；跑出 web/ 或寫法不對回 null。
export function resolvePath(root, rawPath) {
  let p;
  try {
    p = decodeURIComponent(rawPath.split('?')[0]);
  } catch {
    return null;
  }
  if (p.includes('\0') || p.includes('\\')) return null;
  // 跟控制程式一樣：打開網址是新面板，原本的首頁在 /index.html。
  if (p === '/') p += 'work.html';
  const full = normalize(join(root, p));
  if (!full.startsWith(root + sep)) return null;
  return full;
}

// 兩份 JSON 一不一樣：鍵的順序不算。
export function sameJson(a, b) {
  const canon = (v) => (Array.isArray(v) ? v.map(canon) : v && typeof v === 'object' ? Object.fromEntries(Object.keys(v).sort().map((k) => [k, canon(v[k])])) : v);
  return JSON.stringify(canon(a)) === JSON.stringify(canon(b));
}

// 照假資料回按鈕送出（純函式，web-dev.test.mjs 直接測）。
export function pressReply(fx, sent) {
  const replies = Array.isArray(fx.replies) ? fx.replies : [];
  const same = replies.find((r) => sameJson(r.sent, sent));
  if (same) return same.reply;
  const like = replies.find((r) => r.sent.button === sent.button && r.sent.job === sent.job && r.sent.action === sent.action);
  if (like) return like.reply;
  return { format: 4, ok: false, error: 'server', raw: NO_REPLY };
}

export const NO_REPLY = '假資料沒準備這顆的結果';
export const PAIR_CODE = '00000000';
export const PAIR_KEY = 'dev-key-not-secret';
// 演沒成功的碼 → 回的代號；其他碼一律 bad_code。
export const PAIR_BAD = { 11111111: 'code_used', 22222222: 'locked', 33333333: 'buttons_off' };

// 照假資料回配對（純函式，web-dev.test.mjs 直接測）：碼對回鑰匙與那份的開機編號，錯回 PAIR_BAD 那三種或 bad_code。
export function pairReply(fx, sent) {
  if (sent?.code !== PAIR_CODE) return { format: 4, ok: false, error: Object.hasOwn(PAIR_BAD, String(sent?.code)) ? PAIR_BAD[sent.code] : 'bad_code' };
  return { format: 4, ok: true, key: PAIR_KEY, boot: fx.snapshot?.boot ?? null };
}

const MAX_BODY = 64 * 1024;
const notFoundReply = (raw) => ({ format: 4, ok: false, error: 'not_found', raw });

// 讀請求內容：超過 64 KB 回 null。
function readBody(req) {
  return new Promise((ok, fail) => {
    let size = 0;
    const parts = [];
    req.on('data', (c) => {
      size += c.length;
      if (size <= MAX_BODY) parts.push(c);
    });
    req.on('end', () => ok(size > MAX_BODY ? null : Buffer.concat(parts).toString('utf8')));
    req.on('error', fail);
  });
}

async function readJson(file) {
  return JSON.parse(await readFile(file, 'utf8'));
}

// 假網址（api/events 除外，它要一直開著，在 start 裡）。回 {code, body, extra}（extra 是多帶的標頭）或 null（不是 api/ 的網址）。
async function api(req, root, delay) {
  const url = new URL(req.url ?? '/', 'http://x');
  if (!url.pathname.startsWith('/api/')) return null;
  const name = url.searchParams.get('f') || 'normal';
  if (!(await fixtureNames(root)).includes(name)) return { code: 404, body: { ...notFoundReply(`沒有「${name}」這份假資料`), ...(url.pathname === '/api/home' ? { error: 'missing' } : {}) } };
  if (url.pathname === '/api/press' || url.pathname === '/api/pair') {
    if (req.method !== 'POST') return { code: 405, body: { format: 4, ok: false, error: 'server', raw: '只收 POST' } };
    if (!String(req.headers['content-type'] ?? '').toLowerCase().startsWith('application/json')) return { code: 400, body: { format: 4, ok: false, error: 'server', raw: '只收 JSON' } };
    const text = await readBody(req);
    if (text === null) return { code: 400, body: { format: 4, ok: false, error: 'server', raw: '送出內容太大' } };
    let sent;
    try {
      sent = JSON.parse(text);
    } catch {
      return { code: 400, body: { format: 4, ok: false, error: 'server', raw: '送出內容不是 JSON' } };
    }
    if (!sent || typeof sent !== 'object' || Array.isArray(sent)) return { code: 400, body: { format: 4, ok: false, error: 'server', raw: '送出內容不是物件' } };
    const fx = await readJson(join(root, 'fixtures', `${name}.json`));
    const reply = url.pathname === '/api/pair' ? pairReply(fx, sent) : pressReply(fx, sent);
    if (delay) await new Promise((ok) => setTimeout(ok, delay));
    return { code: 200, body: reply };
  }
  if (req.method !== 'GET') return { code: 405, body: { format: 4, ok: false, error: 'server', raw: '只收 GET' } };
  if (url.pathname === '/api/home') {
    const fx = await readJson(join(root, 'fixtures', `${name}.json`));
    const extra = { 'X-Fake-Backend': '1', 'X-Fake-Now': String(fx.now), ...(fx.transport === 'up' ? {} : { 'X-Fake-Transport': 'down' }) };
    return { code: 200, body: fx.snapshot, extra };
  }
  let panels;
  try {
    panels = await readJson(join(root, 'fixtures', 'panels', `${name}.json`));
  } catch {
    return { code: 404, body: notFoundReply('這份情境沒有面板內容') };
  }
  const own = (o, k) => (o && Object.hasOwn(o, k) ? o[k] : undefined);
  if (url.pathname === '/api/panel') {
    // 六種查法，給了好幾個照這個順序取第一個：[網址參數, 面板假資料裡的哪一欄, 回應裡的欄名, 找不到時寫什麼]。
    const KINDS = [
      ['job', 'jobs', 'panel', (v) => `找不到 #${v} 的面板`],
      ['revision', 'revisions', 'revision_panel', (v) => `找不到改版報告 ${v} 的面板`],
      ['report', 'reports', 'report_panel', (v) => `找不到回報 ${v} 的全文`],
      ['digest', 'digests', 'digest_panel', (v) => `找不到 ${v} 的每日整理`],
      ['standup', 'standups', 'standup', (v) => `找不到早會稿 ${v}`],
      ['prevent', 'prevents', 'prevent', () => '這份情境沒有避免再犯的內容'],
    ];
    const kind = KINDS.find(([q]) => url.searchParams.get(q) !== null);
    if (!kind) return { code: 404, body: notFoundReply('沒說要哪件工作、哪份改版報告、哪則回報、哪天的每日整理或哪份早會稿') };
    const [q, field, out, miss] = kind;
    const v = url.searchParams.get(q);
    const found = own(panels[field], v);
    return found ? { code: 200, body: { format: 4, ok: true, [out]: found } } : { code: 404, body: notFoundReply(miss(v)) };
  }
  if (url.pathname === '/api/file') {
    const job = url.searchParams.get('job') ?? '';
    const file = url.searchParams.get('name') ?? '';
    if (!file || /[/\\\0]/.test(file) || file.includes('..')) return { code: 404, body: notFoundReply('檔名不對') };
    const reply = own(panels.files, `${job}/${file}`);
    return reply ? { code: 200, body: reply } : { code: 404, body: notFoundReply(`找不到 ${file}`) };
  }
  return { code: 404, body: notFoundReply('沒有這個網址') };
}

export async function start({ port = 7340, root = WEB_ROOT, delay = 250 } = {}) {
  const headers = await securityHeaders(root);
  const server = createServer(async (req, res) => {
    const send = (code, type, body, extra = {}) => {
      res.writeHead(code, { ...headers, 'Content-Type': type, ...extra });
      res.end(body);
    };
    const notFound = () => send(404, 'text/plain; charset=utf-8', '找不到');
    if (req.method === 'GET' && (req.url ?? '').split('?')[0] === '/api/events') {
      res.writeHead(200, { ...headers, 'Content-Type': 'text/event-stream' });
      res.write(':\n\n');
      return;
    }
    let answer;
    try {
      answer = await api(req, root, delay);
    } catch (e) {
      answer = { code: 500, body: { format: 4, ok: false, error: 'server', raw: String(e?.message ?? e) } };
    }
    if (answer) return send(answer.code, TYPES['.json'], JSON.stringify(answer.body), answer.extra);
    if (req.method !== 'GET' && req.method !== 'HEAD') return send(405, 'text/plain; charset=utf-8', '只收 GET');
    const path = req.url ?? '/';
    const file = resolvePath(root, path);
    const type = file && TYPES[extname(file)];
    if (!type) return notFound();
    try {
      if (!(await stat(file)).isFile()) return notFound();
      send(200, type, await readFile(file));
    } catch {
      notFound();
    }
  });
  await new Promise((ok, fail) => {
    server.once('error', fail);
    server.listen(port, '127.0.0.1', ok);
  });
  const real = server.address().port;
  return { server, port: real, url: `http://127.0.0.1:${real}/` };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const i = process.argv.indexOf('--port');
  const port = i > 0 ? Number(process.argv[i + 1]) : 7340;
  const { url } = await start({ port });
  const names = await fixtureNames();
  console.log(`新首頁：${url}            （預設平常那份；加 ?f=<情境名> 換一份）`);
  console.log(`情境：${names.join('、')}`);
  console.log(`配對碼：${PAIR_CODE}            （頁頂的配對列填這組；只給你自己的瀏覽器用，不要貼給 Claude）`);
}
