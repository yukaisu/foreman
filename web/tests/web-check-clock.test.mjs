// 真瀏覽器檢查要停頁面時鐘的頁：假時鐘在打開網址之前就裝好，停時鐘只走 setClock（為什麼見那裡）。不開瀏覽器。
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';
import { openPage, setClock } from '../../scripts/web-check.mjs';

// 假的瀏覽器：照順序記下對頁面做了什麼。
const fake = () => {
  const calls = [];
  const page = {
    on: () => {},
    addInitScript: async () => {},
    unrouteAll: async () => {},
    close: async () => {},
    goto: async () => calls.push('goto'),
    clock: {
      install: async () => calls.push('install'),
      setFixedTime: async (ms) => calls.push(`setFixedTime ${ms}`),
    },
  };
  return { calls, browser: { newPage: async () => page } };
};

test('沒有事先裝好假時鐘的頁停不了時鐘，錯誤寫明要帶什麼', async () => {
  const { browser, calls } = fake();
  const { page } = await openPage(browser, 1000, 'about:blank');
  await assert.rejects(setClock(page, 5), /clock: true/);
  assert.deepEqual(calls, ['goto']);
});

test('假時鐘裝在打開網址與 before 之前，之後停得了', async () => {
  const { browser, calls } = fake();
  const { page } = await openPage(browser, 1000, 'about:blank', { clock: true, before: async () => calls.push('before') });
  await setClock(page, 5);
  assert.deepEqual(calls, ['install', 'before', 'goto', 'setFixedTime 5']);
});

test('真瀏覽器檢查裡直接停住或設定時間的只有 setClock 一處', async () => {
  const dir = new URL('../../scripts/', import.meta.url);
  const names = (await readdir(dir)).filter((n) => /^web-check.*\.mjs$/.test(n));
  const texts = await Promise.all(names.map((n) => readFile(new URL(n, dir), 'utf8')));
  const hits = texts.join('\n').match(/\.clock\.(setFixedTime|setSystemTime|pauseAt)\(/g);
  assert.deepEqual(hits, ['.clock.setFixedTime(']);
});
