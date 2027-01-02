// 新面板〔新增工作〕那張表怎麼判斷：選得到哪些專案、換類型與指揮線之後選著什麼、缺什麼不送。
// 守不到：畫上畫面的樣子、送出與關掉再打開（web-check-work.mjs 守）、後端收不收（tests/store_lane.rs 守）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { canNew, dirty, emptyForm, fromKey, keyOf, NO_PROJECT, noteForm, oldResult, prefill, projectNow, projectsOf, PURPOSE_MAX, readForm, TITLE_MAX, typesOf, withLead } from '../js/work-new.js';

const choices = { projects: [{ name: 'findmybook', why: null }, { name: 'vfa', why: '專案 vfa 還沒查過跑不跑得起來' }], types: ['feature', 'fix', 'topic', 'measure', 'document'] };
const leads = [{ id: 9, name: '門市庫存上線', project: 'findmybook' }, { id: 10, name: '辨識加速', project: 'vfa' }];
const filled = (o = {}) => ({ ...emptyForm(), title: '搜尋結果加上庫存', purpose: '不用再點進去', type: 'feature', project: 'findmybook', ...o });

test('改程式的兩種選不到還不能開工作的專案，也沒有不分專案；其他三種都選得到', () => {
  for (const type of ['feature', 'fix']) {
    assert.deepEqual(projectsOf(choices, type), choices.projects.map((p) => ({ ...p, stream: null })), type);
    assert.equal(projectNow(filled({ type, project: 'vfa' }), choices), '', type);
    assert.equal(projectNow(filled({ type, project: NO_PROJECT }), choices), '', type);
  }
  for (const type of ['topic', 'measure', 'document']) for (const project of ['findmybook', 'vfa', NO_PROJECT]) assert.equal(projectNow(filled({ type, project }), choices), project, `${type} ${project}`);
});

test('選指揮線就帶成它的專案；那個選不到就留空，不留著原本選的', () => {
  assert.deepEqual([withLead(filled({ project: '' }), leads[0], choices)].map((f) => [f.parent, f.project]), [[9, 'findmybook']]);
  assert.deepEqual([withLead(filled(), leads[1], choices)].map((f) => [f.parent, f.project]), [[10, '']]);
  assert.deepEqual([withLead(filled({ parent: 9 }), undefined, choices)].map((f) => [f.parent, f.project]), [[null, 'findmybook']]);
});

test('缺字、太長、沒選專案都不送，原因寫在那一格', () => {
  assert.deepEqual(Object.keys(readForm({ ...emptyForm(), type: 'feature', title: '  ' }, choices).bad), ['title', 'purpose', 'project']);
  // 後端照字算，不照位元組，也不照 UTF-16：表情符號算一個字。
  assert.ok(readForm(filled({ title: '😀'.repeat(TITLE_MAX), purpose: '字'.repeat(PURPOSE_MAX) }), choices).input);
  assert.deepEqual(readForm(filled({ title: '字'.repeat(TITLE_MAX + 1), purpose: '字'.repeat(PURPOSE_MAX + 1) }), choices).bad, { title: '最多 100 個字，目前 101 個', purpose: '最多 2000 個字，目前 2001 個' });
  assert.deepEqual(readForm(filled({ project: 'vfa' }), choices), { bad: { project: '請選擇專案' } });
});

test('送出的那包：頭尾空白拿掉、沒選指揮線是 null', () => {
  assert.deepEqual(readForm(filled({ title: ' 甲 ', purpose: '乙\n' }), choices).input, { title: '甲', purpose: '乙', project: 'findmybook', stream: null, type: 'feature', parent: null, note: null });
  assert.equal(readForm(filled({ parent: 9 }), choices).input.parent, 9);
});

test('剛打開照看板正在看的帶；填過的再打開不動', () => {
  const pick = { project: 'findmybook', need: false, lead: 9 };
  assert.deepEqual(prefill(emptyForm(), choices, leads, pick), { ...emptyForm(), type: 'feature', project: 'findmybook', parent: 9 });
  assert.equal(prefill(emptyForm(), choices, leads, { project: 'vfa', need: false, lead: null }).project, '');
  const half = filled({ type: 'topic', project: NO_PROJECT });
  assert.deepEqual(prefill(half, choices, leads, pick), half);
  // 只看的那條已經不在名單上：不帶。
  assert.equal(prefill(emptyForm(), choices, leads, { ...pick, lead: 99 }).parent, null);
});

test('只列開得了的類型；一種都沒有就不放入口', () => {
  assert.deepEqual(typesOf({ types: ['topic', 'brand_new'] }), [['topic', '討論與選型']]);
  for (const none of [null, undefined, {}, { types: [] }]) assert.deepEqual(typesOf(none), []);
});

test('字數上限跟後端一樣', async () => {
  const src = await readFile(new URL('../../crates/foreman/src/store/lane.rs', import.meta.url), 'utf8');
  const max = (name) => Number(new RegExp(`${name}: usize = ([\\d_]+);`).exec(src)?.[1].replaceAll('_', ''));
  assert.deepEqual([max('TITLE_MAX'), max('PURPOSE_MAX')], [TITLE_MAX, PURPOSE_MAX]);
});

test('再打開時，關著才到的沒成功要寫；看過的與成功的不重複寫；送出中的照寫', () => {
  const [bad, ok, pending] = ['bad', 'ok', 'pending'].map((phase) => ({ code: 'B92', phase, text: phase }));
  assert.equal(oldResult(null, null), null);
  assert.equal(oldResult(bad, null), null, '關著時才到的');
  assert.equal(oldResult(bad, pending), null, '只看過「處理中」');
  assert.equal(oldResult(bad, bad), bad, '看過了');
  assert.equal(oldResult(ok, null), ok, '成功的不留到下一張');
  assert.equal(oldResult(pending, pending), null, '還在送');
});

// 登記了兩條主線；demo 還沒對到主線。
const MAIN = '工具與流程主線';
const SHOP = '店內找書主線';
const lined = {
  projects: [{ name: 'findmybook', why: null, line: null }, { name: 'demo', why: null, line: '專案「demo」尚未對應主線' }],
  types: ['feature', 'fix', 'topic', 'measure', 'document'],
  mainlines: [MAIN, SHOP],
};
const names = (list) => list.map((p) => [p.stream ? `${p.name}（${p.stream}）` : p.name, p.why]);

test('有主線名單時不分專案一條一項；沒對到主線的專案每種類型都選不到、寫原因', () => {
  const why = '專案「demo」尚未對應主線';
  assert.deepEqual(names(projectsOf(lined, 'topic')), [['findmybook', null], ['demo', why], [`${NO_PROJECT}（${MAIN}）`, null], [`${NO_PROJECT}（${SHOP}）`, null]]);
  assert.deepEqual(names(projectsOf(lined, 'feature')), [['findmybook', null], ['demo', why]]);
  // 名單是空的：跟改之前一樣只有一項不分專案，line 不看。
  const empty = { ...lined, mainlines: [] };
  assert.deepEqual(names(projectsOf({ ...empty, projects: [{ name: 'demo', why: null, line: null }] }, 'topic')), [['demo', null], [NO_PROJECT, null]]);
  for (const type of ['topic', 'feature']) assert.equal(projectNow(filled({ type, project: 'demo' }), lined), '', type);
});

test('選的指揮線掛著名單上的主線就選得到沒對到主線的專案；指揮線沒主線、或主線不在名單上的照擋', () => {
  for (const type of ['topic', 'fix']) {
    assert.equal(projectsOf(lined, type, SHOP).find((p) => p.name === 'demo').why, null, type);
    for (const under of [null, '舊名字']) assert.equal(projectsOf(lined, type, under).find((p) => p.name === 'demo').why, '專案「demo」尚未對應主線', `${type} ${under}`);
  }
  const lane = { id: 11, name: '店內改版', project: 'demo', stream: SHOP };
  const f = withLead(filled({ type: 'topic', project: '' }), lane, lined);
  assert.deepEqual([f.parent, f.project, f.stream, f.under], [11, 'demo', null, SHOP]);
  const bare = withLead(filled({ type: 'topic', project: '' }), { ...lane, stream: null }, lined);
  assert.deepEqual([bare.project, bare.under], ['', null]);
});

test('選項的值拆得回專案與主線；送出時帶那條，一般專案帶 null', () => {
  for (const p of projectsOf(lined, 'topic')) assert.deepEqual(fromKey(keyOf(p)), { project: p.name, stream: p.stream });
  const picked = filled({ type: 'topic', project: NO_PROJECT, stream: SHOP });
  assert.equal(projectNow(picked, lined), `${NO_PROJECT}\t${SHOP}`);
  assert.deepEqual([readForm(picked, lined).input].map((i) => [i.project, i.stream]), [[NO_PROJECT, SHOP]]);
  assert.deepEqual([readForm(filled({ type: 'topic' }), lined).input].map((i) => [i.project, i.stream]), [['findmybook', null]]);
  // 不分專案沒帶主線、帶名單外的：算還沒選。
  for (const stream of [null, '名單外']) assert.deepEqual(readForm(filled({ type: 'topic', project: NO_PROJECT, stream }), lined).bad, { project: '請選擇專案' });
});

test('選不分專案的指揮線帶它那條主線；換到一般專案的指揮線時主線清掉', () => {
  const unscoped = { id: 12, name: '整理流程', project: NO_PROJECT, stream: MAIN };
  const one = withLead(filled({ type: 'topic', project: '' }), unscoped, lined);
  assert.deepEqual([one.project, one.stream, one.under], [NO_PROJECT, MAIN, MAIN]);
  const two = withLead(one, { id: 9, name: '門市庫存上線', project: 'findmybook', stream: SHOP }, lined);
  assert.deepEqual([two.parent, two.project, two.stream, two.under], [9, 'findmybook', null, SHOP]);
  // 名單是空的：不分專案的子專案照舊選上那一項，不因為它寫著主線就對不上。
  const empty = withLead(filled({ type: 'topic', project: '' }), unscoped, { ...lined, mainlines: [] });
  assert.deepEqual([empty.project, empty.stream], [NO_PROJECT, null]);
});

test('從記下的事開：標題用看得懂的那句、沒有用第一行並截到上限，為什麼用全文，不分專案的留空；送出帶 note', () => {
  const n = { id: 7, text: '圖例蓋到櫃位\n平板橫放時才會', title: null, project: 'findmybook' };
  const f = noteForm({ ...emptyForm(), type: 'fix', title: '舊的', parent: 9 }, n);
  assert.deepEqual([f.title, f.purpose, f.project, f.type, f.parent, f.note], ['圖例蓋到櫃位', n.text, 'findmybook', 'fix', null, { id: 7, line: '圖例蓋到櫃位' }]);
  assert.equal(noteForm(emptyForm(), { ...n, title: '平板橫放時圖例蓋到櫃位' }).title, '平板橫放時圖例蓋到櫃位');
  assert.equal([...noteForm(emptyForm(), { ...n, text: '字'.repeat(TITLE_MAX + 20) }).title].length, TITLE_MAX);
  assert.equal(noteForm(emptyForm(), { ...n, project: null }).project, '');
  assert.equal(readForm(noteForm({ ...emptyForm(), type: 'fix' }, n), choices).input.note, 7);
  assert.equal(readForm(filled(), choices).input.note, null, '一般開的 note 是 null');
});

test('表裡原本空的、或原本就是從同一條開的直接換；有別的字要先問', () => {
  const n = { id: 7, text: '圖例蓋到櫃位', title: null, project: null };
  assert.equal(dirty(emptyForm(), n), false);
  assert.equal(dirty(noteForm(emptyForm(), n), n), false);
  assert.equal(dirty(filled(), n), true);
  assert.equal(dirty(noteForm(emptyForm(), { ...n, id: 8 }), n), true);
});

test('〔建立工作〕跟〔新增工作〕入口同一個條件：有開得了的類型才畫', () => {
  assert.equal(canNew({ new_job: choices }), true);
  assert.equal(canNew({ new_job: null }), false);
  assert.equal(canNew({ new_job: { ...choices, types: [] } }), false);
});
