// 讀資料：向後端拿整包（api/home），回傳的形狀：
//   {transport: 'up'|'down', now: 毫秒, snapshot: 一包首頁資料或 null, error: null | {kind: 'missing'|'unreachable'|'unreadable', name}}
//   unreadable：控制程式有回、但讀不到資料檔（503），另帶 raw（它說的原因）。
// 網頁程式裡只有這支能讀真的時鐘；畫面算「等多久」一律用 viewNow()（整包的時間加上拿到之後過了多久），按鈕倒數用 nowMs()。
// 每次拿到整包就換一份工作編號的對照（text.js 的 setCodes）。
// 另有送配對碼（pair）、送按鈕（act）、拿面板內容（panel：一件工作、改版報告、回報全文、某天的每日整理、過去的早會稿）、
// 拿產出的檔（file）、聽「有變了」（watch）：網址照格式說明。
// 開發時由 scripts/web-dev.mjs 的假後端照假資料回答；網址帶 ?f=<情境>，真的後端忽略它。
// 假資料不會因為按了鈕就變，所以按過的結果在這裡疊上去；只在回應帶 X-Fake-Backend: 1（只有假後端會送）時才疊。

import { setCodes } from './text.js';

const DEFAULT = 'normal';
// 送出等多久沒回當連不上。
const PRESS_TIMEOUT_MS = 15000;

export function nowMs() {
  return Date.now();
}

// 這頁讀的是哪份情境，送按鈕、拿面板時一起帶。
let scenario = DEFAULT;
// 上一次拿到整包的是不是假後端。
let fake = false;
// 手上那包的時間，與拿到它時瀏覽器的時鐘。兩邊的時鐘可能差幾分鐘，所以只用瀏覽器的算「過了多久」。
let base = null;

// 畫面上的「現在」。還沒拿到過整包時用瀏覽器的。
export function viewNow() {
  return base ? base.now + Math.max(0, nowMs() - base.got) : nowMs();
}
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

// ---- 配對 ----
// 照格式說明「送出與回應」底下「配對」那節：鑰匙存在瀏覽器，送按鈕、讀整包都帶 X-Now-Key；後端重開過鑰匙照樣有效，
// 帶著鑰匙讀回來的 paired 是 false 才丟（假資料的 paired 是寫死的，所以假後端時不丟，見 load 末段）；收到 not_paired 只清送出去那把（別的分頁剛配好的新鑰匙不動）。
// node 單元測試也會載入這支，那裡沒有 localStorage：讀寫一律包 try，拿不到當沒鑰匙。
const KEYK = 'foreman.key.v1';
const store = () => {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
};
function storedKey() {
  try {
    return store()?.getItem(KEYK) ?? null;
  } catch {
    return null;
  }
}
// 存的鑰匙仍是 key 才刪。
function dropStored(key) {
  try {
    const ls = store();
    if (key && ls?.getItem(KEYK) === key) ls.removeItem(KEYK);
  } catch {}
}
const keyHeader = (key) => (key ? { 'X-Now-Key': key } : {});
// 只在假後端用：這頁送按鈕被回過 not_paired、鑰匙清掉了。假資料檔的 paired 不會跟著變，load() 照這個疊成 false（見 devOverlay）。
let lostKey = false;

// 送配對碼：成功就存鑰匙。
// 回後端的回應原樣（字由 text.js 的 pairText 組）；連不上丟例外。
export async function pair(code) {
  const reply = await call('api/pair', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ code }) });
  if (reply?.ok === true && typeof reply.key === 'string' && reply.key) {
    try {
      store()?.setItem(KEYK, reply.key);
    } catch {}
    lostKey = false;
  }
  return reply;
}

// 假資料檔不會因為按了鈕就變，重抓整包會拿回原樣。送出成功回來的那件記在這裡（照情境分），
// load() 讀完假資料再疊上去，規劃中、回顧中按完重抓才看得到結果。只在假後端疊。
const applied = new Map();

// 左欄清單那幾類（看過的回報、答過的考題、每日整理的反應）不在回來的那件裡：成功送出的動作照順序記著，
// 每次讀假資料、拿每日整理時重放一次（applyLists），重抓才看得到結果。跟 applied 一樣只在假後端疊。
const listActs = new Map();

// 按鈕送出：body 照格式說明「送出與回應」。
export async function act(body) {
  // 送出去的是哪一把：回來之前別的分頁可能已經存了新的。
  const sent = storedKey();
  const reply = await call('api/press', { method: 'POST', headers: { 'Content-Type': 'application/json', ...keyHeader(sent) }, body: JSON.stringify(body) });
  if (reply?.ok === false && reply.error === 'not_paired') {
    dropStored(sent);
    lostKey = true;
  }
  if (!fake) return reply;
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

// 假資料看答案時補的參考答案（只在假後端疊加時用）。
export const FAKE_ANSWER = '（假資料的參考答案）';
const LIST_ACTS = new Set(['report_seen', 'notice_seen', 'quiz_answer', 'quiz_reveal', 'quiz_skip', 'digest_react', 'digest_seen', 'digest_to_job']);
const TIMING = new Set(['now', 'later', 'useless']);

// 開發用：把送出過的清單動作重放到剛讀的那份上（純函式，source.test.mjs 直接測）。
//   snapshot：回報看過（seen、拿掉〔標示已讀〕）、考題答了（judging）、看答案或跳過這題（done），都拿掉那題的按鈕；
//             看答案時那題沒有答案（假資料還沒答的都是 null）就補一句固定的參考答案（真後端看答案時本來就給）；
//             每日整理最新那天看過了（seen）；
//   digest：每日整理那天，反應照送出的 on 開或關（三顆時機只留一顆、「沒用」與「有趣」不能同時），變成工作記下 taken。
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
      else Object.assign(q, { state: 'done', buttons: {}, ...(a.action === 'quiz_reveal' && (q.answer === null || q.answer === undefined) ? { answer: FAKE_ANSWER } : {}) });
    }
    if (d && a.action === 'digest_react') {
      const it = find(d.items, a.input?.item);
      const r = a.input?.reaction;
      if (!it) continue;
      const on = a.input.on === true;
      if (TIMING.has(r)) it.reaction = on ? r : it.reaction === r ? null : it.reaction;
      if (r === 'fun' || r === 'known') it[r] = on;
      if (on && r === 'useless') it.fun = false;
      if (on && r === 'fun' && it.reaction === 'useless') it.reaction = null;
    }
    if (s?.digest && a.action === 'digest_seen' && a.input?.date === s.digest.date) s.digest = { ...s.digest, seen: true };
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

// 面板內容：q 是 {job}、{revision}、{report}、{digest: 日期}、{standup}、{prevent: 1}（避免再犯那一整頁）其中一個；給了好幾個照這個順序取第一個。
export async function panel(q) {
  const k = ['job', 'revision', 'report', 'digest', 'standup', 'prevent'].find((x) => x in q);
  const reply = await call(`api/panel?${k}=${encodeURIComponent(q[k])}`);
  // 開發用：每日整理那天疊上按過的反應（見 applyLists）。
  if (fake && k === 'digest' && reply?.ok === true && reply.digest_panel && typeof reply.digest_panel === 'object') {
    return { ...reply, digest_panel: applyLists(listActs.get(scenario), { digest: reply.digest_panel }).digest };
  }
  return reply;
}

// 產出資料夾裡的一個檔。
export function file(job, name) {
  return call(`api/file?job=${encodeURIComponent(job)}&name=${encodeURIComponent(name)}`);
}

// 讀整包：跟送按鈕一樣等 15 秒沒回當連不上，〔重新整理〕不會卡在「處理中…」。
// 回 {snapshot, dev}；dev 是假後端另外帶的：{on, transport, now}。後端說沒有這份情境時丟 {missing: true}，讀不到資料檔（503）丟 {unreadable: true, raw}，其他都是連不上。
async function getHome(key) {
  const res = await fetch(withScenario('api/home'), { cache: 'no-store', headers: keyHeader(key), signal: AbortSignal.timeout(PRESS_TIMEOUT_MS) });
  const head = (name) => res.headers?.get(name) ?? null;
  const body = await res.json();
  if (!res.ok) throw Object.assign(new Error(`api/home：${res.status}`), { missing: body?.error === 'missing', unreadable: res.status === 503, raw: body?.raw });
  return { snapshot: body, dev: { on: head('X-Fake-Backend') === '1', transport: head('X-Fake-Transport'), now: Number(head('X-Fake-Now')) } };
}

// 假資料上疊這頁做過的事：送出成功的那幾件、清單動作、配對。假資料檔的 paired 是寫死的：
// 手上有鑰匙就當配過；這頁被回過 not_paired 就當沒配。
function devOverlay(raw, name) {
  const { snapshot } = applyLists(listActs.get(name), { snapshot: overlay(raw, name) });
  if (storedKey()) return { ...snapshot, paired: true };
  return lostKey ? { ...snapshot, paired: false } : snapshot;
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
  const key = storedKey();
  let got;
  try {
    got = await getHome(key);
  } catch (e) {
    const v = down(e?.missing ? 'missing' : e?.unreadable ? 'unreadable' : 'unreachable');
    if (e?.unreadable && typeof e.raw === 'string') v.error.raw = e.raw;
    return v;
  }
  let { snapshot } = got;
  const { dev } = got;
  // 不是物件的不當成一包：畫面會整片畫壞。
  if (!snapshot || typeof snapshot !== 'object') return down('unreachable');
  fake = dev.on;
  if (fake) snapshot = devOverlay(snapshot, name);
  else if (key && snapshot.paired === false) dropStored(key);
  const now = dev.on && dev.now ? dev.now : snapshot.at;
  base = { now, got: nowMs() };
  // 後端寫的原因只有內部數字，畫面換成編號用的對照（text.js 的 withCodes）。
  setCodes(snapshot.jobs);
  return { transport: dev.transport === 'down' ? 'down' : 'up', now, snapshot, error: null };
}

// 新讀到的 v 併進畫面現在的 view，回要換掉的欄位。抓不到時留著手上那包，只換連線與這次的原因
// （原因不換的話，資料檔讀不到會照舊寫「控制程式可能停了」，讓人去重開它）。
export function merged(view, v) {
  return !v.snapshot && view.snapshot ? { transport: 'down', error: v.error } : v;
}

// 聽後端的「有變了」：收到、連上（含斷了又連上，補斷線期間漏的）、斷線時各叫一次 onChange，由它重拿整包。
// 斷了瀏覽器自己會重連，這裡不重試。
export function watch(onChange) {
  const line = new EventSource(withScenario('api/events'));
  for (const kind of ['changed', 'open', 'error']) line.addEventListener(kind, () => onChange());
  return line;
}
