// 按著的時候先不重畫：滑鼠（手指、空白鍵）按下與放開之間那顆按鈕被換掉的話，瀏覽器不算按過，什麼都不會送出。
// 重畫前先問 later()：正按著就記下來、回 true，放開、那一下處理完才補畫。
export const LONGEST_MS = 10_000;
export const NO_CLICK_MS = 300;
const PRESSABLE = 'button, a[href], summary, label, input[type="checkbox"]';

let held = null; // {by: 'pointer'|'key', id}
let cap = null;
let end = null;
const owed = new Map();

export function later(key, draw) {
  if (!held) return false;
  owed.set(key, draw);
  return true;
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
  on('visibilitychange', () => { if (doc.hidden && held) flush(); });
  win.addEventListener('blur', () => { if (held) flush(); });
}
