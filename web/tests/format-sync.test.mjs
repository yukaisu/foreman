// 畫面抄的第二份要對得回格式說明（web/format/README.md）那一份。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { GLOBAL_WHY, WHY } from '../js/text.js';

const doc = await readFile(new URL('../format/README.md', import.meta.url), 'utf8');

// 取「`why` 第一版：」後面那張表的第一欄代號。
function whyCodesInDoc() {
  const after = doc.split('`why` 第一版：')[1];
  assert.ok(after, '格式說明找不到「`why` 第一版：」那張表');
  const codes = [];
  let inTable = false;
  for (const line of after.split('\n')) {
    if (line.startsWith('|')) {
      inTable = true;
      const m = line.match(/^\|\s*`([a-z_]+)`\s*\|/);
      if (m) codes.push(m[1]);
    } else if (inTable) {
      break;
    }
  }
  return codes;
}

test('停用原因代號跟格式說明那張表一模一樣', () => {
  const inDoc = whyCodesInDoc();
  assert.ok(inDoc.length >= 5, `表裡只讀到 ${inDoc.length} 個代號`);
  assert.deepEqual(Object.keys(WHY).sort(), inDoc.sort());
});

test('畫面自己判的原因不跟格式的代號撞名', () => {
  for (const k of Object.keys(GLOBAL_WHY)) assert.equal(k in WHY, false, k);
});

test('頁頂用到的三個系統欄位都在「一包首頁資料」表裡', () => {
  const sec = doc.split('## 一包首頁資料')[1].split('**`revisions` 改版報告**')[0];
  for (const f of ['web_version', 'upgrade_raw', 'health', 'paired', 'buttons_open', 'buttons_off_raw', 'at']) {
    assert.match(sec, new RegExp(`^\\| \`${f}\` \\|`, 'm'), f);
  }
});
