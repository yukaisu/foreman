// 按著的時候先不重畫：滑鼠（手指、空白鍵）按下與放開之間那顆按鈕被換掉的話，瀏覽器不算按過，什麼都不會送出。
// 重畫前先問 later()：正按著就記下來、回 true，放開、那一下處理完才補畫。
// 之後新加會自己重畫的地方（不是點了才畫的），也要先問 later()，不然那裡又會按不到。
// 最多等 10 秒：瀏覽器一直沒說放開時的保險，免得畫面從此不更新。數字沿用舊看板，是抓的、沒量過：比一般按著的時間長很多就好。有人說按久了沒反應、或畫面停住太久，才改。
export const LONGEST_MS = 10_000;
// 放開後等 click 多久，沒等到就是拖到別處放開：舊的手機瀏覽器為了等第二下，click 最多晚約 300 毫秒。量到有人的更晚才調大。
export const NO_CLICK_MS = 300;
// 下拉選單（select）刻意不算：選單打開後，瀏覽器不一定會說放開了。
const PRESSABLE = 'button, [role="button"], a[href], summary, label, input[type="checkbox"]';

let held = null; // {by: 'pointer'|'key', id}
let cap = null;
let end = null;
const owed = new Map();

// 輸入法選字選到一半也一樣：那一格被換掉的話，注音會留在字裡、選好的字又多一份。
// 每次現查那一格還在不在、焦點還在不在它身上，所以它被拿掉時不會卡住；停 LONGEST_MS 沒動靜就不再等。
let typing = null;
let idle = null;
const picking = () => !!typing?.isConnected && typing.ownerDocument.activeElement === typing;

export function later(key, draw) {
  if (!held && !picking()) return false;
  owed.set(key, draw);
  return true;
}
// 一張畫面的兩種重畫：redraw 是資料來了（可能跟上次一樣就跳過），repaint 是按鈕有了結果（一定要畫）。
// 兩種各記各的：共用一個鍵的話，後到的 redraw 會蓋掉欠著的 repaint，結果就畫不出來、停在「處理中」。
export function painters(key, draw) {
  const redraw = () => { if (!later(`${key}:auto`, redraw)) draw({ auto: true }); };
  const repaint = () => { if (!later(key, repaint)) draw(); };
  return { redraw, repaint };
}
function letGo() {
  held = null;
  clearTimeout(cap);
  clearTimeout(end);
  cap = end = null;
}
function flush() {
  letGo();
  const all = [...owed.values()];
  owed.clear();
  for (const draw of all) draw();
}
function hold(by, id) {
  letGo();
  held = { by, id };
  cap = setTimeout(flush, LONGEST_MS);
}
const up = () => {
  clearTimeout(end);
  end = setTimeout(flush, NO_CLICK_MS);
};
export function setupHold(doc, win) {
  const on = (ev, fn) => doc.addEventListener(ev, fn, { capture: true, passive: true });
  const hit = (e) => !!e.target?.closest?.(PRESSABLE);
  on('pointerdown', (e) => { if (e.button === 0 && e.isPrimary !== false && hit(e)) hold('pointer', e.pointerId); });
  on('pointerup', (e) => { if (held?.by === 'pointer' && e.pointerId === held.id) up(); });
  on('pointercancel', (e) => { if (held?.by === 'pointer' && e.pointerId === held.id) flush(); });
  on('pointermove', (e) => { if (held?.by === 'pointer' && e.pointerId === held.id && e.buttons === 0 && end === null) flush(); });
  on('keydown', (e) => { if (e.key === ' ' && !e.repeat && hit(e)) hold('key', ' '); });
  on('keyup', (e) => { if (held?.by === 'key' && e.key === ' ') up(); });
  on('click', () => { if (!held) return; letGo(); setTimeout(() => { if (!held) flush(); }, 0); });
  on('visibilitychange', () => { if (held) flush(); });
  // 結束後排到下一輪才補畫：那一格自己的 input 事件要先把草稿存好。
  const picked = () => { typing = null; clearTimeout(idle); setTimeout(() => { if (!held && !typing) flush(); }, 0); };
  const pick = (e) => { typing = e.target; clearTimeout(idle); idle = setTimeout(picked, LONGEST_MS); };
  on('compositionstart', pick);
  on('compositionupdate', pick);
  on('compositionend', picked);
  // 瀏覽器漏送結束時靠這個。
  on('input', (e) => { if (typing && !e.isComposing) picked(); });
  win.addEventListener('blur', () => { if (held) flush(); });
}
