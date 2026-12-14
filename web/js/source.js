// 讀資料。現在讀 web/fixtures/ 的假資料，控制程式接上網頁後端那一關改成抓後端整包，回傳的形狀不變：
//   {transport: 'up'|'down', now: 毫秒, snapshot: 一包首頁資料或 null, error: null | {kind: 'missing'|'unreachable', name}}
// 網頁程式裡只有這支能讀真的時鐘；畫面算「等多久」一律用這裡回的 now，按鈕倒數用 nowMs()。
// 另有送配對碼（pair）、向後端送按鈕（act）、拿面板內容（panel：一件工作、改版報告、回報全文、某天的每日整理、過去的早會稿）、拿產出的檔（file）三個：網址照格式說明，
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

// ---- 配對 ----
// 照格式說明「送出與回應」底下「配對」那節、照 now 的做法：鑰匙與後端開機編號存在瀏覽器，送按鈕、讀整包都帶 X-Now-Key；
// 整包的 boot 跟存的不同就丟鑰匙；收到 not_paired 只清送出去那把（別的分頁剛配好的新鑰匙不動）。
// node 單元測試也會載入這支，那裡沒有 localStorage：讀寫一律包 try，拿不到當沒鑰匙。
const KEYK = 'foreman.key.v1';
const BOOTK = 'foreman.boot.v1';
const store = () => {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
};
function stored() {
  try {
    const ls = store();
    return { key: ls?.getItem(KEYK) ?? null, boot: ls?.getItem(BOOTK) ?? null };
  } catch {
    return { key: null, boot: null };
  }
}
// 存的鑰匙仍是 key 才刪（鑰匙與開機編號一起）。
function dropStored(key) {
  try {
    const ls = store();
    if (key && ls?.getItem(KEYK) === key) {
      ls.removeItem(KEYK);
      ls.removeItem(BOOTK);
    }
  } catch {}
}
const keyHeader = (key) => (key ? { 'X-Now-Key': key } : {});
// 開發用：這頁送按鈕被回過 not_paired、鑰匙清掉了。假資料檔的 paired 不會跟著變，load() 照這個疊成 false（見 load 末段）。
let lostKey = false;

// 送配對碼：成功就存鑰匙與開機編號（先鑰匙後編號：別的分頁在兩次寫入之間讀到「新鑰匙＋舊編號」不會接手）。
// 回後端的回應原樣（字由 text.js 的 pairText 組）；連不上丟例外。
export async function pair(code) {
  const reply = await call('api/pair', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ code }) });
  if (reply?.ok === true && typeof reply.key === 'string' && reply.key) {
    try {
      const ls = store();
      ls?.setItem(KEYK, reply.key);
      if (typeof reply.boot === 'string') ls?.setItem(BOOTK, reply.boot);
    } catch {}
    lostKey = false;
  }
  return reply;
}

// 假資料檔不會因為按了鈕就變，重抓整包會拿回原樣。送出成功回來的那件記在這裡（照情境分），
// load() 讀完假資料再疊上去，規劃中、回顧中按完重抓才看得到結果。接上真後端時整段拿掉。
const applied = new Map();

// 左欄清單那幾類（看過的回報、答過的考題、每日整理的反應）不在回來的那件裡：成功送出的動作照順序記著，
// 每次讀假資料、拿每日整理時重放一次（applyLists），重抓才看得到結果。跟 applied 一樣，接上真後端時整段拿掉。
const listActs = new Map();

// 按鈕送出：body 照格式說明「送出與回應」。
export async function act(body) {
  // 送出去的是哪一把：回來之前別的分頁可能已經存了新的。
  const sent = stored().key;
  const reply = await call('api/press', { method: 'POST', headers: { 'Content-Type': 'application/json', ...keyHeader(sent) }, body: JSON.stringify(body) });
  if (reply?.ok === false && reply.error === 'not_paired') {
    dropStored(sent);
    lostKey = true;
  }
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

// 假資料看答案時補的參考答案（只在開發疊加這段用，接真後端整段拿掉）。
export const FAKE_ANSWER = '（假資料的參考答案）';
const LIST_ACTS = new Set(['report_seen', 'notice_seen', 'quiz_answer', 'quiz_reveal', 'quiz_skip', 'digest_react', 'digest_to_job']);
const TIMING = new Set(['now', 'later', 'useless']);

// 開發用：把送出過的清單動作重放到剛讀的那份上（純函式，source.test.mjs 直接測）。
//   snapshot：回報看過（seen、拿掉〔看完了〕）、考題答了（judging）、看答案或跳過這題（done），都拿掉那題的按鈕；
//             看答案時那題沒有答案（假資料還沒答的都是 null）就補一句固定的參考答案（真後端看答案時本來就給）；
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
      else Object.assign(q, { state: 'done', buttons: {}, ...(a.action === 'quiz_reveal' && (q.answer === null || q.answer === undefined) ? { answer: FAKE_ANSWER } : {}) });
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

// 讀整包：跟送按鈕一樣等 15 秒沒回當連不上，〔重新整理〕不會卡在「處理中…」。
async function getJson(path) {
  const res = await fetch(path, { cache: 'no-store', headers: keyHeader(stored().key), signal: AbortSignal.timeout(PRESS_TIMEOUT_MS) });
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
  let snapshot = fx.snapshot ? applyLists(listActs.get(name), { snapshot: overlay(fx.snapshot, name) }).snapshot : null;
  // 後端重開過（整包的開機編號跟存的不同）：存的鑰匙沒用了，丟掉。
  const mine = stored();
  if (mine.key && typeof snapshot?.boot === 'string' && mine.boot !== snapshot.boot) dropStored(mine.key);
  // 開發用：假資料檔的 paired 是寫死的。手上有這次開機的鑰匙就當配過；這頁被回過 not_paired 就當沒配。
  // 跟 applied 一樣，接上真後端整段拿掉（真的後端照帶來的鑰匙自己給 paired）。
  if (snapshot) {
    const now = stored();
    if (now.key && now.boot === snapshot.boot) snapshot = { ...snapshot, paired: true };
    else if (lostKey) snapshot = { ...snapshot, paired: false };
  }
  return { transport: fx.transport === 'up' ? 'up' : 'down', now: fx.now, snapshot, error: null };
}
