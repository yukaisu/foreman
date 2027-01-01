// 開發伺服器實測：只送 web/ 底下的檔，每個回應都帶安全設定檔裡的每個標頭。
import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import { request } from 'node:http';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { start, securityHeaders, sameJson, WEB_ROOT } from '../../scripts/web-dev.mjs';
import { pairText, resultText } from '../js/text.js';

let srv;
let headers;
before(async () => {
  srv = await start({ port: 0, delay: 0 });
  headers = await securityHeaders();
});
after(() => srv.server.close());

// 用 node:http 送原樣的路徑：fetch 會先把 ../ 解掉，測不到伺服器自己的防守。
function get(path) {
  return new Promise((ok, fail) => {
    const req = request({ host: '127.0.0.1', port: srv.port, path, method: 'GET' }, (res) => {
      let body = '';
      res.setEncoding('utf8');
      res.on('data', (c) => (body += c));
      res.on('end', () => ok({ status: res.statusCode, headers: res.headers, body }));
    });
    req.on('error', fail);
    req.end();
  });
}

function hasAllSecurityHeaders(res) {
  for (const [k, v] of Object.entries(headers)) {
    assert.equal(res.headers[k.toLowerCase()], v, `少了或不對：${k}`);
  }
}

test('首頁與正常的檔回 200，帶齊每個安全標頭與對的類型', async () => {
  for (const [path, type] of [
    ['/', 'text/html'],
    ['/index.html', 'text/html'],
    ['/css/now.css', 'text/css'],
    ['/js/main.js', 'text/javascript'],
    ['/assets/icons.svg', 'image/svg+xml'],
    ['/fixtures/normal.json', 'application/json'],
  ]) {
    const res = await get(path);
    assert.equal(res.status, 200, path);
    assert.ok(res.headers['content-type'].startsWith(type), `${path} 的類型是 ${res.headers['content-type']}`);
    hasAllSecurityHeaders(res);
  }
  assert.equal((await get('/')).body, (await get('/work.html')).body, '打開網址是新面板');
  assert.notEqual((await get('/')).body, (await get('/index.html')).body);
});

test('跑出 web/ 的路徑一律 404，也帶安全標頭', async () => {
  for (const path of [
    '/../scripts/web-dev.mjs',
    '/%2e%2e/scripts/web-dev.mjs',
    '/%2E%2E/%2E%2E/etc/passwd',
    '/..%2fscripts%2fweb-dev.mjs',
    '/css/..%2f..%2fscripts/web-dev.mjs',
    '/css/../../scripts/web-dev.mjs',
    '/%2e%2e%5cscripts%5cweb-dev.mjs',
    '/index.html%00.css',
    '/%E0%A4%A',
  ]) {
    const res = await get(path);
    assert.equal(res.status, 404, path);
    assert.doesNotMatch(res.body, /createServer/, path);
    hasAllSecurityHeaders(res);
  }
});

test('%2f 解開後還在 web/ 底下就照常送', async () => {
  const res = await get('/css%2fnow.css');
  assert.equal(res.status, 200);
});

test('不認得的副檔名與資料夾本身回 404', async () => {
  for (const path of ['/format/README.md', '/css/', '/js', '/fixtures/']) {
    assert.equal((await get(path)).status, 404, path);
  }
});

test('整包：回那份情境的 snapshot，標明是假後端；演連不上的那份另外標；沒有的情境回 missing', async () => {
  for (const name of ['normal', 'offline']) {
    const res = await get(`/api/home?f=${name}`);
    const fx = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', `${name}.json`), 'utf8'));
    assert.equal(res.status, 200);
    hasAllSecurityHeaders(res);
    assert.deepEqual(JSON.parse(res.body), fx.snapshot);
    assert.equal(res.headers['x-fake-backend'], '1');
    assert.equal(res.headers['x-fake-now'], String(fx.now));
    assert.equal(res.headers['x-fake-transport'], name === 'offline' ? 'down' : undefined);
  }
  const miss = await get('/api/home?f=nope');
  assert.equal(miss.status, 404);
  assert.equal(JSON.parse(miss.body).error, 'missing');
});

test('通知線：一直開著、帶安全標頭，不送「有變了」', async () => {
  const res = await new Promise((ok, fail) => {
    const req = request({ host: '127.0.0.1', port: srv.port, path: '/api/events?f=normal' }, ok);
    req.on('error', fail);
    req.end();
  });
  hasAllSecurityHeaders(res);
  assert.equal(res.headers['content-type'], 'text/event-stream');
  const first = await new Promise((ok) => res.once('data', (d) => ok(String(d))));
  assert.ok(first.startsWith(':'), first);
  assert.equal(res.complete, false);
  res.destroy();
});

test('只收 GET', async () => {
  const res = await new Promise((ok, fail) => {
    const req = request({ host: '127.0.0.1', port: srv.port, path: '/', method: 'POST' }, ok);
    req.on('error', fail);
    req.end();
  });
  assert.equal(res.statusCode, 405);
  res.resume();
});

// 送一個請求，回 {status, headers, json}。
function call(path, { method = 'GET', body = null, type = 'application/json' } = {}) {
  return new Promise((ok, fail) => {
    const req = request({ host: '127.0.0.1', port: srv.port, path, method, headers: body === null ? {} : { 'Content-Type': type } }, (res) => {
      let text = '';
      res.setEncoding('utf8');
      res.on('data', (c) => (text += c));
      res.on('end', () => ok({ status: res.statusCode, headers: res.headers, json: JSON.parse(text) }));
    });
    req.on('error', fail);
    if (body !== null) req.write(body);
    req.end();
  });
}
const fixture = async (name) => JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', `${name}.json`), 'utf8'));

test('假後端：每筆 replies 的送出內容拿回第一筆送出一樣的回應', async () => {
  const dup = [];
  for (const name of ['normal', 'trouble', 'planning', 'review', 'act-replies']) {
    const fx = await fixture(name);
    for (const [i, r] of fx.replies.entries()) {
      const first = fx.replies.find((x) => sameJson(x.sent, r.sent));
      if (first !== r) dup.push(`${name} 第 ${i + 1} 筆`);
      const res = await call(`/api/press?f=${name}`, { method: 'POST', body: JSON.stringify(r.sent) });
      assert.equal(res.status, 200);
      hasAllSecurityHeaders(res);
      assert.deepEqual(res.json, first.reply, `${name} 第 ${i + 1} 筆`);
    }
  }
  // 送出內容一樣的只有這兩筆（跟第 5 筆一樣）；多了少了都要回來看假後端該回哪筆。
  assert.deepEqual(dup, ['act-replies 第 9 筆', 'act-replies 第 11 筆']);
});

test('假後端：沒有例子的按法回「後端出錯：假資料沒準備這顆的結果」，不假裝完成；頁面層一樣', async () => {
  const fx = await fixture('normal');
  const j431 = fx.snapshot.jobs.find((j) => j.id === 431);
  const none = { format: 4, ok: false, error: 'server', raw: '假資料沒準備這顆的結果' };
  const sent = { format: 4, button: 'B14', action: 'plan_approve', job: 431, version: j431.version, check: j431.buttons.B14.check ?? null, input: null };
  assert.deepEqual((await call('/api/press?f=normal', { method: 'POST', body: JSON.stringify(sent) })).json, none);
  const page = { format: 4, button: 'B08', action: 'seen_all', job: null, version: null, check: null, input: null };
  assert.deepEqual((await call('/api/press?f=normal', { method: 'POST', body: JSON.stringify(page) })).json, none);
  assert.deepEqual(resultText(none), { phase: 'bad', text: '操作失敗：後端錯誤：假資料沒準備這顆的結果' });
});

test('假後端配對：碼 00000000 回鑰匙與那份的開機編號；11111111 演用過了、22222222 演猜錯太多次；其他錯碼、沒帶碼回 bad_code；只收 POST', async () => {
  const fx = await fixture('unpaired');
  const ok = await call('/api/pair?f=unpaired', { method: 'POST', body: JSON.stringify({ code: '00000000' }) });
  assert.equal(ok.status, 200);
  hasAllSecurityHeaders(ok);
  assert.deepEqual(ok.json, { format: 4, ok: true, key: 'dev-key-not-secret', boot: fx.snapshot.boot });
  for (const body of [{ code: '12345678' }, { code: '' }, {}]) {
    assert.deepEqual((await call('/api/pair?f=unpaired', { method: 'POST', body: JSON.stringify(body) })).json, { format: 4, ok: false, error: 'bad_code' }, JSON.stringify(body));
  }
  for (const [code, error] of [['11111111', 'code_used'], ['22222222', 'locked']]) {
    assert.deepEqual((await call('/api/pair?f=unpaired', { method: 'POST', body: JSON.stringify({ code }) })).json, { format: 4, ok: false, error }, code);
  }
  assert.equal((await call('/api/pair?f=unpaired')).status, 405);
  assert.deepEqual(pairText(ok.json), { ok: true, text: '' });
});

test('假後端：按鈕只收 POST 的 JSON，64 KB 以內；情境名不在清單回 404', async () => {
  assert.equal((await call('/api/press?f=normal', { method: 'POST', body: 'not json' })).status, 400);
  for (const body of ['null', '1', '"x"', '[]']) assert.equal((await call('/api/press?f=normal', { method: 'POST', body })).status, 400, body);
  assert.equal((await call('/api/press?f=normal', { method: 'POST', body: '{}', type: 'Application/JSON; charset=utf-8' })).status, 200);
  assert.equal((await call('/api/press?f=normal', { method: 'POST', body: '{}', type: 'text/plain' })).status, 400);
  assert.equal((await call('/api/press?f=normal', { method: 'POST', body: JSON.stringify({ x: 'a'.repeat(70 * 1024) }) })).status, 400);
  assert.equal((await call('/api/press?f=normal')).status, 405);
  const res = await call('/api/press?f=../security-headers', { method: 'POST', body: '{}' });
  assert.equal(res.status, 404);
  assert.equal(res.json.error, 'not_found');
});

test('假後端：面板找得到回 panel，找不到回 not_found；改版報告另一個鍵', async () => {
  const ok = await call('/api/panel?job=412&f=normal');
  assert.equal(ok.status, 200);
  assert.equal(ok.json.ok, true);
  assert.ok(ok.json.panel.plan.text.length > 0);
  const rev = await call('/api/panel?revision=3&f=normal');
  assert.ok(Array.isArray(rev.json.revision_panel.items));
  for (const path of ['/api/panel?job=999&f=normal', '/api/panel?job=constructor&f=normal', '/api/panel?job=412&f=many', '/api/panel?revision=9&f=normal']) {
    const res = await call(path);
    assert.equal(res.status, 404, path);
    assert.equal(res.json.error, 'not_found', path);
  }
});

test('假後端：回報全文、某天的每日整理、過去的早會稿各回自己的欄；找不到、沒說要什麼回 not_found；好幾個照順序取第一個', async () => {
  assert.equal(typeof (await call('/api/panel?report=31&f=normal')).json.report_panel.text, 'string');
  const day = (await call('/api/panel?digest=2026-12-09&f=normal')).json.digest_panel;
  assert.equal(day.date, '2026-12-09');
  assert.ok(Array.isArray(day.items) && day.items.length > 0);
  assert.ok(Array.isArray((await call('/api/panel?standup=30&f=normal')).json.standup.lines));
  assert.equal((await call('/api/panel?standup=30&report=31&f=normal')).json.report_panel.text.length > 0, true, 'report 排在 standup 前面');
  for (const path of ['/api/panel?report=999&f=normal', '/api/panel?digest=2020-01-01&f=normal', '/api/panel?standup=constructor&f=normal', '/api/panel?f=normal', '/api/panel?report=31&f=many']) {
    const res = await call(path);
    assert.equal(res.status, 404, path);
    assert.equal(res.json.error, 'not_found', path);
  }
});

test('假後端：讀檔只讀那件自己的，檔名帶 / 或 .. 一律找不到', async () => {
  const ok = await call(`/api/file?job=416&name=${encodeURIComponent('README.md')}&f=normal`);
  assert.equal(ok.json.kind, 'text');
  for (const name of ['../README.md', '..', 'a/b', '..%2fREADME.md', 'README.md%00']) {
    const res = await call(`/api/file?job=416&name=${encodeURIComponent(name)}&f=normal`);
    assert.equal(res.status, 404, name);
  }
  assert.equal((await call('/api/file?job=405&name=README.md&f=normal')).status, 404);
});
