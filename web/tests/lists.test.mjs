// 左欄各類清單（lists.js）不碰畫面的部分：件數、第一個分頁列哪些、做完依週分段、做完那列的退路。
// 假的部分：手造幾件最小的工作；另拿 web/fixtures/ 每份原文對一次去處件數。
// 守不到：清單畫上畫面、按鈕按了怎麼變（web-check 守）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';
import { countOf, doneLines, doneWeeks, firstRows, LISTS } from '../js/lists.js';
import { placeCounts } from '../js/board.js';
import { doneWeekLabel, weekStartOf } from '../js/text.js';
import { isStaleLater, staleLater } from '../js/week.js';

const TZ = 'Asia/Taipei';
const DAY = 86_400_000;
// 台北時間某天幾點的毫秒（台北固定 +8，沒有日光節約）。
const tpe = (y, m, d, h = 0, min = 0) => Date.UTC(y, m - 1, d, h - 8, min);
const FIVE = ['undecided', 'later', 'paused', 'done', 'dropped'];

let nextId = 1;
const job = (over = {}) => ({ id: nextId++, title: 'T', place: 'this_week', place_since: 0, created_at: 0, state: null, buttons: {}, ...over });

test('整包沒有 jobs：去處五類的件數是 null（左欄不寫數），清單是空的', () => {
  for (const k of FIVE) {
    assert.equal(countOf({}, k), null, k);
    assert.deepEqual(firstRows({}, k), [], k);
  }
  assert.equal(countOf(null, 'later'), null);
  assert.equal(countOf({ jobs: [] }, 'later'), 0);
});

test('不認得的類回 null；constructor 這類名字不會查到物件原型', () => {
  assert.equal(countOf({ jobs: [] }, 'nope'), null);
  assert.equal(countOf({ jobs: [] }, 'constructor'), null);
});

test('去處五類：件數就是第一頁的列數，跟 placeCounts 一樣；格式外的那筆不算', () => {
  const s = { jobs: [job({ place: 'later' }), job({ place: 'later' }), job({ place: 'done' }), job({ place: 'paused' }), job({ place: 'this_week' }), null, { id: 'x', place: 'later' }] };
  const want = placeCounts(s.jobs.filter((j) => j && Number.isFinite(j.id)));
  for (const k of FIVE) {
    assert.equal(countOf(s, k), want[k], k);
    assert.equal(firstRows(s, k).length, want[k], k);
    assert.ok(firstRows(s, k).every((j) => j.place === k), k);
  }
});

test('每份假資料：去處五類的件數跟 placeCounts 一樣', async () => {
  const dir = new URL('../fixtures/', import.meta.url);
  const names = (await readdir(dir)).filter((f) => f.endsWith('.json') && f !== 'index.json');
  let compared = 0;
  for (const f of names) {
    const fx = JSON.parse(await readFile(new URL(f, dir), 'utf8'));
    if (!fx.snapshot) continue;
    const want = placeCounts(fx.snapshot.jobs);
    for (const k of FIVE) {
      assert.equal(countOf(fx.snapshot, k), want[k], `${f} ${k}`);
      compared++;
    }
  }
  assert.ok(compared >= 40, `只比了 ${compared} 項`);
});

test('以後、暫停、放棄照放進去的時間新的在上；還沒決定照開的時間；同時間照編號', () => {
  const a = job({ place: 'later', place_since: 10 });
  const b = job({ place: 'later', place_since: 30 });
  const c = job({ place: 'later', place_since: 30 });
  const d = job({ place: 'later', place_since: null });
  assert.deepEqual(firstRows({ jobs: [a, b, c, d] }, 'later').map((j) => j.id), [b.id, c.id, a.id, d.id]);
  const u1 = job({ place: 'undecided', created_at: 5, place_since: 99 });
  const u2 = job({ place: 'undecided', created_at: 9, place_since: 1 });
  assert.deepEqual(firstRows({ jobs: [u1, u2] }, 'undecided').map((j) => j.id), [u2.id, u1.id]);
});

test('去處五類都沒有分頁（件數就是整份）', () => {
  for (const k of FIVE) assert.equal(LISTS[k].tabs, null, k);
});

test('週的開頭：台北時間週一 00:00；週日 23:59 還在上一週', () => {
  const mon = tpe(2026, 12, 7);
  assert.equal(weekStartOf(tpe(2026, 12, 7, 0, 0), TZ), mon);
  assert.equal(weekStartOf(tpe(2026, 12, 9, 10), TZ), mon);
  assert.equal(weekStartOf(tpe(2026, 12, 13, 23, 59), TZ), mon);
  assert.equal(weekStartOf(tpe(2026, 12, 6, 23, 59), TZ), tpe(2026, 11, 30));
  // UTC 已經是週一、台北還是週日（台北 07:59 前的週一等於 UTC 週日）：照台北算。
  assert.equal(weekStartOf(tpe(2026, 12, 7, 7, 30), TZ), mon);
  assert.equal(weekStartOf(null, TZ), null);
});

test('跨年那週：12/31（四）與 1/1（五）在同一週，週一是 12/28', () => {
  assert.equal(weekStartOf(tpe(2026, 12, 31, 12), TZ), tpe(2026, 12, 28));
  assert.equal(weekStartOf(tpe(2027, 1, 1, 9), TZ), tpe(2026, 12, 28));
  assert.equal(weekStartOf(tpe(2027, 1, 4, 0), TZ), tpe(2027, 1, 4));
});

test('做完分段：新的週在上，段標寫本週、上週與更早的日期範圍', () => {
  const now = tpe(2026, 12, 9, 10);
  const thisWeek = job({ place: 'done', place_since: tpe(2026, 12, 8, 9) });
  const lastWeek = job({ place: 'done', place_since: tpe(2026, 12, 5, 18) });
  const older = job({ place: 'done', place_since: tpe(2026, 11, 27, 18) });
  const unknown = job({ place: 'done', place_since: null });
  const weeks = doneWeeks([older, unknown, thisWeek, lastWeek], TZ);
  assert.deepEqual(weeks.map((w) => w.jobs.map((j) => j.id)), [[thisWeek.id], [lastWeek.id], [older.id], [unknown.id]]);
  assert.deepEqual(weeks.map((w) => doneWeekLabel(w.start, now, TZ)), ['本週 12/7～12/11', '上週 11/30～12/4', '11/23～11/27', '時間不明']);
});

test('上週跨年：1/4 那週看 12/28 那週寫上週', () => {
  assert.equal(doneWeekLabel(tpe(2026, 12, 28), tpe(2027, 1, 5, 9), TZ), '上週 12/28～1/1');
});

test('做完那列：AI 沒寫原本想做寫標題；沒寫做出了寫 PR 號，沒有 PR 不寫', () => {
  assert.deepEqual(doneLines({ id: 1, title: '標題', intended: '想做', delivered: '做出', pr: { number: 3 } }), { was: '想做', got: '做出' });
  assert.deepEqual(doneLines({ id: 1, title: '標題', intended: null, delivered: null, pr: { number: 219, state: 'merged' } }), { was: '標題', got: 'PR #219' });
  assert.deepEqual(doneLines({ id: 1, title: '標題', intended: '  ', delivered: null, pr: null }), { was: '標題', got: null });
});

test('超過四週：單件判斷跟件數同一個（剛好四週不算）', () => {
  const now = 100 * DAY;
  const at = (d) => job({ place: 'later', place_since: now - d * DAY });
  const jobs = [at(29), at(28), at(1), job({ place: 'paused', place_since: 0 })];
  assert.deepEqual(jobs.map((j) => isStaleLater(j, now)), [true, false, false, false]);
  assert.equal(staleLater({ jobs }, now), 1);
  assert.equal(isStaleLater(at(40), null), false);
});
