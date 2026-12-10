// 會改東西的按鈕能不能按：四個條件逐一拿掉一個，都要變停用並給對的原因。
// 假的部分：輸入全是手寫的最小物件。守不到：停用時畫面寫什麼字（text.test.mjs）、按鈕真的停用（web-check）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { isNew, LOCAL_ONLY, pressable } from '../js/rules.js';

const ok = () => ({ up: true, snapshot: { paired: true, buttons_open: true }, button: { can: true } });

test('四個條件都成立才能按', () => {
  assert.deepEqual(pressable(ok()), { can: true });
});

test('逐一拿掉一個條件就停用', () => {
  const cases = [
    ['連不上', (a) => (a.up = false), 'offline'],
    ['沒配對', (a) => (a.snapshot.paired = false), 'unpaired'],
    ['按鈕沒開', (a) => (a.snapshot.buttons_open = false), 'buttons_off'],
    ['這顆後端說不行', (a) => (a.button = { can: false, why: 'in_progress' }), 'in_progress'],
  ];
  for (const [name, drop, why] of cases) {
    const a = ok();
    drop(a);
    assert.deepEqual(pressable(a), { can: false, why }, name);
  }
});

test('buttons_open 缺了或不是 true 都當關著', () => {
  for (const v of [undefined, null, 'true', 1]) {
    const a = ok();
    a.snapshot.buttons_open = v;
    assert.equal(pressable(a).can, false, String(v));
  }
});

test('paired 不是 true 都當沒配對', () => {
  const a = ok();
  a.snapshot.paired = 'yes';
  assert.deepEqual(pressable(a), { can: false, why: 'unpaired' });
});

test('沒列的按鈕回 null（不畫）', () => {
  const a = ok();
  a.button = undefined;
  assert.equal(pressable(a), null);
});

test('後端給 can false 卻沒給原因：當「這件現在不收」', () => {
  const a = ok();
  a.button = { can: false };
  assert.deepEqual(pressable(a), { can: false, why: 'not_now' });
});

test('連不上又沒配對：先講連不上', () => {
  const a = ok();
  a.up = false;
  a.snapshot.paired = false;
  assert.equal(pressable(a).why, 'offline');
});

test('「新的」：兩個看過時間都是 null 算新；只有一個照那個比；等於不算、晚於才算', () => {
  const s = (all) => ({ last_seen_all_at: all });
  assert.equal(isNew({ changed_at: 5, seen_at: null }, s(null)), true);
  assert.equal(isNew({ changed_at: 5, seen_at: 9 }, s(null)), false);
  assert.equal(isNew({ changed_at: 5, seen_at: null }, s(3)), true);
  assert.equal(isNew({ changed_at: 5, seen_at: 5 }, s(null)), false, '等於不算新');
  assert.equal(isNew({ changed_at: 5, seen_at: 1 }, s(6)), false, '取兩個看過時間較晚那個');
  assert.equal(isNew({ changed_at: 7, seen_at: 1 }, s(6)), true);
  assert.equal(isNew({ changed_at: null, seen_at: null }, s(null)), true, '兩個看過時間都 null 就算新，不看 changed_at');
  assert.equal(isNew({ changed_at: null, seen_at: 1 }, s(null)), false);
});

test('只在畫面動的按鈕不包含會改東西的', () => {
  for (const b of ['B01', 'B08', 'B11', 'B12', 'B33']) assert.equal(LOCAL_ONLY.has(b), false, b);
  assert.equal(LOCAL_ONLY.has('B10'), true);
});
