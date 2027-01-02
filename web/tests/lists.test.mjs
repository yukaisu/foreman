// 左欄各類清單（lists.js）不碰畫面的部分：件數、第一個分頁列哪些、做完依週分段、做完那列的退路。
// 假的部分：手造幾件最小的工作；另拿 web/fixtures/ 每份原文對一次去處件數。
// 列上的字（以後的「超過四週」、放棄的併進寫法與原因、暫停停在哪格、未決定按完移到哪）抽成純函式在這裡測。
// 守不到：清單畫上畫面、按鈕按了怎麼變（web-check 守）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';
import { checkSections, countOf, listMatches, doneLines, doneWeeks, droppedSay, firstRows, laterNote, listDot, LISTS, stoppedAt, UNDECIDED_WHERE } from '../js/lists.js';
import { courseText, dateLabel, quizStateText, reactionText, tryText } from '../js/text.js';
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

// 「已完成」另算本週已做完、還沒收工的（清單最上面「本週（還沒收工）」那段），其他四類照 placeCounts。
test('每份假資料：去處五類的件數跟 placeCounts 一樣（做完加本週做完的）', async () => {
  const dir = new URL('../fixtures/', import.meta.url);
  const names = (await readdir(dir)).filter((f) => f.endsWith('.json') && f !== 'index.json');
  let compared = 0;
  let weekDone = 0;
  for (const f of names) {
    const fx = JSON.parse(await readFile(new URL(f, dir), 'utf8'));
    if (!fx.snapshot) continue;
    const want = placeCounts(fx.snapshot.jobs);
    const thisWeek = fx.snapshot.jobs.filter((j) => j.place === 'this_week' && j.state === 'finished').length;
    weekDone += thisWeek;
    for (const k of FIVE) {
      assert.equal(countOf(fx.snapshot, k), want[k] + (k === 'done' ? thisWeek : 0), `${f} ${k}`);
      compared++;
    }
  }
  assert.ok(compared >= 40, `只比了 ${compared} 項`);
  assert.ok(weekDone > 0, '假資料裡沒有本週做完的，「已完成」多算的那段沒驗到');
});

test('以後、暫停、放棄照放進去的時間新的在上；未決定照開的時間；同時間照編號', () => {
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

test('做完那列：AI 沒寫原定目標寫標題；沒寫做出了寫 PR 號，沒有 PR 不寫', () => {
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

test('以後那列：放 28 天以內只寫日期，超過加「超過四週」，跟回顧中那行同一個判斷', () => {
  const now = tpe(2026, 12, 10, 12);
  const fresh = job({ place: 'later', place_since: tpe(2026, 11, 13, 9) });
  const old = job({ place: 'later', place_since: tpe(2026, 11, 1, 9) });
  assert.equal(laterNote(fresh, now, TZ), '11/13 放進延後');
  assert.equal(laterNote(old, now, TZ), '11/1 放進延後・超過四週');
  assert.equal(isStaleLater(old, now), true);
  assert.equal(isStaleLater(fresh, now), false);
});

test('放棄那列：併進別件寫「併入 → 那件」與併進時間，那件在整包裡才給看那件；沒併進寫原因，沒寫原因寫「沒寫」', () => {
  const target = job({ title: '搜尋建議字詞' });
  const merged = job({ place: 'dropped', place_since: 5, merged_into: { id: target.id, title: '搜尋建議字詞', at: 9 } });
  const gone = job({ place: 'dropped', merged_into: { id: 99999, title: '已經不在的那件', at: 9 } });
  const why = job({ place: 'dropped', place_since: 7, dropped_reason: '沒必要', merged_into: null });
  const blank = job({ place: 'dropped', dropped_reason: '  ', merged_into: null });
  const s = { jobs: [target, merged, gone, why, blank] };
  assert.deepEqual(droppedSay(merged, s), { text: '併入 → 搜尋建議字詞', at: 9, target });
  assert.deepEqual(droppedSay(gone, s), { text: '併入 → 已經不在的那件', at: 9, target: null });
  assert.deepEqual(droppedSay(why, s), { text: '原因：沒必要', at: 7, target: null });
  assert.equal(droppedSay(blank, s).text, '原因：沒寫');
  assert.equal(droppedSay(job({ place: 'dropped', merged_into: { id: 3, title: null, at: 1 } }), s).text, '併入 → #3');
});

test('暫停那列：照進度格寫停在哪一格；格子編號超出範圍或沒有進度格不寫', () => {
  assert.equal(stoppedAt(job({ progress: { track: 'work', at: 2 } })), '，停在「實作」');
  assert.equal(stoppedAt(job({ progress: { track: 'work', at: 5 } })), '');
  assert.equal(stoppedAt(job({ progress: { track: 'nope', at: 0 } })), '');
  assert.equal(stoppedAt(job({ progress: null })), '');
});

test('未決定那排：每個送出的動作都寫得出移到哪，放棄與併進都寫已移至放棄', () => {
  assert.deepEqual(UNDECIDED_WHERE, { place_this_week: '已移至本週', place_later: '已移至延後', place_drop: '已移至放棄', job_merge_into: '等待 10 秒後併入' });
});

test('回報、考題、上課、每日整理的件數：各自第一頁；整包沒那一欄回 null；每日整理用整包給的則數，null 是 0', () => {
  const s = {
    reports: [{ id: 1, seen: false }, { id: 2, seen: true }, { id: 3, seen: 'x' }, null],
    quizzes: [{ id: 1, state: 'open' }, { id: 2, state: 'done' }, { id: 3, state: 'nope' }],
    courses: [{ id: 1 }, { id: 2 }, { id: 'x' }],
    digest: { date: '2026-12-09', count: 7, seen: false },
  };
  assert.equal(countOf(s, 'reports'), 2, '看過的不算；seen 不是 true 的當還沒看');
  assert.deepEqual(firstRows(s, 'quiz').map((q) => q.id), [1, 3], '狀態不認得的放第一頁');
  assert.equal(countOf(s, 'course'), 2, '編號不是數字的那筆不算');
  assert.equal(countOf(s, 'digest'), 7);
  assert.equal(countOf({ ...s, digest: null }, 'digest'), 0);
  for (const k of ['reports', 'quiz', 'course', 'digest']) assert.equal(countOf({ jobs: [] }, k), null, k);
});

test('左欄黃點：回報、考題要還沒看（答）而且比上次全部看過新；每日整理那天還沒看', () => {
  const s = { last_seen_all_at: 100, reports: [{ id: 1, seen: false, at: 50 }], quizzes: [{ id: 1, state: 'done', at: 200 }], digest: { date: 'd', count: 1, seen: true } };
  for (const k of ['reports', 'quiz', 'digest']) assert.equal(listDot(s, k), false, k);
  assert.equal(listDot({ ...s, reports: [{ id: 1, seen: false, at: 150 }] }, 'reports'), true);
  assert.equal(listDot({ ...s, quizzes: [{ id: 1, state: 'retry', at: 150 }] }, 'quiz'), true);
  assert.equal(listDot({ ...s, quizzes: [{ id: 1, state: 'open', at: 50 }] }, 'quiz'), false, '還沒答但比上次全部看過舊：不亮');
  assert.equal(listDot({ ...s, digest: { seen: false } }, 'digest'), true);
  assert.equal(listDot({ ...s, last_seen_all_at: null, reports: [{ id: 1, seen: false, at: 1 }] }, 'reports'), true, '沒按過全部看過：當最早');
});

test('四類清單的句子：日期、考題狀態、答過的一次、反應、上課四種狀態', () => {
  assert.equal(dateLabel('2026-12-09'), '12/9');
  assert.equal(dateLabel('昨天'), '昨天');
  assert.equal(quizStateText('open'), null);
  assert.equal(quizStateText('judging'), '已作答，等待 AI 判定');
  assert.equal(quizStateText('weird'), '狀態：weird');
  assert.equal(tryText({ answer: 'a', verdict: 'wrong', note: 'n' }), '作答：a → 錯：n');
  assert.equal(tryText({ answer: 'a', verdict: null, note: null }), '作答：a → 等待 AI 判定');
  assert.equal(reactionText({ reaction: 'later', fun: true, known: false }), '你：有空再看、有趣');
  assert.equal(reactionText({ reaction: null, fun: false, known: false }), null);
  assert.deepEqual(courseText({ state: 'ok', done: 2, total: 8, next: { no: 3, title: '步驟表' }, due: 2 }), { right: '上完 2／8 課', lines: ['下一課 3「步驟表」', '今天要複考 2 題'] });
  assert.deepEqual(courseText({ state: 'ok', done: 8, total: 8, next: null, due: 0 }), { right: '上完 8／8 課', lines: ['都上完了'] });
  assert.deepEqual(courseText({ state: 'incomplete', missing: 2 }).lines, ['還缺 2 項，貼上課指令接著做']);
  assert.deepEqual(courseText({ state: 'error', why: '讀不到' }), { right: '進度讀不到', lines: ['原因：讀不到'] });
  assert.equal(courseText({ state: 'none' }).right, '還沒開課');
  assert.equal(courseText({ state: 'x' }).right, '狀態：x');
});

test('檢討與試行一頁兩段：檢討建議在前、試行在後，不認得的種類另成一段排最後；件數是全部', () => {
  const items = [{ id: 1, kind: 'rule' }, { id: 2, kind: 'odd' }, { id: 3, kind: 'suggestion' }, { id: 4, kind: 'rule' }];
  assert.deepEqual(checkSections(items).map(([label, list]) => [label, list.map((c) => c.id)]), [['檢討建議', [3]], ['新擋下試行', [1, 4]], ['其他（odd）', [2]]]);
  assert.equal(countOf({ checks: items }, 'checks'), 4);
  assert.equal(countOf({ notes: [{ id: 1 }, { id: 2 }] }, 'notes'), 2);
});

test('清單搜尋：照各清單寫的欄位比（記下的事比 text、考題比 question）；沒寫只比標題，不比去處這類內部代號', () => {
  assert.equal(listMatches({ id: 1, text: '想到一個搜尋的點子' }, LISTS.notes.find, '點子'), true);
  assert.equal(listMatches({ id: 2, question: '為什麼凌晨刪？', state: 'open' }, LISTS.quiz.find, 'open'), false);
  assert.equal(listMatches({ id: 2, question: '為什麼凌晨刪？' }, LISTS.quiz.find, '凌晨'), true);
  assert.equal(listMatches({ id: 5, title: '甲', place: 'paused' }, LISTS.paused.find, 'paused'), false);
  assert.equal(listMatches({ id: 3, title: '甲', dropped_reason: '不做了' }, ['title'], '不做'), false);
  assert.equal(listMatches({ id: 4, title: '甲' }, ['title'], '  '), true);
});
