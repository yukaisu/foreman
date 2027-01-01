// 新面板最上面提醒的〔複製〕（work-view.js 的 renderAlerts）：按了寫「複製好了」，兩秒後回〔複製〕；同一則兩秒內再按，從第二次重算。
// 假的部分：document 只有這支用得到的那幾樣；剪貼簿一律寫得進去；setTimeout 用 node 的 mock.timers。
// 守不到：真瀏覽器的剪貼簿、按鈕樣子（web-check-work.mjs 在真瀏覽器守）。
import { mock, test } from 'node:test';
import assert from 'node:assert/strict';

class El {
  constructor(tag) {
    Object.assign(this, { tag, kids: [], attrs: {}, on: {} });
  }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  toggleAttribute(k, v) { if (v) this.attrs[k] = ''; else delete this.attrs[k]; }
  addEventListener(ev, fn) { this.on[ev] = fn; }
  append(...c) { this.kids.push(...c); }
  replaceChildren(...c) { this.kids = [...c]; }
  get all() { return this.kids.flatMap((k) => (k instanceof El ? [k, ...k.all] : [])); }
  get textContent() { return this.kids.map((k) => k.textContent).join(''); }
}
const alerts = new El('div');
globalThis.document = {
  createElement: (t) => new El(t), createElementNS: (_, t) => new El(t), createTextNode: (t) => ({ textContent: t }),
  getElementById: (i) => (i === 'alerts' ? alerts : null), querySelector: () => null, addEventListener() {}, body: new El('body'), activeElement: null,
};
globalThis.window = { matchMedia: () => ({ matches: false }), scrollTo() {} };
const copiedText = [];
Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { clipboard: { writeText: async (t) => { copiedText.push(t); } } } });

const { renderAlerts } = await import('../js/work-view.js');

const lines = [{ kind: 'health', key: 'health:0', bold: '系統提醒：', text: '備份沒做成，跑 `foreman backup --now` 再試一次', link: false, refresh: false }];
const env = { prevent: () => '#', on: { repaint: () => renderAlerts(lines, env), retry() {} } };
const copyBtn = () => alerts.all.find((e) => e.attrs['data-k'] === 'copy:health:0');
const label = () => copyBtn().textContent;
// 按鈕的 click 回傳 copy 的 promise：等它做完（寫進剪貼簿、排好計時器）才往下。
const press = () => copyBtn().on.click();

test('按〔複製〕寫「複製好了」，兩秒後回〔複製〕；兩秒內再按從第二次重算', async () => {
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    renderAlerts(lines, env);
    assert.equal(label(), '複製');
    await press();
    assert.deepEqual(copiedText, ['系統提醒：備份沒做成，跑 `foreman backup --now` 再試一次'], '複製整則');
    assert.equal(label(), '複製好了');
    mock.timers.tick(1_500);
    assert.equal(label(), '複製好了', '還沒到兩秒');
    await press();
    // 離第一下已經 2.5 秒、離第二下 1 秒：第一下的計時器要已經取消，不然這裡就回〔複製〕了。
    mock.timers.tick(1_000);
    assert.equal(label(), '複製好了', '第二下之後還沒到兩秒，不該被第一下的計時器拿掉');
    mock.timers.tick(1_000);
    assert.equal(label(), '複製', '第二下之後兩秒該回〔複製〕');
  } finally {
    mock.timers.reset();
  }
});
