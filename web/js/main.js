// 新首頁的進入點：讀資料、畫頁頂、左欄、本週總表，把送按鈕、重畫、重抓整包交給 act.js 與面板。
import { act, load, nowMs, pair, webVersionChanged } from './source.js';
import { bindTop, openPair, renderBroken, renderTop } from './topbar.js';
import { openMenu, renderSide, setGoalFilter, setPlanEntry } from './side.js';
import { currentOnly, flashLine, isMerged, onOnly, refreshTable, renderTable, markMerged, setOnly } from './table.js';
import { setupAct } from './act.js';
import { panelKey, redrawPanel, setupPanel } from './panel.js';
import { forgetRevealed } from './quiz.js';
import { setupViews } from './views.js';
import { openPicker, setupPicker } from './picker.js';
import { openList, setupLists } from './lists.js';

// 日期與「幾分鐘前」一律用台北時間算，不跟著瀏覽器的時區跑。
const TIME_ZONE = 'Asia/Taipei';

// 整頁只有這一份；重抓整包時換裡面的欄位，各處拿到的都是同一份。
const view = { transport: 'down', now: 0, snapshot: null, error: null, versionChanged: false };

// 重抓整包。抓不到時留著手上那包、標成連不上（系統橫條寫資料停在什麼時候），不讓畫面空掉。
async function reload() {
  let v;
  try {
    v = await load(location.search);
  } catch {
    v = { transport: 'down', snapshot: null, error: { kind: 'unreachable' } };
  }
  if (!v.snapshot && view.snapshot) {
    view.transport = 'down';
    return;
  }
  Object.assign(view, v, { versionChanged: webVersionChanged(v.snapshot) });
}

// 打到一半的字：重畫前記下焦點在哪一格（data-draft）與游標位置，重畫後照鍵找回那格還回去。
function remember() {
  const el = document.activeElement;
  const key = el?.dataset?.draft;
  if (!key) return null;
  return { key, inPanel: !!el.closest('#panel'), start: el.selectionStart ?? null, end: el.selectionEnd ?? null };
}
function restore(m) {
  if (!m) return;
  const root = document.getElementById(m.inPanel ? 'panel' : 'board');
  const el = [...(root?.querySelectorAll('[data-draft]') ?? [])].find((e) => e.dataset.draft === m.key);
  if (!el || el.disabled) return;
  el.focus();
  if (m.start !== null && typeof el.setSelectionRange === 'function') {
    try {
      el.setSelectionRange(m.start, m.end);
    } catch {}
  }
}

// 按鈕有了結果、面板開關、整包換過：頁頂、左欄、總表、面板一起重畫。每週規劃回顧接上時也呼叫它。
export function redraw() {
  if (!view.snapshot) return;
  const m = remember();
  renderTop(view, TIME_ZONE);
  renderSide(view, TIME_ZONE);
  refreshTable(view);
  redrawPanel();
  restore(m);
}

setupAct({ send: act, redraw, reload, now: nowMs, getView: () => view, openPair });
// 面板開關：總表選中那列的框、左欄打開的那類加框都跟著變。
setupPanel(() => {
  if (!view.snapshot) return;
  // 面板關掉：左欄考題清單裡看了答案、還沒按〔知道了〕的那幾題搬去「答完的」。
  if (panelKey() === null) forgetRevealed();
  renderSide(view, TIME_ZONE);
  refreshTable(view);
});
setupViews({ getView: () => view, tz: TIME_ZONE, markMerged, reload, openList, flashLine });
// 點左欄本週目標：總表只看那個目標；只看的條件換了（含按 ×、自動回到全部）左欄跟著重畫，那格框不框才對得上。
setGoalFilter({ current: currentOnly, toggle: (id) => setOnly({ kind: 'goal', id }) });
onOnly(() => view.snapshot && renderSide(view, TIME_ZONE));
setupLists({ getView: () => view, tz: TIME_ZONE, markMerged, isMerged, reload, redraw, openMenu: () => openMenu(view) });
bindTop(() => view, {
  onMenu: () => openMenu(view),
  pair,
  // 原地重抓整包再重畫：手上那包留著（抓不到時 reload 只標成連不上）。
  refresh: async () => {
    await reload();
    redraw();
  },
});
try {
  await reload();
  renderTop(view, TIME_ZONE);
  // 拿不到資料時頁頂已經寫「拿不到資料」，左欄與總表都不畫。
  if (view.snapshot) {
    renderSide(view, TIME_ZONE);
    renderTable(view, TIME_ZONE);
    // 規劃中一打開就是挑選欄；關掉後按左欄〔週規劃〕打回來。
    setupPicker(view, TIME_ZONE);
    setPlanEntry(() => openPicker());
    openPicker({ auto: true });
  }
} catch (e) {
  renderBroken(String(e?.message ?? e));
}
document.body.dataset.ready = 'yes';
