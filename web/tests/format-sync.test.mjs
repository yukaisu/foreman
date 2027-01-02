// 畫面抄的第二份要對得回格式說明（web/format/README.md）那一份。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { CHECKUP_STATE, CHECKUP_VERDICT, STALL_LOOK, STALL_RING, STALL_STATE, CHECK_KIND, GLOBAL_WHY, KIND_LABEL, NOTE_SOURCE, PR_STATES, REVIEW_PICK, PLAN_DETAIL, RULE_LABEL, STANDUP_PART, TRACKS, WHY } from '../js/text.js';
import { KIND_ORDER, PLACES, STATE_GROUP } from '../js/board.js';
import { LOCAL_ONLY } from '../js/rules.js';
import { ACTIONS, CHANGED_TEXT, CONFIRM_GAP_MS, REPAIRED_TEXT, TWICE } from '../js/act.js';
import { BLOCKED_LABEL, CHAT_MODES, PAIR_FAIL, REFUSED, UNPAIRED_TEXT } from '../js/text.js';
import { SUMMARY_KEYS } from '../js/views.js';
import { GATE_SAY, headline, NO_ASKS, OTHER_LABEL } from '../js/text.js';
import { DEPTH, DEPTH_DEFAULT, JUST_STARTED, KNOW, KNOW_DEFAULT } from '../js/rows.js';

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
  assert.deepEqual([...LOCAL_ONLY].sort(), [...first.matchAll(/B\d{2,}/g)].map((m) => m[0]).sort());
});

// 「每顆按鈕的動作」那張大表：[{code, label, action, twice}]。
function actionRows() {
  const sec = doc.split('## 每顆按鈕的動作')[1].split('\n## ')[0];
  const rows = [...sec.matchAll(/^\| (B\d{2,})([^|]*)\| `([a-z_]+)` \| [^|]+ \| ([^|]+) \|/gm)].map((m) => ({ code: m[1], label: m[2].trim(), action: m[3], twice: m[4].trim() }));
  assert.ok(rows.length >= 70, `動作表只讀到 ${rows.length} 列`);
  return rows;
}

test('每顆按鈕的動作名跟格式說明那張表一樣', () => {
  const want = {};
  for (const r of actionRows()) (want[r.code] ??= new Set()).add(r.action);
  assert.deepEqual(Object.keys(ACTIONS).sort(), Object.keys(want).sort());
  for (const [code, list] of Object.entries(ACTIONS)) assert.deepEqual([...list].sort(), [...want[code]].sort(), code);
});

test('要按兩下的跟表裡「兩次」是「是」的列一樣；同一顆另有「否」的列時照選項字分', () => {
  const rows = actionRows();
  const want = new Set();
  for (const r of rows.filter((x) => x.twice === '是')) {
    const split = rows.some((x) => x.code === r.code && x.twice !== '是');
    want.add(split ? `${r.code} ${r.label}` : r.code);
  }
  assert.ok(want.size >= 7, [...want].join('、'));
  assert.deepEqual([...TWICE].sort(), [...want].sort());
});

test('做不了的原因代號跟「### 做不了」表一樣，前四種的字照抄「意思」欄；told 只寫後端的原文，沒有自己的字', () => {
  const sec = doc.split('### 做不了')[1].split('\n### ')[0];
  const rows = [...sec.split('foreman 拒絕一個動作時')[0].matchAll(/^\| `([a-z_]+)` \| ([^|]+) \|$/gm)].map((m) => [m[1], m[2].trim()]).filter(([c]) => c !== 'reason');
  assert.equal(rows.length, 6);
  assert.deepEqual([...Object.keys(REFUSED), 'told'].sort(), rows.map((r) => r[0]).sort());
  for (const [code, mean] of rows) if (!['failed', 'told'].includes(code)) assert.equal(REFUSED[code], mean, code);
});

test('面板摘要的欄位名跟「面板的摘要」表一樣', () => {
  const sec = doc.split('### 面板的摘要')[1].split('\n### ')[0];
  const names = [...sec.matchAll(/^\| `([a-z_]+)` \|/gm)].map((m) => m[1]);
  assert.deepEqual(SUMMARY_KEYS, names);
});

test('懂多少、要懂到多深：送出的代號與畫面上的字跟格式說明那段一樣', () => {
  const line = doc.split('\n').find((l) => l.startsWith('**懂多少、要懂到多深**'));
  assert.ok(line, '格式說明找不到「懂多少、要懂到多深」那段');
  const read = (lead) => [...line.split(lead)[1].split(/[；。]/)[0].matchAll(/`([a-z]+)` ([^、]+)/g)].map((m) => [m[1], m[2]]);
  assert.deepEqual(KNOW, read('你現在懂多少：'));
  assert.deepEqual(DEPTH, read('要懂到多深：'));
  // 沒選就送預設：要是代號，不是畫面上的字。
  assert.ok(KNOW.some(([code]) => code === KNOW_DEFAULT), KNOW_DEFAULT);
  assert.ok(DEPTH.some(([code]) => code === DEPTH_DEFAULT), DEPTH_DEFAULT);
});

test('配對沒成功的四種代號與字跟「### 配對」表一樣；「沒配對」那句跟「送出與回應」表一樣', () => {
  const sec = doc.split('\n### 配對\n')[1].split('\n### ')[0];
  const rows = [...sec.matchAll(/^\| [^|]+ \| `\{format, ok: false, error: "([a-z_]+)"\}` \| 「(.+?)」 \|$/gm)].map((m) => [m[1], m[2]]);
  assert.equal(rows.length, 4, '表裡該讀到四種失敗');
  assert.deepEqual(Object.fromEntries(rows), PAIR_FAIL);
  const main = doc.split('\n## 送出與回應\n')[1].split('\n### ')[0];
  const unpaired = main.split('\n').find((l) => l.startsWith('| 沒配對 |'))?.split('|')[3].match(/「(.+?)」/)?.[1];
  assert.equal(unpaired, UNPAIRED_TEXT);
  const repaired = main.split('\n').find((l) => l.startsWith('| 沒配對 |'))?.split('|')[3].match(/「([^「」]+)」[^「」]*$/)?.[1];
  assert.equal(repaired, REPAIRED_TEXT, '「沒配對」那列最後一句（重抓後已配對時寫的）');
});

test('只同意看到的那一版：沒送出時那句、0.6 秒，跟格式說明那段一樣', () => {
  const line = doc.split('\n').find((l) => l.startsWith('**只同意看到的那一版**')) ?? '';
  assert.equal(line.match(/旁邊寫「(.+?)」/)?.[1], CHANGED_TEXT);
  assert.equal(Number(line.match(/不到 ([\d.]+) 秒/)?.[1]) * 1000, CONFIRM_GAP_MS);
});

// 畫面自己寫的白話（`other` 認得的兩種、`asks` 是 null 時每種關卡各一句與其他那句）與 `doing` 是 null 時那句：格式說明寫了同一句，兩邊要一樣。
test('白話句：other 兩種、asks 與 doing 是 null 時那句，跟格式說明同一句', () => {
  const other = doc.split('`other` 現在有兩種')[1]?.split('\n')[0] ?? '';
  for (const [code, text] of Object.entries(OTHER_LABEL)) {
    assert.ok(other.includes(`\`${code}\` 寫「${text}」`), `格式說明 other 那段沒寫 ${code} 的「${text}」`);
    assert.equal(headline({ id: 1, state: 'needs_you', you: { kind: 'other', other: code } }), text);
  }
  const asks = doc.split('\n').find((l) => l.startsWith('| `asks` |')) ?? '';
  // 每種關卡各一句：格式說明逐句寫、畫面照寫；種類數也要一樣（格式說明多寫一種、畫面漏了會紅）。
  const gates = asks.split('null 時畫面照種類寫：')[1]?.split('；其他寫')[0] ?? '';
  assert.equal(gates.match(/`[a-z_]+` 寫「/g)?.length, Object.keys(GATE_SAY).length, `格式說明 asks 那格的關卡句是「${gates}」`);
  for (const [code, text] of Object.entries(GATE_SAY)) {
    assert.ok(gates.includes(`\`${code}\` 寫「${text}」`), `格式說明 asks 那格沒寫 ${code} 的「${text}」`);
    assert.equal(headline({ id: 1, state: 'needs_you', you: { kind: code, asks: null } }), text);
  }
  assert.ok(asks.includes(`；其他寫「${NO_ASKS}」`), `格式說明 asks 那格是「${asks}」`);
  assert.equal(headline({ id: 1, state: 'needs_you', you: { kind: 'report', asks: null } }), NO_ASKS);
  assert.ok(doc.includes(`null 時畫面寫「${JUST_STARTED}」`), '格式說明 doing 那句對不上');
});

test('沒叫 AI 的原因代號跟格式說明「`blocked` 是為什麼現在沒去叫 AI」那句一樣', () => {
  const codes = codesIn('`blocked` 是為什麼現在沒去叫 AI', '`why` 是');
  assert.equal(codes.length, 13, codes.join());
  assert.deepEqual(Object.keys(BLOCKED_LABEL).sort(), codes.sort());
});

test('〔對話〕送出會怎樣的代號（`ai.chat_mode`）跟格式說明那段一樣', () => {
  const line = doc.split('\n').find((l) => l.startsWith('`chat_mode` 是'));
  assert.ok(line, '格式說明找不到「`chat_mode` 是」那段');
  // 每個值寫在「值：」之後、每段以頓號分開，括號裡的說明不算。
  const values = line.split('值：')[1].split(/[；。]/)[0];
  const codes = [...values.replace(/（[^）]*）/g, '').matchAll(/`([a-z_]+)`/g)].map((m) => m[1]);
  assert.deepEqual(codes, CHAT_MODES);
});

test('重試中的動作與「你按過什麼」代號跟格式說明「`retry` 是控制程式自己做的那一格」那段一樣', async () => {
  const { RETRY_ACTION, RETRY_AFTER_YOU } = await import('../js/text.js');
  const lead = '`retry` 是控制程式自己做的那一格';
  assert.deepEqual(Object.keys(RETRY_ACTION).sort(), codesIn(lead, '`action` 是哪個動作：').sort());
  assert.deepEqual(Object.keys(RETRY_AFTER_YOU).sort(), codesIn(lead, '`after_you` 是這個動作是不是你按過才做的：').sort());
});

test('控制程式步驟的名稱表（`STEP_SAY`）跟格式說明「`ai`」那節 `step` 的動作代號一樣', async () => {
  const { STEP_SAY } = await import('../js/text.js');
  const lines = doc.split('\n').filter((l) => l.startsWith('`step` 是現在停在哪種步驟'));
  assert.equal(lines.length, 1, '格式說明要剛好一行以「`step` 是現在停在哪種步驟」開頭');
  const lead = '`action` 是控制程式做哪個動作：';
  const codes = [...lines[0].split(lead)[1].split('；')[0].matchAll(/`([a-z_]+)`/g)].map((m) => m[1]);
  assert.ok(codes.length >= 10, codes.join());
  assert.deepEqual(Object.keys(STEP_SAY).sort(), codes.sort());
});

test('做到好停在合併的原因代號跟格式說明「### `through`」那段一樣', async () => {
  const { THROUGH_STOP } = await import('../js/text.js');
  const line = doc.split('\n').find((l) => l.startsWith('`why` 是第一個中的原因：'));
  assert.ok(line, '格式說明找不到「`why` 是第一個中的原因：」那段');
  const codes = [...line.split('。')[0].matchAll(/`([a-z_]+)`/g)].map((m) => m[1]).filter((c) => c !== 'why');
  assert.deepEqual(Object.keys(THROUGH_STOP), codes);
});

test('誰標的、拿掉會怎樣、由誰放行的代號跟格式說明「### `look`」那段一樣', async () => {
  const { LOOK_WHO, LOOK_OFF, PASSED_BY } = await import('../js/text.js');
  const codes = (lead, said) => [...doc.split('\n').find((l) => l.includes(lead)).split(lead)[1].split('。')[0].matchAll(/`([a-z_]+)`/g)].map((m) => m[1]).filter((c) => c in said || c !== 'why');
  assert.deepEqual(Object.keys(LOOK_WHO), codes('`who` 是誰標的：', LOOK_WHO));
  assert.deepEqual(Object.keys(LOOK_OFF), codes('`off` 是現在拿掉會怎樣：', LOOK_OFF));
  assert.deepEqual(Object.keys(PASSED_BY).sort(), codes('`by` 是由誰放行：', PASSED_BY).sort());
});

test('回話換成編號的規則：接工作的動詞、數東西的字跟控制程式那份一樣', async () => {
  const js = await readFile(new URL('../js/text.js', import.meta.url), 'utf8');
  const rs = await readFile(new URL('../../crates/foreman/src/store/codes.rs', import.meta.url), 'utf8');
  const words = (text) => [...text.matchAll(/["']([a-z-]+)["']/g)].map((m) => m[1]).sort();
  const jsVerbs = js.match(/const JOB_VERBS = \[([^\]]+)\]/)?.[1];
  const rsVerbs = rs.match(/const JOB_VERBS: \[&str; \d+\] = \[([^\]]+)\]/)?.[1];
  assert.ok(jsVerbs && rsVerbs);
  assert.deepEqual(words(jsVerbs), words(rsVerbs));
  const rsCounts = rs.match(/const COUNTS: &str = "([^"]+)";/)?.[1];
  assert.ok(rsCounts);
  assert.ok(js.includes(`*[${rsCounts}]`), `text.js 的 JOB_NUMBER 要用「${rsCounts}」`);
});

test('替你填好的退回原因跟控制程式認的一字不差：那不是你的決定，不能拿來把還在談的改成定了', async () => {
  const js = await readFile(new URL('../js/views.js', import.meta.url), 'utf8');
  const rs = await readFile(new URL('../../crates/foreman/src/store/sorted.rs', import.meta.url), 'utf8');
  const filled = js.match(/const AS_SAID = '([^']+)';/)?.[1];
  assert.ok(filled);
  assert.equal(rs.match(/pub const AS_SAID: &str = "([^"]+)";/)?.[1], filled);
});

test('計畫分上下半的那一行跟控制程式認的一字不差', async () => {
  const rs = await readFile(new URL('../../crates/foreman/src/engine/program/check_words.rs', import.meta.url), 'utf8');
  assert.equal(PLAN_DETAIL, rs.match(/pub const DETAIL: &str = "([^"]+)";/)?.[1]);
});

test('失敗卡「另一個 AI」的五種狀態與三種判斷跟格式說明 `failed` 那列一樣', () => {
  assert.deepEqual(Object.keys(CHECKUP_STATE), codesIn('| `failed` | `{how', '`checkup.state` 是'));
  assert.deepEqual(Object.keys(CHECKUP_VERDICT), codesIn('| `failed` | `{how', '`checkup.verdict` 是'));
});

test('摘要「另一個 AI」看卡住的五種狀態、三種原因、三種判斷跟格式說明 `stall` 那列一樣，判斷的字也一樣', () => {
  assert.deepEqual(Object.keys(STALL_STATE), codesIn('| `stall` |', '`stall.state` 是'));
  assert.deepEqual(Object.keys(STALL_RING), codesIn('| `stall` |', '`stall.ring` 是'));
  assert.deepEqual(Object.keys(STALL_LOOK), codesIn('| `stall` |', '`stall.look` 是'));
  const line = doc.split('\n').find((l) => l.startsWith('| `stall` |'));
  const pairs = Object.entries(STALL_LOOK).map(([code, word]) => `\`${code}\` ${word}`).join('、');
  assert.ok(line.includes(pairs), `格式說明要寫「${pairs}」`);
});
