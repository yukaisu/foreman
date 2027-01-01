// scripts/batch-red.mjs（大檢查自動跑的那輪紅了之後：看下一輪或重跑，還紅才開修正工作）。
// 最要防的四種：不穩的紅也開工作（沒先看下一輪或重跑）；同一筆開兩件；手動叫的紅了也去重跑、開工作；重跑一直沒開始時紅的事不見了。
//
// 做法：fixRed 直接叫，GitHub 與開工作換成假的 io，時間直接給；開工作那兩條路（batch-fix、foreman）起假的指令。
// 保護不到：GitHub 真的回的格式、gh run rerun --failed 真的只重跑紅的那幾台再標結果（在分支上重跑一台驗過，見 full.yml）、
// 這台真的 batch-fix 開不開得了線（裝的時候在看板副本試），定時那支有沒有接上它（batch-local.test.mjs）。
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const top = mkdtempSync(join(tmpdir(), 'foreman-batch-red-'));
after(() => rmSync(top, { recursive: true, force: true }));
// 開工作時會寫說明檔到 batch.mjs 的 HOME：先換掉資料夾再載入，不碰真的那份。
process.env.XDG_DATA_HOME = join(top, 'share');
let red;
before(async () => { red = await import('../../scripts/batch-red.mjs'); });

const MIN = 60_000;
const T0 = Date.parse('2027-01-05T00:00:00Z');
const URL = (id) => `https://github.com/o/r/actions/runs/${id}`;
// minutes 是結果標上去的時間（從 T0 起算）；run 是 GitHub 那一輪的編號，沒給是這台跑的。
const commit = (name, state, minutes = 0, run = 1, description = '紅：rust (2)：測試（foreman/guard）') => ({
  oid: name.repeat(40), messageHeadline: `第 ${name} 張`,
  status: state ? { context: { state, description, targetUrl: run ? URL(run) : null, createdAt: new Date(T0 + minutes * MIN).toISOString() } } : null,
});

// 假的 GitHub 與開工作。runs：編號 → { event, status }；pending：上面正在跑或排隊的 push 那幾輪（head_sha）；opened 記每次開工作。
function fake({ runs = { 1: { event: 'push', status: 'completed' } }, pending = [], rerun, open } = {}) {
  const io = {
    calls: [], marks: [], opened: [],
    runOf: (id) => { io.calls.push(`runOf ${id}`); return runs[id] ?? { event: 'push', status: 'completed' }; },
    pushRuns: () => pending.map((head_sha) => ({ head_sha, status: 'queued' })),
    rerun: (id) => { io.calls.push(`rerun ${id}`); if (rerun) rerun(); },
    mark: (sha, state, description, url) => io.marks.push({ sha: sha.slice(0, 1), state, description, url }),
    tail: (c) => `紀錄：${c.oid.slice(0, 1)}`,
    open: (title, purpose, about) => { io.opened.push({ title, purpose, about }); return open ? open(io.opened.length) : { step: 'job', job: 'C9' }; },
  };
  return io;
}
const at = (minutes) => T0 + minutes * MIN;

test('綠的清掉；手動叫的紅了不重跑、不開工作；在跑的先不動', () => {
  const io = fake({ runs: { 1: { event: 'workflow_dispatch' } } });
  const state = {};
  assert.match(red.fixRed(state, [commit('b'), commit('a', 'FAILURE')], { io, now: at(1) }), /手動叫的/);
  assert.equal(state.fix, undefined);
  assert.deepEqual(io.calls, ['runOf 1']);
  assert.equal(red.fixRed(state, [commit('a', 'PENDING')], { io: fake(), now: at(1) }), undefined);
  state.fix = { sha: 'a'.repeat(40), step: 'job', job: 'C9' };
  red.fixRed(state, [commit('b', 'SUCCESS', 5), commit('a', 'FAILURE')], { io, now: at(6) });
  assert.equal(state.fix, undefined);
  // 問不到是怎麼叫的：先不動，下次再看。
  const down = { ...fake(), runOf: () => { throw new Error('HTTP 502'); } };
  assert.equal(red.fixRed(state, [commit('a', 'FAILURE')], { io: down, now: at(1) }), undefined);
  assert.equal(state.fix, undefined);
});

test('上面有新合併那輪在跑：等它當下一輪；它綠了不開，它紅了開一次，之後不再開', () => {
  for (const [next, opens] of [['SUCCESS', 0], ['FAILURE', 1], ['ERROR', 1]]) {
    const io = fake({ runs: { 1: { event: 'push' }, 2: { event: 'push' } }, pending: ['b'.repeat(40)] });
    const state = {};
    const A = commit('a', 'FAILURE', 0, 1);
    assert.match(red.fixRed(state, [commit('b'), A], { io, now: at(1) }), /等上面那一輪/);
    assert.equal(state.fix.step, 'next');
    assert.ok(!io.calls.includes('rerun 1'));
    assert.equal(red.fixWords(state.fix, A.oid), '等下一輪的結果，還是沒過就自動開修正工作。');
    red.fixRed(state, [commit('b', 'PENDING', 2, 2), A], { io, now: at(3) });
    for (let i = 0; i < 3; i += 1) red.fixRed(state, [commit('b', next, 12, 2), A], { io, now: at(13 + i * 10) });
    assert.equal(io.opened.length, opens, next);
    if (!opens) { assert.equal(state.fix, undefined); continue; }
    const [{ title, purpose, about }] = io.opened;
    assert.equal(title, 'fix(full): 大檢查在 aaaaaaaa 沒過');
    assert.match(purpose, /aaaaaaaa {2}第 a 張 這一版沒過，再跑一次還是沒過。.*合起來才紅/);
    assert.match(about, /第一輪沒過的是：紅：rust \(2\)/);
    assert.ok(about.includes(`${URL(1)}　${URL(2)}`), about);
    assert.match(about, /紀錄：b/);
    assert.match(about, /本機路徑與看板代號不要寫進 PR。$/);
    assert.equal(red.fixWords(state.fix, A.oid), '再跑一次還是沒過，已開修正工作 C9 查原因。');
  }
});

test('上面沒有新的一輪：重跑紅的那幾台、標回在跑；重跑過了不開，還紅開一次', () => {
  for (const [after, opens] of [['SUCCESS', 0], ['FAILURE', 1]]) {
    const io = fake();
    const state = {};
    const A = commit('a', 'FAILURE', 0, 1);
    assert.match(red.fixRed(state, [A], { io, now: at(1) }), /重跑/);
    assert.deepEqual(io.calls.filter((c) => c.startsWith('rerun')), ['rerun 1']);
    assert.deepEqual(io.marks, [{ sha: 'a', state: 'pending', description: '在跑（重跑沒過的那幾台）', url: URL(1) }]);
    assert.equal(state.fix.step, 'rerun');
    assert.match(red.fixWords(state.fix, A.oid), /^正在重跑/);
    // 標回在跑之後、結果出來之前：還是舊的紅不算重跑的結果。
    red.fixRed(state, [commit('a', 'PENDING', 1, 1, '在跑（重跑沒過的那幾台）')], { io: fake({ runs: { 1: { event: 'push', status: 'in_progress' } } }), now: at(5) });
    assert.equal(io.opened.length, 0);
    red.fixRed(state, [commit('a', after, 12, 1)], { io, now: at(13) });
    red.fixRed(state, [commit('a', after, 12, 1)], { io, now: at(23) });
    assert.equal(io.opened.length, opens, after);
    if (opens) assert.match(io.opened[0].about, /同一筆重跑/);
  }
});

test('叫重跑：連不上下次再叫、連三次首頁寫原因；4xx（超過 30 天、沒權限）不再叫', () => {
  const io = fake({ rerun: () => { throw Object.assign(new Error('x'), { stderr: 'HTTP 502: Bad Gateway' }); } });
  const state = {};
  const A = commit('a', 'FAILURE');
  for (let i = 1; i <= 3; i += 1) {
    red.fixRed(state, [A], { io, now: at(i * 10) });
    assert.deepEqual([state.fix.step, state.fix.tries], ['again', i]);
  }
  assert.equal(io.marks.length, 0);
  assert.equal(red.fixWords(state.fix, A.oid), '重跑叫不起來（HTTP 502: Bad Gateway）：請編輯器裡的 AI 照 README〈大檢查〉修。');
  const gone = fake({ rerun: () => { throw Object.assign(new Error('x'), { stderr: 'HTTP 403: Unable to retry this workflow run because it was created over a month ago' }); } });
  const other = {};
  red.fixRed(other, [A], { io: gone, now: at(1) });
  red.fixRed(other, [A], { io: gone, now: at(11) });
  assert.equal(gone.calls.filter((c) => c.startsWith('rerun')).length, 1);
  assert.equal(other.fix.step, 'failed');
  assert.match(red.fixWords(other.fix, A.oid), /^修正工作沒開成（重跑叫不起來：HTTP 403/);
});

test('重跑一直沒開始：90 分鐘後標回紅、開工作；已經在跑的照等，A 的在跑隔一陣重標', () => {
  const queued = fake({ runs: { 1: { event: 'push', status: 'queued' } } });
  const state = {};
  red.fixRed(state, [commit('a', 'FAILURE')], { io: queued, now: at(0) });
  const waiting = commit('a', 'PENDING', 0, 1, '在跑（重跑沒過的那幾台）');
  red.fixRed(state, [waiting], { io: queued, now: at(31) });
  assert.equal(queued.marks.at(-1).state, 'pending'); // 重標，免得排隊太久被當成沒跑完
  const again = commit('a', 'PENDING', 31, 1, '在跑（重跑沒過的那幾台）'); // 重標之後的樣子
  red.fixRed(state, [again], { io: queued, now: at(89) });
  assert.equal(queued.opened.length, 0);
  red.fixRed(state, [again], { io: queued, now: at(91) });
  assert.deepEqual(queued.marks.at(-1), { sha: 'a', state: 'failure', description: '紅：重跑一直沒開始（原本：rust (2)：測試（foreman/guard））', url: URL(1) });
  assert.equal(queued.opened.length, 1);
  assert.match(queued.opened[0].purpose, /重跑一直沒開始/);
  assert.ok(!queued.opened[0].about.includes('再跑那一輪'));

  const going = fake({ runs: { 1: { event: 'push', status: 'in_progress' } } });
  const other = {};
  red.fixRed(other, [commit('a', 'FAILURE')], { io: going, now: at(0) });
  red.fixRed(other, [waiting], { io: going, now: at(95) });
  assert.equal(going.opened.length, 0);
  assert.equal(going.marks.at(-1).state, 'pending');
});

test('重跑那輪結束了卻沒標：上面有新合併那輪在排隊就等它（A 標回原樣）；沒有就當沒跑完，下次開工作', () => {
  const io = fake({ pending: ['b'.repeat(40)] });
  const state = {};
  const A = commit('a', 'FAILURE');
  red.fixRed(state, [A], { io, now: at(0) });
  const stuck = commit('a', 'PENDING', 0, 1, '在跑（重跑沒過的那幾台）');
  red.fixRed(state, [commit('b'), stuck], { io, now: at(5) });
  assert.equal(io.marks.length, 1); // 剛結束，end 可能還在標
  red.fixRed(state, [commit('b'), stuck], { io, now: at(11) });
  assert.deepEqual(io.marks.at(-1), { sha: 'a', state: 'failure', description: A.status.context.description, url: URL(1) });
  assert.equal(state.fix.step, 'next');

  const alone = fake();
  const other = {};
  red.fixRed(other, [A], { io: alone, now: at(0) });
  red.fixRed(other, [stuck], { io: alone, now: at(11) });
  assert.deepEqual(alone.marks.at(-1).state, 'error');
  red.fixRed(other, [commit('a', 'ERROR', 11)], { io: alone, now: at(21) });
  assert.equal(alone.opened.length, 1);
});

test('重跑沒標、上面的新合併沒有會跑的那輪，或已經輪流過一次：當成沒跑完、開工作，不一直重跑', () => {
  const stuck = commit('a', 'PENDING', 0, 1, '在跑（重跑沒過的那幾台）');
  // 上面的 B 合進來時 A 還在跑，B 那輪判了不用跑、早就結束：沒有下一輪可等。
  const none = fake();
  const state = {};
  red.fixRed(state, [commit('a', 'FAILURE')], { io: none, now: at(0) });
  red.fixRed(state, [commit('b'), stuck], { io: none, now: at(11) });
  assert.equal(none.marks.at(-1).state, 'error');
  red.fixRed(state, [commit('b'), commit('a', 'ERROR', 11)], { io: none, now: at(21) });
  assert.equal(none.opened.length, 1);
  // 有 B 那輪在排隊：第一次改等它；等滿 90 分鐘沒結果又重跑、重跑又沒標：這次就開工作，總共只重跑兩次。
  const io = fake({ pending: ['b'.repeat(40)] });
  const other = {};
  red.fixRed(other, [commit('a', 'FAILURE')], { io, now: at(0) });
  red.fixRed(other, [commit('b'), stuck], { io, now: at(11) });
  assert.equal(other.fix.step, 'next');
  red.fixRed(other, [commit('b'), commit('a', 'FAILURE')], { io, now: at(102) });
  assert.equal(other.fix.step, 'rerun');
  red.fixRed(other, [commit('b'), commit('a', 'PENDING', 102, 1, '在跑（重跑沒過的那幾台）')], { io, now: at(113) });
  assert.equal(io.marks.at(-1).state, 'error');
  red.fixRed(other, [commit('b'), commit('a', 'ERROR', 113)], { io, now: at(123) });
  assert.equal(io.calls.filter((c) => c.startsWith('rerun')).length, 2);
  assert.equal(io.opened.length, 1);
});

test('A 的「在跑」過期了（這台重跑到一半當機、定時停過）：下面的舊綠不算變回綠', () => {
  // 這台跑的：標回第一輪的紅、開工作，首頁與叫人這一輪就看得到紅的。
  const local = { auto: 'a'.repeat(40), fix: { sha: 'a'.repeat(40), step: 'rerun', ran: true, since: at(0), first: { state: 'red', description: '在自己的電腦跑：紅：x', url: null } } };
  const io = fake();
  const commits = [commit('a', 'PENDING', 1, null, '開始測：'), commit('g', 'SUCCESS', -600)];
  red.fixRed(local, commits, { io, local: true, now: at(100) });
  assert.deepEqual(io.marks, [{ sha: 'a', state: 'failure', description: '在自己的電腦跑：紅：x', url: null }]);
  assert.equal(commits[0].status.context.state, 'FAILURE');
  assert.equal(io.opened.length, 1);
  assert.match(io.opened[0].purpose, /重跑沒有標出結果/);
  assert.ok(!io.opened[0].about.includes('再跑那一輪'));
  assert.equal(local.fix.step, 'job');
  // GitHub 上重跑中：交給 watch 問那一輪，還在跑就重標「在跑」，不清掉、不開工作。
  const going = fake({ runs: { 1: { event: 'push', status: 'in_progress' } } });
  const gh = { fix: { sha: 'a'.repeat(40), step: 'rerun', run: 1, since: at(0), marked: at(0), first: { state: 'red', description: '紅：x', url: URL(1) } } };
  const waiting = [commit('a', 'PENDING', 0, 1, '在跑（重跑沒過的那幾台）'), commit('g', 'SUCCESS', -600)];
  red.fixRed(gh, waiting, { io: going, now: at(100) });
  assert.equal(gh.fix.step, 'rerun');
  assert.equal(going.marks.at(-1).state, 'pending');
  assert.equal(going.opened.length, 0);
  // 問不到 GitHub：丟出去（下次再看），fix 照留；這一輪 A 看起來還在跑，不會先說「變回綠的」。
  const down = { ...fake(), runOf: () => { throw new Error('HTTP 502'); } };
  const again = [commit('a', 'PENDING', 0, 1, '在跑（重跑沒過的那幾台）'), commit('g', 'SUCCESS', -600)];
  assert.throws(() => red.fixRed(gh, again, { io: down, now: at(200) }), /502/);
  assert.equal(gh.fix.step, 'rerun');
  assert.equal(again[0].status.context.state, 'PENDING');
  assert.equal(Date.parse(again[0].status.context.createdAt), at(200));
});

test('第一次看到紅：問有沒有下一輪時丟出去就什麼都不記；A 只是沒跑完、上面那輪件數不夠不會跑，不算下一輪', () => {
  const down = { ...fake(), pushRuns: () => { throw new Error('HTTP 502'); } };
  const state = {};
  assert.throws(() => red.fixRed(state, [commit('b'), commit('a', 'FAILURE')], { io: down, now: at(0) }), /502/);
  assert.equal(state.fix, undefined);
  // A 沒跑完、下面是綠：B 那輪從 B 往下只數到 2 件，判成不用跑。直接重跑 A。
  const io = fake({ pending: ['b'.repeat(40)] });
  const other = {};
  red.fixRed(other, [commit('b'), commit('a', 'ERROR', 0, 1, '沒跑完：rust (2)'), commit('g', 'SUCCESS', -60)], { io, now: at(1) });
  assert.equal(other.fix.step, 'rerun');
  assert.ok(io.calls.includes('rerun 1'));
  // A 紅了：B 那輪會跑（最近一輪是紅的），等它。
  const wait = fake({ pending: ['b'.repeat(40)] });
  const third = {};
  red.fixRed(third, [commit('b'), commit('a', 'FAILURE'), commit('g', 'SUCCESS', -60)], { io: wait, now: at(1) });
  assert.equal(third.fix.step, 'next');
});

test('等下一輪等滿 90 分鐘沒結果（被擠掉、一直沒跑）：改重跑', () => {
  const io = fake({ pending: ['b'.repeat(40)] });
  const state = {};
  const A = commit('a', 'FAILURE');
  red.fixRed(state, [commit('b'), A], { io, now: at(0) });
  red.fixRed(state, [commit('b'), A], { io, now: at(89) });
  assert.ok(!io.calls.includes('rerun 1'));
  red.fixRed(state, [commit('b'), A], { io, now: at(91) });
  assert.ok(io.calls.includes('rerun 1'));
  // 手動叫的那輪不算下一輪：紅了也不開。
  const manual = fake({ runs: { 1: { event: 'push' }, 3: { event: 'workflow_dispatch' } }, pending: ['b'.repeat(40)] });
  const other = {};
  red.fixRed(other, [commit('b'), A], { io: manual, now: at(0) });
  red.fixRed(other, [commit('b', 'FAILURE', 5, 3), A], { io: manual, now: at(10) });
  assert.equal(manual.opened.length, 0);
  assert.equal(other.fix.step, 'next');
});

test('開工作：沒等到回覆下次再開（交給它認同一件）；被鎖住下次再試、三次寫首頁；被拒不再送；開好了新的紅也不開第二件', () => {
  const steps = [{ step: 'unsure' }, { step: 'locked', why: '鎖住' }, { step: 'locked', why: '鎖住' }, { step: 'locked', why: '鎖住' }, { step: 'job', job: 'C7', idle: true }];
  const io = fake({ open: (n) => steps[n - 1] ?? { step: 'job', job: 'C8' } });
  const state = { fix: { sha: 'a'.repeat(40), step: 'rerun', since: at(0), first: { state: 'red', description: '紅：x', url: URL(1) }, run: 1 } };
  const A = commit('a', 'FAILURE', 5);
  red.fixRed(state, [A], { io, now: at(10) });
  assert.equal(red.fixWords(state.fix, A.oid), '開修正工作時沒等到回覆，可能已經開了：先看有沒有「大檢查在 aaaaaaaa 沒過」那件。');
  red.fixRed(state, [A], { io, now: at(20) });
  assert.equal(red.fixWords(state.fix, A.oid), '再跑一次還是沒過，正在開修正工作。');
  red.fixRed(state, [A], { io, now: at(30) });
  red.fixRed(state, [A], { io, now: at(40) });
  assert.equal(red.fixWords(state.fix, A.oid), '修正工作一直開不了（鎖住）：請編輯器裡的 AI 照 README〈大檢查〉修。');
  red.fixRed(state, [A], { io, now: at(50) });
  assert.equal(red.fixWords(state.fix, A.oid), '再跑一次還是沒過，已開修正工作 C7，但沒派出 AI，請到看板按開始。');
  // 開好了：同一筆、上面又紅的新一筆，都不再開。
  red.fixRed(state, [A], { io, now: at(60) });
  red.fixRed(state, [commit('b', 'FAILURE', 70, 2), A], { io, now: at(71) });
  assert.equal(io.opened.length, 5);
  assert.equal(red.fixWords(state.fix, 'b'.repeat(40)), '再跑一次還是沒過，已開修正工作 C7，但沒派出 AI，請到看板按開始。');

  // 沒等到回覆再開時，說明照第一次的「再跑那一輪」寫（上面 B 那輪），不改成 A 自己。
  const retry = fake({ runs: { 1: { event: 'push' }, 2: { event: 'push' } }, open: (n) => (n === 1 ? { step: 'unsure' } : { step: 'job', job: 'C8' }) });
  const third = { fix: { sha: 'a'.repeat(40), step: 'next', since: at(0), first: { state: 'red', description: '紅：x', url: URL(1) } } };
  const B = commit('b', 'FAILURE', 5, 2, '紅：y');
  red.fixRed(third, [B, A], { io: retry, now: at(10) });
  red.fixRed(third, [B, A], { io: retry, now: at(20) });
  assert.deepEqual(retry.opened.map((o) => /再跑那一輪（(.*?)）：(.*)/.exec(o.about)?.slice(1)), [['跑到 bbbbbbbb  第 b 張', '紅：y'], ['跑到 bbbbbbbb  第 b 張', '紅：y']]);
  assert.ok(retry.opened[1].about.includes(`${URL(1)}　${URL(2)}`));

  const refused = fake({ open: () => ({ step: 'failed', why: '看不出主線' }) });
  const other = { fix: { ...state.fix, step: 'rerun', since: at(0), job: undefined, idle: undefined } };
  red.fixRed(other, [A], { io: refused, now: at(10) });
  red.fixRed(other, [A], { io: refused, now: at(20) });
  assert.equal(refused.opened.length, 1);
  assert.equal(red.fixWords(other.fix, A.oid), '修正工作沒開成（看不出主線）：請編輯器裡的 AI 照 README〈大檢查〉修。');
  assert.equal(red.fixWords(undefined, A.oid), '請編輯器裡的 AI 照 README〈大檢查〉修。');
});

test('這台跑的：紅在最上面就等定時再跑同一筆；上面還有沒測的就等最新那筆當下一輪', () => {
  const state = { auto: 'a'.repeat(40) };
  const io = fake();
  red.fixRed(state, [commit('a', 'FAILURE', 0, null)], { io, local: true, now: at(1) });
  assert.deepEqual([state.fix.step, state.fix.ran], ['rerun', false]);
  assert.deepEqual(io.calls, []);
  // 定時跑過（ran）、同一筆又紅：開工作。
  state.fix.ran = true;
  red.fixRed(state, [commit('a', 'FAILURE', 20, null)], { io, local: true, now: at(30) });
  assert.equal(io.opened.length, 1);
  assert.match(io.opened[0].about, /網址：（這台跑的）　（這台跑的）/);
  const other = { auto: 'a'.repeat(40) };
  red.fixRed(other, [commit('b'), commit('a', 'FAILURE', 0, null)], { io, local: true, now: at(1) });
  assert.equal(other.fix.step, 'next');
  // 不是定時自動跑的（人叫的）：不動。
  const byHand = {};
  red.fixRed(byHand, [commit('a', 'FAILURE', 0, null)], { io, local: true, now: at(1) });
  assert.equal(byHand.fix, undefined);
});

test('找同一件：標題一樣、還沒做完也沒放棄的才算', () => {
  const title = 'fix(full): 大檢查在 aaaaaaaa 沒過';
  const rows = [
    `  C3  放棄（原因：重複） · 取消了 · foreman · ${title} · 第 4 版 · 1 天前`,
    `  C4  做完 · 走完了 · foreman · ${title} · 第 9 版 · 1 天前`,
    `  C5  本週 · 停在第 1 格 look「先看一下」等你：關卡 · foreman · ${title}（另一件） · 第 2 版 · 剛剛`,
    `  C6  本週 · 停在第 2 格 plan 等你 · foreman · ${title} · 第 3 版 · 剛剛`,
  ];
  assert.equal(red.findJob(title, () => rows.join('\n')), 'C6');
  assert.equal(red.findJob(title, () => rows.slice(0, 3).join('\n')), null);
  assert.equal(red.findJob(title, () => { throw new Error('找不到 foreman'); }), null);
});

test('開工作的兩條路：有 batch-fix 交給它（0、5 開好、3 先不要、其他沒開成）；沒有就用 foreman（4 可能開了、找不到指令算沒開成）', () => {
  const bin = join(top, 'bin');
  mkdirSync(bin, { recursive: true });
  const put = (file, text) => { writeFileSync(file, text); chmodSync(file, 0o755); };
  const fix = join(top, 'batch-fix');
  for (const [code, want] of [[0, { step: 'job', job: 'C12', idle: false }], [5, { step: 'job', job: 'C12', idle: true }], [3, { step: 'locked', why: 'C12' }], [1, { step: 'failed', why: 'C12' }]]) {
    put(fix, `#!/bin/sh\necho "$1" > "${top}/fix-args"\ncat "$2" >> "${top}/fix-args"\necho 開了\necho C12\nexit ${code}\n`);
    assert.deepEqual(red.openFix('fix(full): 大檢查在 aaaaaaaa 沒過', '目標', '說明', fix), want, String(code));
  }
  assert.equal(readFileSync(join(top, 'fix-args'), 'utf8'), 'fix(full): 大檢查在 aaaaaaaa 沒過\n# 目標\n目標\n\n# 說明\n說明\n');
  // 編號只讀 stdout 的最後一行：叫 wf 時往 stderr 印的警告不能當成編號；什麼都沒印就不算開好。
  put(fix, `#!/bin/sh\necho C77\necho "warning: x" >&2\n`);
  assert.deepEqual(red.openFix('t', 'p', 'a', fix), { step: 'job', job: 'C77', idle: false });
  put(fix, `#!/bin/sh\necho "warning: x" >&2\n`);
  assert.deepEqual(red.openFix('t', 'p', 'a', fix), { step: 'failed', why: 'batch-fix 沒印編號' });
  const path = process.env.PATH;
  try {
    process.env.PATH = `${bin}:/usr/bin:/bin`;
    const none = join(top, 'no-batch-fix');
    assert.deepEqual(red.openFix('t', 'p', 'a', none), { step: 'failed', why: '找不到 foreman 指令' });
    for (const [code, want] of [[0, { step: 'job', job: 'C31' }], [4, { step: 'unsure' }], [3, { step: 'locked', why: '資料檔鎖住' }], [1, { step: 'failed', why: '資料檔鎖住' }]]) {
      put(join(bin, 'foreman'), `#!/bin/sh\n[ "$2" = list ] && exit 0\necho "$*" > "${top}/foreman-args"\necho "開好了：工作 C31「t」，移到本週" \necho 資料檔鎖住 >&2\nexit ${code}\n`);
      assert.deepEqual(red.openFix('t', 'p', 'a', none), want, String(code));
    }
    assert.equal(readFileSync(join(top, 'foreman-args'), 'utf8').trim(), 'job new code-change --project foreman --title t --purpose p --about a --given touches_ui=false --given risk=high --no-issue --now');
    // 已經有同一件：不再開。
    put(join(bin, 'foreman'), `#!/bin/sh\n[ "$2" = list ] && echo "  C40  本週 · 停在第 2 格 · foreman · t · 第 3 版 · 剛剛" && exit 0\necho new > "${top}/foreman-args"\n`);
    assert.deepEqual(red.openFix('t', 'p', 'a', none), { step: 'job', job: 'C40' });
    assert.equal(readFileSync(join(top, 'foreman-args'), 'utf8').trim(), 'job new code-change --project foreman --title t --purpose p --about a --given touches_ui=false --given risk=high --no-issue --now');
  } finally { process.env.PATH = path; }
});
