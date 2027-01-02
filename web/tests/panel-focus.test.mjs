// 原本首頁的右側面板（panel.js）重畫後找回焦點：選項、項目、麵包屑的字裡有雙引號也找得到、不丟錯。
// 假的部分：document 只有這支用得到的那幾樣；選擇器照 CSS 規則解析（css-escape.mjs）。
// 守不到：真瀏覽器的焦點與捲動（web-check 看）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { attrsOf, cssEscape } from './css-escape.mjs';

class El {
  constructor(tag) {
    Object.assign(this, { tag, kids: [], attrs: {}, dataset: {}, hidden: false, scrollTop: 0, disabled: false });
    this.classList = { add() {}, remove() {}, contains: (x) => (this.attrs.class ?? '').split(' ').includes(x), toggle() {} };
  }
  setAttribute(k, v) { this.attrs[k] = String(v); if (k === 'id') this.id = v; if (k.startsWith('data-')) this.dataset[k.slice(5)] = String(v); }
  toggleAttribute(k, v) { if (v) this.attrs[k] = ''; else delete this.attrs[k]; }
  addEventListener() {}
  append(...c) { this.kids.push(...c); }
  // 換掉的那顆有焦點時，焦點掉回最外層，跟瀏覽器一樣。
  replaceChildren(...c) { if (this.all.includes(document.activeElement)) document.activeElement = document.body; this.kids = [...c]; }
  get all() { return this.kids.flatMap((k) => (k instanceof El ? [k, ...k.all] : [])); }
  contains(el) { return this.all.includes(el); }
  querySelector(sel) {
    if (!sel.startsWith('[')) return this.all.find((e) => sel.split(' ').at(-1) === `.${e.attrs.class}`) ?? null;
    const want = attrsOf(sel);
    return this.all.find((e) => want.every(([k, v]) => e.attrs[k] === v)) ?? null;
  }
  focus() { document.activeElement = this; }
}
const ids = { lay: new El('div'), panel: new El('div') };
globalThis.CSS = { escape: cssEscape };
globalThis.document = {
  createElement: (t) => new El(t), createElementNS: (_, t) => new El(t), createTextNode: (t) => ({ textContent: t }),
  getElementById: (i) => ids[i] ?? null, querySelector: () => null, addEventListener() {}, body: new El('body'), activeElement: null,
};
globalThis.window = { matchMedia: () => ({ matches: false }), scrollTo() {} };

const { h } = await import('../js/dom.js');
const { openPanel, redrawPanel } = await import('../js/panel.js');

const NASTY = ['a"b', 'a\\', '"] [x="', '1 天', '-', '選「甲」\n乙'];

test('解析那支自己：跳脫過的還原得回來，沒跳脫的丟錯', () => {
  for (const s of NASTY) assert.deepEqual(attrsOf(`[data-x="${cssEscape(s)}"]`), [['data-x', s]]);
  assert.throws(() => attrsOf('[data-x="a"b"]'), SyntaxError);
});

test('焦點在代號有雙引號的那顆時重畫：不丟錯，焦點回到同一顆', () => {
  for (const attr of ['data-option', 'data-item']) {
    for (const key of NASTY) {
      const body = () => ['別顆', key].map((k) => h('button', { 'data-button': 'B12', [attr]: k }, k));
      openPanel({ key: `job:${attr}${key}`, crumbs: ['甲'], tabs: [], body });
      const was = ids.panel.all.find((e) => e.attrs[attr] === key);
      was.focus();
      redrawPanel();
      const now = document.activeElement;
      assert.notEqual(now, was, '真的重畫過');
      assert.equal(now.attrs?.[attr], key, `${attr} ${key}`);
    }
  }
});

test('焦點在麵包屑、名字有雙引號時重畫：焦點回到那一段', () => {
  openPanel({ key: 'job:crumb', crumbs: [{ text: '子專案 "A"', onClick() {} }, '乙'], tabs: [], body: () => h('p', {}, '內容') });
  ids.panel.all.find((e) => e.attrs['data-crumb']).focus();
  redrawPanel();
  assert.equal(document.activeElement.attrs?.['data-crumb'], '子專案 "A"');
});

test('焦點在內文的產出檔名時重畫：回到那個字；那一頁沒有它了就落到面板標題', () => {
  const name = '對 "照" 表.md';
  let there = true;
  const body = () => (there ? h('code', { role: 'button', tabindex: 0, 'data-file': name }, name) : h('p', {}, '檔案內容'));
  openPanel({ key: 'job:fref', crumbs: ['甲'], tabs: [], body });
  const was = ids.panel.all.find((e) => e.attrs['data-file']);
  was.focus();
  redrawPanel();
  assert.notEqual(document.activeElement, was, '真的重畫過');
  assert.equal(document.activeElement.attrs?.['data-file'], name);
  there = false;
  // 假的 document 用編號只找得到外框：這裡補一個面板標題讓它找。
  const title = (ids['panel-title'] = new El('h2'));
  redrawPanel();
  delete ids['panel-title'];
  assert.equal(document.activeElement, title);
});
