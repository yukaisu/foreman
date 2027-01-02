// 新面板（work.html）的資料怎麼算。預期的件數從假資料原文另算，不經過 work-data.js。
// 守不到：畫上畫面的樣子、點擊與鍵盤、重畫後的還原（web-check-work.mjs 守）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';
import { classify, tabCount } from '../js/board.js';
import { okHere } from '../js/dom.js';
import { BLOCKED_LABEL, KIND_LABEL } from '../js/text.js';
import { alertsOf, columnOf, detailOf, dueOf, effort, FIND_MAX, findOf, groupList, hits, judge, keepView, kidsLine, leadsShown, leftOf, leftOnBoard, modelOf, noCard, noticeCount, QUICK, quotaOf, savedView, statusOf, subsOf, subsShown, tidyPick, turnOf, unseen, viewDefault, visible, wrapCountOf } from '../js/work-data.js';
import { wrapOf } from '../js/wrap.js';

const tz = 'Asia/Taipei';
const now = 1796781600000;
const HOUR = 3_600_000;
const job = (o = {}) => ({ id: 1, title: '甲', project: 'foreman', kind: 'work', parent: null, place: 'this_week', state: 'working', you: null, waits_for: null, ai: { running: true, doing: null, blocked: null, step: { kind: 'ai', action: null, since: null } }, snooze: null, progress: null, changed_at: now, place_since: now, ...o });
const you = (kind, o = {}) => ({ kind, since: now - HOUR, asks: null, other: null, detail: null, ...o });
const st = (o, more = {}) => statusOf(job(o), { tz, ...more });
const model = (...jobs) => modelOf({ jobs }, { now, tz });
const pick = (o = {}) => ({ project: null, turn: null, lead: null, ...o });
const said = (s) => [s.kind, [s.say, s.val].filter(Boolean).join('・')];

const dir = new URL('../fixtures/', import.meta.url);
const fixtures = [];
for (const f of (await readdir(dir)).filter((x) => x.endsWith('.json'))) {
  const fx = JSON.parse(await readFile(new URL(f, dir), 'utf8'));
  if (Array.isArray(fx.snapshot?.jobs)) fixtures.push([f, fx]);
}

// 工作停在任何一種關卡等使用者，一定要算需要你處理。按〔開始〕與〔合併〕點名：漏掉的話工作會停著沒人知道。
test('停在關卡等使用者的，每一種都算需要你處理', () => {
  assert.ok('confirm_start' in KIND_LABEL && 'merge' in KIND_LABEL);
  for (const kind of [...Object.keys(KIND_LABEL), 'brand_new_gate']) {
    const m = model(job({ state: kind === 'failed' ? 'failed' : 'needs_you', you: you(kind), progress: { track: 'work', at: 4 } }));
    assert.equal(m.need, 1, kind);
    assert.equal(m.cards[0].val, KIND_LABEL[kind] ?? '等你處理', kind);
  }
  for (const [kind, word] of [['confirm_start', '等你開始'], ['merge', '合併']]) assert.deepEqual(said(st({ state: 'needs_you', you: you(kind) })), ['need', `需要你處理・${word}`]);
});

test('每種狀態算成什麼、卡上寫什麼、你要做的寫什麼', () => {
  const none = '目前不需要處理';
  const day = now + 48 * HOUR;
  const rows = [
    [{ place: 'later', state: 'failed', you: you('unreadable') }, 'need', '需要你處理・讀不出來', '這條讀不出來'],
    [{ place: 'done', state: null }, 'done', '已結束', none],
    [{ place: 'dropped', state: null }, 'done', '已結束', none],
    [{ state: 'finished' }, 'done', '已結束', none],
    [{ place: 'paused', state: null }, 'paused', '暫停', '想繼續就按〔繼續〕'],
    [{ place: 'undecided', state: null }, 'wait', '等你通知・還沒決定要不要做', '決定要不要做'],
    [{ place: 'later', state: null }, 'wait', '等你通知・以後再做', '想做的時候移回本週'],
    [{ state: 'needs_you', you: you('approve_plan') }, 'need', '需要你處理・核准計畫', '計畫寫好了，等你核准'],
    [{ state: 'not_started' }, 'wait', '等你通知・按開始', '按開始，AI 才會動手'],
    [{ state: 'not_started', approved_waiting_start: true }, 'wait', '等你通知・按開始寫程式', '按開始寫程式，AI 才會動手'],
    [{ state: 'snoozed', you: you('merge'), snooze: { until: day } }, 'wait', '等到某日・12/11', '做完了，等你決定要不要合併'],
    [{ state: 'snoozed', you: you('merge'), snooze: { on_news: true } }, 'wait', '等你通知・有新動靜', '做完了，等你決定要不要合併'],
    [{ state: 'waiting' }, 'run', '馬上接著走', none],
    [{ state: 'waiting', waits_for: { jobs: [{ id: 12, title: '乙' }], until: day, leftovers: null } }, 'wait', '等另一件・#12', none],
    [{ state: 'waiting', waits_for: { jobs: [{ id: 12 }, { id: 13 }, { id: 14 }], until: null } }, 'wait', '等另一件・#12 等 3 件', none],
    [{ state: 'waiting', waits_for: { jobs: [], until: day } }, 'wait', '等到某日・12/11', none],
    [{ state: 'waiting', waits_for: { jobs: [], until: null, leftovers: 2 } }, 'wait', '等你通知・剩 2 件事沒處理', '處理剩下的 2 件事'],
    [{ state: 'waiting', waits_for: { jobs: [], until: null, leftovers: -1 } }, 'wait', '等你通知・看過剩下的事', '看過剩下的事再核准'],
    [{ state: 'waiting', version: 21, waits_for: { jobs: [], until: null, leftovers: null, settled: { left: 1, talking: 0, first: '庫存只顯示有或沒有' } } }, 'need', '需要你處理・1 件談定的事還沒交代（庫存只顯示有或沒有）', '在編輯器貼「接手 1」'],
    [{ state: 'waiting', version: 21, waits_for: { jobs: [], until: null, leftovers: null, settled: { left: 0, talking: 1, first: '首頁要不要放庫存' } } }, 'need', '需要你處理・還有 1 件還在談（首頁要不要放庫存）', '在編輯器貼「接手 1」；硬要結束，在終端機下 foreman job approve 1 --seen 21'],
    [{ state: 'ai_gone' }, 'run', 'AI 沒在跑', '按重新開始'],
    [{ state: 'working' }, 'run', 'AI 執行中', none],
    // 認得的等法都對不上的：沒給現在時間不判，照舊馬上接著走（停多久的判法見下一支）。
    [{ state: 'constructor' }, 'run', '馬上接著走', none],
    [{ state: 'needs_you', you: null }, 'run', '馬上接著走', none],
  ];
  const at = new Intl.DateTimeFormat('en-US', { timeZone: tz, month: 'numeric', day: 'numeric' }).format(day);
  for (const [o, kind, text, todo] of rows) {
    const s = st(o);
    assert.deepEqual([...said(s), s.todo], [kind, text.replace('12/11', at), todo], JSON.stringify(o));
  }
  assert.equal(st({ state: 'ai_gone' }, { stalled: true }).todo, '等控制程式恢復');
});

// 停下後另一個 AI 還在查原因：卡在執行中那區、會轉圈，接最晚幾點有結果；不出「需要你處理」，也不寫停了幾天。
test('另一個 AI 在查停下的原因：執行中、轉圈、寫最晚幾點有結果，不算需要你處理', () => {
  const checkup = (due_at) => you('failed', { since: now - 30 * HOUR, detail: { how: 'not_finished', raw: '逾時', checkup: { state: 'checking', due_at } } });
  const s = st({ state: 'checking', you: checkup(now + HOUR / 4), ai: { running: false, last_output_at: now - 30 * HOUR } }, { now });
  assert.deepEqual([s.kind, s.spin, s.say, s.val, s.todo, s.halt ?? null], ['run', true, '另一個 AI 在查停下的原因', '最晚 10:15 有結果', '目前不需要處理', null]);
  // 後端沒給最晚幾點：只寫在查。
  assert.equal(st({ state: 'checking', you: checkup(null) }, { now }).val, null);
  const m = model(job({ state: 'checking', you: checkup(now + HOUR) }));
  assert.deepEqual([m.need, m.cards[0].kind], [0, 'run']);
});

test('沒叫 AI 的十三種原因：六種要人處理，六種會自己好，握著位置可能卡住的請你看原因；為什麼照原文接在後面；不認得的請你去看', () => {
  const todo = { quota: 0, quota_unknown: 0, quota_near: 0, busy: 0, queued: 0, local_checks: 0, local_checks_stuck: 2, no_age_gate: 1, claude_unverified: 1, editor_open: 1, bad_guard: 1, bad_handbook: 1, bad_handbook_part: 1 };
  assert.deepEqual(Object.keys(todo).sort(), Object.keys(BLOCKED_LABEL).sort());
  for (const [why, you] of Object.entries(todo)) {
    const s = st({ ai: { blocked: { why, raw: '在 …/skills/review 找不到那段' } } });
    assert.equal(s.val, '在 …/skills/review 找不到那段', why);
    const want = [`目前不需要處理`, `要你處理：${BLOCKED_LABEL[why]}`, '看下面的原因'][you];
    assert.deepEqual([s.kind, s.say, s.spin, s.todo], ['run', BLOCKED_LABEL[why], undefined, want], why);
  }
  assert.equal(st({ ai: { blocked: { why: 'toString' } } }).todo, '看下面的原因');
  assert.equal(st({ ai: { blocked: { why: 'busy' } } }).val, null, '沒給原文就只寫哪一種');
});

test('在哪一欄：後端給的優先，沒給才照進度估', () => {
  const work = ['goal', 'answer', 'make', 'result', 'result'];
  work.forEach((c, at) => assert.equal(columnOf(job({ progress: { track: 'work', at } })), c, `工作第 ${at} 格`));
  for (const at of [0, 1, 2]) assert.equal(columnOf(job({ progress: { track: 'topic', at } })), 'answer');
  for (const o of [{ place: 'undecided', state: null }, { place: 'later', state: null }, { state: 'not_started' }]) assert.equal(columnOf(job(o)), 'goal');
  for (const o of [{}, { place: 'paused', state: null }, { progress: { track: 'constructor', at: 0 } }, { progress: { track: 'work', at: 9 } }]) assert.equal(columnOf(job(o)), 'make');
  const progress = { track: 'work', at: 0 };
  assert.equal(columnOf(job({ progress, card: { column: 'result' } })), 'result');
  for (const card of [null, { column: null }, { column: 'constructor' }]) assert.equal(columnOf(job({ progress, card })), 'goal');
});

test('每份假資料：沒結束的每件剛好出現一次（指揮線在那排、其他是卡）；新的加看過的只比原本首頁多開好沒人動過的那幾件', () => {
  assert.ok(fixtures.length > 8);
  for (const [f, fx] of fixtures) {
    const s = fx.snapshot;
    const m = modelOf(s, { now: fx.now, tz });
    const unreadable = (j) => j.state === 'failed' && j.you?.kind === 'unreadable';
    const over = (j) => !unreadable(j) && (['done', 'dropped'].includes(j.place) || j.state === 'finished');
    const lead = (j) => j.kind === 'umbrella';
    const want = s.jobs.filter((j) => !over(j) && !lead(j)).map((j) => j.id).sort((a, b) => a - b);
    const leads = s.jobs.filter((j) => !over(j) && lead(j)).map((j) => j.id).sort((a, b) => a - b);
    assert.deepEqual(m.cards.map((c) => c.id).sort((a, b) => a - b), want, f);
    assert.deepEqual(m.leads.map((l) => l.id), leads, f);
    const both = [...m.cards, ...m.leads].map((c) => c.id);
    assert.equal(new Set(both).size, s.jobs.filter((j) => !over(j)).length, `${f}：卡片加指揮線要剛好等於全部沒結束的`);
    assert.equal(both.length, new Set(both).size, `${f}：同一件不能同時是卡又在指揮線那排`);
    assert.equal(m.open, want.length, f);
    assert.equal(m.ended.length, s.jobs.filter(over).length, f);
    assert.equal(visible(m.cards, pick()).length, want.length, f);
    assert.equal(leadsShown(m, pick()).length, leads.length, f);
    const wrap = wrapOf(s);
    const left = wrap ? wrap.count - wrap.jobs.size : 0;
    // 原本首頁不算開好沒人動過的（要不要做、按開始）、看不出在等什麼的與停在收尾談定的事還差交代的，其他一件不能多、不能少。
    const untouched = [...m.cards, ...m.leads].filter((c) => ['decide', 'start', 'odd', 'settled'].includes(c.ask)).length;
    // 剩事不在頁尾了：要你、自己沒有卡、也沒算在來源卡上的算在〔收尾〕（扣掉做完的結果那部分）。
    const inWrap = wrapCountOf(wrap, leftOnBoard(m)) - (wrap?.done.length ?? 0);
    assert.equal(m.need + m.seen - untouched + noticeCount(s) + inWrap, tabCount(classify(s), left), f);
    // 兩顆按鈕的件數等於各自篩出來的張數加指揮線那排。
    for (const turn of ['new', 'seen']) assert.equal(visible(m.cards, pick({ turn })).length + leadsShown(m, pick({ turn })).length, turn === 'new' ? m.need : m.seen, `${f} ${turn}`);
    for (const p of m.projects) assert.equal(visible(m.cards, pick({ project: p.name })).length, s.jobs.filter((j) => want.includes(j.id) && j.project === p.name).length, `${f} ${p.name}`);
    for (const p of m.projects) assert.equal(leadsShown(m, pick({ project: p.name })).length, s.jobs.filter((j) => leads.includes(j.id) && j.project === p.name).length, `${f} ${p.name}`);
  }
});

const team = [
  job({ id: 9, title: '後台改版', kind: 'umbrella' }),
  job({ id: 10, parent: { id: 9 } }), job({ id: 11, parent: { id: 9 }, state: 'finished' }), job({ id: 12, parent: { id: 9 }, place: 'dropped', state: null }),
  job({ id: 13, parent: { id: 99 } }), job({ id: 14, project: 'vfa', state: 'needs_you', you: you('merge') }),
];
test('指揮線不出卡，在自己那排；停下等你時算進需要你處理、寫已等多久；底下的卡記得在哪條底下', () => {
  const m = model(...team);
  assert.deepEqual(m.cards.map((c) => c.id), [14, 10, 13]);
  assert.deepEqual(m.leads.map((l) => [l.id, l.name, l.kind, l.st.say]), [[9, '後台改版', 'run', 'AI 執行中']]);
  assert.deepEqual(m.cards.map((c) => [c.id, c.lead, c.leadName]), [[14, null, null], [10, 9, '後台改版'], [13, null, null]]);
  assert.deepEqual([m.need, m.open], [1, 3]);
  const asks = model({ ...team[0], state: 'needs_you', you: you('all_done') }, ...team.slice(1));
  assert.ok(!asks.cards.some((c) => c.id === 9));
  assert.deepEqual([asks.leads[0].kind, asks.leads[0].age?.text, asks.need, asks.open], ['need', '已等 1 小時', 2, 3]);
  // 只有指揮線的專案照樣列在上面那排，件數 0。
  assert.deepEqual(model(job({ ...team[0], project: 'vfa' })).projects, [{ name: 'vfa', n: 0 }]);
});

test('指揮線不管在走、停著、暫停、等待都在那排，不出卡；結束的不出現', () => {
  const where = (o) => { const m = model({ ...team[0], ...o }, ...team.slice(1)); return [m.cards.some((c) => c.id === 9), m.leads.some((l) => l.id === 9)]; };
  const wait = { kind: 'outside', what: 'DevOps', until: null, job: null, held_by: null };
  const ai = (o) => ({ running: false, doing: null, blocked: null, ...o });
  for (const [what, o] of Object.entries({
    等待: { place: 'paused', state: 'waiting', card: { wait } }, 等使用者答題時設的等待: { state: 'waiting', card: { wait } }, 暫停: { place: 'paused', state: 'not_started' },
    晚點提醒: { state: 'snoozed', snooze: { until: now + 24 * HOUR } }, 沒在跑: { state: 'ai_gone' }, 還沒開始: { state: 'not_started' }, 還沒決定: { place: 'undecided', state: 'not_started' }, 以後: { place: 'later', state: 'not_started' },
    開始前要等另一件: { state: 'waiting', waits_for: { jobs: [{ id: 14, title: '甲' }], until: null, leftovers: null } }, 剩下的事沒談完: { state: 'waiting', waits_for: { jobs: [], until: null, leftovers: 2 } },
    要人修才走得動: { state: 'working', ai: ai({ blocked: { why: 'bad_guard' } }) }, 執行中: { state: 'working', ai: ai({ running: true }) }, 等底下做完: { state: 'working', waits_for: null, ai: ai() },
    排隊: { state: 'working', ai: ai({ blocked: { why: 'queued' } }) }, 等你: { state: 'needs_you', you: you('all_done') }, 讀不出來: { place: 'later', state: 'failed', you: you('unreadable') },
  })) assert.deepEqual(where(o), [false, true], what);
  for (const o of [{ state: 'finished' }, { place: 'done', state: null }, { place: 'dropped', state: null }]) assert.deepEqual(where(o), [false, false], JSON.stringify(o));
});

test('指揮線的狀態字：沒有 AI 在跑寫等底下的工作做完；AI 在跑、被擋、不見了各寫各的', () => {
  const lead = (o) => st({ kind: 'umbrella', ...o });
  const ai = (o) => ({ running: false, doing: null, blocked: null, step: { kind: 'ai', action: null, since: null }, ...o });
  assert.deepEqual([...said(lead({ ai: ai() })), lead({ ai: ai() }).spin, lead({ ai: ai() }).off, lead({ ai: ai() }).todo], ['run', '等底下的工作做完', undefined, undefined, '目前不需要處理']);
  assert.deepEqual(said(lead({ ai: ai({ running: true }) })), ['run', 'AI 執行中']);
  assert.deepEqual(said(lead({ ai: null })), ['run', '馬上接著走'], '不知道停在哪一步的不算認得的等法');
  assert.deepEqual(said(lead({ ai: ai({ blocked: { why: 'quota' } }) })), ['run', BLOCKED_LABEL.quota]);
  assert.deepEqual(said(lead({ state: 'ai_gone', ai: ai() })), ['run', 'AI 沒在跑']);
  assert.deepEqual(said(st({ ai: ai() })), ['run', '馬上接著走'], '一般工作停在 AI 那格、AI 卻不在，不算認得的等法');
  // 「卡在哪裡」寫「無」，不是當成停住。
  assert.equal(detailOf(job({ kind: 'umbrella', ai: ai() }), { now, tz }).rows.find((r) => r.key === 'stuck')?.text, '無');
});

test('指揮線底下幾件那句：做完、放棄分開寫，一件都沒有另外講', () => {
  assert.equal(kidsLine({ total: 4, done: 1, cancelled: 0 }), '底下 4 件，做完 1 件');
  assert.equal(kidsLine({ total: 3, done: 1, cancelled: 1 }), '底下 3 件，做完 1 件，放棄 1 件');
  assert.equal(kidsLine({ total: 0, done: 0, cancelled: 0 }), '底下還沒有工作');
  assert.deepEqual(model({ ...team[0], children: null }).leads[0].kids, { total: 0, done: 0, cancelled: 0 });
  assert.deepEqual(model({ ...team[0], children: { done: 2, cancelled: 1, total: 3 } }).leads[0].kids, { total: 3, done: 2, cancelled: 1 });
});

test('篩選：專案；只看新的、看過的時跨專案、蓋過只看指揮線底下；只看指揮線底下時不管專案', () => {
  const kids = [...team, job({ id: 15, project: 'vfa', parent: { id: 9 } })];
  const m = model(...kids);
  const ids = (p) => visible(m.cards, pick(p)).map((c) => c.id);
  assert.deepEqual(ids({ project: 'foreman' }), [10, 13]);
  assert.deepEqual(ids({ project: 'foreman', lead: 9 }), [10, 15], '底下在別的專案的也要列');
  assert.deepEqual(ids({ project: 'foreman', lead: 9, turn: 'new' }), [14]);
  assert.deepEqual(ids({ project: 'foreman', lead: 9, turn: 'seen' }), []);
  assert.deepEqual(m.projects, [{ name: 'foreman', n: 2 }, { name: 'vfa', n: 2 }]);
});

// 子專案：編的專案 shop 登記了三個子專案，shop-video 整個算 shop 的「本體」。
const subsSnap = () => {
  const sub = (name, picked = false) => ({ project: 'shop', name, picked, auto: name });
  return {
    subprojects: [{ project: 'shop', covers: [{ project: 'shop-video', name: '本體' }], names: [{ name: '後台', scopes: ['admin'], rest: 0 }, { name: '本體', scopes: [], rest: 1 }, { name: '定位', scopes: ['beacon-*'], rest: 0 }] }],
    jobs: [
      job({ id: 1, project: 'shop', sub: sub('後台') }),
      job({ id: 2, project: 'shop', sub: sub('本體') }),
      job({ id: 3, project: 'shop', sub: sub('後台'), place: 'done', state: null }),
      job({ id: 4, project: 'shop', sub: sub('後台'), place: 'dropped', state: null }),
      job({ id: 5, project: 'shop-video', sub: sub('本體') }),
      job({ id: 6, project: 'shop-video', kind: 'umbrella', sub: null }),
      job({ id: 7, project: 'shop', sub: sub('後台'), place: 'done', state: null, merged_into: { id: 1, title: '甲' } }),
      job({ id: 8, project: 'foreman', sub: null }),
    ],
  };
};

test('子專案：每個一顆、照登記先後、沒有工作的也在；未結束等於點了之後的張數，已完成不算放棄與併進別件的', () => {
  const m = modelOf(subsSnap(), { now, tz });
  assert.deepEqual(m.subs.shop.map((x) => [x.name, x.open, x.done]), [['後台', 1, 1], ['本體', 2, 0], ['定位', 0, 0]]);
  for (const x of m.subs.shop) assert.equal(visible(m.cards, pick({ project: 'shop', subs: new Set([x.id]) })).length, x.open, x.name);
  // 整個算進 shop 的：卡片、指揮線、件數都在 shop，上面那排不單獨列 shop-video。
  assert.deepEqual(m.projects.map((x) => [x.name, x.n]), [['shop', 3], ['foreman', 1]]);
  assert.equal(m.leads[0].project, 'shop');
  assert.equal(m.leads[0].repo, 'shop-video', '指揮線自己的 repo 另外留著，〔新增工作〕開子工作用它');
  assert.equal(m.cards.find((c) => c.id === 5).project, 'shop');
  // 沒登記子專案的專案：卡上沒有子專案、也不出那排。
  assert.equal(m.cards.find((c) => c.id === 8).sub, null);
  assert.equal(subsShown(m, pick({ project: 'foreman' })), null);
  // 名單外的名字（登記改了）不算任何一個。
  const odd = subsSnap();
  odd.jobs[0].sub = { project: 'shop', name: '不在名單', picked: true, auto: null };
  assert.equal(modelOf(odd, { now, tz }).cards.find((c) => c.id === 1).sub, null);
});

test('子專案：專案名剛好是 constructor、__proto__ 也查得對，不會拿到原型上的東西', () => {
  const m = modelOf({ subprojects: [{ project: '__proto__', covers: [], names: [{ name: '甲', scopes: [], rest: 1 }] }], jobs: [job({ id: 1, project: '__proto__', sub: { project: '__proto__', name: '甲', picked: false, auto: '甲' } })] }, { now, tz });
  assert.deepEqual(subsOf(m, '__proto__').map((x) => [x.name, x.open]), [['甲', 1]]);
  assert.equal(subsOf(m, 'constructor'), undefined);
  assert.equal(subsShown(m, pick({ project: 'constructor' })), null);
});

test('子專案：資料更新後選的子專案不在名單上就拿掉；專案不在了回〔全部〕、連子專案一起清；都還在就不換', () => {
  const m = modelOf(subsSnap(), { now, tz });
  const kept = pick({ project: 'shop', subs: new Set(['shop/後台']) });
  assert.equal(tidyPick(kept, m), kept);
  assert.deepEqual([...tidyPick(pick({ project: 'shop', subs: new Set(['shop/後台', 'shop/改名了']) }), m).subs], ['shop/後台']);
  assert.deepEqual([...tidyPick(pick({ project: 'shop', subs: new Set(['foreman/後台']) }), m).subs], [], '別的專案的不算');
  const gone = tidyPick(pick({ project: '不在了', subs: new Set(['不在了/甲']) }), m);
  assert.deepEqual([gone.project, gone.subs.size], [null, 0]);
  assert.equal(tidyPick(pick({ project: 'shop', lead: 999 }), m).lead, null, '指揮線結束了、專案留著');
});

test('子專案篩選：點幾個疊加幾個；沒選是整個專案；〔全部〕、只看要你處理、只看指揮線底下不套、也不出那排', () => {
  const m = modelOf(subsSnap(), { now, tz });
  const ids = (p) => visible(m.cards, pick(p)).map((c) => c.id).sort();
  assert.deepEqual(ids({ project: 'shop', subs: new Set(['shop/後台', 'shop/定位']) }), [1]);
  assert.deepEqual(ids({ project: 'shop', subs: new Set(['shop/後台', 'shop/本體']) }), [1, 2, 5]);
  assert.deepEqual(ids({ project: 'shop', subs: new Set() }), [1, 2, 5]);
  assert.deepEqual(ids({ project: 'shop' }), [1, 2, 5]);
  assert.deepEqual(ids({ project: null, subs: new Set(['shop/定位']) }), [1, 2, 5, 8]);
  assert.equal(subsShown(m, pick({ project: 'shop' })).length, 3);
  for (const p of [{ project: null }, { project: 'shop', turn: 'new' }, { project: 'shop', lead: 6 }]) assert.equal(subsShown(m, pick(p)), null, JSON.stringify(p));
});

test('分組清單：選了一個專案時組名只寫子專案；〔全部〕、只看要你處理、只看指揮線底下時連專案寫，兩個專案都有「後台」分得開', () => {
  const snap = subsSnap();
  snap.subprojects.push({ project: 'lib', covers: [], names: [{ name: '後台', scopes: ['admin'], rest: 1 }] });
  snap.jobs.push(job({ id: 9, project: 'lib', sub: { project: 'lib', name: '後台', picked: false, auto: '後台' } }));
  const m = modelOf(snap, { now, tz });
  const titles = (p) => groupList(m, visible(m.cards, pick(p)), pick(p)).filter((g) => g.cards.length).map((g) => [g.title, g.cards.map((c) => c.id).sort()]);
  assert.deepEqual(titles({ project: 'shop' }), [['後台', [1]], ['本體', [2, 5]]]);
  assert.deepEqual(titles({ project: 'shop', subs: new Set(['shop/本體']) }), [['本體', [2, 5]]]);
  // 只看要你處理、只看指揮線底下時篩出哪幾張另有測試，這裡拿全部的卡只看組名。
  const names = (p) => groupList(m, m.cards, pick(p)).filter((g) => g.cards.length).map((g) => g.title);
  for (const p of [{ project: null }, { project: 'shop', turn: 'new' }, { project: 'shop', lead: 6 }]) {
    const got = names(p);
    assert.ok(got.includes('shop・後台') && got.includes('lib・後台') && !got.includes('後台'), JSON.stringify([p, got]));
  }
});

test('指揮線那排出哪幾條：全部、選了專案只列那個專案的、只看新的或看過的時只列那一種', () => {
  const m = model(job({ id: 9, kind: 'umbrella', ai: { running: false } }), job({ id: 8, kind: 'umbrella', project: 'vfa', state: 'needs_you', you: you('all_done') }), job({ id: 7, kind: 'umbrella', state: 'finished' }));
  const ids = (p) => leadsShown(m, pick(p)).map((l) => l.id);
  assert.deepEqual(ids({}), [8, 9]);
  assert.deepEqual(ids({ project: 'foreman' }), [9]);
  assert.deepEqual(ids({ project: 'foreman', turn: 'new' }), [8]);
  const seen = model(job({ id: 8, kind: 'umbrella', state: 'needs_you', you: you('all_done'), seen_at: now }), job({ id: 6, kind: 'umbrella', state: 'needs_you', you: you('merge') }));
  assert.deepEqual([seen.need, seen.seen], [1, 1], '指揮線那排也分新的、看過的');
  assert.deepEqual([leadsShown(seen, pick({ turn: 'new' })).map((l) => l.id), leadsShown(seen, pick({ turn: 'seen' })).map((l) => l.id)], [[6], [8]]);
});

test('頁尾扣掉已經算在卡片與指揮線上的剩下的事，不重複算', () => {
  const ending = (o) => job({ state: 'waiting', waits_for: { jobs: [], until: null, leftovers: 2 }, ...o });
  const left = new Map([[1, { n: 2, what: '甲' }], [9, { n: 3, what: '乙' }]]);
  const m = modelOf({ jobs: [ending({ id: 1 }), ending({ id: 9, kind: 'umbrella' })] }, { now, tz, left });
  assert.deepEqual([m.cards.length, m.leads.length, m.need], [1, 1, 2]);
  assert.equal(leftOnBoard(m), 5);
  assert.equal(leftOnBoard(null), 0);
});

test('搜尋比編號、標題、名稱、上面那條指揮線的名字；空白不算；指揮線自己也搜得到', () => {
  const m = model(team[0], job({ id: 10, title: '開店清單 ABC', parent: { id: 9 }, card: { name: '後台｜清單' } }));
  const [c] = m.cards;
  for (const q of ['10', '#10', 'abc', '後台｜', '後台改版 ']) assert.ok(hits(c, q), q);
  for (const q of ['', '  ', '找不到']) assert.ok(!hits(c, q), q);
  for (const q of ['9', '後台改版']) assert.ok(hits(m.leads[0], q), q);
});

// 搜尋清單：已結束的也找得到；找不到、超過上限要講；順序照面板由左到右、等待中在後、已結束新的在前。
const ended = (o) => job({ place: 'done', state: null, ...o });
test('搜尋清單：編號完全相同的第一，再來沒結束的照欄，等待中、暫停在後，已結束新結束的在前', () => {
  const m = model(
    job({ id: 1, title: '搜尋甲', card: { column: 'goal', wait: { kind: 'date', until: now + 96 * HOUR } } }),
    job({ id: 2, title: '搜尋乙', card: { column: 'make' } }),
    job({ id: 3, title: '搜尋丙', card: { column: 'result' }, state: 'needs_you', you: you('merge') }),
    job({ id: 4, title: '搜尋丁', place: 'paused', state: null, card: { column: 'answer' } }),
    ended({ id: 5, title: '搜尋戊', place_since: now - 30 * HOUR }),
    ended({ id: 6, title: '搜尋己', place: 'dropped', place_since: now - 200 * HOUR }),
    job({ id: 7, title: '搜尋庚', kind: 'umbrella' }),
    job({ id: 8, title: '別的' }),
  );
  const f = findOf(m, '搜尋');
  // 定目標欄的等待中不能排在做出來欄的執行中前面：只照欄排會排錯。
  assert.deepEqual(f.rows.map((r) => r.id), [7, 2, 3, 1, 4, 5, 6]);
  assert.deepEqual(f.rows.map((r) => r.status), ['指揮線・AI 執行中', '做出來・AI 執行中', '看結果・需要你處理', '等待中・等到某日 12/13', '暫停', '已結束・12/8 做完', '已結束・12/1 放棄']);
  assert.deepEqual([f.more, f.query, f.rows[0].mark], [0, '搜尋', [0, 2]]);
  assert.deepEqual(findOf(m, '#6').rows.map((r) => r.id), [6], '打編號把已結束的那件排第一');
  assert.deepEqual(findOf(m, '5').rows.map((r) => r.id)[0], 5, '編號完全相同的排在最前');
});

test('搜尋清單：只對到已結束的、併進別件的、指揮線結束後用上一層的名字；名稱沒對到不畫底色', () => {
  const m = model(ended({ id: 20, code: 'C709', title: '結果看得到還有幾本', place_since: now }), ended({ id: 21, place: 'dropped', place_since: now, merged_into: { id: 20, title: '甲' } }),
    ended({ id: 22, title: '丁', parent: { id: 90, title: '門市改版' } }));
  assert.deepEqual(findOf(m, 'c709').rows.map((r) => [r.code, r.status, r.mark]), [['C709', '已結束・12/9 做完', null]]);
  assert.equal(findOf(m, '#21').rows[0].status, '已結束・併進「甲」');
  assert.deepEqual(findOf(m, '門市').rows.map((r) => r.id), [22]);
  assert.deepEqual(findOf(m, '看得到').rows[0].mark, [2, 5]);
});

test('搜尋清單：找不到回空的列；空白、沒資料回 null；超過上限只列前面的、寫還有幾件', () => {
  const m = model(...Array.from({ length: FIND_MAX + 5 }, (_, i) => job({ id: 100 + i, title: `清單 ${i}` })));
  assert.deepEqual(findOf(m, '找不到的字'), { query: '找不到的字', more: 0, rows: [] });
  for (const q of ['', '   ']) assert.equal(findOf(m, q), null);
  assert.equal(findOf(null, '清單'), null);
  const f = findOf(m, ' 清單 ');
  assert.deepEqual([f.rows.length, f.more, f.query], [FIND_MAX, 5, '清單']);
  assert.deepEqual(findOf(model(), '清單'), { query: '清單', more: 0, rows: [] }, '0 件工作也寫找不到');
});

test('搜尋清單的狀態跟卡片寫的一樣：很久沒動靜的寫停了幾天；轉小寫長度會變的名稱不畫底色', () => {
  const old = { changed_at: now - 5 * 24 * HOUR, place_since: now - 5 * 24 * HOUR };
  const m = model(job({ id: 7, title: '停很久', ...old }), job({ id: 8, title: '停很久沒跑', state: 'ai_gone', ...old }), job({ id: 9, title: 'İstanbul x' }));
  assert.deepEqual(findOf(m, '停很久').rows.map((r) => r.status), ['做出來・停了 5 天，沒有進展', '做出來・AI 沒在跑，停了 5 天']);
  assert.equal(findOf(m, 'x').rows[0].mark, null);
});

test('搜尋清單不管上面選了哪個專案：別的專案的、不是需要你處理的都在', () => {
  const m = model(job({ id: 1, title: '搜尋', project: 'vfa' }), job({ id: 2, title: '搜尋', project: 'findmybook', state: 'needs_you', you: you('merge') }));
  assert.deepEqual(findOf(m, '搜尋').rows.map((r) => r.id).sort(), [1, 2]);
});

test('編好的編號印編號，還沒編到的印內部數字；兩種都找得到', () => {
  const [old, coded] = model(job({ id: 27 }), job({ id: 28, code: 'C1004' })).cards;
  assert.deepEqual([old.code, coded.code], ['#27', 'C1004']);
  for (const q of ['C1004', 'c1004', '28', '#28']) assert.ok(hits(coded, q), q);
  assert.ok(hits(old, '27'));
  assert.equal(detailOf(job({ id: 28, code: 'C1004' }), { now, tz }).code, 'C1004');
  const from = detailOf(job({ card: { came_from: { id: 9, code: 'T3', title: '丙' } } }), { now, tz }).from;
  assert.equal(from.code, 'T3');
  const waits = statusOf(job({ card: { wait: { kind: 'job', job: { id: 9, code: 'M7', title: '丙' } } } }), { tz });
  assert.equal(waits.val, 'M7');
});

test('標了優先的卡片與右側說明帶 priority；做完、放棄的一律不算', () => {
  const [on, off] = model(job({ id: 27, card: { priority: true } }), job({ id: 28, card: { priority: false } })).cards;
  assert.deepEqual([on.priority, off.priority], [true, false]);
  assert.equal(model(job({ card: {} })).cards[0].priority, false);
  assert.equal(detailOf(job({ card: { priority: true } }), { now, tz }).priority, true);
  assert.equal(detailOf(job({ place: 'dropped', card: { priority: true } }), { now, tz }).priority, false);
});

test('需要處理的排最前、等越久越前；七天以上標最重', () => {
  const need = (id, hours) => job({ id, state: 'needs_you', you: you('merge', { since: now - hours * HOUR }) });
  const m = model(job({ id: 1 }), need(5, 2), need(3, 24 * 8), need(4, 24 * 3), job({ id: 6, state: 'needs_you', you: you('merge', { since: null }) }));
  assert.deepEqual(m.cards.map((c) => c.id), [3, 4, 5, 6, 1]);
  assert.deepEqual(m.cards.map((c) => c.age && [c.age.text, c.age.level]), [['已等 8 天', 3], ['已等 3 天', 2], ['已等 2 小時', 1], null, null]);
});

test('做到好：開著、停下來、沒按過，帶到卡片上的各不一樣', () => {
  const through = (o) => model(job(o)).cards[0].through;
  assert.equal(through({ through: { at: now, stopped: null } }), 'on');
  assert.equal(through({ state: 'needs_you', you: you('merge'), through: { at: now, stopped: { why: 'criteria_changed', raw: null } } }), 'stopped');
  for (const o of [{}, { through: null }]) assert.equal(through(o), null);
  // 停在要使用者處理的卡、但〔做到好〕本身沒停；收進暫停的：照樣算開著。
  assert.equal(through({ state: 'needs_you', you: you('choose'), through: { at: now, stopped: null } }), 'on');
  assert.equal(through({ place: 'paused', state: null, through: { at: now, stopped: null } }), 'on');
});

test('已結束照結束時間新的在上；本週做完的看最後有變的時間；結論、放棄原因、併進都寫', () => {
  const m = model(
    job({ id: 1, place: 'done', state: null, place_since: now - 9 * HOUR, delivered: '做好了' }),
    job({ id: 2, state: 'finished', place_since: now - 99 * HOUR, changed_at: now }),
    job({ id: 3, place: 'dropped', state: null, place_since: now - 5 * HOUR, dropped_reason: '不需要了' }),
    job({ id: 4, place: 'dropped', state: null, place_since: null, merged_into: { id: 1, title: '甲' }, dropped_reason: '併進：甲' }),
  );
  assert.deepEqual(m.ended.map((e) => [e.id, e.out]), [[2, '沒有寫結論'], [3, '放棄：不需要了'], [1, '做好了'], [4, '併進「甲」']]);
});

const detail = (o) => detailOf(job(o), { now, tz });
const rowsOf = (d) => Object.fromEntries(d.rows.map((r) => [r.key, r.text]));
test('右側說明：沒有的整列不出現，補了資料照補的寫', () => {
  const need = { state: 'needs_you', you: you('approve_plan') };
  for (const card of [undefined, null]) {
    const d = detail({ ...need, card });
    assert.deepEqual(rowsOf(d), { todo: '計畫寫好了，等你核准' });
    assert.deepEqual([d.type, d.change, d.note, d.incomplete, d.from], [null, null, null, false, null]);
  }
  const card = { type: 'fix', name: '短名', change: '變快', origin: '起', progress: '進', stuck: '卡', todo: '做', after: '後', note: '註', incomplete: true };
  const d = detail({ ...need, card });
  assert.deepEqual(d.rows.map((r) => [r.label, r.text]), [['起因', '起'], ['目前進度', '進'], ['卡在哪裡', '卡'], ['你要做的', '做'], ['完成之後', '後']]);
  assert.deepEqual([d.name, d.change, d.type, d.note, d.incomplete], ['短名', '變快', 'fix', '註', true]);
  assert.deepEqual(rowsOf(detail({ ai: { doing: '正在改測試' } })), { progress: '正在改測試', stuck: '無', todo: '目前不需要處理' });
  assert.deepEqual(rowsOf(detail({ state: 'not_started' })), { stuck: '等你通知・按開始', todo: '按開始，AI 才會動手' });
  assert.equal(rowsOf(detail({ state: 'waiting', waits_for: { jobs: [{ id: 2, title: '乙' }] } })).stuck, '等「乙」做完。');
  assert.equal(rowsOf(detail({ state: 'ai_gone' })).stuck, 'AI 沒在跑');
  assert.equal(rowsOf(detail({ place: 'paused', state: null })).stuck, '暫停');
  const over = detail({ state: 'finished', delivered: '做好了' });
  assert.deepEqual(rowsOf(over), { out: '做好了' });
});

test('最上面的提醒：每則全文不截字，按鈕沒開、連不上也寫，換新版與拿不到資料不放這裡', () => {
  const base = { at: now, buttons_open: false, buttons_off_raw: '沒開', upgrade_raw: null, health: [], jobs: [] };
  const alerts = (o, v = {}) => alertsOf({ transport: 'up', now, snapshot: { ...base, ...o }, ...v }, tz);
  assert.deepEqual(alerts({ buttons_open: true, buttons_off_raw: null }), []);
  const long = '備份沒做成，'.repeat(34); // 200 字以上
  const late = { raw: '避免再犯有 6 筆等你決定，最久的放了 9 天', since: now - 9 * 24 * HOUR, link: 'prevent.html' };
  const got = alerts({ buttons_open: true, buttons_off_raw: null, health: [{ raw: long, since: now }, late] }, { versionChanged: true });
  assert.deepEqual(got.map((l) => l.kind), ['health', 'health']);
  assert.ok(got[0].text.startsWith(long), '原文整段都要在，不截字');
  assert.deepEqual([got[1].text, got[1].link], [late.raw, 'prevent.html']);
  assert.match(alerts({})[0].bold, /按鈕/);
  assert.match(alerts({}, { transport: 'down' })[0].bold, /^連不上，資料停在/);
  assert.deepEqual(alertsOf({ transport: 'down', now, snapshot: null, error: { kind: 'unreachable' } }, tz), []);
  assert.equal(noticeCount({ revisions: [{ id: 1 }], reports: [{ id: 1, job: null, seen: false }, { id: 2, job: null, seen: true }] }), 2);
  assert.equal(noticeCount(null), 0);
});

test('頁尾額度：5 小時在 7 天前、80% 以上才寫重算、停了寫停到幾點、一小時沒更新才寫多久前讀到', () => {
  const at = now + 2 * HOUR;
  const acct = (o = {}) => ({ account: 'me@example.com', stopped: null, usage: [{ span: 'seven_day', used: 67, resets_at: at }, { span: 'five_hour', used: 79, resets_at: at }], read_at: now, ...o });
  const [a] = quotaOf([acct()], now, tz);
  assert.deepEqual(a, { name: 'me@example.com', spans: [{ label: '5 小時', used: 79, reset: null }, { label: '7 天', used: 67, reset: null }], stop: null, stale: null });
  const [b] = quotaOf([acct({ usage: [{ span: 'five_hour', used: 80, resets_at: at }, { span: 'other', used: 1, resets_at: null }] })], now, tz);
  assert.deepEqual(b.spans.map((u) => [u.label, u.reset]), [['5 小時', '12:00 重算'], ['other', null]]);
  assert.equal(quotaOf([acct({ stopped: { since: now, until: at, raw: 'x' } })], now, tz)[0].stop, '停到 12:00');
  assert.equal(quotaOf([acct({ stopped: { since: now, until: null, raw: 'x' } })], now, tz)[0].stop, '停著，等你看');
  assert.equal(quotaOf([acct({ read_at: now - 59 * 60_000 })], now, tz)[0].stale, null);
  assert.equal(quotaOf([acct({ read_at: now - 2 * HOUR })], now, tz)[0].stale, '2 小時前讀到');
  assert.deepEqual(quotaOf([acct({ account: 3 }), null], now, tz), []);
  assert.deepEqual(quotaOf(undefined, now, tz), []);
});

test('記住上次的樣子：讀不懂、不合、瀏覽器不准存都照預設；跟上次一樣不重寫', () => {
  const box = (text) => ({ data: new Map(text === undefined ? [] : [['k', text]]), getItem(k) { return this.data.get(k) ?? null; }, setItem(k, v) { this.data.set(k, v); } });
  const good = { layout: '3', pick: { project: 'findmybook', turn: 'new', lead: 7, subs: new Set(['findmybook/後台']) } };
  // 選了的子專案存成陣列，讀回來是 Set；不是字的丟掉。
  const stored = { ...good, pick: { ...good.pick, subs: ['findmybook/後台'] } };
  const odd = { ...good, pick: { ...good.pick, subs: ['findmybook/後台', 3, null] } };
  // [存著的字（undefined 是沒存）, 該讀回的]
  for (const [raw, want] of [
    [JSON.stringify(stored), good],
    [JSON.stringify(odd), good],
    [JSON.stringify({ ...stored, pick: { ...stored.pick, subs: '後台' } }), { ...good, pick: { ...good.pick, subs: new Set() } }],
    [undefined, viewDefault()],
    ['{壞的', viewDefault()],
    [JSON.stringify({ layout: '9', pick: { project: 3, turn: 'x', lead: '7' } }), viewDefault()],
    [JSON.stringify({ layout: '2', pick: null }), { ...viewDefault(), layout: '2' }],
  ]) assert.deepEqual(savedView(box(raw), 'k'), want, String(raw));
  const locked = { getItem() { throw new Error('SecurityError'); }, setItem() { throw new Error('QuotaExceeded'); } };
  assert.deepEqual(savedView(locked, 'k'), viewDefault());
  assert.deepEqual(savedView(null, 'k'), viewDefault());
  assert.equal(keepView(locked, { ...good, query: '甲' }, null, 'k'), null);
  const b = box();
  let writes = 0;
  const set = b.setItem.bind(b);
  b.setItem = (k, v) => { writes += 1; set(k, v); };
  const text = keepView(b, { ...good, query: '甲', folds: new Set(['x']) }, null, 'k');
  assert.deepEqual(JSON.parse(b.getItem('k')), stored, '搜尋字、收合不記');
  assert.equal(keepView(b, good, text, 'k'), text);
  assert.equal(writes, 1);
});

// 停在收尾、還有事要使用者決定的：算在來源那張卡上，頁尾不再算一次。
const wrapped = (items, ...jobs) => {
  const s = { jobs, wrap_up: { blocks: [{ id: 1, name: '塊', items: items.map((x, i) => ({ id: i + 1, live: true, you: true, job: null, ...x })) }], dropped: [], done: [] } };
  return leftOf(wrapOf(s));
};
const ending = (o = {}) => job({ state: 'waiting', waits_for: { jobs: [], until: null, leftovers: 2 }, ...o });
test('剩下的事有要你決定的，來源那件算需要你處理；全是 AI 會做的照舊等著', () => {
  const see = (left, j = ending()) => { const s = statusOf(j, { tz, left: left.get(j.id) }); return [...said(s), s.todo, s.left ?? 0]; };
  const one = { from: { id: 1 }, what: '示意圖要不要換' };
  assert.deepEqual(see(wrapped([one], ending())), ['need', '需要你處理・剩 1 件事要你決定', '決定：示意圖要不要換', 1]);
  assert.deepEqual(see(wrapped([one, { ...one, what: '乙' }], ending())), ['need', '需要你處理・剩 2 件事要你決定', '決定剩下的 2 件事', 2]);
  const waiting = ['wait', '等你通知・剩 2 件事沒處理', '處理剩下的 2 件事', 0];
  assert.deepEqual(see(wrapped([{ ...one, you: false }], ending())), waiting);
  // 變成的那件工作自己有卡；放棄了的又回到使用者手上。
  const became = (o) => wrapped([{ ...one, job: { id: 2 } }], ending(), job({ id: 2, ...o }));
  assert.deepEqual(see(became({ state: 'needs_you', you: you('merge') })), waiting);
  assert.equal(see(became({ place: 'dropped', state: null }))[3], 1);
  // 暫停的不算在卡上，頁尾才不會少算。
  assert.deepEqual(see(wrapped([one], ending()), ending({ place: 'paused' })).filter((_, i) => i !== 2), ['paused', '暫停', 0]);
  const m = modelOf({ jobs: [ending()] }, { now, tz, left: wrapped([one], ending()) });
  assert.deepEqual([m.need, m.cards[0].left, m.cards[0].age], [1, 1, null]);
  const d = detailOf(ending(), { now, tz, left: wrapped([one], ending()).get(1) });
  assert.deepEqual([d.status.kind, d.left, d.rows.at(-1).text], ['need', 1, '決定：示意圖要不要換']);
});

test('停在收尾、談定的事還差交代或還在談：需要你處理，寫差幾件、第一條、要貼哪一句；只剩還在談的才寫硬要結束那行', () => {
  const settled = (o, more = {}) => job({ state: 'waiting', code: 'C1090', version: 21, ai: { running: false, step: { kind: 'wrap_up', action: null, since: null } }, waits_for: { jobs: [], until: null, leftovers: null, settled: { left: 0, talking: 0, first: '庫存只顯示有或沒有', ...o } }, ...more });
  const see = (j) => { const s = statusOf(j, { tz }); return [...said(s), s.todo]; };
  const paste = '在編輯器貼「接手 C1090」';
  const hard = '；硬要結束，在終端機下 foreman job approve C1090 --seen 21';
  assert.deepEqual(see(settled({ left: 1 })), ['need', '需要你處理・1 件談定的事還沒交代（庫存只顯示有或沒有）', paste]);
  assert.deepEqual(see(settled({ left: 3, talking: 2 })), ['need', '需要你處理・3 件談定的事還沒交代（庫存只顯示有或沒有…）', paste], '兩種都有時寫沒交代那句、不寫硬結束');
  assert.deepEqual(see(settled({ talking: 1 })), ['need', '需要你處理・還有 1 件還在談（庫存只顯示有或沒有）', paste + hard]);
  assert.deepEqual(see(settled({ talking: 2 })), ['need', '需要你處理・還有 2 件還在談（庫存只顯示有或沒有…）', paste + hard]);
  // 還沒編到編號的用內部數字，兩處一樣。
  for (const code of [null, '', '  ']) {
    assert.equal(statusOf(settled({ talking: 1 }, { id: 7, code }), { tz }).todo, '在編輯器貼「接手 7」；硬要結束，在終端機下 foreman job approve 7 --seen 21', JSON.stringify(code));
  }
  // 卡片、件數、右側說明都照這一句。
  const m = modelOf({ jobs: [settled({ left: 1 })] }, { now, tz });
  assert.deepEqual([m.need, m.cards[0].kind, m.cards[0].ask, m.cards[0].val], [1, 'need', 'settled', '1 件談定的事還沒交代（庫存只顯示有或沒有）']);
  assert.equal(detailOf(settled({ left: 1 }), { now, tz }).rows.at(-1).text, paste);
});

test('收尾那份假資料：603 號卡 3 件，來源已經結束的 3 件不出卡、留給收尾', () => {
  const s = fixtures.find(([f]) => f === 'wrap-up.json')[1].snapshot;
  const wrap = wrapOf(s);
  const m = modelOf(s, { now, tz, left: leftOf(wrap) });
  assert.deepEqual(m.cards.filter((c) => c.left).map((c) => [c.id, c.kind, c.left]), [[603, 'need', 3]]);
  assert.equal(m.cards.find((c) => c.id === 601).kind, 'wait');
  assert.equal(wrap.count - wrap.jobs.size - 3, 3);
  // 〔收尾〕：3 件做完的結果，加上卡上沒算到的 3 件剩事；頁尾不再算剩事。
  assert.equal(wrapCountOf(wrap, leftOnBoard(m)), 6);
  assert.equal(noticeCount(s), 0);
});

test('〔收尾〕的數字：變成工作還在走的、跟前一件一起修的不算，放棄了的那件算；扣掉卡上算過的；沒有就是 0', () => {
  const w = (items, done = []) => ({ blocks: [{ items }], done });
  const job = (place) => ({ id: 1, place });
  assert.equal(noCard({ job: null, same: null }), true);
  assert.equal(noCard({ job: job('dropped'), same: null }), true);
  assert.equal(noCard({ job: job('this_week'), same: null }), false);
  assert.equal(noCard({ job: null, same: { id: 1 } }), false);
  const items = [{ job: null }, { job: job('dropped') }, { job: job('this_week') }, { job: null, same: {} }];
  assert.equal(wrapCountOf(w(items)), 2);
  assert.equal(wrapCountOf(w(items), 1), 1, '來源卡上算過的扣掉');
  assert.equal(wrapCountOf(w(items, [{ id: 7 }]), 5), 1, '扣過頭也不會把結果扣掉');
  assert.equal(wrapCountOf(w([])), 0);
  assert.equal(wrapCountOf(null), 0);
});

test('同站連結只收新面板、避免再犯與原本的首頁', () => {
  for (const v of ['./', './?job=412', './index.html', './index.html?job=412&f=normal', './prevent.html', './prevent.html?f=prevent']) assert.ok(okHere(v), v);
  for (const v of ['//evil.com', '../', './work.html', './index.html/x', './index.htmlx', './prevent.htmlx', './prevent/', './?a=<b>', '/api/home', 'javascript:alert(1)', './\n', null]) assert.ok(!okHere(v), String(v));
});

test('設了等待的先看等待，不寫成暫停；條件到了還沒開始寫被什麼擋著', () => {
  const w = (o) => ({ place: 'paused', state: 'waiting', card: { wait: { kind: 'outside', what: 'DevOps', until: null, job: null, held_by: null, ...o } } });
  const day = now + 48 * HOUR;
  const rows = [
    [w({}), '等待外部・DevOps'], [w({ kind: 'notice', what: '主管看過' }), '等你通知・主管看過'], [w({ kind: 'date', until: day }), '等到某日・12/11'], [w({ kind: 'job', job: { id: 12, title: '乙' } }), '等另一件・#12'],
    [w({ held_by: 'pace' }), '條件到了・等每天額度'], [w({ held_by: 'pace_turn' }), '條件到了・排隊中'], [w({ held_by: 'pace_unknown' }), '條件到了・讀不到用量'], [w({ held_by: 'switch' }), '條件到了・等你按開始'],
  ];
  for (const [o, text] of rows) assert.deepEqual(said(st(o)), ['wait', text]);
  // 停著等你答題時設的等待，去處與狀態都不動：一樣算等待中，不能還留在需要你處理。
  assert.equal(st({ ...w({}), place: 'this_week', state: 'needs_you', you: you('choose') }).kind, 'wait');
  assert.equal(detailOf(job({ card: { came_from: { id: 9, title: '丙' } } }), { now, tz }).from.id, 9);
});

// 面板上對使用者一律叫「指揮線」：程式裡的統籌工作不能漏在畫面的字裡。子專案是真正的子專案（同一個專案底下的分類），會上畫面。註解不算。
test('面板的字不再把指揮線叫成統籌工作', async () => {
  const js = new URL('../js/', import.meta.url);
  const files = (await readdir(js)).filter((f) => /^work.*\.js$/.test(f) || f === 'text.js');
  assert.ok(files.length > 5);
  for (const f of files) {
    const code = (await readFile(new URL(f, js), 'utf8')).replace(/\/\*[\s\S]*?\*\//g, '').split('\n').map((l) => l.replace(/(^|\s)\/\/.*$/, ''));
    code.forEach((l, i) => assert.ok(!/統籌/.test(l), `${f} 第 ${i + 1} 行：${l.trim()}`));
  }
});

test('只看指揮線底下時，底下的工作再拆出來的也在；資料繞成圈不會卡住', () => {
  const m = model(...team, job({ id: 20, parent: { id: 10 } }), job({ id: 21, parent: { id: 20 } }), job({ id: 30, parent: { id: 31 } }), job({ id: 31, parent: { id: 30 } }));
  assert.deepEqual(visible(m.cards, pick({ lead: 9 })).map((c) => c.id), [10, 20, 21]);
  assert.deepEqual(m.cards.filter((c) => [30, 31].includes(c.id)).map((c) => c.lead), [null, null]);
});

// 新的、看過還沒回：比的是「從什麼時候開始等你」，不是 changed_at（改標題也會動）。
const asked = (o = {}) => job({ state: 'needs_you', you: you('merge'), ...o });
test('新的還是看過：沒看過、看過、看過又停、按過全部看過、點開時留著的', () => {
  const turn = (o, opts = {}) => { const j = asked(o); return turnOf(j, statusOf(j, { tz }), j.you.since, opts); };
  assert.equal(turn({}), 'new', '兩個都沒有');
  assert.equal(turn({ seen_at: now - 2 * HOUR }), 'new', '上次看是停下來之前');
  assert.equal(turn({ seen_at: now - HOUR / 2 }), 'seen', '停下來之後看過');
  assert.equal(turn({ seen_at: now - HOUR / 2, you: you('merge', { since: now - HOUR / 4 }) }), 'new', '看過之後又停下來一次');
  assert.equal(turn({}, { all: now }), 'seen', '按過全部看過');
  assert.equal(turn({ seen_at: now - 2 * HOUR }, { all: now }), 'seen', '兩個取較晚那個');
  assert.equal(turn({ seen_at: now }, { fresh: new Set([1]) }), 'new', '點開時留著的照舊是新的');
  assert.equal(turn({ changed_at: now + HOUR, seen_at: now - HOUR / 2 }), 'seen', '改標題讓 changed_at 變了也不跳回新的');
  // 走卡片實際用的那條路（judge、modelOf），從什麼時候開始等要拿 you.since，不是 changed_at。
  const renamed = asked({ changed_at: now, seen_at: now - HOUR / 2 });
  assert.equal(judge(renamed, { now, tz }).turn, 'seen', 'judge：改標題不跳回新的');
  assert.equal(model(renamed).cards[0].turn, 'seen', 'modelOf：改標題不跳回新的');
  assert.equal(turnOf(job(), statusOf(job(), { tz }), null, {}), null, '不是需要你處理的');
  assert.equal(unseen(job({ seen_at: now }), null, {}), false, '讀不出從什麼時候等的，有看過就算看過');
});

test('卡片、件數、排序照新舊分：新的在前、看過的其次，兩個件數各算各的', () => {
  const m = model(job({ id: 1 }), asked({ id: 2, seen_at: now }), asked({ id: 3 }), asked({ id: 4, you: you('merge', { since: now - 9 * HOUR }), seen_at: now }));
  assert.deepEqual(m.cards.map((c) => [c.id, c.turn]), [[3, 'new'], [4, 'seen'], [2, 'seen'], [1, null]]);
  assert.deepEqual([m.need, m.seen], [1, 2]);
  assert.deepEqual(visible(m.cards, pick({ turn: 'seen' })).map((c) => c.id), [4, 2]);
  // 點開時留著的：位置、件數一起不動。
  const held = modelOf({ jobs: [asked({ id: 2, seen_at: now }), asked({ id: 3 })] }, { now, tz, fresh: new Set([2]) });
  assert.deepEqual([held.need, held.seen, held.cards.map((c) => c.turn)], [2, 0, ['new', 'new']]);
  assert.equal(detailOf(asked({ seen_at: now }), { now, tz }).turn, 'seen');
  assert.equal(detailOf(asked({ seen_at: now }), { now, tz, fresh: new Set([1]) }).turn, 'new');
});

// 剩下的事要你決定的卡只有帶了那件的那筆才算需要你處理：點開時少傳就會算成等待中、照樣跳走。
test('judge：剩下的事要你決定的卡，帶了那筆才是新的，跟卡片上算的一樣', () => {
  const j = ending();
  const left = wrapped([{ from: { id: 1 }, what: '示意圖要不要換' }], j);
  assert.equal(judge(j, { now, tz, left: left.get(1) }).turn, 'new');
  assert.equal(modelOf({ jobs: [j] }, { now, tz, left }).cards[0].turn, judge(j, { now, tz, left: left.get(1) }).turn);
  assert.equal(judge(j, { now, tz }).st.kind, 'wait');
  assert.equal(judge(j, { now, tz }).turn, null);
});

const born = now - 2 * HOUR;
const fresh = (o = {}) => job({ moved_from: null, created_at: born, place_since: born, ...o });
test('開好沒人動過的：沒看過算新的，看過回等待中；動過的、搬來的、缺欄位的照舊等待中', () => {
  const kinds = [[{ place: 'undecided', state: null }, 'decide', '需要你處理・要不要做'], [{ state: 'not_started' }, 'start', '需要你處理・按開始']];
  for (const [o, ask, text] of kinds) {
    const s = st({ ...fresh(), ...o });
    assert.deepEqual([...said(s), s.ask], ['need', text, ask], ask);
    const m = model(fresh(o));
    assert.deepEqual([m.cards[0].turn, m.cards[0].age?.text, m.need], ['new', '已等 2 小時', 1], ask);
    assert.equal(st({ ...fresh(), ...o, seen_at: born + 1 }).kind, 'wait', `${ask} 看過`);
    assert.equal(statusOf(fresh(o), { tz, all: now }).kind, 'wait', `${ask} 按過全部看過`);
    assert.equal(statusOf(fresh({ ...o, seen_at: now }), { tz, fresh: new Set([1]) }).kind, 'need', `${ask} 點開時留著的`);
    for (const more of [{ place_since: born + 1 }, { moved_from: 'C12' }, { moved_from: undefined }, { created_at: null }, { place_since: undefined }]) {
      assert.equal(st({ ...fresh(), ...o, ...more }).kind, 'wait', `${ask} ${JSON.stringify(more)}`);
    }
  }
  assert.equal(st({ ...fresh(), state: 'not_started', approved_waiting_start: true }).kind, 'wait', '核准過等你按開始寫程式的照舊');
  // 沒人動過的看過就回等待中，不會變成看過還沒回。
  assert.equal(model(fresh({ state: 'not_started', seen_at: now })).seen, 0);
});

test('按一下就好只有合併、按開始、全部結束三種；其他每一種都要花時間想', () => {
  assert.deepEqual(QUICK, ['merge', 'confirm_start', 'all_done', 'start']);
  for (const kind of Object.keys(KIND_LABEL)) assert.equal(effort(kind), ['merge', 'confirm_start', 'all_done'].includes(kind) ? '按一下就好' : '要花時間想', kind);
  for (const kind of ['decide', 'left', null, 'toString', 'brand_new_gate']) assert.equal(effort(kind), '要花時間想', String(kind));
  assert.equal(model(asked({ seen_at: now })).cards[0].ask, 'merge');
});

test('AI 在跑的多久沒動靜：剛剛、幾分鐘、幾小時，滿一天寫停了幾天', () => {
  const MIN = 60_000;
  const step = { kind: 'ai', action: null, since: null };
  const at = (gap, o = {}) => statusOf(job({ changed_at: now - 99 * 24 * HOUR, ai: { running: true, last_output_at: now - gap, run_started_at: null, doing: null, blocked: null, step }, ...o }), { tz, now });
  const show = (s) => [s.moved ?? null, s.halt ?? null, s.spin ?? false];
  assert.deepEqual(show(at(59_000)), ['剛剛還有動靜', null, true]);
  assert.deepEqual(show(at(MIN)), ['1 分鐘前還有動靜', null, true]);
  assert.deepEqual(show(at(59 * MIN)), ['59 分鐘前還有動靜', null, true]);
  assert.deepEqual(show(at(60 * MIN)), ['1 小時前還有動靜', null, true]);
  assert.deepEqual(show(at(24 * HOUR - MIN)), ['23 小時前還有動靜', null, true]);
  assert.deepEqual(show(at(24 * HOUR)), [null, 1, false]);
  assert.deepEqual(show(at(50 * HOUR)), [null, 2, false]);
  // 這輪開始、工作狀態變的時間也算：程式自己等外面的結果時沒有 AI 輸出。
  assert.deepEqual(show(at(50 * HOUR, { changed_at: now - 5 * MIN })), ['5 分鐘前還有動靜', null, true]);
  assert.deepEqual(show(at(50 * HOUR, { ai: { running: true, last_output_at: null, run_started_at: now - 2 * HOUR, blocked: null, step } })), ['2 小時前還有動靜', null, true]);
  // 沒在跑的原因留著，後面才接停了幾天。
  const quota = at(72 * HOUR, { ai: { running: null, last_output_at: now - 72 * HOUR, blocked: { why: 'quota' } } });
  assert.deepEqual([quota.say, quota.off, quota.halt], [BLOCKED_LABEL.quota, true, 3]);
  assert.equal(rowsOf(detailOf(job({ changed_at: now - 72 * HOUR, ai: { running: null, last_output_at: null, blocked: { why: 'quota' } } }), { now, tz })).stuck, `${BLOCKED_LABEL.quota}，停了 3 天`);
  assert.equal(rowsOf(detailOf(job({ changed_at: now - 72 * HOUR }), { now, tz })).stuck, '停了 3 天，沒有進展');
  // 重試中寫哪一步一直回錯，不算停了；等底下的工作做完的指揮線、沒給現在時間的，都不寫。
  const retry = at(72 * HOUR, { ai: { running: true, last_output_at: now - 72 * HOUR, blocked: null, retry: { action: 'merge', attempt: 3 }, step: { kind: 'program', action: 'merge', since: null } } });
  assert.deepEqual([...show(retry), retry.say], [null, null, false, '合併・一直回錯']);
  assert.deepEqual(show(at(72 * HOUR, { kind: 'umbrella', children: { total: 3, done: 1, cancelled: 0 } })), [null, null, true]);
  assert.deepEqual(show(statusOf(job({ changed_at: now - 72 * HOUR }), { tz })), [null, null, true]);
  assert.deepEqual(show(statusOf(job({ changed_at: null, ai: { running: true, step } }), { tz, now })), [null, null, true]);
  // 卡片只放字與天數。
  const c = modelOf({ jobs: [job({ changed_at: now - 3 * MIN })] }, { now, tz }).cards[0];
  assert.deepEqual([c.moved, c.halt], ['3 分鐘前還有動靜', null]);
});

// 認得的等法列完、剩下的停 10 分鐘就標看不出在等什麼（格式說明「`ai`」的 `step`）。
test('控制程式在做的步驟寫步驟名；重試中寫哪步一直回錯；等底下的寫等底下；其他停滿 10 分鐘算看不出在等什麼', () => {
  const MIN = 60_000;
  const prog = (action, o = {}) => ({ running: true, doing: null, blocked: null, retry: null, step: { kind: 'program', action, since: null }, ...o });
  const at = (o, more = {}) => statusOf(job(o), { tz, now, ...more });
  assert.deepEqual([...said(at({ ai: prog('wait_ci') })), at({ ai: prog('wait_ci') }).spin], ['run', '等 GitHub 跑自動檢查', true]);
  assert.deepEqual(said(at({ ai: prog('brand_new') })), ['run', '控制程式在做：brand_new'], '面板還沒取名的動作');
  assert.equal(at({ ai: prog('wait_ci'), changed_at: now - 80 * MIN }).moved, undefined, '控制程式的步驟不寫多久前還有動靜');
  // 控制程式那格還沒跑起來（running 不是 true）不算在做，照停多久判。
  for (const running of [false, null]) assert.deepEqual(said(at({ ai: prog('wait_ci', { running }), changed_at: now - 11 * MIN })), ['need', '需要你處理・看不出在等什麼'], String(running));
  const retry = at({ ai: prog('push_branch', { retry: { action: 'push_branch', attempt: 3, next_at: now + MIN } }) });
  assert.deepEqual([...said(retry), retry.off, retry.todo], ['run', '推分支到 GitHub・一直回錯', true, '目前不需要處理']);
  assert.deepEqual(said(at({ ai: prog('merge', { retry: { action: 'merge', attempt: 'x' } }) })), ['run', '合併中'], '重試的形狀不對當沒在重試');
  assert.deepEqual(said(at({ ai: { running: false, blocked: null, step: { kind: 'children', action: null, since: null } }, changed_at: now - 99 * HOUR })), ['run', '等底下的工作做完']);

  const stuck = (o, gap) => at({ changed_at: now - gap, ...o });
  const rows = [
    [{ state: 'waiting' }, 9 * MIN, '馬上接著走'],
    [{ state: 'waiting' }, 11 * MIN, '看不出在等什麼'],
    [{ state: 'waiting', ai: { running: false, step: { kind: 'wrap_up', action: null, since: null } } }, 99 * HOUR, '收尾還有事沒談定'],
    [{ state: 'waiting', ai: { running: false, step: { kind: 'start', action: null, since: now - 5 * MIN } } }, 30 * MIN, '馬上接著走'],
    [{ state: 'waiting', ai: { running: false, step: { kind: 'start', action: null, since: now - 11 * MIN } } }, 30 * MIN, '看不出在等什麼'],
    [{ ai: { running: null, blocked: null, step: { kind: 'ai', action: null, since: null } } }, 11 * MIN, '看不出在等什麼'],
    [{ ai: { running: true, blocked: null, step: null } }, 11 * MIN, '看不出在等什麼'],
    [{ state: 'constructor' }, 11 * MIN, '看不出在等什麼'],
    [{ state: 'needs_you', you: null }, 11 * MIN, '看不出在等什麼'],
  ];
  for (const [o, gap, want] of rows) {
    const s = stuck(o, gap);
    assert.equal(s.val ?? s.say, want, `${JSON.stringify(o)} ${gap / MIN} 分鐘`);
  }
  const odd = stuck({ state: 'waiting' }, 25 * MIN);
  assert.deepEqual([odd.kind, odd.odd, odd.since, odd.todo, odd.ask], ['need', true, now - 25 * MIN, '按〔到編輯器處理〕，把這件交給編輯器裡的 AI 查', 'odd']);
  assert.equal(at({ state: 'waiting', changed_at: null }).val, '看不出在等什麼', '沒有時間可比的也算');
  assert.match(rowsOf(detailOf(job({ state: 'waiting', changed_at: null }), { now, tz })).stuck, /^已經不知道多久沒往下走。/);
  const wrap = at({ state: 'waiting', ai: { running: false, step: { kind: 'wrap_up', action: null, since: null } }, changed_at: now - 99 * HOUR });
  assert.deepEqual([wrap.kind, wrap.todo], ['wait', '到〔收尾〕把還沒談定的事交代完']);
  // 控制程式整個停住時不標，寫等它恢復。
  assert.deepEqual(said(statusOf(job({ state: 'waiting', changed_at: now - 25 * MIN }), { tz, now, stalled: true })), ['run', '等控制程式恢復']);
});

test('看不出在等什麼算進需要你處理、從停住那刻算已等多久；點開看過退到看過還沒回，計時不歸零', () => {
  const MIN = 60_000;
  const gone = job({ id: 5, state: 'waiting', changed_at: now - 25 * MIN });
  const m = model(gone);
  assert.deepEqual([m.need, m.cards[0].turn, m.cards[0].since, m.cards[0].age?.text], [1, 'new', now - 25 * MIN, '已等 25 分鐘']);
  const seen = model({ ...gone, seen_at: now - MIN });
  assert.deepEqual([seen.need, seen.seen, seen.cards[0].since], [0, 1, now - 25 * MIN]);
  assert.equal(model(job({ id: 5, state: 'waiting', changed_at: now - 9 * MIN })).need, 0);
});

test('右側說明：看不出在等什麼寫為什麼算異常、你要做的；控制程式的步驟寫開始多久；重試中照原本首頁那句', () => {
  const MIN = 60_000;
  const odd = rowsOf(detailOf(job({ state: 'waiting', changed_at: now - 25 * MIN, card: { stuck: 'AI 寫的舊句子', todo: 'AI 寫的舊待辦' } }), { now, tz }));
  assert.equal(odd.stuck, '已經 25 分鐘沒往下走。不是在等你、等額度、等電腦、等 GitHub，也不是在等別件工作，照理說幾秒內就會接著走，可能是控制程式漏接了這件。');
  assert.equal(odd.todo, '按〔到編輯器處理〕，把這件交給編輯器裡的 AI 查');
  const started = now - 12 * MIN;
  const hm = new Intl.DateTimeFormat('en-GB', { timeZone: tz, hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(started);
  const prog = rowsOf(detailOf(job({ ai: { running: true, blocked: null, run_started_at: started, step: { kind: 'program', action: 'wait_ci', since: null } }, card: { stuck: '無' } }), { now, tz }));
  assert.equal(prog.stuck, `等 GitHub 跑自動檢查，${hm} 開始，已經 12 分鐘`);
  const retry = rowsOf(detailOf(job({ ai: { running: true, blocked: null, retry: { action: 'push_branch', attempt: 3, next_at: now + 5 * MIN, after_you: null }, step: { kind: 'program', action: 'push_branch', since: null } } }), { now, tz }));
  assert.match(retry.stuck, /^推分支到 GitHub 時一直回錯：已經試了 3 次，.* 再試一次。$/);
});

test('截止日照台北日期算：剩 3 天以內、今天、過了才算快到期；不存在的日期與格式不對的不畫', () => {
  const of = (due) => dueOf(due, now, tz); // now 是台北 2026-12-09 10:00
  assert.deepEqual(['2026-12-13', '2026-12-12', '2026-12-10', '2026-12-09', '2026-12-07'].map((d) => [of(d).days, of(d).soon, of(d).text]), [
    [4, false, '剩 4 天（12/13）'], [3, true, '剩 3 天（12/12）'], [1, true, '剩 1 天（12/10）'], [0, true, '今天到期（12/9）'], [-2, true, '過了 2 天（12/7）'],
  ]);
  // 台北晚上 11:59 與過了午夜 00:01（UTC 還是同一天）差一天。
  const at = (h, m) => dueOf('2026-12-12', Date.UTC(2026, 11, 9, h, m), tz).days;
  assert.deepEqual([at(15, 59), at(16, 1)], [3, 2]);
  for (const bad of ['2026-02-30', '2026-12-00', '2026-12-32', '2026-13-01', '2026-00-10', '2026/12/10', '', null, undefined, 20261210]) assert.equal(of(bad), null, String(bad));
});

test('同一組裡截止日近的在前、過了的最前、沒寫的在後；組與組的先後不變', () => {
  const need = (id, due, o = {}) => job({ id, state: 'needs_you', you: you('merge', { since: now - id * HOUR }), card: { due }, ...o });
  const seen = (id, due) => need(id, due, { seen_at: now });
  const other = (id, due) => job({ id, card: { due } });
  const m = model(
    other(1, null), other(2, '2026-12-30'), other(3, '2026-12-10'),
    seen(4, null), seen(5, '2026-12-20'), seen(6, '2026-12-01'),
    need(7, null), need(8, '2026-12-11'), need(9, null),
  );
  assert.deepEqual(m.cards.map((c) => [c.turn, c.id]), [
    ['new', 8], ['new', 9], ['new', 7],
    ['seen', 6], ['seen', 5], ['seen', 4],
    [null, 3], [null, 2], [null, 1],
  ]);
});

test('後面幾件在等它：不是正整數的當 0；說明的截止日列三種寫法，兩樣都沒有、結束的工作不寫', () => {
  assert.deepEqual([2, 0, -1, 1.5, '2', null, undefined].map((behind) => model(job({ card: { behind } })).cards[0].behind), [2, 0, 0, 0, 0, 0, 0]);
  const row = (card, o = {}) => rowsOf(detail({ card, ...o })).due;
  assert.equal(row({ due: '2026-12-17', behind: 2 }), '剩 8 天（12/17）・後面 2 件在等它');
  assert.equal(row({ due: '2026-12-17', behind: 0 }), '剩 8 天（12/17）');
  assert.equal(row({ due: null, behind: 1 }), '沒填・後面 1 件在等它');
  assert.equal(row({ due: null, behind: 0 }), undefined);
  assert.equal(row({ due: '2026-12-17', behind: 2 }, { place: 'done', state: null }), undefined);
});
