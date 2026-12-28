// 小事清單怎麼分段（work-small.js 的 smallOf）。
// 守不到：畫上畫面的樣子、點編號、收起來（web-check-work.mjs 在真瀏覽器守）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { smallOf } from '../js/work-small.js';

const from = (...ids) => ids.map((id) => ({ id, code: null, title: `工作${id}` }));
const chore = (id, o = {}) => ({ id, project: '甲', what: `事${id}`, from: from(1), job: null, waits: '等湊滿', ...o });
const seen = (...chores) => smallOf({ chores }).map((p) => [p.project, p.job?.id ?? null, p.waits, p.items.map((c) => c.id)]);

test('專案與原因都一樣的合成一段，中間隔著別的也合；段照第一件出現的先後', () => {
  const batch = { job: { id: 9, code: null, title: '一批' }, waits: null };
  assert.deepEqual(seen(chore(1), chore(2, batch), chore(3), chore(4, batch), chore(5, { project: '乙' })), [
    ['甲', null, '等湊滿', [1, 3]], ['甲', 9, null, [2, 4]], ['乙', null, '等湊滿', [5]],
  ]);
});

test('同專案在等不同的事、在不同的批，各自一段', () => {
  const on = (id) => ({ job: { id, code: null, title: '' }, waits: null });
  assert.deepEqual(seen(chore(1), chore(2, { waits: '放回來的' }), chore(3, on(8)), chore(4, on(9))).map((p) => p[3]), [[1], [2], [3], [4]]);
});

test('哪幾件發現的都帶著；空的是空清單，後端沒給這一欄是 null', () => {
  assert.deepEqual(smallOf({ chores: [chore(1, { from: from(3, 4) })] })[0].items[0].from.map((j) => j.id), [3, 4]);
  assert.deepEqual(smallOf({ chores: [] }), []);
  assert.equal(smallOf({}), null);
  assert.equal(smallOf(null), null);
});
