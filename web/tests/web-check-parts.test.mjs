// 真瀏覽器檢查分成幾份跑（GitHub 上一台跑一份）：合起來剛好是全部、該查的沒查到要紅；連線斷了兩次放掉的請求也要紅。
// 段的名單是真的那份，每一段不真的跑。守不到：畫面本身、Playwright 真的會重連（在真瀏覽器試過，GitHub 上每一輪也在跑）。
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { SECS, allClear, emptyKinds, oldFlows, parsePart, refetch, splitChecks, tasksOf } from '../../scripts/web-check.mjs';
import { workCheck } from '../../scripts/web-check-work.mjs';
import { fixtureNames } from '../../scripts/web-dev.mjs';

const read = (name) => readFileSync(new URL(`../../scripts/${name}`, import.meta.url), 'utf8');
const ALL = [
  ...oldFlows({ url: '', quick: '', doc: {}, loadFx: async () => ({}), out: '' }),
  ...workCheck({ base: '', out: '' }).map((t) => ({ kind: 'work', ...t })),
  ...(await fixtureNames()).map((name) => ({ kind: 'scene', name })),
  { kind: 'scene', name: '?f=不存在的情境' },
];
const names = (tasks) => tasks.map((t) => t.name).sort();
// 每一項都比到了的數字。
const FULL = { panels: 1, lists: 1, listJumps: 1, menu: 1, listPresses: 1, replies: 1, held: 1, placed: 1, typing: 1, fixes: 1, tryout: 1, work: 1 };

test('分 1 到 9 份，合起來剛好是全部：不漏、不重複、沒有空的一份', () => {
  assert.equal(new Set(names(ALL)).size, ALL.length, '段名不能重複');
  for (let total = 1; total <= 9; total++) {
    const parts = splitChecks(ALL, total);
    assert.equal(parts.length, total);
    assert.ok(parts.every((p) => p.length), `分 ${total} 份有一份是空的`);
    assert.deepEqual(names(parts.flat()), names(ALL), `分 ${total} 份`);
  }
});

test('第 N 台跑的就是第 N 份：三台合起來剛好是全部，久的先跑；沒分份就全部照原本的順序', () => {
  const parts = ['1/3', '2/3', '3/3'].map((text) => tasksOf(ALL, parsePart(text)));
  assert.deepEqual(names(parts.flat()), names(ALL));
  for (const part of parts) {
    const secs = part.map((t) => SECS[t.name] ?? 6);
    assert.deepEqual(secs, [...secs].sort((a, b) => b - a));
  }
  assert.deepEqual(tasksOf(ALL, null), ALL);
});

test('每一台自己算，算出來的分法要一樣；情境都在第 1 份', () => {
  assert.deepEqual(splitChecks(ALL, 3).map(names), splitChecks([...ALL], 3).map(names));
  for (const part of splitChecks(ALL, 3).slice(1)) assert.deepEqual(part.filter((t) => t.kind === 'scene'), []);
});

test('分 3 份時沒有一份明顯比別份久', () => {
  const secs = splitChecks(ALL, 3).map((p) => p.reduce((sum, t) => sum + (SECS[t.name] ?? 6), 0));
  assert.ok(Math.max(...secs) - Math.min(...secs) <= 20, `${secs}`);
});

test('秒數表上的每一段都真的存在', () => {
  assert.deepEqual(Object.keys(SECS).filter((name) => !ALL.some((t) => t.name === name)), []);
});

test('每一項歸零，有那一段的那一份報，別份不報', () => {
  const parts = splitChecks(ALL, 3);
  for (const part of [ALL, ...parts]) assert.deepEqual(emptyKinds(ALL, part, FULL), []);
  for (const what of Object.keys(FULL)) {
    for (const none of [0, undefined]) {
      const said = parts.map((p) => emptyKinds(ALL, p, { ...FULL, [what]: none }).map((e) => e.what));
      assert.ok(said.flat().length >= 1, `${what} 沒有一份報`);
      assert.ok(said.flat().every((w) => w === what), `${what}：${said}`);
      assert.deepEqual(emptyKinds(ALL, ALL, { ...FULL, [what]: none }).map((e) => e.what), [what]);
    }
  }
  // 情境那四項只在第 1 份比，別份本來就是 0。
  for (const what of ['panels', 'lists', 'listJumps', 'menu']) assert.deepEqual(parts.map((p) => emptyKinds(ALL, p, { ...FULL, [what]: 0 }).length), [1, 0, 0], what);
});

test('綁的那一段改名了要丟錯，不能讓那項檢查默默消失', () => {
  for (const name of ['清單上的按鈕', '每種回應', '按到一半收到新資料', '原地按兩下']) {
    const renamed = ALL.map((t) => (t.name === name ? { ...t, name: `${name}二` } : t));
    assert.throws(() => emptyKinds(renamed, renamed, FULL), new RegExp(name));
  }
  for (const kind of ['scene', 'typing', 'fixes', 'tryout', 'work']) {
    const gone = ALL.filter((t) => t.kind !== kind);
    assert.throws(() => emptyKinds(gone, gone, FULL), new RegExp(kind));
  }
});

test('第幾份的寫法', () => {
  assert.deepEqual(parsePart('2/3'), { n: 2, of: 3 });
  assert.deepEqual(parsePart('9/9'), { n: 9, of: 9 });
  for (const text of [undefined, '', '0/3', '4/3', '1/10', '1', '1/3 ', 'a/b']) assert.equal(parsePart(text), null, String(text));
});

// 假的一筆請求：fetch 照 answer 做，記下有沒有放掉。
const route = (answer) => {
  const did = { asked: [], aborted: 0 };
  return { did, request: () => ({ url: () => 'http://假後端/api/home?f=normal' }), abort: async () => { did.aborted++; }, fetch: async (opts) => { did.asked.push(opts); return answer(); } };
};

test('連線被切斷時叫 Playwright 重連；連斷兩次就放掉、記下網址，整支算錯', async () => {
  const good = route(() => '回應');
  const lost = [];
  assert.equal(await refetch(good, lost), '回應');
  assert.ok(good.did.asked[0].maxRetries > 0, '沒叫它重連');
  assert.deepEqual([lost, good.did.aborted], [[], 0]);
  assert.equal(allClear({ a: 0 }, lost), true);

  const cut = route(() => { throw new Error('route.fetch: Failed after 2 attempt(s): read ECONNRESET'); });
  assert.equal(await refetch(cut, lost), null);
  assert.deepEqual([lost, cut.did.aborted], [['http://假後端/api/home?f=normal'], 1]);
  assert.equal(allClear({ a: 0 }, lost), false, '每一項都是 0，還是要算錯');
  assert.equal(allClear({ a: 1 }, []), false);
});

test('不是斷線的錯照丟', async () => {
  await assert.rejects(refetch(route(() => { throw new Error('Target page, context or browser has been closed'); }), []), /has been closed/);
});

test('直接跟假後端要資料的都走 refetch，自我檢查那一處除外', () => {
  const text = read('web-check.mjs');
  const self = text.slice(text.indexOf('async function selfTestRoutes'), text.indexOf('async function selfTest(chromium)'));
  const calls = (t) => t.match(/\b[A-Za-z_$][\w$]*\.fetch\(/g) ?? [];
  assert.equal(calls(self).length, 1);
  assert.deepEqual(calls(text.replace(self, '')), ['r.fetch('], '只有 refetch 自己');
  for (const name of ['web-check-work.mjs', 'web-check-work-real.mjs']) assert.deepEqual(calls(read(name)), [], name);
});

test('配假資料、接真的兩種，結尾都先印斷線的網址、再丟錯，算過不過也看它', () => {
  const text = read('web-check.mjs');
  for (const [from, to] of [['async function runFixtures(', 'export async function startForeman('], ['async function runForeman(', 'async function walkShared(']]) {
    const body = text.slice(text.indexOf(from), text.indexOf(to));
    assert.match(text, /console\.log\(`  連線斷了兩次/, '前面要空兩格，stage.sh 才會印這個原因');
    const at = ['sayDropped();', 'throwFailed(failed);', 'return allClear('].map((s) => body.indexOf(s));
    assert.ok(at.every((n, i) => n > (at[i - 1] ?? -1)), `${from} 順序不對或少了：${at}`);
  }
});
