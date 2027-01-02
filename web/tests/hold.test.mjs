// 按著時先不重畫那支（hold.js）：什麼算按著、什麼算結束、欠著的什麼時候補。
// 假的部分：document 與 window 用 EventTarget，事件只帶用得到的欄位；計時器用 node 的 mock.timers。
// 守不到：真的瀏覽器按下與放開之間換掉按鈕會怎樣、手指與空白鍵實際發哪些事件（web-check 在真瀏覽器按）。
import { test, beforeEach, mock } from 'node:test';
import assert from 'node:assert/strict';
import { later, LONGEST_MS, NO_CLICK_MS, painters, setupHold } from '../js/hold.js';

const doc = new EventTarget();
const win = new EventTarget();
setupHold(doc, win);

// 只比程式裡寫的那串選擇器有沒有這一種：真的 closest 由瀏覽器檢查守。
const kind = (name) => ({ closest: (sel) => (sel.split(', ').includes(name) ? {} : null) });
const button = kind('button');
const plain = { closest: () => null };
function fire(on, type, fields = {}) {
  const e = new Event(type);
  for (const [k, v] of Object.entries({ target: button, button: 0, isPrimary: true, pointerId: 1, buttons: 1, ...fields })) Object.defineProperty(e, k, { value: v });
  on.dispatchEvent(e);
}
const down = (f) => fire(doc, 'pointerdown', f);
const up = (f) => fire(doc, 'pointerup', f);
const click = () => fire(doc, 'click');
const space = (type, f) => fire(doc, type, { key: ' ', ...f });

let drawn;
// 跟畫面那幾個入口同一種寫法：正按著就先記下，不然馬上畫。
const redraw = (key = 'all') => {
  if (!later(key, () => redraw(key))) drawn.push(key);
};

beforeEach(() => {
  // 上一條留下的按著狀態先放掉，要在換掉假計時器之前：舊的計時器拿到新的那組去取消，會弄亂新的。
  fire(win, 'blur');
  mock.timers.reset();
  mock.timers.enable({ apis: ['setTimeout'] });
  drawn = [];
});

test('沒按著：馬上畫', () => {
  redraw();
  assert.deepEqual(drawn, ['all']);
});

test('按著時不畫，那一下處理完才補畫一次', () => {
  down();
  redraw();
  redraw();
  assert.deepEqual(drawn, [], '按著時');
  up();
  assert.deepEqual(drawn, [], '放開當下還在等 click：手指的 click 晚一拍才來');
  click();
  assert.deepEqual(drawn, [], 'click 還在一層層往下傳，這時畫會把那顆換掉');
  mock.timers.tick(0);
  assert.deepEqual(drawn, ['all']);
  mock.timers.tick(LONGEST_MS * 2);
  assert.deepEqual(drawn, ['all'], '之後不會再補一次');
});

test('那顆自己的處理叫的重畫不用等：click 一來先放手', () => {
  const own = () => redraw('own');
  doc.addEventListener('click', own);
  down();
  up();
  click();
  doc.removeEventListener('click', own);
  assert.deepEqual(drawn, ['own']);
});

test('放開後沒等到 click（拖到別處放開）：滿 300 毫秒補畫', () => {
  down();
  redraw();
  up();
  mock.timers.tick(NO_CLICK_MS - 1);
  assert.deepEqual(drawn, []);
  mock.timers.tick(1);
  assert.deepEqual(drawn, ['all']);
});

// 瀏覽器沒說「放開了」的四種：馬上補畫。
const endings = {
  手指被捲動取消: () => fire(doc, 'pointercancel'),
  切到別的視窗: () => fire(win, 'blur'),
  切走分頁: () => fire(doc, 'visibilitychange'),
  滑鼠回來時已經沒按著: () => fire(doc, 'pointermove', { buttons: 0 }),
};
for (const [what, end] of Object.entries(endings)) {
  test(`${what}：馬上補畫，之後恢復平常`, () => {
    down();
    redraw();
    assert.deepEqual(drawn, []);
    end();
    assert.deepEqual(drawn, ['all']);
    redraw();
    assert.deepEqual(drawn, ['all', 'all']);
  });
}

test('還按著時滑鼠移動、別根手指放開或取消：都不算結束', () => {
  down();
  redraw();
  fire(doc, 'pointermove');
  up({ pointerId: 2 });
  fire(doc, 'pointercancel', { pointerId: 2 });
  mock.timers.tick(NO_CLICK_MS);
  assert.deepEqual(drawn, []);
});

test('一直沒放：滿 10 秒補畫', () => {
  down();
  redraw();
  mock.timers.tick(LONGEST_MS - 1);
  assert.deepEqual(drawn, []);
  mock.timers.tick(1);
  assert.deepEqual(drawn, ['all']);
});

test('空白鍵：按下到放開、click 處理完才補畫；按住一直重送不會重算 10 秒', () => {
  space('keydown');
  redraw();
  space('keyup');
  click();
  assert.deepEqual(drawn, []);
  mock.timers.tick(0);
  assert.deepEqual(drawn, ['all']);

  space('keydown');
  redraw();
  mock.timers.tick(LONGEST_MS - 1);
  space('keydown', { repeat: true });
  mock.timers.tick(1);
  assert.deepEqual(drawn, ['all', 'all']);
});

test('不是在按按鈕的不等：一般文字上、右鍵、第二根手指、在格子裡打空白、按 Enter', () => {
  const others = [
    () => down({ target: plain }),
    () => down({ button: 2 }),
    () => down({ isPrimary: false }),
    () => space('keydown', { target: plain }),
    () => fire(doc, 'keydown', { key: 'Enter' }),
  ];
  others.forEach((begin, i) => {
    begin();
    redraw();
    assert.equal(drawn.length, i + 1, `第 ${i + 1} 種`);
  });
});

test('放開後在等 click 時又按下另一顆：按下當口不畫，等第二顆的 click', () => {
  down();
  redraw();
  up();
  mock.timers.tick(NO_CLICK_MS - 1);
  down();
  assert.deepEqual(drawn, [], '這時畫會把正要按的那顆換掉');
  mock.timers.tick(1);
  assert.deepEqual(drawn, [], '第一顆的 300 毫秒不算在第二顆頭上');
  up();
  click();
  mock.timers.tick(0);
  assert.deepEqual(drawn, ['all']);
});

test('click 剛處理完、還沒補畫就又按下：留到第二下處理完', () => {
  down();
  redraw();
  up();
  click();
  down();
  mock.timers.tick(0);
  assert.deepEqual(drawn, []);
  up();
  click();
  mock.timers.tick(0);
  assert.deepEqual(drawn, ['all']);
});

test('內文裡當按鈕用的字（role="button" 的產出檔名）按著時也不重畫', () => {
  down({ target: kind('[role="button"]') });
  redraw();
  assert.deepEqual(drawn, []);
});

test('按得下去的五種都算：按鈕、連結、摺疊標題、勾選框與它的字', () => {
  for (const name of ['button', 'a[href]', 'summary', 'label', 'input[type="checkbox"]']) {
    drawn = [];
    down({ target: kind(name) });
    redraw();
    assert.deepEqual(drawn, [], name);
    fire(win, 'blur');
  }
});

test('不相干的動作不算放開：別的指標移動、放開後 click 前的滑鼠移動、放開別的鍵', () => {
  down();
  redraw();
  fire(doc, 'pointermove', { pointerId: 2, buttons: 0 });
  space('keyup');
  mock.timers.tick(NO_CLICK_MS);
  assert.deepEqual(drawn, [], '手指還按著');
  up();
  fire(doc, 'pointermove', { buttons: 0 });
  assert.deepEqual(drawn, [], 'click 還沒到');
  click();
  mock.timers.tick(0);
  assert.deepEqual(drawn, ['all']);

  space('keydown');
  redraw();
  fire(doc, 'keyup', { key: 'a' });
  mock.timers.tick(NO_CLICK_MS);
  assert.deepEqual(drawn, ['all'], '空白鍵還按著');
});

test('上一次按的不影響下一次：10 秒重新算，補過的不再補', () => {
  down();
  redraw();
  up();
  click();
  mock.timers.tick(LONGEST_MS - 1000);
  assert.deepEqual(drawn, ['all']);
  down();
  redraw('panel');
  mock.timers.tick(1000);
  assert.deepEqual(drawn, ['all'], '上一次的 10 秒不算在這次頭上');
  up();
  click();
  mock.timers.tick(0);
  assert.deepEqual(drawn, ['all', 'panel']);
});

// 選字選到一半。那一格用 EventTarget 上掛的欄位代替：還在不在畫面上、焦點在不在它身上。
const box = () => { const el = { isConnected: true, closest: () => null, ownerDocument: {} }; el.ownerDocument.activeElement = el; return el; };
const ime = (type, target, f = {}) => fire(doc, type, { target, isComposing: type !== 'compositionend', ...f });

test('選字選到一半不畫，選完下一輪才補畫一次', () => {
  const el = box();
  ime('compositionstart', el);
  redraw();
  ime('compositionupdate', el);
  ime('input', el);
  redraw();
  mock.timers.tick(LONGEST_MS - 1);
  assert.deepEqual(drawn, []);
  ime('compositionend', el);
  assert.deepEqual(drawn, [], '那一格的 input 事件還沒來，草稿還沒存');
  mock.timers.tick(0);
  assert.deepEqual(drawn, ['all']);
  redraw();
  assert.deepEqual(drawn, ['all', 'all'], '之後照常');
});

test('選字的那一格被拿掉、焦點移走：馬上照常畫', () => {
  for (const gone of [(el) => { el.isConnected = false; }, (el) => { el.ownerDocument.activeElement = null; }]) {
    drawn = [];
    const el = box();
    ime('compositionstart', el);
    gone(el);
    redraw();
    assert.deepEqual(drawn, ['all']);
    ime('compositionend', el);
  }
});

test('選字停著不動滿 10 秒補畫；有動就重算', () => {
  const el = box();
  ime('compositionstart', el);
  redraw();
  mock.timers.tick(LONGEST_MS - 1);
  ime('compositionupdate', el);
  mock.timers.tick(LONGEST_MS - 1);
  assert.deepEqual(drawn, []);
  mock.timers.tick(1);
  mock.timers.tick(0);
  assert.deepEqual(drawn, ['all']);
});

test('瀏覽器漏送選字結束：下一個一般的輸入就算結束', () => {
  const el = box();
  ime('compositionstart', el);
  redraw();
  ime('input', el, { isComposing: false });
  mock.timers.tick(0);
  assert.deepEqual(drawn, ['all']);
});

test('選完字時正按著按鈕：等放開才補畫', () => {
  const el = box();
  ime('compositionstart', el);
  redraw();
  down();
  ime('compositionend', el);
  mock.timers.tick(0);
  assert.deepEqual(drawn, []);
  up();
  click();
  mock.timers.tick(0);
  assert.deepEqual(drawn, ['all']);
});

test('欠著的同一種只補一次，不同種各補一次，照先後', () => {
  down();
  redraw('all');
  redraw('panel');
  redraw('all');
  fire(doc, 'pointercancel');
  assert.deepEqual(drawn, ['all', 'panel']);
});

// 畫面照真的寫法：資料來的那種（auto）跟上次一樣就跳過，看不到按鈕的結果；按鈕的結果那種一律畫。
test('按住時按鈕的結果與新資料都到了：不論誰先到，放開後結果都畫得出來', () => {
  for (const order of [['repaint', 'redraw'], ['redraw', 'repaint']]) {
    let result = '處理中';
    let shown = result;
    const paint = painters('work', ({ auto = false } = {}) => { if (!auto) shown = result; });
    down();
    result = '沒成功';
    for (const how of order) paint[how]();
    assert.equal(shown, '處理中', '按著時不畫');
    up();
    click();
    mock.timers.tick(0);
    assert.equal(shown, '沒成功', order.join('、'));
  }
});
