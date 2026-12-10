// 讀資料。現在讀 web/fixtures/ 的假資料，控制程式接上網頁後端那一關改成抓後端整包，回傳的形狀不變：
//   {transport: 'up'|'down', now: 毫秒, snapshot: 一包首頁資料或 null, error: null | {kind: 'missing'|'unreachable', name}}
// 網頁程式裡只有這支能讀真的時鐘；畫面算「等多久」一律用這裡回的 now，按鈕倒數用 nowMs()。
// 另有向後端送按鈕（act）、拿面板內容（panel：一件工作、改版報告、回報全文、某天的每日整理、過去的早會稿）、拿產出的檔（file）三個：網址照格式說明，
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

// 左欄清單那幾類（看過的回報、答過的考題、每日整理的反應）不在回來的那件裡：成功送出的動作照順序記著，
// 每次讀假資料、拿每日整理時重放一次（applyLists），重抓才看得到結果。跟 applied 一樣，接上真後端時整段拿掉。
const listActs = new Map();

// 按鈕送出：body 照格式說明「送出與回應」。
export async function act(body) {
  const reply = await call('api/press', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
  const job = reply?.ok === true ? reply.job : null;
  if (job && typeof job === 'object' && Number.isFinite(job.id)) {
    if (!applied.has(scenario)) applied.set(scenario, new Map());
    applied.get(scenario).set(job.id, job);
  }
  if (reply?.ok === true && LIST_ACTS.has(body?.action)) {
    if (!listActs.has(scenario)) listActs.set(scenario, []);
    listActs.get(scenario).push(body);
  }
  return reply;
}

const LIST_ACTS = new Set(['report_seen', 'notice_seen', 'quiz_answer', 'quiz_reveal', 'quiz_skip', 'digest_react', 'digest_to_job']);
const TIMING = new Set(['now', 'later', 'useless']);

// 開發用：把送出過的清單動作重放到剛讀的那份上（純函式，source.test.mjs 直接測）。
//   snapshot：回報看過（seen、拿掉〔看完了〕）、考題答了（judging）、看答案或先不考（done），都拿掉那題的按鈕；
//   digest：每日整理那天，反應鈕三選一再按同一顆是取消、有趣與早就知道了各自切換，變成工作記下 taken。
export function applyLists(acts, { snapshot = null, digest = null } = {}) {
  if (!acts?.length) return { snapshot, digest };
  const list = (v) => (Array.isArray(v) ? v.map((x) => (x && typeof x === 'object' ? { ...x } : x)) : v);
  const s = snapshot ? { ...snapshot } : null;
  for (const k of ['reports', 'quizzes']) if (s && k in s) s[k] = list(s[k]);
  const d = digest ? { ...digest, items: list(digest.items) } : null;
  const find = (arr, id) => (Array.isArray(arr) ? arr.find((x) => x?.id === id) : undefined);
  for (const a of acts) {
    if (s && (a.action === 'report_seen' || a.action === 'notice_seen')) {
      const r = find(s.reports, a.check?.report);
      if (r) Object.assign(r, { seen: true, buttons: {} });
    }
    if (s && a.action?.startsWith('quiz_')) {
      const q = find(s.quizzes, a.check?.quiz);
      if (!q) continue;
      if (a.action === 'quiz_answer') Object.assign(q, { state: 'judging', tries: [...(q.tries ?? []), { answer: a.input?.answer ?? '', verdict: null, note: null }], buttons: {} });
      else Object.assign(q, { state: 'done', buttons: {} });
    }
    if (d && a.action === 'digest_react') {
      const it = find(d.items, a.input?.item);
      const r = a.input?.reaction;
      if (!it) continue;
      if (TIMING.has(r)) it.reaction = it.reaction === r ? null : r;
      if (r === 'fun' || r === 'known') it[r] = !it[r];
    }
    if (d && a.action === 'digest_to_job') {
      const it = find(d.items, a.input?.item);
      if (it) it.taken = { id: null, title: it.title };
    }
  }
  return { snapshot: s, digest: d };
}

// 把送出回來的那幾件疊到剛讀的假資料上：同編號換掉，沒有的加在最後。
function overlay(snapshot, name) {
  const mine = applied.get(name);
  if (!mine || !Array.isArray(snapshot?.jobs)) return snapshot;
  const jobs = snapshot.jobs.map((j) => mine.get(j?.id) ?? j);
  for (const [id, j] of mine) if (!jobs.some((k) => k?.id === id)) jobs.push(j);
  return { ...snapshot, jobs };
}

// 面板內容：q 是 {job}、{revision}、{report}、{digest: 日期}、{standup} 其中一個；給了好幾個照這個順序取第一個。
export async function panel(q) {
  const k = ['job', 'revision', 'report', 'digest', 'standup'].find((x) => x in q);
  const reply = await call(`api/panel?${k}=${encodeURIComponent(q[k])}`);
  // 開發用：每日整理那天疊上按過的反應（見 applyLists）。
  if (k === 'digest' && reply?.ok === true && reply.digest_panel && typeof reply.digest_panel === 'object') {
    return { ...reply, digest_panel: applyLists(listActs.get(scenario), { digest: reply.digest_panel }).digest };
  }
  return reply;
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
  const snapshot = fx.snapshot ? applyLists(listActs.get(name), { snapshot: overlay(fx.snapshot, name) }).snapshot : null;
  return { transport: fx.transport === 'up' ? 'up' : 'down', now: fx.now, snapshot, error: null };
}
