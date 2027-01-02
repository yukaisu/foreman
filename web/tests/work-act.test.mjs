// 新面板的按鈕區（work-act.js）：每顆按鈕都有地方按、哪顆是主要的、單選題的去向、暫不處理的五種、送出的內容、復原。
// 假的部分：document 只有這支用得到的那幾樣，後端的回應手寫。
// 守不到：排版、真瀏覽器的焦點與連點（web-check-work.mjs 守）。
import { beforeEach, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';

class El {
  constructor(tag) {
    Object.assign(this, { tag, kids: [], attrs: {}, ons: {}, style: {}, scrollTop: 0, value: '', forCode: undefined });
    const camel = (k) => k.replace(/-(\w)/g, (_, c) => c.toUpperCase());
    this.dataset = new Proxy({}, { set: (o, k, v) => { o[k] = v === null || v === undefined ? String(v) : String(v); return true; } });
    this.setAttribute = (k, v) => { this.attrs[k] = String(v); if (k.startsWith('data-')) this.dataset[camel(k.slice(5))] = v; if (k === 'value') this.value = String(v); };
    this.classList = {
      list: () => this.className.split(/\s+/).filter(Boolean),
      contains: (x) => this.classList.list().includes(x),
      add: (...x) => { this.className = [...new Set([...this.classList.list(), ...x])].join(' '); },
      remove: (...x) => { this.className = this.classList.list().filter((c) => !x.includes(c)).join(' '); },
      toggle: (x, on) => (on ? this.classList.add(x) : this.classList.remove(x)),
    };
  }
  get className() { return this.attrs.class ?? ''; }
  set className(v) { this.attrs.class = v; }
  get title() { return this.attrs.title ?? ''; }
  set title(v) { this.attrs.title = v; }
  get disabled() { return 'disabled' in this.attrs; }
  set disabled(v) { this.toggleAttribute('disabled', v); }
  toggleAttribute(k, v) { if (v) this.attrs[k] = ''; else delete this.attrs[k]; }
  addEventListener(e, f) { (this.ons[e] ??= []).push(f); }
  removeEventListener() {}
  append(...c) { this.kids.push(...c); }
  prepend(...c) { this.kids.unshift(...c); }
  replaceChildren(...c) { this.kids = [...c]; }
  // 只認得 [data-x]、[data-x="v"]、.名字 這三種，別的直接炸，免得測試以為找過了。
  match(sel) {
    const m = /^\[data-([\w-]+)(?:="([^"]*)")?\]$/.exec(sel);
    if (m) { const v = this.attrs[`data-${m[1]}`]; return v !== undefined && (m[2] === undefined || v === m[2]); }
    if (/^\.[\w-]+$/.test(sel)) return this.classList.contains(sel.slice(1));
    throw new Error(`假的 document 不認得：${sel}`);
  }
  get all() { return this.kids.flatMap((k) => (k instanceof El ? [k, ...k.all] : [])); }
  querySelectorAll(sel) { return this.all.filter((e) => e.match(sel)); }
  querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
  get textContent() { return this.kids.map((k) => k.textContent).join(''); }
  focus() {}
  click() { if (!this.disabled) for (const f of this.ons.click ?? []) f({ target: this, detail: 1, preventDefault() {}, stopPropagation() {} }); }
}
globalThis.document = {
  createElement: (t) => new El(t), createElementNS: (_, t) => new El(t), createTextNode: (t) => ({ textContent: t }),
  getElementById: () => null, querySelector: () => null, querySelectorAll: () => [], addEventListener() {}, activeElement: null,
};
globalThis.window = { matchMedia: () => ({ matches: false }), addEventListener() {} };

const { answerWaits } = await import('../js/rows.js');
const { draft, resetAct, resultFor, setDraft, setupAct } = await import('../js/act.js');
const { dueDelay, HELD_BY, resultText, waitText } = await import('../js/text.js');
const { jobView, loadJob, setupViews } = await import('../js/views.js');
const { h } = await import('../js/dom.js');
const { LISTS } = await import('../js/lists.js');
const { openOther, otherView } = await import('../js/work-other.js');
const { wrapOf, wrapRows } = await import('../js/wrap.js');
const { opinionBlock, opinionReply } = await import('../js/work-opinion.js');
const { autoArea, choices, closePop, ownArea, codeOf, forgetJob, goLabel, laneNote, NOT_DRAWN, priorityButton, renderAct, reopenRow, sessionText, SETTLE_MS, waitInput, WAITS, WHAT_MAX } = await import('../js/work-act.js');

const DAY = 86_400_000;
const dir = new URL('../fixtures/', import.meta.url);
const fixtures = [];
for (const f of (await readdir(dir)).filter((x) => x.endsWith('.json'))) {
  const fx = JSON.parse(await readFile(new URL(f, dir), 'utf8'));
  if (Array.isArray(fx.snapshot?.jobs)) fixtures.push([f.replace('.json', ''), fx]);
}
const normal = () => structuredClone(fixtures.find(([n]) => n === 'normal')[1]);

let view;
let sent;
let reply;
let opened;
const env = { wrapForm: null, on: { redraw() {}, focus() {}, pair() {}, open: (id) => opened.push(id), auto() {} } };
const show = (fx, more = {}) => {
  view = { transport: 'up', now: fx.now, snapshot: { ...fx.snapshot, paired: true, buttons_open: true, ...more } };
  return view.snapshot;
};
beforeEach(() => {
  resetAct();
  forgetJob();
  sent = [];
  opened = [];
  reply = (b) => ({ format: 4, ok: true, job: view.snapshot.jobs.find((j) => j.id === b.job) });
  setupAct({ getView: () => view, redraw() {}, reload: async () => {}, openPair() {}, now: () => view.now, later() {}, send: async (b) => { sent.push(structuredClone(b)); return reply(b); } });
  setupViews({ getView: () => view, tz: 'Asia/Taipei', host: { key: () => null, redraw() {}, close() {}, show() {}, snoozed() {}, picks: true, waits: WAITS } });
});
const jobOf = (id) => view.snapshot.jobs.find((j) => j.id === id);
const foot = (id, tab = 'sum') => renderAct(jobOf(id), jobView(id), tab, env);
const press = async (el) => { el.click(); await new Promise((ok) => setTimeout(ok, 0)); };
const byK = (root, k) => root.querySelector(`[data-k="${k}"]`);
// 打開某個浮框之後的按鈕區。
const popped = (id, key) => { closePop(); const t = byK(foot(id), `pop:${key}`); if (!t) return null; t.click(); return foot(id); };
const codes = (root) => root.querySelectorAll('[data-button]').map(codeOf);
const pri = (root) => root.querySelectorAll('.go').filter((e) => e.classList.contains('pri'));

test('後端給的每一顆都有地方按；不畫的都在清單上寫了理由', () => {
  let n = 0;
  for (const [name, fx] of fixtures) {
    const s = show(fx);
    for (const j of s.jobs) {
      const drawn = new Set([...codes(foot(j.id)), ...['revise', 'wait', 'more'].flatMap((k) => {
        const r = popped(j.id, k);
        if (k === 'wait') r?.querySelector('[data-k="way:outside"]')?.click(); // 選了等什麼才有那格與〔確定〕
        return r ? codes(foot(j.id)) : [];
      })]);
      if (choices(j, env)) drawn.add('B12');
      // 併進別件正在等 10 秒：去處那幾顆本來就收起來。
      const held = (j.held ?? []).some((x) => x.button === 'B31' || x.action === 'job_merge_into');
      const miss = Object.keys(j.buttons ?? {}).filter((c) => !drawn.has(c) && !NOT_DRAWN.has(c) && !(held && c === 'B31'));
      assert.deepEqual(miss, [], `${name} #${j.id}（${j.you?.kind ?? j.state ?? j.place}）`);
      n++;
    }
  }
  assert.ok(n > 1000);
});

test('〔標優先〕／〔取消優先〕照現在標了沒換字，送的 on 是相反；沒給 B97 的（做完、放棄）不畫', async () => {
  const fx = normal();
  show(fx);
  const marked = priorityButton(jobOf(412), jobView(412));
  const plain = priorityButton(jobOf(416), jobView(416));
  assert.deepEqual([marked.textContent, plain.textContent], ['取消優先', '標優先']);
  await press(marked);
  await press(plain);
  assert.deepEqual(sent.map((b) => [b.button, b.action, b.job, b.input]), [['B97', 'priority_set', 412, { on: false }], ['B97', 'priority_set', 416, { on: true }]]);
  assert.equal(priorityButton(jobOf(405), jobView(405)), null);
});

test('一件最多一顆藍的，每種停下是哪一顆', () => {
  const fx = normal();
  show(fx);
  for (const j of fx.snapshot.jobs) assert.ok(pri(foot(j.id)).length <= 1, `#${j.id}`);
  const want = { 412: 'B14', 413: 'B12', 414: 'B17', 416: 'B24', 433: 'B51', 417: 'B27', 435: 'B85', 421: 'B33', 432: 'B63', 442: 'B39', 443: 'B38', 405: 'B90', 470: 'B57', 471: 'B73', 472: 'B22', 473: 'B73' };
  assert.deepEqual(Object.fromEntries(Object.keys(want).map((id) => [id, pri(foot(Number(id))).map(codeOf).join()])), want);
  // 好幾件要親手做的：每件自己一顆〔做好了〕，沒有整件的那顆。
  assert.equal(pri(foot(419)).length, 0);
  assert.ok(codes(foot(419)).includes('B29'));
});

// 會合進去的三種卡：有 AI 還沒讀到的話，主要那顆是交給 AI 修、先填好一句；AI 都讀過、只剩沒分的，跟沒有話時一樣。
test('AI 讀過、只是沒人分的話：主要那顆不換成退回去修，也不預先填字', () => {
  const pick = (name, id) => {
    show(structuredClone(fixtures.find(([n]) => n === name)[1]));
    const see = (words) => {
      resetAct();
      Object.assign(jobOf(id), { words, version: jobOf(id).version + 1 });
      const parts = jobView(id).parts();
      return { main: pri(foot(id)).map(codeOf).join(), line: parts.line.flat(Infinity).filter(Boolean).map(codeOf), filled: draft(`back:${id}`) };
    };
    const word = (read) => [{ at: 1, text: '沒貨的排在後面好不好', read }];
    return { none: see([]), read: see(word(true)), unread: see(word(false)) };
  };
  const merge = pick('normal', 416);
  assert.deepEqual(merge.read, merge.none);
  assert.deepEqual([merge.read.main, merge.unread.main], ['B24', 'B26']);
  // 停在合併那格的失敗卡：缺你按〔合併〕的，與按〔放行重跑〕就會合的。
  for (const [name, id, go] of [['trouble', 465, 'B24'], ['from-store', 51, 'B21']]) {
    const card = pick(name, id);
    assert.deepEqual(card.read, card.none, `${name} #${id}`);
    assert.equal(card.read.filled, '');
    assert.equal(card.unread.filled, '照我在對話說的改');
    assert.equal(card.unread.line[0], 'B77');
    assert.ok(card.read.line.includes(go) && card.unread.main === 'B77', `${name} #${id}`);
  }
});

// 看結論：〔退回重寫〕與它的輸入框在〔要求修改〕，按鈕旁邊那幾句直接看得到。沒看過的沒有主要那顆。
test('看結論：看過了主要那顆是〔收掉〕，沒看過整顆沒有；你說了、AI 沒讀到的話寫在旁邊', async () => {
  const LATE = '直接按〔收掉〕就不會有 AI 讀到';
  show(structuredClone(fixtures.find(([n]) => n === 'review')[1]));
  const chat = (read) => { globalThis.fetch = async () => ({ ok: true, status: 200, text: async () => JSON.stringify({ format: 4, ok: true, panel: { chat: [{ who: 'you', at: 1, text: '還有嗎', read, settled: false }] } }) }); };
  const above = (id) => { closePop(); return foot(id).textContent; };
  chat(true);
  for (const id of [461, 462]) await loadJob(jobOf(id));
  assert.deepEqual([461, 462].map((id) => pri(foot(id)).map(codeOf).join()), ['', 'B95']);
  for (const id of [461, 462]) {
    const box = popped(id, 'revise').querySelector('.p-revise');
    assert.deepEqual([codes(box), box.querySelectorAll('[data-draft]').length], [['B96'], 1], `#${id}`);
  }
  assert.match(above(461), /還不能收掉：在編輯器的對話貼「接手 461」/);
  assert.match(above(462), /AI 記下你說：「可以，就這樣」/);
  assert.ok(!above(461).includes(LATE) && !above(462).includes(LATE));
  // 看法那關打了沒送出的字，不跟到這一關的框裡。
  const key = (kind) => { const j = jobOf(461); j.you.kind = kind; j.buttons.B20 = j.buttons.B96; closePop(); return popped(461, 'revise').querySelector('[data-draft]').dataset.draft; };
  assert.notEqual(key('first_take'), key('conclusion'));
  delete jobOf(461).buttons.B20;
  chat(false);
  for (const id of [461, 462]) { jobOf(id).version += 1; await loadJob(jobOf(id)); }
  assert.ok(above(461).includes(LATE) && above(462).includes(LATE));
});

test('做到好直接看得到，不收在選單裡', () => {
  show(normal());
  assert.ok(codes(foot(414)).includes('B83'));
});

test('內容還沒讀到或抓不到：核准、合併、示意圖可以、併回 main、這次照樣審完合併都按不下去，讀到了才行', async () => {
  show(normal());
  const all = [[412, 'B14'], [416, 'B24'], [414, 'B17'], [433, 'B51'], [471, 'B73']];
  const off = () => all.map(([id, code]) => foot(id).querySelector(`[data-button="${code}"]`).disabled);
  assert.deepEqual(off(), all.map(() => true), '還沒讀到');
  globalThis.fetch = async () => { throw new Error('斷線'); };
  for (const [id] of all) await loadJob(jobOf(id));
  assert.deepEqual(off(), all.map(() => true), '抓不到');
  globalThis.fetch = async () => ({ ok: true, status: 200, text: async () => JSON.stringify({ format: 4, ok: true, panel: {} }) });
  for (const [id] of all) await loadJob(jobOf(id));
  assert.deepEqual(off(), all.map(() => false), '讀到了');
});

// 停在〔對話〕時換了一版、之後又抓不到：那一版沒在這裡畫給他看過，切回來不能按。
test('停在對話時才換的版，切回來抓不到內容就按不動', async () => {
  const fx = normal();
  const s = show(fx);
  let up = true;
  globalThis.fetch = async () => { if (!up) throw new Error('斷線'); return { ok: true, status: 200, text: async () => JSON.stringify({ format: 4, ok: true, panel: {} }) }; };
  const off = (tab) => foot(433, tab).querySelector('[data-button="B51"]')?.disabled;
  await loadJob(jobOf(433));
  assert.equal(off('sum'), false);
  s.jobs = s.jobs.map((j) => (j.id === 433 ? { ...j, version: j.version + 1 } : j));
  foot(433, 'chat');
  await loadJob(jobOf(433)); // 新的一版讀到了，但他停在〔對話〕
  foot(433, 'chat');
  up = false;
  await loadJob(jobOf(433));
  assert.equal(off('sum'), true);
  up = true;
  await loadJob(jobOf(433));
  assert.equal(off('sum'), false);
});

test('單選題：確定的字跟著去向，預選建議的，送出只帶選了哪個', async () => {
  const rows = [
    [undefined, '確定，交回 AI'], [null, '確定，交回 AI'], [{ to: 'pause' }, '確定，收進暫停'], [{ to: 'end' }, '確定，移到已結束'],
    [{ to: 'outside', what: '設備' }, '確定，收進等待中'], [{ to: 'notice', what: '主管看過' }, '確定，收進等待中'], [{ to: 'date', date: '2027-01-31' }, '確定，收進等待中'], [{ to: 'job', job: 31 }, '確定，收進等待中'],
    [{ to: 'brand_new' }, '確定'],
  ];
  for (const [goes, label] of rows) assert.equal(goLabel({ key: 'a', goes }), label);

  const fx = normal();
  const s = show(fx);
  const q = jobOf(413).you.detail.questions[0];
  q.options.forEach((o, i) => { o.recommended = false; o.goes = i ? { to: 'end' } : null; });
  assert.equal(foot(413).querySelector('[data-button="B12"]').disabled, true, '沒有建議的就要先選');
  q.options[0].recommended = true;
  assert.equal(foot(413).querySelector('[data-button="B12"]').textContent, '確定，交回 AI');
  byK(choices(jobOf(413), env), `op:${q.options[1].key}`).click();
  assert.equal(byK(choices(jobOf(413), env), `op:${q.options[1].key}`).attrs['aria-checked'], 'true', '重畫後選到的還在');
  const go = foot(413).querySelector('[data-button="B12"]');
  assert.equal(go.textContent, '確定，移到已結束');
  await press(go);
  assert.deepEqual(sent.map((b) => [b.button, b.action, b.job, b.input]), [['B12', 'question_answer', 413, { key: q.options[1].key }]]);
  // 換了一題：上一題選的不帶過來。
  s.jobs = s.jobs.map((j) => (j.id === 413 ? { ...j, you: { ...j.you, detail: { ...j.you.detail, questions: [{ ...q, id: q.id + 100 }] } } } : j));
  assert.equal(byK(choices(jobOf(413), env), `op:${q.options[1].key}`).attrs['aria-checked'], 'false');
});

test('選完還在等 10 秒的：有復原，送出的是收回那一題', async () => {
  const fx = normal();
  show(fx);
  const j = jobOf(413);
  const q = j.you.detail.questions[0];
  j.held = [{ id: 9, button: 'B12', action: 'question_answer', question: q.id, input: { key: q.options[0].key }, until: fx.now + 8_000 }];
  j.buttons.B74 = { can: true };
  assert.ok(answerWaits(j, { up: true, snapshot: view.snapshot }, { below: [], whys: new Set() }).length);
  const undo = foot(413).querySelector('[data-button="B74"]');
  assert.ok(undo, '沒有〔復原〕');
  await press(undo);
  assert.equal(sent[0].button, 'B74');
});

test('暫不處理四種送出的內容，與不收的', () => {
  const now = Date.parse('2027-01-10T15:00:00+08:00');
  const job = { id: 5 };
  const jobs = [job, { id: 6, place: 'this_week', state: 'working' }, { id: 7, place: 'done' }, { id: 8, place: 'this_week', state: 'finished' }];
  const go = (kind, text) => waitInput(kind, text, { job, jobs, now });
  jobs[1].code = 'C1004';
  jobs[2].code = 'C1005';
  job.code = 'C1003';
  for (const text of ['C1004', 'c1004', ' 6 ', '#6']) assert.equal(go('job', text).input?.job, 6, text);
  assert.equal(go('job', 'C1003').why, '不能等自己');
  assert.equal(go('job', 'c9').why, '找不到 C9');
  assert.equal(go('job', '7').why, 'C1005 已經結束了');
  const base = { what: null, until: null, job: null };
  assert.deepEqual(go('outside', '  DevOps \n 回覆 '), { input: { ...base, kind: 'outside', what: 'DevOps 回覆' } });
  assert.deepEqual(go('notice', '主管看過'), { input: { ...base, kind: 'notice', what: '主管看過' } });
  assert.deepEqual(go('date', '2027-01-11'), { input: { ...base, kind: 'date', until: Date.parse('2027-01-11T00:00:00+08:00') } });
  for (const text of ['6', '#6', ' #6 ']) assert.deepEqual(go('job', text), { input: { ...base, kind: 'job', job: 6 } });
  assert.ok(go('outside', '字'.repeat(WHAT_MAX)).input);
  const no = [['outside', ' '], ['notice', ''], ['outside', '字'.repeat(WHAT_MAX + 1)], ['date', ''], ['date', '2027-01-10'], ['date', '2020-01-01'], ['job', ''], ['job', 'abc'], ['job', '5'], ['job', '7'], ['job', '8'], ['job', '999']];
  for (const [kind, text] of no) { const r = go(kind, text); assert.ok(r.why && !r.input, `${kind}「${text}」`); }
});

test('暫不處理的選單：寫了才送，送完收起來，旁邊有不再等待', async () => {
  const fx = normal();
  show(fx);
  const open = popped(421, 'wait');
  assert.deepEqual(open.querySelectorAll('.mi').map((e) => e.querySelectorAll('.x').length === 0 && e.kids[1].textContent), ['等待外部', '等你通知', '等到某日', '等另一件', '暫停']);
  byK(open, 'way:outside').click();
  await press(foot(421).querySelector('[data-button="B87"]'));
  assert.deepEqual(sent, [], '沒寫等誰就送出去了');
  setDraft('wait:outside:421', 'DevOps');
  jobOf(421).buttons.B88 = { can: true };
  await press(foot(421).querySelector('[data-button="B87"]'));
  assert.deepEqual(sent.map((b) => [b.action, b.input]), [['wait_set', { kind: 'outside', what: 'DevOps', until: null, job: null }]]);
  const after = foot(421);
  assert.equal(after.querySelector('.pop'), null, '送完選單該收起來');
  assert.match(after.textContent, /收進等待中，等DevOps/);
  assert.ok(after.querySelectorAll('[data-button="B88"]').length);
  // 沒有 B22 的（AI 沒停、已合併）沒有暫停那格；等著底下做完的統籌沒有「等另一件」。
  assert.ok(!popped(418, 'wait').textContent.includes('暫停'));
  assert.ok(!popped(430, 'wait').textContent.includes('等另一件'));
});

test('暫停成功後那一行有〔繼續〕，按了寫接著要按哪顆；核准那種退不回來的沒有復原', async () => {
  show(normal());
  const pause = popped(421, 'wait').querySelector('[data-button="B22"]');
  reply = () => { const j = jobOf(421); Object.assign(j, { place: 'paused', state: null, buttons: { B10: { can: true }, B38: { can: true } } }); return { format: 4, ok: true, job: j }; };
  await press(pause);
  const back = () => foot(421).querySelector('[data-option="back"]');
  assert.deepEqual([codeOf(back()), back().textContent], ['B38', '繼續']);
  // 核准過的要先按〔開始寫程式〕，〔開始〕才會出現。
  for (const [approved_waiting_start, then] of [[false, '再按〔開始〕就從停下的地方接著走'], [true, '再按〔開始寫程式〕，然後按〔開始〕，就從停下的地方接著走']]) {
    const paused = { place: 'paused', state: null, buttons: { B22: { can: true }, B38: { can: true } } };
    Object.assign(jobOf(421), paused);
    reply = () => ({ format: 4, ok: true, job: Object.assign(jobOf(421), paused) });
    await press(popped(421, 'wait').querySelector('[data-button="B22"]'));
    reply = () => ({ format: 4, ok: true, job: Object.assign(jobOf(421), { place: 'this_week', state: 'not_started', approved_waiting_start }) });
    await press(back());
    assert.equal(resultFor(421).text, `完成：回到本週了，${then}`);
  }
  reply = () => ({ format: 4, ok: true, job: jobOf(432) });
  await press(foot(432).querySelector('[data-button="B63"]'));
  assert.equal(foot(432).querySelector('[data-option="back"]'), null);
});

test('左欄「暫停」清單那顆也叫〔繼續〕，按了寫在清單最上面的是同一句', async () => {
  const snapshot = show(normal());
  const left = [];
  const row = () => LISTS.paused.draw({ key: 'paused', ctx: { up: true, snapshot, now: snapshot.now, tz: 'Asia/Taipei', isOpen: () => false, toggle() {} }, left: (...x) => left.push(x) }, [jobOf(443)])[0].querySelector('[data-button="B38"]');
  assert.equal(row().textContent, '繼續');
  reply = () => ({ format: 4, ok: true, job: Object.assign(jobOf(443), { place: 'this_week', state: 'not_started' }) });
  await press(row());
  assert.equal(left[0][1], '回到本週了，再按〔開始〕就從停下的地方接著走');
  assert.equal(resultFor(443).text, `完成：${left[0][1]}`);
});

test('重新開啟：另開一件就打開那件、寫從哪件來；不收時照原文寫原因', async () => {
  const fx = normal();
  const s = show(fx);
  const fresh = { ...structuredClone(jobOf(421)), id: 900 };
  reply = () => ({ format: 4, ok: true, job: fresh });
  await press(foot(405).querySelector('[data-button="B90"]'));
  assert.deepEqual([sent[0].action, sent[0].job, sent[0].input], ['job_reopen', 405, null]);
  assert.deepEqual(opened, [900]);
  assert.ok(s.jobs.some((j) => j.id === 900));
  const from = (state) => { Object.assign(jobOf(900), { state }); return /從 #405 另開的[^。]*。/.exec(foot(900).textContent)[0]; };
  assert.equal(from('not_started'), '從 #405 另開的，按〔開始〕才會動。');
  assert.equal(from('working'), '從 #405 另開的。', '開始之後不能還叫他按〔開始〕');
  reply = () => ({ format: 4, ok: false, error: 'refused', reason: 'told', raw: '已經併進 #12' });
  await press(reopenRow(jobOf(450), { up: true, snapshot: s }, env).querySelector('[data-button="B90"]'));
  assert.equal(resultFor(450).text, '沒成功：已經併進 #12');
  assert.equal(reopenRow(jobOf(448), { up: true, snapshot: s }, env), null, '後端沒給的不畫');
});

test('改類型：選了別種才按得動', async () => {
  show(normal());
  const pick = () => popped(412, 'more').querySelector('[data-button="B89"]');
  assert.equal(pick().disabled, true);
  setDraft('type:412', jobOf(412).card?.type === 'fix' ? 'topic' : 'fix');
  await press(pick());
  assert.deepEqual(sent.map((b) => [b.action, b.input]), [['type_set', { type: jobOf(412).card?.type === 'fix' ? 'topic' : 'fix' }]]);
});

test('開指揮線：接上的輸入框畫在更多的最後一格；沒接上不留空的更多', () => {
  show(normal());
  env.wrapForm = () => document.createTextNode('指揮線的名字');
  assert.equal(popped(412, 'more').querySelector('[data-slot="wrap"]').textContent, '指揮線的名字');
  env.wrapForm = null;
  const j = jobOf(418);
  j.buttons = { B91: { can: true } };
  assert.equal(byK(foot(418), 'pop:more'), null);
});

test('沒配對、連不上：按不動、寫原因', () => {
  const fx = normal();
  for (const [more, up, why] of [[{ paired: false }, 'up', /配對/], [{}, 'down', /連不上/]]) {
    show(fx, more);
    view.transport = up;
    const f = foot(421);
    assert.ok(f.querySelectorAll('[data-button]').every((e) => e.disabled));
    assert.match(f.textContent, why);
    assert.equal(byK(f, 'to-pair') !== null, more.paired === false);
  }
});

test('自動開始的兩個開關：送相反的值；被擋著的件數與讀不到用量才寫', async () => {
  const fx = normal();
  const s = show(fx, { buttons: { ...fx.snapshot.buttons, B93: { can: true }, B94: { can: true } } });
  const area = (open = true) => { const root = new El('div'); root.append(...autoArea(view, open, env).filter(Boolean)); return root; };
  assert.equal(area(false).querySelector('[data-button]'), null);
  assert.ok(!/件條件到了|讀不到用量/.test(area().textContent));
  await press(area().querySelector('[data-button="B93"]'));
  await press(area().querySelector('[data-button="B94"]'));
  assert.deepEqual(sent.map((b) => [b.action, b.job, b.input]), [['start_when_met_set', null, { on: false }], ['pace_ignore_set', null, { on: true }]]);
  // 擋著的是哪幾件、為什麼；件數照列出來的算，不會寫 3 件卻只列兩件。
  const hold = (ids, by) => { for (const j of s.jobs) j.card = { ...j.card, wait: ids.includes(j.id) ? { kind: 'notice', what: '甲', held_by: by } : null }; };
  s.when_met = { ...s.when_met, held: 3 };
  hold([421, 412], 'pace');
  assert.match(area().textContent, /有 2 件條件到了、還沒開始：#412、#421。用量超過每天進度，降下來就自己開始。/);
  hold([421], 'pace_turn');
  assert.match(area().textContent, /有 1 件條件到了、還沒開始：#421。.*下一次讀到用量就輪到它。/);
  hold([421, 412], 'pace_turn');
  assert.match(area().textContent, /下一次讀到用量就接著輪。/);
  hold([421], 'brand_new');
  assert.match(area().textContent, /還沒開始：#421。完成$/, '認不得的不寫原因');
  hold([], null);
  assert.ok(!area().textContent.includes('件條件到了'), '一件都沒有就不寫');
  hold([421], 'pace_unknown');
  assert.match(area().textContent, /還沒開始：#421。讀不到用量，先不自己開始。/);
  s.when_met.pace = { ...s.when_met.pace, why: 'cswap 沒回' };
  assert.match(area().textContent, /還沒開始：#421。讀不到用量：cswap 沒回/, '讀不到用量只講一次');
  s.when_met = null;
  assert.equal(autoArea(view, true, env), null);
});

test('〔工具自己合〕：收著只有那顆鈕；打開送相反的值，管哪幾個專案照後端列的寫；沒給就不畫', async () => {
  const fx = normal();
  const s = show(fx);
  const area = (open = true) => { const root = new El('div'); root.append(...ownArea(view, open, env).filter(Boolean)); return root; };
  assert.equal(area(false).querySelector('[data-button]'), null);
  assert.match(area(false).textContent, /^工具自己合：開/);
  const on = area().querySelector('[data-button="B103"]');
  assert.equal(on.attrs['aria-checked'], 'true');
  assert.match(area().textContent, /管 claude-config、foreman 兩個專案。〔開始〕和核准計畫照舊等你按/);
  assert.match(area().textContent, /這些專案的工作照舊等你按〔合併〕/);
  await press(on);
  assert.deepEqual(sent.map((b) => [b.action, b.job, b.input]), [['own_merge_set', null, { on: false }]]);
  // 關著：字跟著換、送出的是打開；只標了一個專案時不寫「兩個」。
  s.own_merge = { on: false, projects: ['foreman'] };
  assert.match(area(false).textContent, /^工具自己合：關/);
  assert.match(area().textContent, /管 foreman 一個專案。/);
  assert.match(area().textContent, /這個專案的工作照舊等你按/);
  await press(area().querySelector('[data-button="B103"]'));
  assert.deepEqual(sent.at(-1).input, { on: true });
  s.own_merge = { on: false, projects: [] };
  assert.match(area().textContent, /還沒有標成自己的工具的專案。〔開始〕/);
  assert.doesNotMatch(area().textContent, /管 還沒有/);
  // 沒配對：按不動、寫原因。
  show(fx, { paired: false });
  assert.ok(area().querySelectorAll('[data-button]').every((e) => e.disabled));
  view.snapshot.own_merge = null;
  assert.equal(ownArea(view, true, env), null);
});

test('等什麼、為什麼還沒開始，都寫得出來', () => {
  const day = Date.parse('2027-01-31T00:00:00+08:00');
  const w = (o) => waitText({ kind: 'outside', what: null, until: null, job: null, picked: null, held_by: null, ...o }, 'Asia/Taipei');
  assert.equal(w({ what: '設備到貨', picked: '延後' }), '你選了「延後」，等設備到貨。');
  assert.equal(w({ kind: 'notice', what: '主管看過' }), '等到主管看過。');
  assert.match(w({ kind: 'date', until: day }), /1\/31/);
  assert.equal(w({ kind: 'job', job: { id: 12, title: '乙' } }), '等「乙」做完。');
  const four = ['pace', 'pace_turn', 'pace_unknown', 'switch'].map((k) => { assert.ok(HELD_BY[k], k); return w({ what: '甲', held_by: k }); });
  assert.equal(new Set(four).size, 4);
  assert.ok(!/超過/.test(HELD_BY.pace_turn), '只是還沒輪到，不能寫成超過用量');
});

test('等很久以後的日期：到時重抓最多排一天後，不會馬上到點一直重抓', () => {
  assert.equal(dueDelay(60 * DAY, 0), DAY);
  assert.ok(dueDelay(5_000, 0) >= 5_000 && dueDelay(5_000, 0) < 10_000);
});

test('後端寫好整句原因的照原文，別種照舊有前綴', () => {
  assert.equal(resultText({ ok: false, error: 'refused', reason: 'told', raw: '已經併進 #12' }).text, '沒成功：已經併進 #12');
  assert.notEqual(resultText({ ok: false, error: 'refused', reason: 'failed', raw: '甲' }).text, '沒成功：甲');
});

const READY = { state: 'ready', branch: 'feat/pause', at: '/r', fetch: 'git fetch /r feat/pause:feat/pause', on_github: false, unsaved: false };
const PRESS = '到〔摘要〕按〔複製給編輯器的 AI〕';
const clipboard = (writeText) => Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { clipboard: { writeText } } });
const panel = (paused_work) => { globalThis.fetch = async () => ({ ok: true, status: 200, text: async () => JSON.stringify({ format: 4, ok: true, panel: { paused_work } }) }); };

test('〔到編輯器處理〕複製的是「接手 <編號>」：哪一種狀態都一樣，沒有編號的寫內部數字', () => {
  for (const [name, fx] of fixtures) for (const j of fx.snapshot.jobs) assert.equal(sessionText({ ...j, code: 'C1024' }), '接手 C1024', `${name} ${j.id}`);
  assert.equal(sessionText({ id: 412, place: 'this_week' }), '接手 412');
});

test('〔到編輯器處理〕按下去：暫停的多講一句怎麼把程式抓回來，沒有那顆可按的不講', async () => {
  let clip;
  clipboard(async (t) => { clip = t; });
  const go = async () => { clip = null; await press(byK(foot(443), 'session')); return [clip, foot(443).textContent]; };
  const start = async (paused_work) => { show(normal()); panel(paused_work); await loadJob(jobOf(443)); };
  for (const [paused_work, more] of [
    [READY, `已複製，貼到編輯器的對話。要把程式抓回編輯器改：${PRESS}`],
    [{ state: 'stopping' }, `已複製，貼到編輯器的對話。要把程式抓回編輯器改：等 AI 停好（約半分鐘），再${PRESS}`],
    [{ state: 'unknown', why: '這個專案現在沒有登記', at: null }, null],
    [null, null],
  ]) {
    await start(paused_work);
    const [text, said] = await go();
    assert.equal(text, '接手 443');
    if (more) assert.ok(said.includes(more), said);
    else { assert.match(said, /已複製，貼到編輯器的對話/); assert.ok(!said.includes('抓回編輯器'), said); }
  }
  // 設了等待的，條件到了由 foreman 接著做：不叫他抓回來。
  await start(READY);
  jobOf(443).card = { ...jobOf(443).card, wait: { kind: 'notice', what: '主管看過', held_by: null } };
  const [text, said] = await go();
  assert.equal(text, '接手 443');
  assert.ok(!said.includes('抓回編輯器'), said);
  // PR 已經合併的不會再改。
  await start(READY);
  jobOf(443).pr = { number: 7, state: 'merged', url: null };
  assert.ok(!(await go())[1].includes('抓回編輯器'));
  // 內容抓不到也照樣複製得到。
  await start(READY);
  globalThis.fetch = async () => { throw new Error('斷線'); };
  await loadJob(jobOf(443));
  assert.equal((await go())[0], '接手 443');
  // 剪貼簿寫不進去：整句印出來給他選。
  clipboard(async () => { throw new Error('不准'); });
  await start(READY);
  const failed = (await go())[1];
  assert.match(failed, /複製不了，請自己選起來：接手 443/);
  assert.ok(!failed.includes('抓回編輯器'), failed);
});

test('正在停下的說明開著：隔一會兒自己重抓，停好後那句跟著換；關掉說明就不再抓', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const settled = () => new Promise((ok) => setImmediate(ok));
  let asked = 0;
  let now = { state: 'stopping' };
  clipboard(async () => {});
  globalThis.fetch = async () => { asked++; return { ok: true, status: 200, text: async () => JSON.stringify({ format: 4, ok: true, panel: { paused_work: now } }) }; };
  const wait = async () => { foot(443); t.mock.timers.tick(SETTLE_MS); await settled(); };
  show(normal());
  await loadJob(jobOf(443));
  foot(443);
  foot(443);
  await wait();
  assert.equal(asked, 2, '重畫好幾次也只排一次');
  byK(foot(443), 'session').click();
  await settled();
  assert.match(foot(443).textContent, /等 AI 停好（約半分鐘）/);
  // 後端很慢：上一次還沒回來就不再送，那句先留著。
  const quick = globalThis.fetch;
  let free;
  globalThis.fetch = () => { asked++; return new Promise((ok) => { free = ok; }); };
  for (let i = 0; i < 3; i++) await wait();
  assert.equal(asked, 3, '同一時間只有一個在路上');
  assert.match(foot(443).textContent, /等 AI 停好（約半分鐘）/, '重抓途中不閃掉');
  globalThis.fetch = quick;
  free(await quick());
  await settled();
  asked = 2;
  now = { ...READY };
  await wait();
  assert.ok(foot(443).textContent.includes(`抓回編輯器改：${PRESS}`), '停好了不留「等 AI 停好」');
  await wait();
  assert.equal(asked, 3, '準備好了就不再抓');
  // 已經離開暫停（剛按〔繼續〕）而內容還在重抓：那句不留。
  globalThis.fetch = () => new Promise(() => {});
  Object.assign(jobOf(443), { place: 'this_week', version: jobOf(443).version + 1 });
  loadJob(jobOf(443));
  assert.ok(!foot(443).textContent.includes('抓回編輯器'), foot(443).textContent);
  Object.assign(jobOf(443), { place: 'paused' });
  globalThis.fetch = quick;
  now = { state: 'stopping' };
  await loadJob(jobOf(443));
  foot(443);
  forgetJob();
  t.mock.timers.tick(SETTLE_MS);
  await settled();
  assert.equal(asked, 4, '關掉說明就不再抓');
});

test('計時途中另有一次慢的重抓：同一時間只有一個在路上', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  show(normal());
  panel({ state: 'stopping' });
  await loadJob(jobOf(443));
  foot(443);
  t.mock.timers.tick(SETTLE_MS / 2);
  let asked = 0;
  globalThis.fetch = () => { asked++; return new Promise(() => {}); };
  loadJob(jobOf(443));
  foot(443);
  t.mock.timers.tick(SETTLE_MS);
  await new Promise((ok) => setImmediate(ok));
  assert.equal(asked, 1);
});

test('停在答題也能暫停：選項上寫明那題不留、留得住的是哪個', () => {
  show(normal());
  const j = jobOf(413);
  assert.equal(popped(413, 'wait')?.querySelector('[data-button="B22"]') ?? null, null, '後端沒給就不畫');
  j.buttons.B87 = { can: true };
  j.buttons.B22 = { can: true };
  const pop = () => popped(413, 'wait').querySelector('.pop').textContent;
  assert.match(pop(), /暫停這題不留，回來時 AI 從這一步重做/);
  assert.match(pop(), /要留著這題，選〔等你通知〕。$/);
  delete j.buttons.B87;
  assert.doesNotMatch(pop(), /等你通知/, '沒有那個選項就不叫他選');
  assert.doesNotMatch(popped(421, 'wait').textContent, /這題/, '不是停在答題的照舊');
});

test('改完成條件的框開著時，主要那顆變成一般樣子、照樣按得到', () => {
  const j = structuredClone(show(normal()).jobs.find((x) => x.id === 412));
  const draw = (above) => {
    const v = jobView(412);
    const parts = v.parts();
    if (above) parts.more.push(h('div', { class: 'crit-edit' }));
    return renderAct(jobOf(412), { ...v, parts: () => parts }, 'sum', env);
  };
  assert.ok(j.buttons.B14);
  assert.deepEqual(pri(draw(false)).map(codeOf), ['B14']);
  const open = draw(true);
  assert.deepEqual(pri(open), []);
  assert.ok(open.querySelector('[data-button="B14"]').classList.contains('go'));
});

test('原本在指揮線底下的，重新開啟會去哪說得對；指揮線結束了、不在底下的不寫', () => {
  const lane = { id: 9, kind: 'umbrella', place: 'this_week', state: 'working', title: '門市庫存上線' };
  const job = (o) => ({ id: 5, place: 'done', parent: { id: 9 }, buttons: { B90: { can: true } }, ...o });
  const say = (o, l = {}) => laneNote(job(o), { jobs: [{ ...lane, ...l }] });
  assert.equal(say(), '原本在指揮線「門市庫存上線」底下；重新開啟會另開一件，不會放在它底下。');
  assert.equal(say({ place: 'dropped' }), '原本在指揮線「門市庫存上線」底下；重新開啟後如果是另開一件，就不會放在它底下。');
  for (const none of [say({ parent: null }), say({ buttons: {} }), say({}, { state: 'finished' }), say({}, { place: 'dropped' }), say({}, { kind: 'normal' }), laneNote(job(), { jobs: [] })]) assert.equal(none, null);
  // 右側說明與已結束清單都寫。
  const s = show(normal());
  s.jobs.push({ ...lane, id: 9001 });
  jobOf(405).parent = { id: 9001, title: '' };
  assert.match(foot(405).textContent, /原本在指揮線「門市庫存上線」底下/);
  assert.match(reopenRow(jobOf(405), { up: true, snapshot: s }, env).textContent, /原本在指揮線「門市庫存上線」底下/);
});

// 重畫後照「按鈕編號＋data-item」找回焦點：少了 data-item 或重複，第二件按到一半焦點會跳到第一件，再按就合到別件。
test('清單與改版報告裡，好幾件都有的同一顆按鈕認得出是哪一件', async () => {
  const one = (root, want) => {
    const all = root.querySelectorAll('[data-button]').map((e) => [e.attrs['data-button'], e.attrs['data-item']]);
    for (const code of want) assert.ok(all.filter(([c]) => c === code).length > 1, `${code} 要有兩顆以上才驗得到`);
    assert.deepEqual(all.filter(([, item]) => !item), [], '沒寫是哪一件');
    assert.equal(new Set(all.map(String)).size, all.length, '有兩顆分不出來');
  };
  const draw = (key) => h('div', {}, otherView(key, view, 'Asia/Taipei', env).body('sum'));
  const s = show(structuredClone(fixtures.find(([n]) => n === 'wrap-up')[1]));
  one(draw('wrap'), ['B79', 'B10', 'B98', 'B99']);
  // 原本首頁那份同一批剩事不畫〔做好了〕〔不用做〕，照舊叫「最近劃掉的」；新面板叫「最近關掉的」。
  const old = h('div', {}, wrapRows(wrapOf(s), { up: true, snapshot: s, tz: 'Asia/Taipei', sel: null, isOpen: () => true, keep: () => {}, openJob: () => {} }));
  assert.equal(old.querySelectorAll('[data-button="B98"]').length, 0);
  assert.match(old.textContent, /最近劃掉的/);
  assert.doesNotMatch(draw('wrap').textContent, /最近劃掉的/);
  s.revisions = [{ id: 9, table: 'demo', title: '小表', from: 1, to: 2 }];
  const on = s.jobs.find((j) => j.buttons?.B24)?.buttons.B24;
  const it = (job, more) => ({ job, title: `工作 ${job}`, state: 'needs_you', verdict: 'move_on', old_cell: '甲', new_cell: '乙', ai: '沒變', ...more });
  const choices = [{ key: 'a', verdict: 'move_on', text: '換' }, { key: 'b', verdict: 'keep_old', text: '不換' }];
  const items = [it(1), it(2), it(3, { verdict: 'unsure', choices }), it(4, { verdict: 'unsure', choices })].map((x) => ({ ...x, buttons: { B61: on, B67: on } }));
  globalThis.fetch = async () => ({ ok: true, status: 200, text: async () => JSON.stringify({ format: 4, ok: true, revision_panel: { items } }) });
  openOther('rev:9');
  await new Promise((ok) => setTimeout(ok, 0));
  one(draw('rev:9'), ['B61', 'B67']);
});

test('討論交看法的題：都不先點好，〔全部照建議〕不送出，送出的那句寫每題選了什麼與沒回的；0 題不畫按鈕；〔談完了〕旁多一句', async () => {
  show(structuredClone(fixtures.find(([n]) => n === 'review')[1]));
  const q = (text, rec) => ({ text, options: [{ key: 'yes', text: '要', outcome: '開一件', recommended: rec === 'yes' }, { key: 'no', text: '先不做', outcome: '記下來', recommended: rec === 'no' }] });
  const panel = (opinion) => { globalThis.fetch = async () => ({ ok: true, status: 200, text: async () => JSON.stringify({ format: 4, ok: true, panel: { summary: { take: '全文', opinion }, chat: [] } }) }); };
  panel({ conclusion: '只有打錯字那項值得做', questions: [q('打錯字也找得到，要不要做？', 'yes'), q('用說的找書，要不要做？', 'no')] });
  await loadJob(jobOf(460));
  const block = () => opinionBlock(jobOf(460), jobView(460), env);
  const checked = (root) => root.all.filter((e) => e.attrs?.['aria-checked'] === 'true').length;
  assert.equal(checked(block()), 0, '不先點好');
  assert.equal(byK(block(), 'opn:send').disabled, true, '一題都沒選、框也空：停用');
  assert.match(foot(460).textContent, /這一版的 2 題還沒從這裡送出/);
  assert.match(foot(460).textContent, /〔談完了〕按兩下才送出/, '原本那句還在');
  byK(block(), 'opn:all').click();
  assert.equal(checked(block()), 2);
  assert.deepEqual(sent, [], '全部照建議只點起來，不送出');
  byK(block(), 'opn:1:no').click();
  byK(block(), 'opn:0:no').click();
  setDraft('take:460', '另外想問價錢');
  await press(byK(block(), 'opn:send'));
  assert.deepEqual(sent.map((b) => [b.button, b.input.text]), [['B20', '回你問的題：\n打錯字也找得到，要不要做？ → 先不做\n用說的找書，要不要做？ → 先不做\n\n另外想問價錢']]);
  assert.equal(jobView(460).data.chat.at(-1)?.text, sent[0].input.text, '跟〔回一句〕一樣，送出的那句接在對話最後');
  assert.equal(opinionReply([q('甲？', 'yes'), q('乙？\n', 'no')], { 0: 'yes' }), '回你問的題：\n甲？ → 要\n乙？ → 沒回（不算同意）', '頭尾換行不拆散一題一行');
  const wrapped = [{ text: '丙？', options: [{ key: 'a', text: '\n要\n', outcome: '', recommended: true }, { key: 'b', text: '不要', outcome: '', recommended: false }] }];
  assert.equal(opinionReply(wrapped, { 0: 'a' }), '回你問的題：\n丙？ → 要', '選項頭尾換行也去掉');
  panel({ conclusion: '不用換', questions: [] });
  jobOf(460).version += 1;
  await loadJob(jobOf(460));
  assert.match(block().textContent, /這次沒有要你決定的/);
  assert.equal(byK(block(), 'opn:send'), null);
  assert.doesNotMatch(foot(460).textContent, /還沒從這裡送出/);
  // 換了一版、面板還在重抓：畫的還是上一版的題，〔送出選的〕跟〔談完了〕一樣先按不動。
  panel({ conclusion: '舊的', questions: [q('舊題？', 'yes')] });
  jobOf(460).version += 1;
  await loadJob(jobOf(460));
  // 框裡先打字：不然〔送出選的〕本來就因為沒選也沒打字而停用，測不出重抓時的停用。
  setDraft('take:460', '有打字');
  assert.equal(byK(block(), 'opn:send').disabled, false, '有打字、面板抓好了：按得動');
  globalThis.fetch = () => new Promise(() => {});
  jobOf(460).version += 1;
  loadJob(jobOf(460));
  assert.equal(jobView(460).state, 'loading');
  for (const k of ['opn:send', 'opn:all', 'opn:0:yes']) assert.equal(byK(block(), k).disabled, true, `${k} 重抓中按不動`);
});

// 停下後另一個 AI 還在查原因（checking）：分組在做組，點開的按鈕照等你的失敗卡給，〔重試〕（B21）照樣按得到。
test('另一個 AI 在查停下的原因：點開的按鈕跟停下等你時一樣，有〔重試〕', () => {
  const fx = structuredClone(fixtures.find(([n]) => n === 'trouble')[1]);
  show(fx);
  const parts = jobView(471).parts();
  assert.equal(parts.kind, 'failed');
  assert.ok(parts.line.map(codeOf).includes('B21'));
  // 跟同一件已經列給你（failed）時給的一樣。
  Object.assign(jobOf(471), { state: 'failed', version: jobOf(471).version + 1 });
  assert.deepEqual(parts.line.map(codeOf), jobView(471).parts().line.map(codeOf));
});

// 總表那一列：在做組，寫另一個 AI 在查、最晚幾點有結果；沒有紅色「失敗了」標籤，也不寫多久沒動。
test('另一個 AI 在查停下的原因：總表那列沒有類別標籤，寫最晚幾點有結果、不寫多久沒動', async () => {
  const { jobRow } = await import('../js/rows.js');
  const fx = structuredClone(fixtures.find(([n]) => n === 'trouble')[1]);
  const s = show(fx);
  const ctx = { up: true, snapshot: s, now: fx.now, tz: 'Asia/Taipei', isOpen: () => false, toggle() {}, keep() {}, children: {}, above: {}, sel: null, openJob() {}, openRev() {}, openReport() {}, reveal: null };
  const row = jobRow(jobOf(471), 'working', ctx);
  assert.equal(row.querySelector('.kind'), null);
  assert.equal(row.querySelector('[data-ago]'), null);
  assert.equal(row.querySelector('.l2').textContent.includes('另一個 AI 在查停下的原因'), true);
  assert.match(row.querySelector('.right').textContent, /^最晚 \d\d:\d\d 有結果/);
  // 同一件列給你之後才有紅色標籤。
  const failed = jobRow({ ...jobOf(471), state: 'failed' }, 'you', ctx);
  assert.equal(failed.querySelector('.kind')?.textContent, '失敗了');
});

// 按兩下的按鈕第一下之後不移位（真的位置由 web-check-work.mjs 量；這裡守排的順序與留位置的那格在不在）。
const kidIndex = (root, pred) => root.kids.findIndex((k) => k instanceof El && (pred(k) || k.all.some(pred)));

test('〔更多〕裡按第一下〔放棄〕：原因框排在那排按鈕上面，浮框往上長、按鈕不被推走', async () => {
  show(normal());
  closePop();
  byK(foot(470), 'pop:more').click();
  await press(foot(470).querySelector('[data-button="B23"]'));
  const pop = foot(470).querySelector('.pop');
  const reason = kidIndex(pop, (e) => e.classList.contains('reason'));
  const btn = kidIndex(pop, (e) => e.attrs['data-button'] === 'B23');
  assert.ok(reason >= 0, '按第一下後有原因框');
  assert.ok(reason < btn, `原因框（第 ${reason} 格）要在〔放棄〕那排（第 ${btn} 格）前面`);
});

test('按第一下收掉的結果字與提醒：那一行還在、帶著舊字留位置，底部那塊不縮', async () => {
  show(normal());
  const j = jobOf(470);
  // 提醒：「先寫一句」之後他改了那格，提醒收掉但留位置。
  setDraft('chat:470', '');
  (await import('../js/act.js')).hint(j, '你打的字還沒送出', 'chat:470');
  setDraft('chat:470', '改了');
  const tip = foot(470).querySelector('[data-room="你打的字還沒送出"]');
  assert.ok(tip, '提醒收掉時那行還在');
  assert.equal(tip.textContent, '');
  // 結果字：上一顆成功的「完成」，按別顆第一下時收掉，那格照樣畫出來。
  await press(popped(421, 'wait').querySelector('[data-button="B22"]'));
  const done = resultFor(421);
  assert.equal(done?.phase, 'ok');
  const b23 = () => foot(421).querySelector('[data-button="B23"]') ?? popped(421, 'more').querySelector('[data-button="B23"]');
  await press(b23());
  const said = foot(421).querySelector(`[data-room="${done.text}"]`);
  assert.ok(said, '收掉的結果字那格還在');
  assert.equal(said.textContent, '');
});

test('做到好開著時「做到好中」與〔停〕排在〔更多〕後面；沒開時照原位', () => {
  show(normal());
  const acts = () => foot(421).querySelector('.acts');
  const off = acts();
  assert.equal(off.querySelector('.thr-on'), null);
  assert.ok(kidIndex(off, (e) => e.attrs['data-button'] === 'B83') < kidIndex(off, (e) => e.attrs['data-k'] === 'pop:more'));
  jobOf(421).through = { at: view.now - DAY / 24, stopped: null };
  const on = acts();
  const box = on.querySelector('.thr-on');
  assert.ok(box, '開著時有 .thr-on');
  assert.ok(box.querySelector('[data-button="B83"]'), '〔停〕在 .thr-on 裡');
  assert.match(box.textContent, /做到好中/);
  assert.ok(on.kids.indexOf(box) > kidIndex(on, (e) => e.attrs['data-k'] === 'pop:more'), '排在〔更多〕後面');
  assert.ok(on.kids.indexOf(box) < kidIndex(on, (e) => e.attrs['data-k'] === 'session'), '〔到編輯器處理〕緊接在後');
  // 停下來、後端沒給〔停〕（暫停、已結束）：沒東西可搬，不畫空的靠右框把〔到編輯器處理〕擠走。
  jobOf(421).through = { at: view.now - DAY / 24, stopped: { why: 'look_first' } };
  delete jobOf(421).buttons.B83;
  assert.equal(acts().querySelector('.thr-on'), null);
});
