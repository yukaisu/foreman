// 真瀏覽器檢查的截圖：機器忙時瀏覽器偶爾截不到，再截就好；其他錯不能被蓋掉。不開瀏覽器。
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { snap } from '../../scripts/web-check.mjs';

const BUSY = 'page.screenshot: Protocol error (Page.captureScreenshot): Unable to capture screenshot';

// 假的頁面：照順序丟這幾個錯，丟完就截成功。
const page = (...errors) => {
  const calls = [];
  return { calls, screenshot: async (opts) => {
    calls.push(opts);
    if (errors.length) throw new Error(errors.shift());
    return 'png';
  } };
};

test('截不到就再截，第三次成功算成功，每次都用同一份設定', async () => {
  const p = page(BUSY, BUSY);
  const opts = { path: 'a.png', fullPage: true };
  assert.equal(await snap(p, opts, 0), 'png');
  assert.deepEqual(p.calls, [opts, opts, opts]);
});

test('連三次都截不到就丟錯，不一直試', async () => {
  const p = page(BUSY, BUSY, BUSY, BUSY);
  await assert.rejects(snap(p, {}, 0), /Unable to capture/);
  assert.equal(p.calls.length, 3);
});

test('其他錯第一次就丟，不再試', async () => {
  const p = page('Target page, context or browser has been closed');
  await assert.rejects(snap(p, {}, 0), /has been closed/);
  assert.equal(p.calls.length, 1);
});

test('檢查裡的截圖都走 snap', async () => {
  const text = await readFile(new URL('../../scripts/web-check.mjs', import.meta.url), 'utf8');
  assert.deepEqual(text.match(/[\w)]+\.screenshot\(/g), ['on.screenshot(']);
});
