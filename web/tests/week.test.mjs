// 每週功能的數字（week.js）：目標件數、規劃中與回顧中那句的數字、以後放太久的、早會稿分段與複製的字。
// 假的部分：手造幾件最小的工作；另拿 web/fixtures/ 的 planning、review 原文對一次。
// 守不到：數字畫上畫面的樣子（web-check 守）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { canPick, goalCounts, goalShorts, planLine, ungoaled, reviewLine, shownLines, staleLater, standupParts, standupText, unpicked } from '../js/week.js';

const fx = async (n) => JSON.parse(await readFile(new URL(`../fixtures/${n}.json`, import.meta.url), 'utf8'));
const DAY = 86_400_000;

let nextId = 1;
const job = (over = {}) => ({ id: nextId++, place: 'this_week', state: 'working', you: null, goal: null, review_pick: null, buttons: {}, ...over });
const week = (over = {}) => ({ start: 0, end: 4 * DAY, goals: [{ id: 1, text: 'A' }, { id: 2, text: 'B' }], done_before: [], summary: null, leftover: [], nudge: null, ...over });

test('goalCounts：只數本週、掛到那個目標的；做完另數；不掛目標、不在本週的不算', () => {
  const s = {
    week: week(),
    jobs: [
      job({ goal: 1 }), job({ goal: 1, state: 'finished' }), job({ goal: 2 }),
      job({ goal: null }), job({ goal: 1, place: 'later', state: null }), job({ goal: 9 }),
    ],
  };
  const c = goalCounts(s);
  assert.deepEqual([...c.keys()], [1, 2], '照 week.goals 的順序');
  assert.deepEqual(c.get(1), { done: 1, total: 2 });
  assert.deepEqual(c.get(2), { done: 0, total: 1 });
  assert.equal(goalCounts({ week: null, jobs: [job({ goal: 1 })] }).size, 0);
});

test('ungoaled：本週沒掛目標的，連掛到不認得的目標編號一起算；不在本週的不算', () => {
  const s = {
    week: week(),
    jobs: [job({ goal: null }), job({ goal: null, state: 'finished' }), job({ goal: 9, state: 'finished' }), job({ goal: 1 }), job({ goal: null, place: 'later', state: null })],
  };
  assert.deepEqual(ungoaled(s), { done: 2, total: 3 });
  assert.deepEqual(ungoaled({ week: null, jobs: [job({ goal: 1 })] }), { done: 0, total: 1 }, '沒有本週目標時每件都算沒掛');
});

test('planLine：過去幾週沒資料、多了、少了、一樣', () => {
  const jobs = [job(), job(), job()];
  assert.equal(planLine({ week: week(), jobs }).avg, null);
  assert.equal(planLine({ week: week(), jobs }).diff, null);
  assert.deepEqual(
    (({ planned, avg, diff, weeks }) => ({ planned, avg, diff, weeks }))(planLine({ week: week({ done_before: [1, 2, 2] }), jobs })),
    { planned: 3, avg: 2, diff: 1, weeks: 3 },
  );
  assert.equal(planLine({ week: week({ done_before: [5] }), jobs }).diff, -2);
  assert.equal(planLine({ week: week({ done_before: [3, 3] }), jobs }).diff, 0);
  assert.equal(planLine({ week: null, jobs }), null);
});

test('沒選去處：只數有 B44 的；子工作有 B44 也數；等你組的另數', () => {
  const B44 = { B44: { can: true } };
  const jobs = [
    job({ buttons: B44 }),
    job({ buttons: B44, review_pick: 'keep' }),
    job({ buttons: {} }),
    job({ buttons: B44, parent: { id: 1, title: 'x' } }),
    job({ buttons: B44, state: 'needs_you', you: { kind: 'approve_plan' } }),
  ];
  const line = planLine({ week: week(), jobs });
  assert.equal(line.unpicked, 3);
  assert.equal(line.unpickedYou, 1);
  assert.equal(reviewLine({ week: week(), jobs }).unpicked, 3);
  assert.equal(canPick(jobs[2]), false);
  assert.equal(unpicked(jobs[1]), false);
  assert.equal(canPick({ buttons: Object.create({ B44: 1 }) }), false, '原型上的鍵不算');
});

test('reviewLine：做完、沒做完照本週算', () => {
  const s = { week: week(), jobs: [job({ state: 'finished' }), job(), job({ state: 'not_started' }), job({ place: 'done', state: null })] };
  assert.deepEqual((({ done, notDone }) => ({ done, notDone }))(reviewLine(s)), { done: 1, notDone: 2 });
});

test('假資料原文：規劃中 6 件、平均 5、多 1、1 件沒選；回顧中做完 4、沒做完 5、3 件沒選', async () => {
  const p = planLine((await fx('planning')).snapshot);
  assert.deepEqual([p.planned, p.avg, p.diff, p.unpicked, p.unpickedYou], [6, 5, 1, 1, 0]);
  assert.equal(planLine((await fx('planning-ready')).snapshot).unpicked, 0);
  const r = reviewLine((await fx('review')).snapshot);
  assert.deepEqual([r.done, r.notDone, r.unpicked], [4, 5, 3]);
  const review = await fx('review');
  assert.equal(staleLater(review.snapshot, review.now), 2);
});

test('staleLater：剛好 28 天不算、29 天算；不是以後的不算', () => {
  const now = 100 * DAY;
  const s = { jobs: [
    job({ place: 'later', place_since: now - 28 * DAY }),
    job({ place: 'later', place_since: now - 29 * DAY }),
    job({ place: 'paused', place_since: now - 60 * DAY }),
    job({ place: 'later', place_since: null }),
  ] };
  assert.equal(staleLater(s, now), 1);
  assert.equal(staleLater(s, NaN), 0);
});

const line = (n, stream, part, text, dropped = false) => ({ n, stream, part, job: null, text, dropped });

test('standupParts：依主線第一次出現的順序分段、段內照昨天做完、現在在做、今天等我處理；拿掉的不出現', () => {
  const s = { id: 1, at: 0, lines: [
    line(1, '找書', 'you', 'A'),
    line(2, '影像', 'doing', 'B'),
    line(3, '找書', 'done', 'C'),
    line(4, '找書', 'done', 'D', true),
    line(5, '影像', 'you', 'E', true),
    line(6, '空的', 'you', 'F', true),
  ] };
  const parts = standupParts(s);
  assert.deepEqual(parts.map((p) => p.stream), ['找書', '影像'], '整段拿掉的主線不出現');
  assert.deepEqual(parts[0].parts.map((p) => p.part), ['done', 'you']);
  assert.deepEqual(parts[0].parts[0].lines.map((l) => l.text), ['C']);
  assert.deepEqual(shownLines(s).map((l) => l.n), [1, 2, 3]);
});

test('standupParts：主線缺、part 不認得、standup 是 null 都不當掉', () => {
  const parts = standupParts({ lines: [line(1, null, 'weird', 'A'), line(2, '', 'done', 'B')] });
  assert.deepEqual(parts.map((p) => p.stream), ['沒寫主線']);
  assert.deepEqual(parts[0].parts.map((p) => p.part), ['done', 'other']);
  assert.deepEqual(standupParts(null), []);
  assert.equal(standupText(null), '');
});

test('standupText：主線一行、小段標一行、每句「・」開頭，段與段空一行，拿掉的不進去', () => {
  const s = { lines: [line(1, '找書', 'doing', '在補測試'), line(2, '找書', 'done', '合併了'), line(3, '影像', 'you', '等你看'), line(4, '影像', 'you', '拿掉的', true)] };
  assert.equal(standupText(s), '找書\n昨天做完\n・合併了\n現在在做\n・在補測試\n\n影像\n今天等我處理\n・等你看');
});

test('goalShorts：取前兩個字；重複的照順序加 1、2；一個字、英文開頭、沒寫字都有短名', () => {
  const got = goalShorts([
    { id: 1, text: '找書：新版搜尋' }, { id: 2, text: '找書：書單分享' }, { id: 3, text: '工' }, { id: 4, text: ' UI redesign' }, { id: 5, text: null }, { id: 6, text: '🙂表情' },
  ]);
  assert.deepEqual([...got], [[1, '找書1'], [2, '找書2'], [3, '工'], [4, 'UI'], [5, '目標'], [6, '🙂表']]);
});

test('goalShorts：加了號碼還撞到別的短名就往後數；組合起來的表情符號不切壞', () => {
  assert.deepEqual([...goalShorts([{ id: 1, text: 'A' }, { id: 2, text: 'A' }, { id: 3, text: 'A1' }]).values()], ['A2', 'A3', 'A1']);
  assert.deepEqual([...goalShorts([{ id: 1, text: '👨‍👩‍👧家庭' }]).values()], ['👨‍👩‍👧家']);
});
