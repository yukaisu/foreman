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
