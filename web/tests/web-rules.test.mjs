// 網頁程式的寫法規則：掃 web/js/*.js 原文。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';

const dir = new URL('../js/', import.meta.url);
const files = (await readdir(dir)).filter((f) => f.endsWith('.js'));
const src = Object.fromEntries(await Promise.all(files.map(async (f) => [f, await readFile(new URL(f, dir), 'utf8')])));

// 拿掉註解再掃，說明文字裡提到這些字不算。
function code(f) {
  return src[f].replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|[^:])\/\/.*$/gm, '$1');
}

function offenders(pattern, except = []) {
  return files.filter((f) => !except.includes(f) && pattern.test(code(f)));
}

test('有掃到網頁程式', () => {
  for (const f of ['dom.js', 'source.js', 'text.js', 'rules.js', 'board.js', 'topbar.js', 'main.js', 'rows.js', 'table.js', 'side.js']) assert.ok(files.includes(f), f);
});

test('不把字串當 HTML 塞進畫面', () => {
  assert.deepEqual(offenders(/\b(innerHTML|outerHTML|insertAdjacentHTML)\b|document\.write\b/), []);
});

test('建元素只走 dom.js', () => {
  assert.deepEqual(offenders(/\bcreateElement(NS)?\s*\(/, ['dom.js']), []);
});

test('只有 source.js 碰得到真的時鐘', () => {
  assert.deepEqual(offenders(/\bDate\.now\s*\(|\bnew Date\s*\(\s*\)|\bperformance\.now\s*\(/, ['source.js']), []);
});

test('純函式那四支不碰畫面、也不引畫畫面的檔', () => {
  for (const f of ['text.js', 'rules.js', 'board.js', 'week.js']) {
    assert.doesNotMatch(code(f), /\b(document|window|location|navigator)\b/, f);
    assert.doesNotMatch(code(f), /from\s+['"]\.\/(dom|topbar|main|source|rows|table|side|summary|picker|panel|act)\.js['"]/, f);
  }
});
