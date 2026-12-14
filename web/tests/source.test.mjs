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

// 假的 fetch：files 是 路徑 → 內容；沒列的回 404；down 為 true 時一律丟錯（連不上）。
function fakeFetch(files, { down = false } = {}) {
  const asked = [];
  globalThis.fetch = async (path) => {
    asked.push(path);
    if (down) throw new TypeError('fetch failed');
    if (!(path in files)) return { ok: false, status: 404, json: async () => ({}) };
    return { ok: true, status: 200, json: async () => files[path] };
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

test('讀得到：回假資料的 transport、now、snapshot', async () => {
  const { load } = await fresh();
  fakeFetch({ 'fixtures/index.json': ['normal', 'offline'], 'fixtures/offline.json': { ...FX, transport: 'down' } });
  const v = await load('?f=offline');
  assert.deepEqual(v, { transport: 'down', now: FX.now, snapshot: FX.snapshot, error: null });
});

test('清單裡沒有的名字：不去抓那份檔，當連不上並寫哪份找不到', async () => {
  const { load } = await fresh();
  const asked = fakeFetch({ 'fixtures/index.json': ['normal'] });
  const v = await load('?f=../security-headers');
  assert.equal(v.snapshot, null);
  assert.equal(v.transport, 'down');
  assert.deepEqual(v.error, { kind: 'missing', name: '../security-headers' });
  assert.deepEqual(asked, ['fixtures/index.json']);
  assert.ok(Number.isFinite(v.now));
});

test('清單或那份檔抓不到：當連不上', async () => {
  let m = await fresh();
  fakeFetch({}, { down: true });
  assert.equal((await m.load('')).error.kind, 'unreachable');
  m = await fresh();
  fakeFetch({ 'fixtures/index.json': ['normal'] });
  assert.equal((await m.load('')).error.kind, 'unreachable');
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
    if (path === 'fixtures/index.json') return { ok: true, status: 200, json: async () => ['normal', 'trouble'] };
    if (path.startsWith('fixtures/')) return { ok: true, status: 200, json: async () => FX };
    if (down) throw new TypeError('fetch failed');
    return { ok: true, status: 200, text: async () => text };
  };
  return calls;
}

test('送按鈕：POST api/press，帶這頁的情境名與 JSON 內容；回應原樣解開', async () => {
  const { load, act } = await fresh();
  const calls = recordFetch('{"format":3,"ok":true,"job":null}');
  await load('?f=trouble');
  const body = { format: 3, button: 'B08', action: 'seen_all', job: null, version: null, check: null, input: null };
  assert.deepEqual(await act(body), { format: 3, ok: true, job: null });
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
    { format: 3, ok: true, job: { id: 1, version: 2, title: '新' } },
    { format: 3, ok: false, error: 'refused', job: { id: 2, version: 9 } },
    { format: 3, ok: true, job: { id: 7, version: 1 } },
  ];
  const files = { 'fixtures/index.json': ['planning', 'review'], 'fixtures/planning.json': { ...FX, snapshot: snap }, 'fixtures/review.json': { ...FX, snapshot: snap } };
  globalThis.fetch = async (path, init) => {
    if (init?.method === 'POST') return { text: async () => JSON.stringify(replies.shift()) };
    if (!(path in files)) return { ok: false, status: 404, json: async () => ({}) };
    return { ok: true, status: 200, json: async () => structuredClone(files[path]) };
  };
  await load('?f=planning');
  for (let i = 0; i < 3; i++) await act({ format: 3 });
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

test('開發用重放：回報看過、考題答了與跳過、每日整理反應三選一再按取消、有趣切換、變成工作；原本那份不被改', async () => {
  const { applyLists } = await fresh();
  const snap = {
    reports: [{ id: 31, seen: false, buttons: { B27: { can: true } } }],
    quizzes: [{ id: 31, state: 'open', tries: [], buttons: { B28: { can: true } } }, { id: 30, state: 'retry', tries: [], buttons: { B28: { can: true } } }],
  };
  const day = { date: '2026-12-09', items: [{ id: 901, title: 'A', reaction: null, fun: false, known: false, taken: null }] };
  const acts = [
    { action: 'report_seen', check: { report: 31 } },
    { action: 'quiz_answer', check: { quiz: 31 }, input: { answer: '我的答案' } },
    { action: 'quiz_skip', check: { quiz: 30 } },
    { action: 'digest_react', input: { item: 901, reaction: 'now' } },
    { action: 'digest_react', input: { item: 901, reaction: 'later' } },
    { action: 'digest_react', input: { item: 901, reaction: 'fun' } },
    { action: 'digest_to_job', input: { item: 901 } },
  ];
  const { snapshot, digest } = applyLists(acts, { snapshot: snap, digest: day });
  assert.deepEqual(snapshot.reports[0], { id: 31, seen: true, buttons: {} });
  assert.equal(snapshot.quizzes[0].state, 'judging');
  assert.deepEqual(snapshot.quizzes[0].tries, [{ answer: '我的答案', verdict: null, note: null }]);
  assert.equal(snapshot.quizzes[1].state, 'done');
  assert.deepEqual(digest.items[0], { id: 901, title: 'A', reaction: 'later', fun: true, known: false, taken: { id: null, title: 'A' } });
  const again = applyLists([...acts, { action: 'digest_react', input: { item: 901, reaction: 'later' } }], { digest: day }).digest;
  assert.equal(again.items[0].reaction, null, '同一顆再按一次是取消');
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
function pairFetch({ snapshot, pairReply = null, pressReply = { format: 3, ok: true, job: null } }) {
  const calls = [];
  globalThis.fetch = async (path, init = {}) => {
    calls.push({ path, init });
    if (path === 'fixtures/index.json') return { ok: true, status: 200, json: async () => ['unpaired'] };
    if (path.startsWith('fixtures/')) return { ok: true, status: 200, json: async () => ({ transport: 'up', now: 1, snapshot }) };
    const reply = path.startsWith('api/pair') ? pairReply : pressReply;
    return { ok: true, status: 200, text: async () => JSON.stringify(typeof reply === 'function' ? reply() : reply) };
  };
  return calls;
}
const SNAP = { at: 1, boot: 'b1', paired: false, buttons_open: true, jobs: [] };

test('配對：送 api/pair 帶碼；成功存鑰匙與開機編號，之後送按鈕與讀整包都帶 X-Now-Key，開發時整包疊成已配對', async () => {
  const ls = fakeStorage();
  const { load, pair, act } = await fresh();
  const calls = pairFetch({ snapshot: SNAP, pairReply: { format: 3, ok: true, key: 'k1', boot: 'b1' } });
  assert.equal((await load('?f=unpaired')).snapshot.paired, false);
  assert.deepEqual(await pair('00000000'), { format: 3, ok: true, key: 'k1', boot: 'b1' });
  const sent = calls.at(-1);
  assert.equal(sent.path, 'api/pair?f=unpaired');
  assert.equal(sent.init.method, 'POST');
  assert.deepEqual(JSON.parse(sent.init.body), { code: '00000000' });
  assert.deepEqual([ls.get('foreman.key.v1'), ls.get('foreman.boot.v1')], ['k1', 'b1']);
  assert.equal((await load('?f=unpaired')).snapshot.paired, true);
  assert.equal(calls.at(-1).init.headers['X-Now-Key'], 'k1');
  await act({});
  assert.equal(calls.at(-1).init.headers['X-Now-Key'], 'k1');
});

test('配對：碼不對不存任何東西，回應原樣', async () => {
  const ls = fakeStorage();
  const { pair } = await fresh();
  pairFetch({ snapshot: SNAP, pairReply: { format: 3, ok: false, error: 'bad_code' } });
  assert.deepEqual(await pair('1'), { format: 3, ok: false, error: 'bad_code' });
  assert.equal(ls.size, 0);
});

test('送按鈕回 not_paired：只清送出去那把；另一個分頁剛換的新鑰匙不清；之後整包疊成沒配對', async () => {
  const ls = fakeStorage({ 'foreman.key.v1': 'old', 'foreman.boot.v1': 'b1' });
  const { act } = await fresh();
  pairFetch({ snapshot: { ...SNAP, paired: true }, pressReply: () => {
    // 送出之後、回來之前，別的分頁配好換了新鑰匙。
    ls.set('foreman.key.v1', 'new');
    return { format: 3, ok: false, error: 'not_paired' };
  } });
  await act({});
  assert.equal(ls.get('foreman.key.v1'), 'new', '別的分頁剛存的新鑰匙不能被清掉');
  const m2 = await fresh();
  fakeStorage({ 'foreman.key.v1': 'old', 'foreman.boot.v1': 'b1' });
  pairFetch({ snapshot: { ...SNAP, paired: true, boot: 'b1' }, pressReply: { format: 3, ok: false, error: 'not_paired' } });
  await m2.act({});
  assert.equal(globalThis.localStorage.getItem('foreman.key.v1'), null, '送出去那把要清');
  assert.equal(globalThis.localStorage.getItem('foreman.boot.v1'), null);
  assert.equal((await m2.load('?f=unpaired')).snapshot.paired, false, '假資料寫 paired: true，被回過 not_paired 就當沒配');
});

test('整包的開機編號跟存的不同（後端重開過）：丟掉存的鑰匙，不當已配對', async () => {
  const ls = fakeStorage({ 'foreman.key.v1': 'k1', 'foreman.boot.v1': 'b0' });
  const { load } = await fresh();
  pairFetch({ snapshot: SNAP });
  assert.equal((await load('?f=unpaired')).snapshot.paired, false);
  assert.equal(ls.has('foreman.key.v1'), false);
  assert.equal(ls.has('foreman.boot.v1'), false);
});

test('沒有 localStorage（node、或瀏覽器擋了）：當沒鑰匙，照常讀與送', async () => {
  const { load, act } = await fresh();
  const calls = pairFetch({ snapshot: SNAP });
  assert.equal((await load('?f=unpaired')).snapshot.paired, false);
  await act({});
  assert.equal(calls.at(-1).init.headers['X-Now-Key'], undefined);
});
