// 新首頁的進入點：讀資料、畫頁頂、左欄、本週總表，把送按鈕、重畫、重抓整包交給 act.js 與面板。
import { later, setupHold } from './hold.js';
import { act, load, merged, nowMs, pair, viewNow, watch, webVersionChanged } from './source.js';
import { AGO, answerLeft, hasHeld, heldText, nextDue } from './text.js';
import { bindTop, openPair, renderBroken, renderToday, renderTop, tickSys } from './topbar.js';
import { openMenu, renderSide, setGoalFilter, setPlanEntry } from './side.js';
import { holdRow, currentOnly, flashLine, onOnly, refreshTable, renderTable, setOnly } from './table.js';
import { boxUp, fitBoxes } from './rows.js';
import { dropStale, setupAct } from './act.js';
import { panelKey, redrawPanel, setupPanel } from './panel.js';
import { forgetRevealed } from './quiz.js';
import { openJobPanel, setupViews } from './views.js';
import { openPicker, setupPicker } from './picker.js';
import { openList, setupLists } from './lists.js';

// 日期與「幾分鐘前」一律用台北時間算，不跟著瀏覽器的時區跑。
const TIME_ZONE = 'Asia/Taipei';

// 整頁只有這一份；重抓整包時換裡面的欄位，各處拿到的都是同一份。
const view = { transport: 'down', now: 0, snapshot: null, error: null, versionChanged: false };

// 多久換一次「等了 3 小時」這類字；這些字最細到分鐘。
const TICK_MS = 30_000;
// 沒收到通知也補拿一次整包：時間到了才會變的事（AI 太久沒回報算不在、晚點提醒到期）沒有寫入，後端不會通知。
const TOP_UP_MS = 120_000;

// 重抓整包。抓不到時留著手上那包、標成連不上（系統橫條寫資料停在什麼時候），不讓畫面空掉。
async function reloadOnce() {
  let v;
  try {
    v = await load(location.search);
  } catch {
    v = { transport: 'down', snapshot: null, error: { kind: 'unreachable' } };
  }
  Object.assign(view, merged(view, v), v.snapshot ? { versionChanged: webVersionChanged(v.snapshot) } : {});
}
// 同一時間只抓一次：抓到一半又有人要，就記著、抓完再抓一次，舊的不會蓋掉新的，要的人也一定等到他要之後才抓的那包。
let running = null;
let again = false;
function reload() {
  again = true;
  running ??= (async () => {
    try {
      while (again) {
        again = false;
        await reloadOnce();
      }
    } finally {
      running = null;
    }
  })();
  return running;
}

// 通知與補拿：內容真的變了才重畫。整頁重畫會關掉打開的下拉、洗掉反白的字，沒變就不要動它。
const looks = () => JSON.stringify([view.transport, view.versionChanged, { ...view.snapshot, at: 0 }]);
async function catchUp() {
  const before = looks();
  await reload();
  if (looks() !== before) redraw();
  else tick();
}

// 到時才會變的事（〔併進〕等的 10 秒、晚點提醒選的時間）：在最早那個時間過後一下補抓一次整包。
// 〔併進〕到時後端會發通知，這裡是保險；晚點提醒到期沒有寫入、不會通知，靠這裡才不會晚 2 分鐘才回到等你區。
const DUE_SLACK_MS = 1_000;
let dueTimer = null;
function armDue() {
  clearTimeout(dueTimer);
  dueTimer = null;
  const at = nextDue(view.snapshot, view.now);
  if (at !== null) dueTimer = setTimeout(catchUp, at - view.now + DUE_SLACK_MS);
  armCountdown();
}

// 「8 秒後併進「…」」「8 秒後送出」那幾個字每秒換一次。開不開計時器看整包有沒有在等 10 秒的（〔併進〕或選了的題目），不看畫面上有沒有那幾個字：
// 面板、左欄清單、攤開新工作那塊都不經 redraw()，看畫面的話從那幾處畫出來的倒數會停住。
let countdown = null;
function armCountdown() {
  const waiting = (view.snapshot?.jobs ?? []).some((j) => j && hasHeld(j));
  if (waiting && countdown === null) {
    countdown = setInterval(tickHeld, 1_000);
    tickHeld();
  }
  if (!waiting && countdown !== null) {
    clearInterval(countdown);
    countdown = null;
  }
}
function tickHeld() {
  const now = viewNow();
  for (const el of document.querySelectorAll('[data-until]')) {
    const until = Number(el.dataset.until);
    const text = el.dataset.held === 'answer' ? answerLeft(until, now) : heldText(until, now, el.dataset.into ?? '');
    if (text !== el.textContent) el.textContent = text;
  }
}

// 只換跟著時間走的字，其他都不動。
function tick() {
  if (!view.snapshot || later('tick', tick)) return;
  view.now = viewNow();
  renderToday(view, TIME_ZONE);
  tickSys(view);
  for (const el of document.querySelectorAll('[data-ago]')) {
    const text = AGO[el.dataset.agoKind]?.(Number(el.dataset.ago), view.now);
    if (text && text !== el.textContent) el.textContent = text;
  }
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
  if (!view.snapshot || later('all', redraw)) return;
  view.now = viewNow();
  dropStale();
  const m = remember();
  const keep = holdRow();
  const up = boxUp();
  renderTop(view, TIME_ZONE);
  renderSide(view, TIME_ZONE);
  refreshTable(view);
  redrawPanel();
  keep();
  fitBoxes(up);
  restore(m);
  armDue();
}

// 從新面板連過來（?job=編號）：整包有那件就直接打開；沒帶、不是編號、找不到都當沒這回事。
function openAsked(search) {
  const id = Number(new URLSearchParams(search).get('job') || NaN);
  const job = view.snapshot.jobs?.find((j) => j?.id === id);
  if (job) openJobPanel(job);
}

setupHold(document, window);
setupAct({ send: act, redraw, reload, now: nowMs, getView: () => view, openPair });
// 面板開關：總表選中那列的框、左欄打開的那類加框都跟著變。
setupPanel(() => {
  if (!view.snapshot) return;
  // 面板關掉：左欄考題清單裡看了答案、還沒按〔知道了〕的那幾題搬去「答完的」。
  if (panelKey() === null) forgetRevealed();
  renderSide(view, TIME_ZONE);
  refreshTable(view);
});
setupViews({ getView: () => view, tz: TIME_ZONE, reload, catchUp, openList, flashLine });
// 點左欄本週目標：總表只看那個目標；只看的條件換了（含按 ×、自動回到全部）左欄跟著重畫，那格框不框才對得上。
setGoalFilter({ current: currentOnly, toggle: (id) => setOnly({ kind: 'goal', id }) });
onOnly(() => view.snapshot && renderSide(view, TIME_ZONE));
setupLists({ getView: () => view, tz: TIME_ZONE, reload, catchUp, redraw, openMenu: () => openMenu(view) });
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
  dropStale();
  renderTop(view, TIME_ZONE);
  // 拿不到資料時頁頂已經寫「拿不到資料」，左欄與總表都不畫。
  if (view.snapshot) {
    renderSide(view, TIME_ZONE);
    renderTable(view, TIME_ZONE);
    // 規劃中一打開就是挑選欄；關掉後按左欄〔週規劃〕打回來。
    setupPicker(view, TIME_ZONE);
    setPlanEntry(() => openPicker());
    openPicker({ auto: true });
    openAsked(location.search);
    armDue();
    watch(catchUp);
    setInterval(tick, TICK_MS);
    setInterval(catchUp, TOP_UP_MS);
  }
} catch (e) {
  renderBroken(String(e?.message ?? e));
}
document.body.dataset.ready = 'yes';
