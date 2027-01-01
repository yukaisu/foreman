// 本週總表的分組與排法（board.js）。
// 假的部分：前半讀 web/fixtures/ 每份真的假資料原文；後半用 job() 手造幾件最小的工作。
// 守不到：分好的結構畫上畫面的樣子與畫面上每件出現幾次（web-check 守）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';
import { asYou, byStream, classify, KIND_ORDER, matches, placeCounts, revealKeys, slotOf, tabCount } from '../js/board.js';

const dir = new URL('../fixtures/', import.meta.url);
const names = (await readdir(dir)).filter((f) => f.endsWith('.json') && f !== 'index.json').map((f) => f.replace(/\.json$/, ''));
const fixtures = Object.fromEntries(await Promise.all(names.map(async (n) => [n, JSON.parse(await readFile(new URL(`${n}.json`, dir), 'utf8'))])));

// 從原文算該出現的：本週的、去處還沒決定的、讀不出來的（不管去處）。
function expectedIds(snapshot) {
  return snapshot.jobs
    .filter((j) => j.place === 'this_week' || j.place === 'undecided' || (j.state === 'failed' && j.you?.kind === 'unreadable'))
    .map((j) => j.id)
    .sort((a, b) => a - b);
}

// 分好的結構裡收集每件工作的編號（會重複就留重複）。
function collected(c) {
  return [
    ...c.waiting.filter((w) => w.type === 'job').map((w) => w.job.id),
    ...c.leftover.map((j) => j.id),
    ...Object.values(c.groups).flat().map((j) => j.id),
    ...Object.values(c.children).flat().map((j) => j.id),
    ...c.snoozed.map((j) => j.id),
    ...c.newJobs.map((j) => j.id),
  ].sort((a, b) => a - b);
}

test('每份假資料：該出現的每件恰好一次，依狀態與攤平各算一次', () => {
  assert.ok(names.length >= 8, `只讀到 ${names.length} 份假資料`);
  for (const n of names) {
    const s = fixtures[n].snapshot;
    for (const flat of [false, true]) {
      assert.deepEqual(collected(classify(s, { flat })), expectedIds(s), `${n} flat=${flat}`);
    }
    assert.equal(classify(s).waiting.filter((w) => w.type === 'rev').length, s.revisions.length, n);
  }
});

test('依主線：每件仍只出現一次', () => {
  for (const n of names) {
    const c = classify(fixtures[n].snapshot, { flat: true });
    const ids = byStream(c).flatMap((g) => g.items.filter((it) => it.job).map((it) => it.job.id));
    const rest = [...c.snoozed, ...c.newJobs].map((j) => j.id);
    assert.deepEqual([...ids, ...rest].sort((a, b) => a - b), expectedIds(fixtures[n].snapshot), n);
  }
});

let nextId = 1000;
function job(over = {}) {
  const id = over.id ?? nextId++;
  return {
    id, title: `工作 ${id}`, project: 'p', stream: '主線', moved_from: null, kind: 'work', parent: null, children: null,
    place: 'this_week', state: 'working', you: null, ...over,
  };
}
const you = (kind, since = 100, more = {}) => ({ kind, since, asks: null, other: null, more: [], detail: null, blocks_ai: true, ...more });
const snap = (jobs, revisions = []) => ({ jobs, revisions });

// 停下後另一個 AI 還在查原因（checking）：查完要你決定後端才改成 failed，這之前不算等你；點開照等你的畫失敗卡與按鈕。
test('另一個 AI 在查停下的原因：放在做組、不進等你組，點開照等你的畫', () => {
  const checking = job({ id: 1, state: 'checking', you: you('failed') });
  assert.equal(slotOf(checking), 'working');
  assert.equal(asYou(checking), true);
  const c = classify(snap([checking, job({ id: 2, state: 'failed', you: you('failed') })]));
  assert.deepEqual([c.waiting.map((w) => w.id), c.groups.working.map((j) => j.id)], [[2], [1]]);
  // 一般在做的、晚點提醒的照舊：前者點開不畫等你的，後者畫。
  assert.equal(asYou(job({ id: 3 })), false);
  assert.equal(asYou(job({ id: 4, state: 'snoozed', you: you('merge') })), true);
  // 假資料裡那件也在做組。
  const t = classify(fixtures.trouble.snapshot, { flat: true });
  assert.ok(t.groups.working.some((j) => j.id === 471) && !t.waiting.some((w) => w.id === 471));
});

test('讀不出來、去處是暫停：照樣進等你組', () => {
  const c = classify(snap([job({ id: 1, place: 'paused', state: 'failed', you: you('unreadable') })]));
  assert.deepEqual(c.waiting.map((w) => w.id), [1]);
  assert.equal(c.count, 1);
});

test('十五類打亂順序：照格式說明的順序排；同類早的在上、since 是 null 的最後', () => {
  const kinds = KIND_ORDER.filter((k) => k !== 'revision');
  const jobs = [...kinds].reverse().map((k, i) => job({ id: 10 + i, state: k === 'failed' || k === 'unreadable' ? 'failed' : 'needs_you', you: you(k) }));
  jobs.push(job({ id: 90, state: 'needs_you', you: you('choose', null) }));
  jobs.push(job({ id: 91, state: 'needs_you', you: you('choose', 50) }));
  const c = classify(snap(jobs));
  assert.deepEqual(c.waiting.map((w) => w.kind), ['choose', 'choose', 'choose', ...kinds.slice(1)]);
  assert.deepEqual(c.waiting.slice(0, 3).map((w) => w.id), [91, jobs.find((j) => j.you.kind === 'choose' && j.id < 90).id, 90]);
});

test('改版報告插在讀不出來與合併之間；只有改版報告時也在等你組', () => {
  const jobs = [
    job({ id: 1, state: 'needs_you', you: you('merge') }),
    job({ id: 2, state: 'failed', you: you('unreadable') }),
  ];
  const revs = [{ id: 7, since: 300, summary: 's', table: 't', count: 1 }, { id: 3, since: 300, summary: 's', table: 't', count: 2 }];
  const c = classify(snap(jobs, revs));
  assert.deepEqual(c.waiting.map((w) => `${w.type}${w.id}`), ['job2', 'rev3', 'rev7', 'job1']);
  assert.equal(c.count, 2, '改版報告不算工作件數');
  assert.deepEqual(classify(snap([], revs)).waiting.map((w) => w.id), [3, 7]);
  assert.equal(tabCount(classify(snap([], revs))), 2);
});

test('沒看過的系統通知排進等你組「看回報」那類，跟工作寫的回報照時間排；看過的、有所屬工作的不排', () => {
  const jobs = [
    job({ id: 1, state: 'needs_you', you: you('report', 200) }),
    job({ id: 2, state: 'needs_you', you: you('by_hand', 50) }),
  ];
  const reports = [
    { id: 5, job: null, seen: false, at: 100, title: '步驟表「改一段程式」第 6 版換好了', gist: '審查前先跑測試' },
    { id: 6, job: null, seen: true, at: 90, title: '看過的', gist: '' },
    { id: 7, job: { id: 1, title: '工作 1' }, seen: false, at: 80, title: '工作寫的', gist: '' },
    { id: 8, job: null, seen: false, at: 300, title: '第二則', gist: '' },
  ];
  const c = classify({ jobs, revisions: [], reports });
  assert.deepEqual(c.waiting.map((w) => `${w.type}${w.id}`), ['note5', 'job1', 'note8', 'job2']);
  assert.equal(c.count, 2, '通知不算工作件數');
  assert.equal(tabCount(c), 4);
  assert.deepEqual(classify({ jobs, revisions: [], reports }, { query: '改一段' }).waiting.map((w) => w.id), [5], '搜尋比通知標題');
  assert.deepEqual(classify({ jobs, revisions: [], reports }, { only: () => true }).waiting.filter((w) => w.type === 'note'), [], '只看某幾件時不列');
  const g = byStream(classify({ jobs, revisions: [], reports }, { flat: true })).find((x) => x.key === 'notices');
  assert.deepEqual(g.items.map((it) => it.note.id), [5, 8], '依主線時自成一組');
  // 沒有 reports 欄（還沒接上）：不丟例外。
  assert.deepEqual(classify({ jobs: [], revisions: [] }).waiting, []);
});

test('改版報告搜尋也比步驟表中文名', () => {
  const revs = [{ id: 3, since: 1, summary: 's', table: 'code-change', title: '改一段程式', count: 1 }];
  assert.deepEqual(classify(snap([], revs), { query: '改一段' }).waiting.map((w) => w.id), [3]);
});

test('子工作：等你、晚點提醒在上面並記在指揮線；其他放進指揮線攤開處；孫工作放最上層', () => {
  const top = job({ id: 1, kind: 'umbrella' });
  const p = { id: 1, title: '指揮線' };
  const jobs = [
    top,
    job({ id: 2, parent: p, state: 'needs_you', you: you('approve_plan') }),
    job({ id: 3, parent: p, state: 'snoozed', you: you('approve_plan') }),
    job({ id: 4, parent: p, state: 'not_started' }),
    job({ id: 5, parent: { id: 4, title: '工作 4' }, state: 'working' }),
    job({ id: 6, parent: { id: 99, title: '不在畫面上' }, state: 'waiting' }),
  ];
  const c = classify(snap(jobs));
  assert.deepEqual(c.waiting.map((w) => w.id), [2]);
  assert.deepEqual(c.snoozed.map((j) => j.id), [3]);
  assert.deepEqual(c.children[1].map((j) => j.id), [5, 4], '攤開處照組序：在做在前');
  assert.deepEqual(c.above[1], { you: 1, snoozed: 1 });
  assert.deepEqual(c.groups.working.map((j) => j.id), [1]);
  assert.deepEqual(c.groups.waiting.map((j) => j.id), [6], '指揮線不在畫面上的子工作照自己的狀態放');
  // 搜尋或攤平時不收進攤開處
  const f = classify(snap(jobs), { flat: true });
  assert.deepEqual(f.children, {});
  assert.deepEqual(f.groups.not_started.map((j) => j.id), [4]);
});

test('〔做到好〕停在合併的子工作：在等你組畫成完整一列（寫得出停下的原因），不在攤開處', () => {
  const through = { at: 1, stopped: { why: 'look_first', raw: null } };
  const c = classify(snap([
    job({ id: 1, kind: 'umbrella' }),
    job({ id: 2, parent: { id: 1, title: '統籌' }, state: 'needs_you', you: you('merge'), through }),
  ]));
  assert.deepEqual(c.waiting.map((w) => [w.id, w.job.through]), [[2, through]]);
  assert.deepEqual(c.children, {});
});

test('不認得的狀態、類別，與在等你卻沒有 you：都不丟例外', () => {
  const c = classify(snap([
    job({ id: 1, state: 'weird' }),
    job({ id: 2, state: 'needs_you', you: you('brand_new_kind') }),
    job({ id: 3, state: 'needs_you', you: null }),
  ]));
  assert.deepEqual(c.groups.working.map((j) => j.id), [1, 3]);
  assert.deepEqual(c.waiting.map((w) => [w.id, w.kind]), [[2, 'other']]);
});

test('依主線：組名照 stream ?? project，同一個 repo 有兩條主線時加 repo 名', () => {
  const labels = (n) => byStream(classify(fixtures[n].snapshot, { flat: true })).map((g) => g.label).sort();
  assert.deepEqual(labels('review'), ['foreman・工具與流程', '商品辨識', '找書'].sort());
  assert.deepEqual(labels('trouble'), ['findmybook', '工具與流程', '找書'].sort());
  const many = byStream(classify(fixtures.many.snapshot, { flat: true }));
  const where = (id) => many.find((g) => g.items.some((it) => it.job?.id === id))?.label;
  // many 是程式造的、編號跟著造法變：從原文挑主線跟指揮線不同的子工作、一件晚點提醒。
  const mj = fixtures.many.snapshot.jobs;
  const byId = new Map(mj.map((j) => [j.id, j]));
  const kid = mj.find((j) => j.parent && j.state !== 'snoozed' && j.stream !== byId.get(j.parent.id)?.stream);
  assert.ok(kid, 'many 裡找不到主線跟指揮線不同的子工作');
  assert.equal(where(kid.id), kid.stream, '子工作進自己主線那組，不跟著指揮線');
  assert.equal(where(kid.parent.id), byId.get(kid.parent.id).stream);
  const snoozed = mj.find((j) => j.state === 'snoozed');
  assert.ok(snoozed, 'many 裡找不到晚點提醒的工作');
  assert.equal(where(snoozed.id), undefined, '晚點提醒照樣在最後那行');
  const normal = byStream(classify(fixtures.normal.snapshot, { flat: true }));
  assert.equal(normal[0].label, '步驟表改版');
  assert.deepEqual(normal[0].items.map((it) => it.rev.id), [3]);
});

test('依主線：組內等你在最上面，照類別順序', () => {
  const g = byStream(classify(fixtures.normal.snapshot, { flat: true })).find((x) => x.label === '找書');
  const slots = g.items.map((it) => it.slot);
  assert.deepEqual(slots, [...slots].sort((a, b) => ['you', 'working', 'waiting', 'not_started', 'finished'].indexOf(a) - ['you', 'working', 'waiting', 'not_started', 'finished'].indexOf(b)));
  const kinds = g.items.filter((it) => it.slot === 'you').map((it) => KIND_ORDER.indexOf(it.w.kind));
  assert.deepEqual(kinds, [...kinds].sort((a, b) => a - b));
});

test('搜尋：比標題、問句、#編號、主線，不分大小寫；空字串是全部', () => {
  const j = job({ id: 412, title: 'Search Stock', stream: '找書', you: you('choose', 1, { asks: '要含運費嗎？' }), moved_from: 'C88' });
  for (const q of ['search', 'STOCK', '運費', '#412', '找書', 'c88', '', '  ']) assert.equal(matches(j, q), true, q);
  for (const q of ['#41', '庫存']) assert.equal(matches(j, q), q === '#41', q);
  const c = classify(fixtures.normal.snapshot, { query: '搜尋結果加上庫存' });
  assert.deepEqual(collected(c), [412]);
  assert.equal(c.flat, true);
});

test('分頁標題的件數：平常那份 15（14 件加一則沒看過的系統通知）、沒有等你時 0', () => {
  assert.equal(tabCount(classify(fixtures.normal.snapshot)), 15);
  assert.equal(tabCount(classify(snap([job()]))), 0);
});

test('左欄去處件數照 place 算', () => {
  const c = placeCounts(fixtures.normal.snapshot.jobs);
  assert.deepEqual(c, { undecided: 3, later: 1, this_week: 24, paused: 1, done: 2, dropped: 2 });
});

// ---- 審查第 1 輪：用手造的亂序輸入釘住排法 ----

test('其他組照編號由小到大；AI 沒在跑放在做組；晚點提醒照等多久', () => {
  const c = classify(snap([
    job({ id: 9, state: 'waiting' }), job({ id: 3, state: 'waiting' }), job({ id: 7, state: 'ai_gone' }), job({ id: 2, state: 'working' }),
    job({ id: 5, state: 'snoozed', you: you('approve_plan', 300) }), job({ id: 4, state: 'snoozed', you: you('approve_plan', 100) }),
  ]));
  assert.deepEqual(c.groups.waiting.map((j) => j.id), [3, 9]);
  assert.deepEqual(c.groups.working.map((j) => j.id), [2, 7]);
  assert.deepEqual(c.snoozed.map((j) => j.id), [4, 5]);
});

test('讀不出來又是還沒決定：只在等你組出現一次', () => {
  const c = classify(snap([job({ id: 1, place: 'undecided', state: 'failed', you: you('unreadable') })]));
  assert.deepEqual(collected(c), [1]);
  assert.deepEqual(c.waiting.map((w) => w.id), [1]);
});

test('改版報告照等多久排、搜尋時比摘要與步驟表名', () => {
  const revs = [{ id: 1, since: 500, summary: '審查改兩輪', table: 'code-change', count: 1 }, { id: 2, since: 100, summary: '別的', table: 'deploy', count: 1 }];
  assert.deepEqual(classify(snap([], revs)).waiting.map((w) => w.id), [2, 1]);
  assert.deepEqual(classify(snap([], revs), { query: '兩輪' }).waiting.map((w) => w.id), [1]);
  assert.deepEqual(classify(snap([], revs), { query: 'DEPLOY' }).waiting.map((w) => w.id), [2]);
  assert.deepEqual(classify(snap([], revs), { query: '沒有' }).waiting, []);
});

test('搜尋比專案名', () => {
  assert.equal(matches(job({ project: 'findmybook' }), 'FindMy'), true);
});

test('依主線：組照組名排，組內照組序再照編號；組名照全部工作算，不跟著搜尋變', () => {
  const jobs = [
    job({ id: 8, stream: 'B', project: 'r', state: 'working' }), job({ id: 4, stream: 'B', project: 'r', state: 'working' }),
    job({ id: 6, stream: 'B', project: 'r', state: 'needs_you', you: you('merge') }),
    job({ id: 5, stream: 'A', project: 'r', state: 'finished' }), job({ id: 1, stream: 'A', project: 'x', state: 'working' }),
  ];
  const g = byStream(classify(snap(jobs), { flat: true }));
  assert.deepEqual(g.map((x) => x.label), ['A', 'r・B'], 'A 組混了 r 與 x 不加 repo 名；B 組全是 r、r 有兩條主線才加');
  assert.deepEqual(g[1].items.map((it) => it.job.id), [6, 4, 8]);
  assert.deepEqual(g[0].items.map((it) => it.job.id), [1, 5]);
  const searched = byStream(classify(snap(jobs), { query: 'B', flat: true }));
  assert.deepEqual(searched.map((x) => x.label), ['r・B'], '搜尋後只剩 B，組名照樣加 repo 名');
});

test('格式外的值不丟例外：原型上的名字、指到自己或繞圈的上一層', () => {
  const c = classify(snap([
    job({ id: 1, state: 'constructor' }), job({ id: 2, state: 'toString' }),
    job({ id: 3, parent: { id: 3, title: '自己' } }),
    job({ id: 4, parent: { id: 5, title: '5' } }), job({ id: 5, parent: { id: 4, title: '4' } }),
  ]));
  assert.deepEqual(c.groups.working.map((j) => j.id), [1, 2, 3, 4, 5]);
  assert.deepEqual(c.children, {});
  const counts = placeCounts([{ place: 'toString' }, { place: 'constructor' }, { place: 'later' }]);
  assert.deepEqual(counts, { undecided: 0, later: 1, this_week: 0, paused: 0, done: 0, dropped: 0 });
});

// ---- 規劃中「上週沒選去處」那組 ----

const planning = (jobs, leftover, mode = 'planning') => ({ ...snap(jobs), mode, week: { leftover } });

test('規劃中：上週沒選去處的從原本的組移進那組，等你的照留在等你組', () => {
  const s = fixtures.planning.snapshot;
  const c = classify(s);
  assert.deepEqual(c.leftover.map((j) => j.id), [470, 471]);
  assert.ok(c.waiting.some((w) => w.job?.id === 472), '停在等你的那件照留在等你組');
  for (const g of Object.values(c.groups)) for (const j of g) assert.ok(![470, 471].includes(j.id), `#${j.id} 還在原本的組`);
});

test('上週沒選去處：依主線、搜尋、平常模式都不分這組，那幾件照留在各組', () => {
  const jobs = [job({ id: 1 }), job({ id: 2, state: 'not_started' })];
  assert.deepEqual(classify(planning(jobs, [1, 2]), { flat: true }).leftover, []);
  assert.deepEqual(classify(planning(jobs, [1, 2]), { query: '工作' }).leftover, []);
  assert.deepEqual(classify(planning(jobs, [1, 2]), { query: '工作' }).groups.working.map((j) => j.id), [1]);
  assert.deepEqual(classify(planning(jobs, [1, 2], 'normal')).leftover, []);
  assert.deepEqual(classify(planning(jobs, [1, 2], 'review')).groups.not_started.map((j) => j.id), [2]);
});

test('上週沒選去處：指到不在本週的編號、week 是 null 都不當掉', () => {
  const jobs = [job({ id: 1 }), job({ id: 2, place: 'later', state: null })];
  assert.deepEqual(classify(planning(jobs, [2, 99])).leftover, []);
  assert.deepEqual(classify({ ...snap(jobs), mode: 'planning', week: null }).leftover, []);
  assert.deepEqual(classify({ ...snap(jobs), mode: 'planning', week: { leftover: 'x' } }).leftover, []);
});

// ---- 點早會稿一句：要先攤開哪幾處 ----

test('revealKeys：做完組、晚點提醒、新工作、等你組、指揮線底下各一例', () => {
  const s = snap([
    job({ id: 1, state: 'finished' }),
    job({ id: 2, state: 'snoozed', you: you('approve_plan'), snooze: { until: 1, on_news: false } }),
    job({ id: 3, place: 'undecided', state: null }),
    job({ id: 4, state: 'needs_you', you: you('approve_plan') }),
    job({ id: 5, kind: 'umbrella' }),
    job({ id: 6, parent: { id: 5, title: '指揮線' } }),
    job({ id: 7 }),
  ]);
  const c = classify(s);
  assert.deepEqual(revealKeys(c, 1), ['finished']);
  assert.deepEqual(revealKeys(c, 2), ['snoozed']);
  assert.deepEqual(revealKeys(c, 3), ['new']);
  assert.deepEqual(revealKeys(c, 4), []);
  assert.deepEqual(revealKeys(c, 6), ['kids:5']);
  assert.deepEqual(revealKeys(c, 7), []);
  assert.equal(revealKeys(c, 99), null, '不在本週總表');
});

test('revealKeys：指揮線與子工作都做完、做完組收起時，要攤開做完組與指揮線兩處', () => {
  const s = snap([
    job({ id: 5, kind: 'umbrella', state: 'finished' }),
    job({ id: 6, state: 'finished', parent: { id: 5, title: '指揮線' } }),
    job({ id: 8, state: 'finished', parent: { id: 6, title: '子工作' } }),
  ]);
  const c = classify(s);
  assert.deepEqual(revealKeys(c, 6), ['kids:5', 'finished']);
  assert.deepEqual(revealKeys(c, 8), ['kids:5', 'finished'], '孫工作收在最上層指揮線');
});

test('revealKeys：每份假資料裡本週與還沒決定的每件都找得到位置', () => {
  for (const n of names) {
    const s = fixtures[n].snapshot;
    const c = classify(s);
    for (const id of expectedIds(s)) assert.notEqual(revealKeys(c, id), null, `${n} #${id}`);
  }
});

test('只看某幾件：件數等於那個目標的「共 y」；子線掛了目標、指揮線沒掛時照樣看得到（攤平）', async () => {
  const { goalCounts } = await import('../js/week.js');
  const s = fixtures.normal.snapshot;
  for (const g of s.week.goals) {
    const c = classify(s, { only: (j) => j.goal === g.id && j.place === 'this_week' });
    assert.equal(c.count, goalCounts(s).get(g.id).total, `目標 ${g.id}`);
    assert.equal(c.flat, true);
    assert.equal(c.newJobs.length, 0, '新工作不列');
    assert.equal(c.waiting.filter((w) => w.type === 'rev').length, 0, '改版報告不列');
  }
  const kid = job({ id: 2, goal: 9, parent: { id: 1, title: '指揮線' } });
  const c = classify(snap([job({ id: 1, kind: 'umbrella', goal: null }), kid]), { only: (j) => j.goal === 9 });
  assert.deepEqual(c.groups.working.map((j) => j.id), [2]);
});

test('依主線：組照左欄本週目標的順序排，沒掛目標的排後面照名字', () => {
  const jobs = [
    job({ id: 1, stream: '甲', project: 'r', goal: null }), job({ id: 2, stream: '乙', project: 'r', goal: 2 }),
    job({ id: 3, stream: '丙', project: 'r', goal: 1 }), job({ id: 4, stream: '乙', project: 'x', goal: 3 }),
  ];
  const goals = [{ id: 1 }, { id: 2 }, { id: 3 }];
  assert.deepEqual(byStream(classify(snap(jobs), { flat: true }), goals).map((g) => g.key), ['丙', '乙', '甲']);
});

test('搜尋：第一題在等 10 秒時，標題換成第二題，打第二題的字找得到', () => {
  const j = { id: 1, title: '工作', you: { asks: '含運費嗎', detail: { questions: [{ id: 1, text: '含運費嗎' }, { id: 2, text: '要留多久' }] } }, held: [{ question: 1 }] };
  assert.equal(matches(j, '留多久'), true);
  assert.equal(matches({ ...j, held: [] }, '留多久'), false);
});

test('上面收尾列過的不在等你組再列一次：依狀態、依主線都是；搜尋、只看時與回顧中要選去處的照列', () => {
  const waits = (id, over = {}) => job({ id, state: 'needs_you', you: you('merge'), ...over });
  const s = snap([waits(1), waits(2), waits(3, { buttons: { B44: { can: true } } })]);
  const hide = new Set([1, 3]);
  const ids = (o) => classify(s, { hide, ...o }).waiting.map((w) => w.id);
  assert.deepEqual(ids(), [2, 3]);
  assert.deepEqual(byStream(classify(s, { hide, flat: true })).flatMap((g) => g.items.map((it) => it.job.id)), [2, 3]);
  assert.equal(classify(s, { hide }).count, 3, '總表件數照算');
  assert.deepEqual(ids({ query: '工作 1' }), [1]);
  assert.deepEqual(ids({ only: () => true }), [1, 2, 3]);
  assert.equal(tabCount(classify(s, { hide }), 4), 6);
});

test('收尾已經列的那件底下有子工作：子工作照自己的狀態放，一件都不會不見', () => {
  const p = { id: 1, title: '工作 1' };
  const jobs = [job({ id: 1, state: 'needs_you', you: you('merge') }), job({ id: 2, parent: p, state: 'working' }), job({ id: 3, parent: p, state: 'needs_you', you: you('merge') })];
  const c = classify(snap(jobs), { hide: new Set([1]) });
  assert.deepEqual(collected(c), [2, 3]);
  assert.deepEqual([c.groups.working.map((j) => j.id), c.children, c.above], [[2], {}, {}]);
  const done = classify(snap([jobs[0], job({ id: 2, parent: p, state: 'finished' })]), { hide: new Set([1]) });
  assert.deepEqual(revealKeys(done, 2), ['finished'], '早會稿點得到');
  assert.deepEqual(classify(snap(jobs)).children[1].map((j) => j.id), [2], '沒藏時照舊收在它底下');
});
