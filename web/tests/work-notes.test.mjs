// 新面板〔尚未建立工作的事項〕怎麼分組、預設攤開哪一組、記一句送什麼。
// 守不到：畫上畫面的樣子、按了送出與清單跟著變（web-check-work.mjs 守）、後端收不收（tests/store_notes.rs 守）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdir, readFile } from 'node:fs/promises';
import { afterAdd, noteCount, noteGroupsOf, noteInput, placesOf, talkLine } from '../js/work-notes.js';
import { draft, setDraft } from '../js/act.js';
import { ENTRIES } from '../js/work-entry.js';
import { NO_PROJECT } from '../js/work-new.js';

const note = (id, project, at, extra = {}) => ({ id, source: 'mine', text: `第 ${id} 則`, title: null, project, at, stream: null, guess: null, buttons: { B48: { can: true } }, ...extra });
const shape = (groups) => groups.map((g) => [g.name, g.items.map((n) => n.id), g.open]);

test('照專案分組：件數多的在前、同數照名字，不分專案永遠最後；組內新記的在前', () => {
  const s = { notes: [note(1, 'vfa', 10), note(2, null, 50), note(3, 'findmybook', 20), note(4, 'vfa', 30), note(5, null, 40), note(6, null, 60), note(7, 'claude-config', 5)] };
  assert.deepEqual(shape(noteGroupsOf(s, { project: null })), [
    ['vfa', [4, 1], false], ['claude-config', [7], false], ['findmybook', [3], false], [NO_PROJECT, [6, 2, 5], false],
  ]);
});

test('預設攤開看板正選的那個專案；選全部、或那個專案沒有記下的事時每組都收著', () => {
  const s = { notes: [note(1, 'vfa', 10), note(2, 'vfa', 20), note(3, 'findmybook', 30)] };
  const open = (pick) => noteGroupsOf(s, pick).filter((g) => g.open).map((g) => g.name);
  assert.deepEqual(open({ project: 'findmybook' }), ['findmybook']);
  // 舊筆記搬過來那批一組幾十條：選全部時攤開最多的那組，其他組會被擠到很下面。
  assert.deepEqual(open({ project: null }), []);
  assert.deepEqual(open({ project: 'foreman' }), []);
  // 看板上「沒寫專案」那種選法不會對到不分專案那組。
  assert.deepEqual(noteGroupsOf({ notes: [note(1, 'vfa', 1), note(2, null, 2)] }, { project: '沒寫專案' }).filter((g) => g.open).map((g) => g.name), []);
});

test('〔引導討論〕那句：照組帶 --project 或 --no-project，資料檔不在平常位置時帶 --db，引號包得住', () => {
  const groups = noteGroupsOf({ notes: [note(1, 'vfa', 1), note(2, 'vfa', 2), note(3, null, 3)] }, { project: null });
  assert.equal(talkLine(groups[0], null), '跑 foreman note discuss --project \'vfa\'，照它印的帶我把 vfa 還沒開成工作的 2 條一次看完');
  assert.equal(talkLine(groups[1], { exe: null, db: null }), `跑 foreman note discuss --no-project，照它印的帶我把 ${NO_PROJECT} 還沒開成工作的 1 條一次看完`);
  const odd = noteGroupsOf({ notes: [note(1, "bob's 書", 1)] }, {})[0];
  assert.equal(talkLine(odd, { exe: '/opt/fore man/foreman', db: '/tmp/a b.db' }),
    "跑 '/opt/fore man/foreman' note discuss --project 'bob'\\''s 書' --db '/tmp/a b.db'，照它印的帶我把 bob's 書 還沒開成工作的 1 條一次看完");
});

test('沒有記下的事、整欄沒給都是空的；壞掉的那則不算', () => {
  assert.deepEqual(noteGroupsOf({ notes: [] }, { project: null }), []);
  assert.deepEqual(noteGroupsOf({}, { project: null }), []);
  assert.deepEqual(shape(noteGroupsOf({ notes: [null, 3, note(1, '', 1)] }, null)), [[NO_PROJECT, [1], false]]);
  assert.equal(noteCount({ notes: [null, 3, note(1, '', 1)] }), 1, '入口件數跟清單一樣不算壞掉的');
  assert.equal(noteCount({}), 0);
});

test('記一句：沒寫字不送；選不分專案不帶 project，不然後端回專案沒登記', () => {
  assert.equal(noteInput('   ', 'vfa'), null);
  assert.deepEqual(noteInput('  條碼門檻要重調 ', 'vfa'), { text: '條碼門檻要重調', project: 'vfa' });
  const none = placesOf({ new_job: null }).at(-1)[0];
  assert.deepEqual(noteInput('一句', none), { text: '一句' });
  assert.deepEqual(noteInput('一句', ''), { text: '一句' });
});

test('所屬專案：〔新增工作〕的專案名單加不分專案；new_job 是 null 時只有不分專案', () => {
  const s = { new_job: { projects: [{ name: 'findmybook', why: null, line: null }, { name: 'vfa', why: '還不能開', line: null }], types: ['topic'], mainlines: [] } };
  assert.deepEqual(placesOf(s).map(([, t]) => t), ['findmybook', 'vfa', NO_PROJECT]);
  assert.deepEqual(placesOf({ new_job: null }).map(([, t]) => t), [NO_PROJECT]);
});

test('入口有〔尚未建立工作的事項〕；每一份假資料的件數等於各組加總', async () => {
  assert.ok(ENTRIES.some((e) => e.key === 'notes' && e.name === '尚未建立工作的事項'));
  const dir = new URL('../fixtures/', import.meta.url);
  let seen = 0;
  for (const f of (await readdir(dir)).filter((x) => x.endsWith('.json'))) {
    const s = JSON.parse(await readFile(new URL(f, dir), 'utf8')).snapshot;
    if (!Array.isArray(s?.notes)) continue;
    const groups = noteGroupsOf(s, { project: null });
    assert.equal(groups.reduce((n, g) => n + g.items.length, 0), noteCount(s), f);
    assert.equal(noteCount(s), s.notes.length, `${f}：假資料裡不該有壞掉的那則`);
    assert.ok(groups.every((g) => !g.open), `${f}：選全部時每組都收著`);
    seen += s.notes.length;
  }
  assert.ok(seen > 0, '假資料裡要有記下的事');
});

test('記下成功後：輸入格還是送出的那句才清空，送出中接著打的下一句留著', () => {
  setDraft('note:text', ' 第一句 ');
  afterAdd({ text: '第一句' });
  assert.equal(draft('note:text'), '');
  setDraft('note:text', '第二句打到一半');
  afterAdd({ text: '第一句' });
  assert.equal(draft('note:text'), '第二句打到一半');
  setDraft('note:text', '');
});
