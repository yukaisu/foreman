// 每日整理那份清單（lists.js 的 openList、digestBody、digestRow）接的線：停在哪天、什麼時候送「看過」、按鈕送什麼、
// 沒開成怎麼辦、上面那行說明。
// 假的部分：document 只有這支用得到的那幾樣（畫出來的東西讀 textContent），後端的回應手寫。
// 守不到：排版、真瀏覽器的焦點與捲動（web-check 與截圖看）。
import { beforeEach, test } from 'node:test';
import assert from 'node:assert/strict';
import { cssEscape } from './css-escape.mjs';

class El {
  constructor(tag) {
    Object.assign(this, { tag, kids: [], attrs: {}, on: {}, dataset: {}, hidden: false, scrollTop: 0 });
    const names = new Set();
    this.classList = { add: (x) => names.add(x), remove: (x) => names.delete(x), contains: (x) => names.has(x), toggle() {} };
  }
  setAttribute(k, v) { this.attrs[k] = v; }
  toggleAttribute(k, v) { if (v) this.attrs[k] = ''; else delete this.attrs[k]; }
  addEventListener(e, f) { this.on[e] = f; }
  removeEventListener() {}
  append(...c) { this.kids.push(...c); }
  replaceChildren(...c) { this.kids = [...c]; }
  querySelector() { return null; }
  querySelectorAll() { return []; }
  contains() { return false; }
  focus() {}
  getClientRects() { return []; }
  get textContent() { return this.text ?? this.kids.map((k) => k.textContent).join(''); }
  find(f) { return [f(this) ? this : null, ...this.kids.flatMap((k) => (k.find ? k.find(f) : []))].filter(Boolean); }
}
const ids = {};
globalThis.CSS = { escape: cssEscape };
globalThis.document = {
  createElement: (t) => new El(t), createElementNS: (_, t) => new El(t), createTextNode: (t) => ({ textContent: t }),
  getElementById: (i) => (ids[i] ??= new El('div')), querySelector: () => null, querySelectorAll: () => [], addEventListener() {}, activeElement: null,
};
globalThis.window = { matchMedia: () => ({ matches: false }), scrollTo() {}, addEventListener() {} };

// 面板的回應：日期 → digest_panel；沒列的回後端出錯。asked 是要過哪幾天。
let panels = {};
const asked = [];
globalThis.fetch = async (url) => {
  const date = /digest=([^&]+)/.exec(String(url))[1];
  asked.push(date);
  const got = panels[date] ? { format: 4, ok: true, digest_panel: { date, days: Object.keys(panels), note: null, ...panels[date] } } : { format: 4, ok: false, error: 'server', raw: '壞了' };
  return { ok: true, status: 200, text: async () => JSON.stringify(got) };
};

const { openList, setupLists } = await import('../js/lists.js');
const { closePanel, redrawPanel, setupPanel, showTab } = await import('../js/panel.js');
const { resetAct, setupAct } = await import('../js/act.js');

const OK = { format: 4, ok: true, job: null };
let view;
let reply;
const sent = [];
setupPanel(() => {});
setupLists({ getView: () => view, redraw: redrawPanel, reload: async () => {} });

// 每支測試用自己的日期：lists.js 抓過的內容留在模組裡，清不掉。
beforeEach(() => {
  closePanel();
  resetAct();
  sent.length = 0;
  asked.length = 0;
  panels = {};
  reply = OK;
  setupAct({ getView: () => view, redraw: redrawPanel, reload: async () => {}, send: async (b) => { sent.push(b); return reply; } });
});

const show = (digest) => { view = { transport: 'up', now: Date.now(), snapshot: { paired: true, buttons_open: true, jobs: [], digest } }; };
const wait = () => new Promise((ok) => setTimeout(ok, 20));
const open = async () => { openList('digest', { fresh: true }); await wait(); };
const text = () => ids.panel.textContent;
const seen = () => sent.filter((b) => b.action === 'digest_seen').map((b) => b.input.date);
const item = (over = {}) => ({ id: 1, title: '甲', source: '重點', text: '內文<b>粗</b>', url: 'javascript:alert(1)', reaction: null, fun: false, known: false, taken: null, buttons: { B49: { can: true }, B54: { can: true } }, ...over });
const press = async (key) => {
  ids.panel.find((e) => e.attrs?.['data-item'] === key)[0].on.click();
  await wait();
  return sent.at(-1).input;
};

test('從左欄點都停在最新那天；拿到內容才送看過，送的是畫面上那天，同一天只送一次', async () => {
  const [old, fresh] = ['2026-12-08', '2026-12-09'];
  show({ date: old, count: 1, seen: false, note: null });
  await open();
  assert.match(text(), /拿不到這件的內容/);
  assert.deepEqual(seen(), [], '拿不到內容不送');

  panels = { [old]: { items: [item()] } };
  await open();
  assert.deepEqual(seen(), [old]);
  assert.match(text(), /內文<b>粗<\/b>/, '外面來的字當字印');
  assert.equal(ids.panel.find((e) => e.tag === 'a').length, 0, '網址不是連結');

  // 清單還開在舊的那天，出了新的一天。
  panels = { [fresh]: { items: [item({ id: 2, title: '新的' })] }, [old]: { items: [item()] } };
  view.snapshot.digest = { date: fresh, count: 1, seen: false, note: null };
  await open();
  assert.match(text(), /新的/);
  assert.deepEqual(seen(), [old, fresh]);
  showTab(old);
  await wait();
  assert.match(text(), /甲/);
  await open();
  assert.match(text(), /新的/, '停在別天時再點也換回最新');
  assert.deepEqual(seen(), [old, fresh], '同一天不重複送');
});

test('切到還沒看過的別天：送的是那天，不是最新那天', async () => {
  const [before, latest] = ['2026-07-01', '2026-07-02'];
  panels = { [latest]: { items: [item()] }, [before]: { items: [item()] } };
  show({ date: latest, count: 1, seen: false, note: null });
  await open();
  showTab(before);
  await wait();
  assert.deepEqual(seen(), [latest, before]);
});

test('上面那行：今天的還沒出只寫在最新那天；那天自己的另寫一行，有寫就不寫「這天沒有東西」', async () => {
  const [latest, before] = ['2026-11-02', '2026-11-01'];
  panels = { [latest]: { items: [item()], note: '另有 3 則掃過但沒選。' }, [before]: { items: [], note: null } };
  show({ date: latest, count: 1, seen: true, note: '今天的還沒出。' });
  await open();
  assert.match(text(), /今天的還沒出。.*另有 3 則掃過但沒選。/);
  showTab(before);
  await wait();
  assert.doesNotMatch(text(), /還沒出|另有/);
  assert.match(text(), /這天沒有東西/);

  closePanel();
  show({ date: null, count: 0, seen: true, note: '找不到放每日整理的資料夾：/x。' });
  await open();
  assert.match(text(), /找不到放每日整理的資料夾：\/x。/);
  assert.doesNotMatch(text(), /還沒有每日整理/);
  closePanel();
  show(null);
  await open();
  assert.match(text(), /還沒有每日整理。/);
});

test('那天的檔壞掉時不送看過：檔修好、同一頁再點左欄才送，黃點才消得掉', async () => {
  const day = '2026-10-01';
  panels = { [day]: { items: [], note: '10/1 的每日整理讀不了：內容壞了。' } };
  show({ date: day, count: 0, seen: true, note: null });
  await open();
  assert.match(text(), /讀不了/);
  assert.doesNotMatch(text(), /這天沒有東西/);
  assert.deepEqual(seen(), []);
  panels = { [day]: { items: [item()] } };
  view.snapshot.digest = { date: day, count: 1, seen: false, note: null };
  await open();
  assert.deepEqual(seen(), [day]);
});

test('反應鈕送的是按完要開還是關；〔現在就想試〕真的新開一件才寫放在哪，加進那天那件的寫加進哪件', async () => {
  const day = '2026-09-01';
  panels = { [day]: { items: [item({ reaction: 'now', fun: true })] } };
  show({ date: day, count: 1, seen: true, note: null });
  await open();
  assert.deepEqual(await press('1-now'), { item: 1, reaction: 'now', on: false });
  assert.match(text(), /完成/);
  assert.doesNotMatch(text(), /已放到/, '回應沒有工作：沒有新開');
  assert.deepEqual(await press('1-fun'), { item: 1, reaction: 'fun', on: false });
  assert.deepEqual(await press('1-later'), { item: 1, reaction: 'later', on: true });
  panels = { [day]: { items: [item()] } };
  await open();
  reply = { ...OK, job: { id: 77, title: 'x', place: 'later' } };
  assert.deepEqual(await press('1-now'), { item: 1, reaction: 'now', on: true });
  assert.match(text(), /已放到「以後」，按〔開始〕才會查/);
  // 加進那天已經開的那件：寫加進哪件，不寫成新開。
  panels = { [day]: { items: [item()] } };
  await open();
  reply = { ...OK, job: { id: 78, title: '看看 2 則值不值得用', place: 'later' }, joined: true };
  await press('1-now');
  assert.match(text(), /已加進那天的那件（#78），跟那天其他幾則一起談/);
  assert.doesNotMatch(text(), /已放到/);
});

test('〔現在就想試〕〔變成工作〕沒開成：寫原因，也重抓那天（反應可能已經記下了）', async () => {
  const day = '2026-08-01';
  panels = { [day]: { items: [item()] } };
  show({ date: day, count: 1, seen: true, note: null });
  await open();
  for (const [key, reaction] of [['1-now', 'now'], ['1-job', 'later']]) {
    reply = { format: 4, ok: false, error: 'server', raw: `沒開成 ${key}` };
    panels = { [day]: { items: [item({ reaction })] } };
    const before = asked.length;
    await press(key);
    assert.equal(asked.length, before + 1, `${key} 沒重抓`);
    assert.match(text(), new RegExp(`沒開成 ${key}`));
    const lit = ids.panel.find((e) => e.attrs?.['aria-pressed'] === 'true').map((e) => e.attrs['data-item']);
    assert.deepEqual(lit, [`1-${reaction}`], '記下的那顆照實亮著');
  }
});
