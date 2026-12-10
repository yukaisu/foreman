// 讀資料。現在讀 web/fixtures/ 的假資料，控制程式接上網頁後端那一關改成抓後端整包，回傳的形狀不變：
//   {transport: 'up'|'down', now: 毫秒, snapshot: 一包首頁資料或 null, error: null | {kind: 'missing'|'unreachable', name}}
// 網頁程式裡只有這支能讀真的時鐘；畫面算「等多久」一律用這裡回的 now，按鈕倒數用 nowMs()。
// 另有向後端送按鈕（act）、拿面板內容（panel）、拿產出的檔（file）三個：網址照格式說明，
// 開發時由 scripts/web-dev.mjs 的假後端照假資料回答；網址帶 ?f=<情境>，真的後端忽略它。

const DEFAULT = 'normal';
// 送出等多久沒回當連不上。
const PRESS_TIMEOUT_MS = 15000;

export function nowMs() {
  return Date.now();
}

// 這頁讀的是哪份情境，送按鈕、拿面板時一起帶。
let scenario = DEFAULT;
const withScenario = (path) => `${path}${path.includes('?') ? '&' : '?'}f=${encodeURIComponent(scenario)}`;

// 回 JSON 原文解出來的值（是不是物件由呼叫端判）；不是 JSON 回 undefined（畫面當「回應看不懂」）。連不上、逾時丟例外。
async function call(path, init = {}, timeoutMs = PRESS_TIMEOUT_MS) {
  const ctl = new AbortController();
  const timer = setTimeout(() => ctl.abort(), timeoutMs);
  try {
    const res = await fetch(withScenario(path), { cache: 'no-store', ...init, signal: ctl.signal });
    const text = await res.text();
    try {
      return JSON.parse(text);
    } catch {
      return undefined;
    }
  } finally {
    clearTimeout(timer);
  }
}

// 假資料檔不會因為按了鈕就變，重抓整包會拿回原樣。送出成功回來的那件記在這裡（照情境分），
// load() 讀完假資料再疊上去，規劃中、回顧中按完重抓才看得到結果。接上真後端時整段拿掉。
const applied = new Map();

// 按鈕送出：body 照格式說明「送出與回應」。
export async function act(body) {
  const reply = await call('api/press', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
  const job = reply?.ok === true ? reply.job : null;
  if (job && typeof job === 'object' && Number.isFinite(job.id)) {
    if (!applied.has(scenario)) applied.set(scenario, new Map());
    applied.get(scenario).set(job.id, job);
  }
  return reply;
}

// 把送出回來的那幾件疊到剛讀的假資料上：同編號換掉，沒有的加在最後。
function overlay(snapshot, name) {
  const mine = applied.get(name);
  if (!mine || !Array.isArray(snapshot?.jobs)) return snapshot;
  const jobs = snapshot.jobs.map((j) => mine.get(j?.id) ?? j);
  for (const [id, j] of mine) if (!jobs.some((k) => k?.id === id)) jobs.push(j);
  return { ...snapshot, jobs };
}

// 面板內容：q 是 {job: 編號} 或 {revision: 編號}。
export function panel(q) {
  const [k, v] = 'job' in q ? ['job', q.job] : ['revision', q.revision];
  return call(`api/panel?${k}=${encodeURIComponent(v)}`);
}

// 產出資料夾裡的一個檔。
export function file(job, name) {
  return call(`api/file?job=${encodeURIComponent(job)}&name=${encodeURIComponent(name)}`);
}

async function getJson(path) {
  const res = await fetch(path, { cache: 'no-store' });
  if (!res.ok) throw new Error(`${path}：${res.status}`);
  return res.json();
}

export function scenarioOf(search) {
  return new URLSearchParams(search).get('f') || DEFAULT;
}

// 這頁打開時拿到的第一包的網頁版本碼；之後每包拿來比，不同就提示重新整理。
let firstWebVersion;

export function webVersionChanged(snapshot) {
  if (!snapshot || typeof snapshot.web_version !== 'string') return false;
  if (firstWebVersion === undefined) firstWebVersion = snapshot.web_version;
  return snapshot.web_version !== firstWebVersion;
}

export async function load(search) {
  const name = scenarioOf(search);
  scenario = name;
  const down = (kind) => ({ transport: 'down', now: Date.now(), snapshot: null, error: { kind, name } });
  let names;
  try {
    names = await getJson('fixtures/index.json');
  } catch {
    return down('unreachable');
  }
  if (!Array.isArray(names) || !names.includes(name)) return down('missing');
  let fx;
  try {
    fx = await getJson(`fixtures/${name}.json`);
  } catch {
    return down('unreachable');
  }
  return { transport: fx.transport === 'up' ? 'up' : 'down', now: fx.now, snapshot: fx.snapshot ? overlay(fx.snapshot, name) : null, error: null };
}
