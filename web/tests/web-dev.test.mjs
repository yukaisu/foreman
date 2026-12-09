// 開發伺服器實測：只送 web/ 底下的檔，每個回應都帶安全設定檔裡的每個標頭。
import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import { request } from 'node:http';
import { readdir } from 'node:fs/promises';
import { join } from 'node:path';
import { start, securityHeaders, WEB_ROOT } from '../../scripts/web-dev.mjs';

let srv;
let headers;
before(async () => {
  srv = await start({ port: 0 });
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

test('/fixtures/index.json 只列 web/fixtures/ 裡的 .json，去掉副檔名', async () => {
  const res = await get('/fixtures/index.json');
  assert.equal(res.status, 200);
  hasAllSecurityHeaders(res);
  const want = (await readdir(join(WEB_ROOT, 'fixtures')))
    .filter((f) => f.endsWith('.json'))
    .map((f) => f.replace(/\.json$/, ''))
    .sort();
  assert.deepEqual(JSON.parse(res.body), want);
  assert.ok(want.includes('normal') && want.includes('offline'));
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
