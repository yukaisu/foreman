// 畫面抄的第二份要對得回格式說明（web/format/README.md）那一份。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { CHECK_KIND, GLOBAL_WHY, KIND_LABEL, NOTE_SOURCE, PR_STATES, REVIEW_PICK, RULE_LABEL, STANDUP_PART, TRACKS, WHY } from '../js/text.js';
import { KIND_ORDER, PLACES, STATE_GROUP } from '../js/board.js';
import { LOCAL_ONLY } from '../js/rules.js';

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

// 取某個標題後面第一張表的第一欄代號，照表的順序。
function codesAfter(marker) {
  const sec = doc.split(marker)[1];
  assert.ok(sec, `格式說明找不到「${marker}」`);
  return [...sec.split('\n\n')[1].matchAll(/^\| `([a-z_]+)` \|/gm)].map((m) => m[1]);
}

test('等你的類別與順序跟格式說明 `you.kind` 表一樣', () => {
  const codes = codesAfter('**`you.kind` 等你的哪一類**');
  assert.ok(codes.length >= 14, `表裡只讀到 ${codes.length} 個代號`);
  assert.deepEqual(KIND_ORDER, codes);
  assert.deepEqual(Object.keys(KIND_LABEL).sort(), [...codes].sort());
});

test('本週的組代號跟格式說明 `state` 表一樣', () => {
  const codes = codesAfter('**`state` 本週的哪一組**');
  assert.ok(codes.length >= 8, `表裡只讀到 ${codes.length} 個代號`);
  assert.deepEqual(Object.keys(STATE_GROUP).sort(), [...codes].sort());
});

test('去處六個代號跟格式說明「`place` 去處」那行一樣', () => {
  const line = doc.split('\n').find((l) => l.startsWith('**`place` 去處**'));
  assert.ok(line, '格式說明找不到「`place` 去處」那行');
  assert.deepEqual(PLACES, [...line.split('：')[1].matchAll(/`([a-z_]+)`/g)].map((m) => m[1]));
});

test('進度格兩種的格子名字跟格式說明「`progress`」那節一樣', () => {
  const sec = doc.split('### `progress`')[1].split('###')[0];
  const read = (track) => sec.match(new RegExp(`\`${track}\`（[^：]+：([^）]+)）`))?.[1].split('・');
  assert.deepEqual(TRACKS.work, read('work'));
  assert.deepEqual(TRACKS.topic, read('topic'));
});

test('PR 五種狀態跟格式說明欄位表 `pr` 那列一樣', () => {
  const row = doc.split('\n').find((l) => l.startsWith('| `pr` |'));
  assert.ok(row, '欄位表找不到 `pr` 那列');
  const codes = [...row.split('`state` 是')[1].matchAll(/`([a-z_]+)`/g)].map((m) => m[1]);
  assert.equal(codes.length, 5, row);
  assert.deepEqual(Object.keys(PR_STATES).sort(), codes.sort());
});

// 一行裡某幾個字之後、到「；」「。」或「|」之前的代號（跟形狀測試讀代號的寫法一樣）。
function codesIn(startsWith, lead) {
  const line = doc.split('\n').find((l) => l.startsWith(startsWith));
  assert.ok(line, `格式說明找不到「${startsWith}」那行`);
  const rest = line.split(lead)[1];
  assert.ok(rest !== undefined, `「${startsWith}」那行沒有「${lead}」`);
  return [...rest.split(/[；。|]/)[0].matchAll(/`([a-z_]+)`/g)].map((m) => m[1]);
}

test('每週功能的五組代號跟格式說明一樣：回顧選的去處、早會稿的段、記下的事從哪來、檢討與試行兩種、該亮哪個入口', () => {
  assert.deepEqual(Object.keys(REVIEW_PICK), codesIn('| `review_pick` |', '選了哪個：'));
  assert.deepEqual(Object.keys(STANDUP_PART), codesIn('| `lines` |', '是哪一段：'));
  assert.deepEqual(Object.keys(NOTE_SOURCE), codesIn('| `source` |', '從哪來：'));
  assert.deepEqual(Object.keys(CHECK_KIND), codesIn('| `kind` | 代號 | 哪種', '哪種：'));
  assert.deepEqual(['plan', 'review'], codesIn('| `nudge` |', '入口：'));
});

test('試行規則 B47 的按鈕字跟動作表那幾列一樣', () => {
  const rows = doc.split('\n').filter((l) => l.startsWith('| B47 '));
  const inDoc = Object.fromEntries(rows.map((l) => {
    const c = l.split('|').map((x) => x.trim());
    return [c[2].replaceAll('`', ''), c[1].replace(/^B47 /, '')];
  }));
  assert.ok(rows.length >= 7, `動作表只讀到 ${rows.length} 列 B47`);
  assert.deepEqual(RULE_LABEL, inDoc);
});

test('只在畫面動的按鈕跟格式說明那段第一句一樣', () => {
  const line = doc.split('\n').find((l) => l.startsWith('**只在畫面上動、不送後端的按鈕**'));
  assert.ok(line, '格式說明找不到「只在畫面上動、不送後端的按鈕」那段');
  const first = line.split('。')[0];
  assert.deepEqual([...LOCAL_ONLY].sort(), [...first.matchAll(/B\d\d/g)].map((m) => m[0]).sort());
});
