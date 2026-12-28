// 新面板的進入點：拿資料、記住畫面現在的樣子、接事件、重畫。只能看：要按的事都連回原本的首頁。
import { later, setupHold } from './hold.js';
import { load, merged, scenarioOf, viewNow, watch, webVersionChanged } from './source.js';
import { nextDue, sysLines } from './text.js';
import { detailOf, footOf, lanesOf, modelOf } from './work-data.js';
import { placeThumb, renderBoard, renderDrawer, renderEnded, renderFoot, renderNone, renderTop } from './work-view.js';
import { wrapOf } from './wrap.js';
import { renderNew } from './work-new.js';

const TZ = 'Asia/Taipei';
// 跟原本的首頁同一組數字：30 秒換一次「已等多久」，2 分鐘補拿一次整包（有些變化沒有寫入、不會通知）。
const TICK_MS = 30_000;
const TOP_UP_MS = 120_000;
const DUE_SLACK_MS = 1_000;

const $ = (id) => document.getElementById(id);
const view = { transport: 'down', now: 0, snapshot: null, error: null, versionChanged: false };
const fake = new URLSearchParams(location.search).get('f') === null ? null : scenarioOf(location.search);
const search = $('search');

// 回原本的首頁；給編號就直接打開那件。開發時的假資料名一起帶。
function home(job = null) {
  const q = new URLSearchParams();
  if (job !== null) q.set('job', job);
  if (fake) q.set('f', fake);
  return `./${q.size ? `?${q}` : ''}`;
}

const env = {
  layout: '1', pick: { project: null, lanes: new Set(), need: false }, query: '', folds: new Set(), openId: null, wide: false, ended: { open: false, id: null }, home,
  on: {
    // 剛打開時焦點放〔關閉〕；上下一件時留在那顆按鈕上，連按才會一直往下走（到底了那顆按不動，才回〔關閉〕）。
    open: (id) => {
      const enter = env.openId === null;
      if (enter) moved = true;
      env.openId = id;
      draw({ enter });
      if (enter || !$('drawer').contains(document.activeElement)) $('drawer').querySelector('[data-k="bar:close"]')?.focus({ preventScroll: true });
    },
    close: () => { moved = true; const id = env.openId; env.openId = null; draw(); find(`job:${id}`)?.focus({ preventScroll: true }); },
    wide: () => { moved = true; env.wide = !env.wide; draw(); },
    moved: () => { moved = true; },
    fold: (key) => { if (!env.folds.delete(key)) env.folds.add(key); draw(); },
    project: (name) => { env.pick = { project: name, lanes: new Set(), need: false }; draw(); },
    lane: (id) => { env.pick.need = false; if (!env.pick.lanes.delete(id)) env.pick.lanes.add(id); draw(); },
    need: () => { env.pick.need = !env.pick.need; draw(); },
    // 換一件展開時，舊的那件收起來的通知可能後到，不能把新的洗掉。
    ended: (id, open) => { if (open) env.ended.id = id; else if (env.ended.id === id) env.ended.id = null; },
    reload: () => location.reload(),
  },
};
// 這一下把說明打開、關掉或換了大小：連點兩下時，第二下會落在剛換上來的東西上（遮罩、下一件、連結、底下的卡），不算數。
let moved = false;
const find = (k) => [...document.querySelectorAll('[data-k]')].find((e) => e.dataset.k === k);

// 上一件、下一件：照畫面上看得到的順序（收合起來的不算）。
function around(id) {
  const ids = [...document.querySelectorAll('#main [data-id]')].map((e) => Number(e.dataset.id));
  const i = ids.indexOf(id);
  return i < 0 ? { next: ids[0] } : { prev: ids[i - 1], next: ids[i + 1] };
}

// 重畫：算好要畫的那份跟上次一樣就不動畫面（AI 每次有輸出整包都會變，比整包會一直重畫）。
let last = '';
function draw({ enter = false, auto = false } = {}) {
  view.now = viewNow();
  const s = view.snapshot;
  const wrap = wrapOf(s);
  const foot = footOf(view, wrap ? wrap.count - wrap.jobs.size : 0, TZ);
  const model = s ? modelOf(s, { now: view.now, tz: TZ }) : null;
  renderNew(view, model, env);
  // 篩選的對象已經不在（那個專案、那個統籌全結束了，或子專案那排已經沒有那個名稱）：回到看得到東西的樣子，不停在空的一頁。
  if (model && env.pick.project !== null && !model.projects.some((p) => p.name === env.pick.project)) env.pick = { ...env.pick, project: null, lanes: new Set() };
  if (model && env.pick.lanes.size) {
    const named = lanesOf(model, env.pick.project);
    for (const id of env.pick.lanes) if (!named.some((l) => l.id === id)) env.pick.lanes.delete(id);
  }
  const job = env.openId === null ? null : s?.jobs?.find((j) => j?.id === env.openId) ?? null;
  if (!job) env.openId = null;
  const detail = job && detailOf(job, { now: view.now, tz: TZ, stalled: Number.isFinite(s.stalled_since) });
  const none = s ? null : sysLines(view, TZ)[0];
  const looks = JSON.stringify([model, foot, detail, none]);
  if (auto && looks === last) return;
  last = looks;
  const focus = document.activeElement?.dataset?.k;
  document.body.dataset.l = env.layout;
  if (model) {
    renderTop(model, env);
    renderBoard(model, env);
    renderEnded(model, env);
  } else renderNone(none, env);
  renderFoot(model, foot, env);
  renderDrawer(detail, job ? around(job.id) : {}, env, enter);
  if (focus && document.activeElement?.dataset?.k !== focus) find(focus)?.focus({ preventScroll: true });
}

// 不是使用者點出來的重畫都走這裡：正按著東西時先記下，放開才畫。
function redraw() {
  if (later('work', redraw)) return;
  draw({ auto: true });
}

// 同一時間只抓一次：抓到一半又有人要，抓完再抓一次。抓不到時留著手上那包，頁尾寫資料停在什麼時候。
let running = null;
let again = false;
function reload() {
  again = true;
  running ??= (async () => {
    try {
      while (again) {
        again = false;
        const v = await load(location.search).catch(() => ({ transport: 'down', snapshot: null, error: { kind: 'unreachable' } }));
        Object.assign(view, merged(view, v), v.snapshot ? { versionChanged: webVersionChanged(v.snapshot) } : {});
      }
    } finally {
      running = null;
    }
  })();
  return running;
}
let due = null;
async function catchUp() {
  await reload();
  redraw();
  clearTimeout(due);
  const at = nextDue(view.snapshot, view.now);
  due = at === null ? null : setTimeout(catchUp, at - view.now + DUE_SLACK_MS);
}

function toggleEnded(open = !env.ended.open) {
  env.ended.open = open;
  draw();
}
function setQuery(text) {
  env.query = text;
  draw();
}

setupHold(document, window);
for (const b of document.querySelectorAll('[data-go]')) b.addEventListener('click', () => { env.layout = b.dataset.go; draw(); });
search.addEventListener('input', () => setQuery(search.value));
$('scrim').addEventListener('click', env.on.close);
document.addEventListener('click', (e) => {
  if (e.detail < 2) moved = false;
  else if (moved) { e.preventDefault(); e.stopImmediatePropagation(); }
}, true);
$('corner').addEventListener('click', () => toggleEnded());
// 點清單外面就收：先記下來（點到的按鈕處理完就被重畫換掉了，那時才問會問不到），那一下沒有重畫到才自己畫。
document.addEventListener('click', (e) => { if (!e.target.closest('#ended, #corner')) env.ended.open = false; }, true);
document.addEventListener('click', () => { if (!env.ended.open && !$('ended').hidden) draw(); });
addEventListener('keydown', (e) => {
  if (e.key === '/' && !e.target.closest('input')) {
    e.preventDefault();
    if (env.openId === null) search.focus();
  }
  if (e.key !== 'Escape') return;
  if (env.ended.open) toggleEnded(false);
  else if (env.openId !== null) env.on.close();
  else {
    search.value = '';
    search.blur();
    setQuery('');
  }
});
addEventListener('resize', placeThumb);
// 流光：新出現的卡片也對齊同一個時間軸，全部一起閃。
addEventListener('animationstart', (e) => {
  if (e.animationName === 'blink') for (const a of document.getAnimations()) if (a.animationName === 'blink') a.startTime = 0;
});
// 頁尾字多時會變成兩三行：頁面底部留白與已結束清單的位置跟著它的高度走。
new ResizeObserver(() => document.documentElement.style.setProperty('--footh', `${$('foot').offsetHeight}px`)).observe($('foot'));

try {
  await catchUp();
} catch (e) {
  renderNone({ bold: '畫面出錯。', text: String(e?.message ?? e) }, env);
}
watch(catchUp);
setInterval(redraw, TICK_MS);
setInterval(catchUp, TOP_UP_MS);
document.body.dataset.ready = 'yes';
