// 讀資料那支：選哪份情境、抓不到時怎麼退、網頁版本碼跟第一包比。
// 假的部分：fetch 換成手寫的（給一份檔名到內容的對照、或一律丟錯當連不上），情境內容也是手寫的幾欄。
// 守不到：真的開發伺服器回什麼（web-dev.test.mjs 守）、畫面怎麼畫（web-check 在真瀏覽器守）。
import { test, afterEach } from 'node:test';
import assert from 'node:assert/strict';

let n = 0;
// 每個測試拿一份新的模組：webVersionChanged 記著「第一包」，不能跨測試共用。
const fresh = () => import(`../js/source.js?t=${++n}`);

const realFetch = globalThis.fetch;
afterEach(() => {
  globalThis.fetch = realFetch;
});

// 後端回的整包：dev 給了就多帶假後端才有的標頭。
function packed(snapshot, { now = 1, transport = 'up', dev = true, status = 200 } = {}) {
  const head = dev ? { 'X-Fake-Backend': '1', 'X-Fake-Now': String(now), ...(transport === 'up' ? {} : { 'X-Fake-Transport': 'down' }) } : {};
  return { ok: status === 200, status, headers: new Headers(head), json: async () => structuredClone(snapshot) };
}
// 假的 fetch：homes 是 情境名 → packed 的結果；沒列的回「沒有這份」；down 為 true 時一律丟錯（連不上）。
function fakeFetch(homes, { down = false } = {}) {
  const asked = [];
  globalThis.fetch = async (path) => {
    asked.push(path);
    if (down) throw new TypeError('fetch failed');
    const name = new URL(path, 'http://x').searchParams.get('f');
    return homes[name] ?? packed({ error: 'missing' }, { status: 404 });
  };
  return asked;
}

const FX = { transport: 'up', now: 1796781600000, snapshot: { at: 1796781600000, web_version: 'w1' } };

test('沒帶 ?f= 就讀 normal，帶了讀那份', async () => {
  const { scenarioOf } = await fresh();
  assert.equal(scenarioOf(''), 'normal');
  assert.equal(scenarioOf('?f='), 'normal');
  assert.equal(scenarioOf('?f=offline'), 'offline');
});

test('假後端：回它標頭寫的連線與時間，整包照樣', async () => {
  const { load } = await fresh();
  fakeFetch({ offline: packed(FX.snapshot, { now: FX.now, transport: 'down' }) });
  const v = await load('?f=offline');
  assert.deepEqual(v, { transport: 'down', now: FX.now, snapshot: FX.snapshot, error: null });
});

test('真的後端：連得上就是 up，現在幾點用整包的 at', async () => {
  const { load } = await fresh();
  fakeFetch({ normal: packed({ at: 42, paired: false }, { dev: false }) });
  assert.deepEqual(await load(''), { transport: 'up', now: 42, snapshot: { at: 42, paired: false }, error: null });
});

test('沒有這份情境：寫哪份找不到；連不進去是連不上；後端說讀不到資料檔（503）另外分開、帶它說的原因', async () => {
  const { load } = await fresh();
  const asked = fakeFetch({ normal: packed({ error: 'server', raw: '資料檔不在：/x' }, { status: 503 }) });
  const v = await load('?f=../security-headers');
  assert.equal(v.snapshot, null);
  assert.equal(v.transport, 'down');
  assert.deepEqual(v.error, { kind: 'missing', name: '../security-headers' });
  assert.deepEqual(asked, [`api/home?f=${encodeURIComponent('../security-headers')}`]);
  assert.deepEqual((await load('')).error, { kind: 'unreadable', name: 'normal', raw: '資料檔不在：/x' });
  fakeFetch({ normal: packed({ error: 'server', raw: 'x' }, { status: 500 }) });
  assert.equal((await load('')).error.kind, 'unreachable');
  fakeFetch({}, { down: true });
  assert.equal((await load('')).error.kind, 'unreachable');
});

test('畫面上已有資料、新的一次抓不到：留著手上那包，換成這次的原因；抓得到或手上本來就沒有就整個換', async () => {
  const { load, merged } = await fresh();
  const view = { transport: 'up', now: 1, snapshot: FX.snapshot, error: null, versionChanged: false };
  fakeFetch({ normal: packed({ error: 'server', raw: '壞了' }, { status: 503 }) });
  const gone = { ...view, ...merged(view, await load('')) };
  assert.deepEqual(gone, { ...view, transport: 'down', error: { kind: 'unreadable', name: 'normal', raw: '壞了' } });
  // 之後控制程式也停了：原因跟著換。
  fakeFetch({}, { down: true });
  const off = { ...gone, ...merged(gone, await load('')) };
  assert.deepEqual([off.error.kind, off.snapshot], ['unreachable', FX.snapshot]);
  fakeFetch({ normal: packed({ at: 42 }, { dev: false }) });
  const back = await load('');
  assert.equal(merged(off, back), back);
  const empty = { ...view, snapshot: null };
  assert.equal(merged(empty, off), off);
});

test('畫面的「現在」：拿到整包之後跟著瀏覽器的時鐘走；抓不到時照舊往前走，不歸零', async (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: 5_000_000 });
  const { load, viewNow } = await fresh();
  // 後端的時鐘跟瀏覽器差很多也沒關係：只拿瀏覽器的算過了多久。
  fakeFetch({ normal: packed({ at: 1000 }, { dev: false }) });
  await load('');
  assert.equal(viewNow(), 1000);
  t.mock.timers.tick(61_000);
  assert.equal(viewNow(), 62_000);
  fakeFetch({}, { down: true });
  await load('');
  assert.equal(viewNow(), 62_000);
});

test('聽「有變了」：收到、連上、斷線各叫一次', async () => {
  const { watch } = await fresh();
  const lines = [];
  globalThis.EventSource = class extends EventTarget {
    constructor(url) {
      super();
      this.url = url;
      lines.push(this);
    }
  };
  try {
    let n = 0;
    watch(() => n++);
    assert.equal(lines[0].url, 'api/events?f=normal');
    for (const kind of ['open', 'changed', 'error', 'open', 'message']) lines[0].dispatchEvent(new Event(kind));
    assert.equal(n, 4, '不認得的事件不算');
  } finally {
    delete globalThis.EventSource;
  }
});

test('網頁版本碼：第一包記下，之後一樣不提示、不同才提示', async () => {
  const { webVersionChanged } = await fresh();
  assert.equal(webVersionChanged({ web_version: 'w1' }), false);
  assert.equal(webVersionChanged({ web_version: 'w1' }), false);
  assert.equal(webVersionChanged({ web_version: 'w2' }), true);
  assert.equal(webVersionChanged(null), false);
});

test('網頁版本碼：第一包沒有這欄就等下一包有的再記', async () => {
  const { webVersionChanged } = await fresh();
  assert.equal(webVersionChanged({}), false);
  assert.equal(webVersionChanged({ web_version: 'w1' }), false);
  assert.equal(webVersionChanged({ web_version: 'w2' }), true);
});

// 送按鈕、拿面板與檔：記下每次 fetch 的網址與內容，回 text 給的原文。
function recordFetch(text, { down = false } = {}) {
  const calls = [];
  globalThis.fetch = async (path, init = {}) => {
    calls.push({ path, init });
    if (path.startsWith('api/home')) return packed(FX.snapshot);
    if (down) throw new TypeError('fetch failed');
    return { ok: true, status: 200, text: async () => text };
  };
  return calls;
}

test('送按鈕：POST api/press，帶這頁的情境名與 JSON 內容；回應原樣解開', async () => {
  const { load, act } = await fresh();
  const calls = recordFetch('{"format":4,"ok":true,"job":null}');
  await load('?f=trouble');
  const body = { format: 4, button: 'B08', action: 'seen_all', job: null, version: null, check: null, input: null };
  assert.deepEqual(await act(body), { format: 4, ok: true, job: null });
  const last = calls.at(-1);
  assert.equal(last.path, 'api/press?f=trouble');
  assert.equal(last.init.method, 'POST');
  assert.equal(last.init.headers['Content-Type'], 'application/json');
  assert.deepEqual(JSON.parse(last.init.body), body);
  assert.ok(last.init.signal, '要帶逾時用的 signal');
});

test('送按鈕：回的不是 JSON 給 undefined；連不上丟例外', async () => {
  let m = await fresh();
  recordFetch('<html>壞了</html>');
  assert.equal(await m.act({}), undefined);
  m = await fresh();
  recordFetch('', { down: true });
  await assert.rejects(() => m.act({}));
});

test('面板與讀檔的網址：編號與檔名照樣編碼，情境名接在最後', async () => {
  const { load, panel, file } = await fresh();
  const calls = recordFetch('{"ok":true}');
  await load('?f=normal');
  await panel({ job: 412 });
  await panel({ revision: 3 });
  await file(416, '抽查 結果.csv');
  assert.deepEqual(calls.slice(-3).map((c) => c.path), [
    'api/panel?job=412&f=normal',
    'api/panel?revision=3&f=normal',
    `api/file?job=416&name=${encodeURIComponent('抽查 結果.csv')}&f=normal`,
  ]);
});

test('送按鈕：15 秒沒回就中止（當連不上）', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const { act } = await fresh();
  globalThis.fetch = (path, init) => new Promise((_, fail) => init.signal.addEventListener('abort', () => fail(new Error('aborted'))));
  const p = act({});
  t.mock.timers.tick(14999);
  let settled = false;
  p.catch(() => {}).finally(() => (settled = true));
  await Promise.resolve();
  assert.equal(settled, false);
  t.mock.timers.tick(1);
  await assert.rejects(p, /aborted/);
});

test('nowMs 是真的時鐘', async () => {
  const { nowMs } = await fresh();
  assert.ok(Math.abs(nowMs() - Date.now()) < 1000);
});

test('假資料：送出成功回來的那件，重抓時疊回去；失敗的、別份情境的不疊', async () => {
  const { load, act } = await fresh();
  const snap = { at: 1, web_version: 'w1', jobs: [{ id: 1, version: 1, title: '舊' }, { id: 2, version: 1 }] };
  const replies = [
    { format: 4, ok: true, job: { id: 1, version: 2, title: '新' } },
    { format: 4, ok: false, error: 'refused', job: { id: 2, version: 9 } },
    { format: 4, ok: true, job: { id: 7, version: 1 } },
  ];
  globalThis.fetch = async (path, init) => {
    if (init?.method === 'POST') return { text: async () => JSON.stringify(replies.shift()) };
    return packed(snap);
  };
  await load('?f=planning');
  for (let i = 0; i < 3; i++) await act({ format: 4 });
  const v = await load('?f=planning');
  assert.deepEqual(v.snapshot.jobs.map((j) => [j.id, j.version]), [[1, 2], [2, 1], [7, 1]]);
  assert.equal(v.snapshot.jobs[0].title, '新');
  const other = await load('?f=review');
  assert.deepEqual(other.snapshot.jobs.map((j) => j.version), [1, 1], '別份情境照原樣');
});

test('面板查法：五種各打到自己的網址，給了好幾個照 job、revision、report、digest、standup 的順序取第一個', async () => {
  const { panel } = await fresh();
  const asked = [];
  globalThis.fetch = async (path) => {
    asked.push(path);
    return { text: async () => '{"ok":false}' };
  };
  await panel({ report: 31 });
  await panel({ digest: '2026-12-09' });
  await panel({ standup: 30 });
  await panel({ digest: 'x', report: 1, job: 412 });
  assert.deepEqual(asked, ['api/panel?report=31&f=normal', 'api/panel?digest=2026-12-09&f=normal', 'api/panel?standup=30&f=normal', 'api/panel?job=412&f=normal']);
});

test('開發用重放：回報看過、考題答了與跳過、每日整理看過、反應照 on 開關與互斥、變成工作；原本那份不被改', async () => {
  const { applyLists } = await fresh();
  const snap = {
    reports: [{ id: 31, seen: false, buttons: { B27: { can: true } } }],
    digest: { date: '2026-12-09', count: 1, seen: false, note: null },
    quizzes: [{ id: 31, state: 'open', tries: [], buttons: { B28: { can: true } } }, { id: 30, state: 'retry', tries: [], buttons: { B28: { can: true } } }],
  };
  const day = { date: '2026-12-09', items: [{ id: 901, title: 'A', reaction: null, fun: false, known: false, taken: null }] };
  const react = (reaction, on) => ({ action: 'digest_react', input: { item: 901, reaction, on } });
  const acts = [
    { action: 'report_seen', check: { report: 31 } },
    { action: 'quiz_answer', check: { quiz: 31 }, input: { answer: '我的答案' } },
    { action: 'quiz_skip', check: { quiz: 30 } },
    { action: 'digest_seen', input: { date: '2026-12-08' } },
    react('now', true),
    react('later', true),
    react('fun', true),
    { action: 'digest_to_job', input: { item: 901 } },
  ];
  const { snapshot, digest } = applyLists(acts, { snapshot: snap, digest: day });
  assert.deepEqual(snapshot.reports[0], { id: 31, seen: true, buttons: {} });
  assert.equal(snapshot.quizzes[0].state, 'judging');
  assert.deepEqual(snapshot.quizzes[0].tries, [{ answer: '我的答案', verdict: null, note: null }]);
  assert.equal(snapshot.quizzes[1].state, 'done');
  assert.deepEqual(digest.items[0], { id: 901, title: 'A', reaction: 'later', fun: true, known: false, taken: { id: null, title: 'A' } });
  assert.equal(snapshot.digest.seen, false, '看過的是別天，最新那天照樣亮著');
  const after = (...more) => {
    const { reaction, fun } = applyLists([...acts, ...more], { digest: day }).digest.items[0];
    return { reaction, fun };
  };
  assert.deepEqual(after(react('later', false)), { reaction: null, fun: true }, '關掉同一顆是取消');
  assert.deepEqual(after(react('now', false)), { reaction: 'later', fun: true }, '關掉沒亮著的那顆不動別顆');
  assert.deepEqual(after(react('useless', true)), { reaction: 'useless', fun: false }, '沒用會關掉有趣');
  assert.deepEqual(after(react('useless', true), react('fun', true)), { reaction: null, fun: true }, '有趣會關掉沒用');
  const seen = applyLists([{ action: 'digest_seen', input: { date: '2026-12-09' } }], { snapshot: snap }).snapshot;
  assert.equal(seen.digest.seen, true);
  assert.equal(snap.reports[0].seen, false, '原本那份不改');
  assert.equal(day.items[0].reaction, null);
});

test('開發用重放：看答案時沒有答案就補一句固定的參考答案，跳過的不補、已經有答案的不蓋掉', async () => {
  const { applyLists, FAKE_ANSWER } = await fresh();
  const snap = { quizzes: [{ id: 1, state: 'open', answer: null }, { id: 2, state: 'open', answer: null }, { id: 3, state: 'open', answer: '原本的' }] };
  const { snapshot } = applyLists([
    { action: 'quiz_reveal', check: { quiz: 1 } }, { action: 'quiz_skip', check: { quiz: 2 } }, { action: 'quiz_reveal', check: { quiz: 3 } },
  ], { snapshot: snap });
  assert.deepEqual(snapshot.quizzes.map((q) => [q.state, q.answer]), [['done', FAKE_ANSWER], ['done', null], ['done', '原本的']]);
});

// ---- 配對 ----
// 假的 localStorage：node 沒有，測完拿掉。
function fakeStorage(init = {}) {
  const m = new Map(Object.entries(init));
  globalThis.localStorage = {
    getItem: (k) => (m.has(k) ? m.get(k) : null),
    setItem: (k, v) => m.set(k, String(v)),
    removeItem: (k) => m.delete(k),
  };
  return m;
}
afterEach(() => {
  delete globalThis.localStorage;
});

// 照網址回：整包、配對、送按鈕各給一份。
function pairFetch({ snapshot, dev = true, pairReply = null, pressReply = { format: 4, ok: true, job: null } }) {
  const calls = [];
  globalThis.fetch = async (path, init = {}) => {
    calls.push({ path, init });
    if (path.startsWith('api/home')) return packed(snapshot, { dev });
    const reply = path.startsWith('api/pair') ? pairReply : pressReply;
    return { ok: true, status: 200, text: async () => JSON.stringify(typeof reply === 'function' ? reply() : reply) };
  };
  return calls;
}
const SNAP = { at: 1, boot: 'b1', paired: false, buttons_open: true, jobs: [] };

test('配對：送 api/pair 帶碼；成功存鑰匙，之後送按鈕與讀整包都帶 X-Now-Key，開發時整包疊成已配對', async () => {
  const ls = fakeStorage();
  const { load, pair, act } = await fresh();
  const calls = pairFetch({ snapshot: SNAP, pairReply: { format: 4, ok: true, key: 'k1', boot: 'b1' } });
  assert.equal((await load('?f=unpaired')).snapshot.paired, false);
  assert.deepEqual(await pair('00000000'), { format: 4, ok: true, key: 'k1', boot: 'b1' });
  const sent = calls.at(-1);
  assert.equal(sent.path, 'api/pair?f=unpaired');
  assert.equal(sent.init.method, 'POST');
  assert.deepEqual(JSON.parse(sent.init.body), { code: '00000000' });
  assert.deepEqual([...ls], [['foreman.key.v1', 'k1']]);
  assert.equal((await load('?f=unpaired')).snapshot.paired, true);
  assert.equal(calls.at(-1).init.headers['X-Now-Key'], 'k1');
  await act({});
  assert.equal(calls.at(-1).init.headers['X-Now-Key'], 'k1');
});

test('配對：碼不對不存任何東西，回應原樣', async () => {
  const ls = fakeStorage();
  const { pair } = await fresh();
  pairFetch({ snapshot: SNAP, pairReply: { format: 4, ok: false, error: 'bad_code' } });
  assert.deepEqual(await pair('1'), { format: 4, ok: false, error: 'bad_code' });
  assert.equal(ls.size, 0);
});

test('送按鈕回 not_paired：只清送出去那把；另一個分頁剛換的新鑰匙不清；之後整包疊成沒配對', async () => {
  const ls = fakeStorage({ 'foreman.key.v1': 'old' });
  const { act } = await fresh();
  pairFetch({ snapshot: { ...SNAP, paired: true }, pressReply: () => {
    // 送出之後、回來之前，別的分頁配好換了新鑰匙。
    ls.set('foreman.key.v1', 'new');
    return { format: 4, ok: false, error: 'not_paired' };
  } });
  await act({});
  assert.equal(ls.get('foreman.key.v1'), 'new', '別的分頁剛存的新鑰匙不能被清掉');
  const m2 = await fresh();
  fakeStorage({ 'foreman.key.v1': 'old' });
  pairFetch({ snapshot: { ...SNAP, paired: true, boot: 'b1' }, pressReply: { format: 4, ok: false, error: 'not_paired' } });
  await m2.act({});
  assert.equal(globalThis.localStorage.getItem('foreman.key.v1'), null, '送出去那把要清');
  assert.equal((await m2.load('?f=unpaired')).snapshot.paired, false, '假資料寫 paired: true，被回過 not_paired 就當沒配');
});

test('後端重開過（整包的開機編號換了）：鑰匙留著、照樣算配過', async () => {
  const ls = fakeStorage({ 'foreman.key.v1': 'k1' });
  const { load } = await fresh();
  for (const boot of ['b1', 'b2']) {
    const calls = pairFetch({ snapshot: { ...SNAP, boot } });
    assert.equal((await load('?f=unpaired')).snapshot.paired, true, boot);
    assert.equal(calls.at(-1).init.headers['X-Now-Key'], 'k1', boot);
  }
  assert.equal(ls.get('foreman.key.v1'), 'k1');
});

test('沒有 localStorage（node、或瀏覽器擋了）：當沒鑰匙，照常讀與送', async () => {
  const { load, act } = await fresh();
  const calls = pairFetch({ snapshot: SNAP });
  assert.equal((await load('?f=unpaired')).snapshot.paired, false);
  await act({});
  assert.equal(calls.at(-1).init.headers['X-Now-Key'], undefined);
});

test('真的後端：帶著鑰匙讀回來說沒配過，就丟掉那把；說配過就留著；畫面照後端說的，不自己疊', async () => {
  const ls = fakeStorage({ 'foreman.key.v1': 'k1' });
  const { load, act } = await fresh();
  pairFetch({ dev: false, snapshot: { ...SNAP, paired: true, jobs: [{ id: 1, version: 1 }] }, pressReply: { format: 4, ok: true, job: { id: 1, version: 2 } } });
  assert.equal((await load('')).snapshot.paired, true);
  assert.equal(ls.get('foreman.key.v1'), 'k1');
  await act({});
  assert.equal((await load('')).snapshot.jobs[0].version, 1, '假後端才把按過的結果疊上去');
  pairFetch({ dev: false, snapshot: SNAP });
  assert.equal((await load('')).snapshot.paired, false);
  assert.equal(ls.size, 0, '作廢的鑰匙要丟');
});
