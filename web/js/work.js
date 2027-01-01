// 新面板的進入點：拿資料、記住畫面現在的樣子、接事件、重畫。按鈕怎麼送在 act.js，放哪裡在 work-act.js。
import { painters, setupHold } from './hold.js';
import { dropStale, markSeen, setupAct } from './act.js';
import { act, load, merged, nowMs, pair, scenarioOf, viewNow, watch, webVersionChanged } from './source.js';
import { answerLeft, dueDelay, hasHeld, heldText, nextDue, sysLines } from './text.js';
import { bindPair, openPair, renderPairOnly } from './topbar.js';
import { jobView, loadJob, setupViews } from './views.js';
import { closePop, forgetJob, WAITS } from './work-act.js';
import { alertsOf, detailOf, findOf, judge, keepView, leftOf, leftOnBoard, modelOf, noticeCount, quotaOf, savedView, VIEW_KEY, wrapCountOf } from './work-data.js';
import { placeThumb, renderAlerts, renderAuto, renderBoard, renderDrawer, renderEnded, renderFind, renderFoot, renderNone, renderPrevent, renderTop } from './work-view.js';
import { wrapOf } from './wrap.js';
import { isEntry, renderEntries } from './work-entry.js';
import { renderNew, wrapForm } from './work-new.js';
import { isEnter } from './rows.js';
import { renderSmall } from './work-small.js';
import { firstTab, openOther, otherLooks, otherView, renderOther } from './work-other.js';
import { noteCount } from './work-notes.js';
import { setupLists } from './lists.js';

const TZ = 'Asia/Taipei';
// 跟原本的首頁同一組數字：30 秒換一次「已等多久」，2 分鐘補拿一次整包（有些變化沒有寫入、不會通知）。
const TICK_MS = 30_000;
const TOP_UP_MS = 120_000;

const $ = (id) => document.getElementById(id);
const view = { transport: 'down', now: 0, snapshot: null, error: null, versionChanged: false };
const fake = new URLSearchParams(location.search).get('f') === null ? null : scenarioOf(location.search);
const search = $('search');

// 上次的排法與篩選記在這個瀏覽器（手機、桌機各記各的）；帶假資料時各份分開記，換一份假資料不會互相帶到。
const viewKey = fake ? `${VIEW_KEY}:${fake}` : VIEW_KEY;
const store = (() => { try { return localStorage; } catch { return null; } })();
const first = savedView(store, viewKey);
let kept = null;

// find：搜尋清單開著沒、選著哪一件（存編號不存第幾列：重抓整包後順序可能變，存位置 Enter 會開到別件）。
// from：開著的那件是從搜尋清單打開的（'find'）就照清單順序走〔上一件〕〔下一件〕，其他入口是 null。
const env = {
  ...first, query: '', find: { open: false, at: null }, from: null, folds: new Set(), fresh: new Set(), openId: null, other: null, wide: false, tab: 'sum', auto: false, ended: { open: false, id: null }, small: false,
  prevent: () => `./prevent.html${fake ? `?f=${encodeURIComponent(fake)}` : ''}`,
  // 〔開指揮線〕的輸入框與按鈕：(job, ctx, rs) => 元素；沒接上時那一格是空的。
  wrapForm,
  reopen: (id, draw) => draw(jobOf(id), { up: view.transport === 'up', snapshot: view.snapshot }, env),
  on: {
    // 剛打開時焦點放〔關閉〕；上下一件時留在那顆按鈕上，連按才會一直往下走（到底了那顆按不動，才回〔關閉〕）。
    // how.from 是 'find'：從搜尋清單點的；how.keep：〔上一件〕〔下一件〕，照原本的來處走。其他入口都不帶，算不是從清單來的。
    open: (id, how = {}) => {
      const enter = env.openId === null && env.other === null;
      if (enter) moved = true;
      const job = jobOf(id);
      if (!job) return;
      // 點開時是新的，就在關掉前照舊算新的：卡片不往下跳，〔下一件〕才走得過每一件新的。
      // 照當下整包算，不靠上次畫面的結果：剛開好的那件、網址帶編號打開的，中間都還沒重畫過。
      if (judge(job, { ...seenCtx(view.snapshot), left: leftOf(wrapOf(view.snapshot)).get(id) ?? null }).turn === 'new') env.fresh.add(id);
      // 從一件換到另一件：原本那件又停下來過的話，這時才記成看過。
      if (env.openId !== null && env.openId !== id) markSeen(jobOf(env.openId));
      if (env.openId !== id) { env.tab = 'sum'; forgetJob(); }
      if (!how.keep) env.from = how.from === 'find' ? 'find' : null;
      env.find.open = false;
      env.openId = id;
      env.other = null;
      env.ended.open = env.small = false;
      draw({ enter });
      // 每次打開都重抓內容；打開就記成看過這件。
      loadJob(job);
      markSeen(job);
      if (enter || !$('drawer').contains(document.activeElement)) $('drawer').querySelector('[data-k="bar:close"]')?.focus({ preventScroll: true });
    },
    // 從搜尋清單打開的，關掉時回搜尋框（清單跟著再出來），不找那張卡：已結束的沒有卡。
    close: () => {
      moved = true;
      const k = env.from === 'find' ? null : env.other === null ? `job:${env.openId}` : isEntry(env.other) ? `entry:${env.other}` : 'entry:notice';
      leave();
      Object.assign(env, { openId: null, other: null, from: null });
      forgetJob();
      draw();
      if (k) find(k)?.focus({ preventScroll: true });
      else search.focus({ preventScroll: true });
    },
    // 不是工作的那幾件：排法那排右邊的入口（wrap、digest、notice），rev:編號、report:編號、seen:編號 是系統通知其中一份的內容（每次打開都重抓）。
    // tab：打開停在哪一頁，沒給照那一份自己的（每日整理是最新那天）。
    other: (key, tab = firstTab(key, view)) => {
      moved = true;
      const enter = env.openId === null && env.other === null;
      leave();
      forgetJob();
      Object.assign(env, { openId: null, other: key, tab, from: null });
      env.ended.open = env.small = false;
      openOther(key, view);
      draw({ enter });
      $('drawer').querySelector('[data-k="bar:prev"], [data-k="bar:close"]')?.focus({ preventScroll: true });
    },
    wide: () => { moved = true; env.wide = !env.wide; draw(); },
    moved: () => { moved = true; },
    fold: (key) => { if (!env.folds.delete(key)) env.folds.add(key); draw(); },
    project: (name) => { env.pick = { project: name, turn: null, lead: null, subs: new Set() }; draw(); },
    // 點一顆子專案加進來，再點一次拿掉；全拿掉就是整個專案。
    sub: (id) => { const subs = new Set(env.pick.subs); if (!subs.delete(id)) subs.add(id); env.pick = { ...env.pick, subs }; draw(); },
    // 只看新的（〔需要你處理〕）或看過還沒回的；再按同一顆回到原本的專案。
    // 選了的子專案一起清掉：這時看不到子專案那排，按回專案時還套著舊的選擇會以為工作少了。
    turn: (which) => { env.pick = { ...env.pick, turn: env.pick.turn === which ? null : which, lead: null, subs: new Set() }; draw(); },
    // 只看這條指揮線底下的；再按一次回到它那個專案。正在只看需要你處理時按也算數。按了關掉說明，才看得到看板。
    lead: (id) => {
      const job = jobOf(id);
      if (!job) return;
      // 專案用指揮線那排算好的（整個算別的專案的已經換成那個），不然被涵蓋的專案不在專案那排，會被清成〔全部〕。
      const raw = typeof job.project === 'string' && job.project.trim() ? job.project.trim() : '沒寫專案';
      const project = lastModel?.leads.find((l) => l.id === id)?.project ?? raw;
      env.pick = { project, turn: null, lead: env.pick.lead === id ? null : id, subs: new Set() };
      // 要看的是看板：從搜尋清單打開的也不回搜尋框，不然清單又蓋在看板上。
      env.from = null;
      env.on.close();
    },
    // 換一件展開時，舊的那件收起來的通知可能後到，不能把新的洗掉。
    ended: (id, open) => {
      if (!open) { if (env.ended.id === id) env.ended.id = null; return; }
      if (env.ended.id === id) return; // 重畫後自己又打開的那次
      env.ended.id = id;
      draw(); // 〔重新開啟〕只畫在展開的那件
    },
    reload: () => location.reload(),
    // 連不上那則的〔重新整理〕：原地重抓、手上那包留著（整頁重載在連不上時會連網頁都打不開）。
    retry: () => catchUp(),
    redraw: () => draw(),
    repaint: () => repaint(),
    tab: (key) => { env.tab = key; draw(); find(`tab:${key}`)?.focus({ preventScroll: true }); },
    auto: () => { env.auto = !env.auto; draw(); },
    focus: (key) => findDraft(key)?.focus(),
    // 從搜尋清單打開的也不回搜尋框：焦點要去配對碼那格，清單不能又蓋上來。
    pair: () => { env.from = null; env.on.close(); openPair(); draw(); scrollTo(0, 0); document.querySelector('#pairbar input')?.focus(); },
  },
};
// 這一下把說明打開、關掉或換了大小：連點兩下時，第二下會落在剛換上來的東西上（遮罩、下一件、連結、底下的卡），不算數。
let moved = false;
const find = (k) => [...document.querySelectorAll('[data-k]')].find((e) => e.dataset.k === k);

const jobOf = (id) => view.snapshot?.jobs?.find((j) => j?.id === id);
// 判新舊要的那幾樣，卡片與點開時用同一份。
const seenCtx = (s) => ({ now: view.now, tz: TZ, stalled: Number.isFinite(s?.stalled_since), all: Number.isFinite(s?.last_seen_all_at) ? s.last_seen_all_at : null });
// 離開開著的那件（關掉、換到不是工作的面板）：那件開著時又停下來過的話這時才記成看過（版本號變了才會真的送），
// 點開時留著算新的那幾件也一起放掉。
function leave() {
  if (env.openId !== null) markSeen(jobOf(env.openId));
  env.fresh.clear();
}
const findDraft = (key) => [...document.querySelectorAll('[data-draft]')].find((e) => e.dataset.draft === key);

// 重畫前焦點在哪：打字格連游標一起記；按鈕照 data-k，或照按鈕編號加選項。
function remember() {
  const el = document.activeElement;
  const d = el?.dataset;
  if (!d) return () => {};
  if (d.draft) {
    const at = [el.selectionStart ?? null, el.selectionEnd ?? null];
    return () => {
      const now = findDraft(d.draft);
      if (!now || now === document.activeElement || now.disabled) return;
      now.focus({ preventScroll: true });
      if (at[0] !== null) try { now.setSelectionRange(...at); } catch {}
    };
  }
  const near = (e) => e.closest('#drawer, #ended, #small, #auto')?.id;
  const box = near(el);
  const back = () => (d.k ? find(d.k) : d.button ? [...document.querySelectorAll('[data-button]')].find((e) => e.dataset.button === d.button && e.dataset.option === d.option && e.dataset.item === d.item && e.type === el.type && near(e) === box) : null);
  return () => { if (document.activeElement === document.body || !document.activeElement) back()?.focus({ preventScroll: true }); };
}

// 上一件、下一件：照畫面上看得到的順序（收合起來的不算）；從搜尋清單打開的照清單順序，已經不在清單裡就從清單第一列開始。
function around(id) {
  const ids = env.from === 'find' ? (findOf(lastModel, env.query)?.rows ?? []).map((r) => r.id) : [...document.querySelectorAll('#main [data-id]')].map((e) => Number(e.dataset.id));
  const i = ids.indexOf(id);
  return i < 0 ? { next: ids[0] } : { prev: ids[i - 1], next: ids[i + 1] };
}

// 重畫：算好要畫的那份跟上次一樣就不動畫面（AI 每次有輸出整包都會變，比整包會一直重畫）。
let last = '';
let lastModel = null;
function draw({ enter = false, auto = false } = {}) {
  view.now = viewNow();
  const s = view.snapshot;
  const wrap = wrapOf(s);
  const left = leftOf(wrap);
  const model = s ? modelOf(s, { now: view.now, tz: TZ, left, fresh: env.fresh }) : null;
  lastModel = model;
  // 搜尋清單照這包資料重算；選著的那件不在了就選第一列。
  const found = env.find.open ? findOf(model, env.query) : null;
  if (found && !found.rows.some((r) => r.id === env.find.at)) env.find.at = found.rows[0]?.id ?? null;
  // 已經算在卡片與指揮線上的剩事，〔收尾〕不再算一次。
  const wrapN = wrapCountOf(wrap, leftOnBoard(model));
  const notices = noticeCount(s);
  const entries = { wrap: { n: wrapN, hot: wrapN > 0 }, digest: { badge: s?.digest?.seen === false ? '新' : null, hot: s?.digest?.seen === false }, notice: { n: notices, hot: false }, notes: { n: noteCount(s), hot: false } };
  const alerts = s ? alertsOf(view, TZ) : [];
  const foot = { quota: quotaOf(s?.accounts, view.now, TZ), fresh: view.versionChanged === true };
  renderNew(view, model, env);
  // 篩選的對象已經不在（那條指揮線結束了、那個專案全結束了）：回到看得到東西的樣子，不停在空的一頁。指揮線結束時專案留著。
  if (model && env.pick.lead !== null && !model.leads.some((l) => l.id === env.pick.lead)) env.pick = { ...env.pick, lead: null };
  if (model && env.pick.project !== null && !model.projects.some((p) => p.name === env.pick.project)) env.pick = { ...env.pick, project: null, subs: new Set() };
  // 選的子專案不在這個專案的名單上（讀回舊的記錄、登記改了）就拿掉，不然變 0 張又沒有按鈕可以取消。
  if (model && env.pick.subs?.size) {
    const here = new Set((model.subs[env.pick.project] ?? []).map((x) => x.id));
    const subs = new Set([...env.pick.subs].filter((id) => here.has(id)));
    if (subs.size !== env.pick.subs.size) env.pick = { ...env.pick, subs };
  }
  // 清掉已經不在的之後才記：記到不在的專案，下次打開又是空的一頁。
  kept = keepView(store, env, kept, viewKey);
  const job = env.openId === null ? null : s?.jobs?.find((j) => j?.id === env.openId) ?? null;
  // 開著的那件從整包不見了：關掉，點開時留著算新的也放掉，不然會一直亮成新的。
  if (!job) { env.openId = null; env.fresh.clear(); }
  const detail = job && detailOf(job, { ...seenCtx(s), left: left.get(job.id) ?? null, fresh: env.fresh });
  const none = s ? null : sysLines(view, TZ)[0];
  // 說明開著時，那件的按鈕、題目、授權變了也要重畫；AI 每次輸出都會變的那幾欄不算。
  const inside = job && [job.version, job.buttons, job.held, job.you, job.grants, job.look, job.through, job.children, job.pr];
  const beside = env.other && [env.other, env.tab, s?.revisions, s?.reports, s?.wrap_up, s?.digest, otherLooks(env.other, view)];
  const looks = JSON.stringify([beside, model, alerts, foot, entries, detail, none, inside, found, env.find.at, view.transport, s?.paired, s?.buttons_open, s?.when_met, s?.chores, s?.prevent]);
  if (auto && looks === last) return;
  last = looks;
  dropStale();
  const refocus = remember();
  document.body.dataset.l = env.layout;
  renderPrevent(s, env);
  if (model) {
    renderTop(model, env);
    renderBoard(model, env);
    renderFind(found, env);
    renderEnded(model, env);
    renderSmall(s, env);
    renderEntries(entries, env);
    renderAuto(view, env);
    renderPairOnly(view);
  } else renderNone(none, env);
  renderAlerts(alerts, env);
  renderFoot(model, foot, env);
  const content = job && jobView(job.id);
  if (content && !content.tabs.some((t) => t.key === env.tab)) env.tab = 'sum';
  // 開著的那份按完就不在了：退回〔系統通知〕，那裡寫得出剛才的結果。
  let other = s && env.other ? otherView(env.other, view, TZ, env) : null;
  if (s && env.other && !other) { env.tab = env.other.startsWith('seen:') ? 'seen' : 'sum'; env.other = 'notice'; other = otherView('notice', view, TZ, env); }
  // 分頁不在了（每日整理過了半夜換了一批日期）：回第一頁。
  if (other && !other.tabs.some((t) => t.key === env.tab)) env.tab = other.tabs[0]?.key ?? 'sum';
  if (other) renderOther(other, env.other, env.tab, view, env, enter);
  else renderDrawer(detail, content && { job, view: content, tab: env.tab, under: model ? model.cards.filter((c) => c.lead === job.id).length : 0 }, job ? around(job.id) : {}, env, enter);
  refocus();
  armCountdown();
}

// 等 10 秒才送出的，倒數的字每秒換一次。
let countdown = null;
function armCountdown() {
  const waiting = (view.snapshot?.jobs ?? []).some((j) => j && hasHeld(j));
  if (waiting && countdown === null) countdown = setInterval(tickHeld, 1_000);
  if (!waiting && countdown !== null) { clearInterval(countdown); countdown = null; }
}
function tickHeld() {
  const now = viewNow();
  for (const el of document.querySelectorAll('[data-until]')) {
    const until = Number(el.dataset.until);
    el.textContent = el.dataset.held === 'answer' ? answerLeft(until, now) : heldText(until, now, el.dataset.into ?? '');
  }
}

// 不是使用者點出來的重畫都走這兩個：正按著東西時先記下，放開才畫。
// 按鈕有了結果、內容讀到了用 repaint：一律重畫，不看「跟上次一樣就跳過」。
const { redraw, repaint } = painters('work', draw);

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
// 網址帶 ?job=編號（舊書籤、別處連過來）：第一次拿到整包就打開那件；不是編號、找不到都當沒帶。
let asked = Number(new URLSearchParams(location.search).get('job') || NaN);
let due = null;
async function catchUp() {
  await reload();
  if (view.snapshot && Number.isFinite(asked)) { const id = asked; asked = NaN; env.on.open(id); }
  redraw();
  clearTimeout(due);
  const at = nextDue(view.snapshot, view.now);
  due = at === null ? null : setTimeout(catchUp, dueDelay(at, view.now));
}

function toggleEnded(open = !env.ended.open) {
  env.ended.open = open;
  env.small = false;
  draw();
}
function toggleSmall(open = !env.small) {
  env.small = open;
  env.ended.open = false;
  draw();
}
// 打字就打開搜尋清單、選第一列；清掉字就收起來。
function setQuery(text) {
  env.query = text;
  env.find = { open: !!text.trim(), at: null };
  draw();
}
// 上下鍵換列（到頭、到底就停），Enter 打開選著那列；輸入法選字中的不搶。清單收著時按下鍵打開它。
// Safari 用注音按 Enter 確定候選字時 isComposing 是 false、keyCode 是 229，一起擋（跟原本首頁的 isEnter 同一個判斷）。
function findKey(e) {
  if (e.isComposing || e.keyCode === 229 || !['ArrowDown', 'ArrowUp', 'Enter'].includes(e.key)) return;
  if (!env.find.open) {
    if (e.key === 'ArrowDown' && env.query.trim()) { e.preventDefault(); env.find.open = true; draw(); }
    return;
  }
  const rows = findOf(lastModel, env.query)?.rows ?? [];
  if (!rows.length) return;
  e.preventDefault();
  const i = Math.max(0, rows.findIndex((r) => r.id === env.find.at));
  if (isEnter(e)) return env.on.open(rows[i].id, { from: 'find' });
  env.find.at = rows[Math.min(rows.length - 1, Math.max(0, i + (e.key === 'ArrowDown' ? 1 : -1)))].id;
  draw();
}

setupHold(document, window);
setupAct({ send: act, redraw: repaint, reload, now: nowMs, getView: () => view, openPair });
setupViews({
  getView: () => view, tz: TZ, reload, catchUp,
  host: {
    key: () => (env.openId === null ? env.other : `job:${env.openId}`), redraw: repaint, close: () => env.on.close(), snoozed: repaint, picks: true, waits: WAITS, reloads: true, yours: (id) => leftOf(wrapOf(view.snapshot)).get(id)?.n,
    show: (tab) => { env.tab = tab; repaint(); },
  },
});
// 每日整理的內容與按鈕跟原本首頁同一份（lists.js）；抓回來時開著的是〔每日整理〕才重畫。
setupLists({ getView: () => view, tz: TZ, reload, catchUp, redraw: repaint, host: { key: () => env.other, redraw: repaint } });
bindPair({ pair, refresh: async () => { await reload(); repaint(); } });
// 按鈕列按下去常會換位置：同一串連點的第二下不算。隔開的另一下（兩次確認）不受影響。
$('drawer').addEventListener('click', (e) => { if (e.target.closest('.dfoot button, .tabs button')) moved = true; });
for (const b of document.querySelectorAll('[data-go]')) b.addEventListener('click', () => { env.layout = b.dataset.go; draw(); });
search.addEventListener('input', () => setQuery(search.value));
search.addEventListener('keydown', findKey);
// 回到搜尋框時，有字就把清單再打開。
search.addEventListener('focus', () => { if (env.query.trim() && !env.find.open) { env.find.open = true; draw(); } });
// 焦點離開搜尋框（按 Tab、點別處）就收起來。點清單裡面不算：清單上按下時不讓搜尋框失去焦點。
// 只收清單、不整頁重畫：按下滑鼠時就會失去焦點，這時重畫會把正要點的按鈕或連結換掉，放開時就點不到了。
search.addEventListener('blur', (e) => { if (env.find.open && !e.relatedTarget?.closest('.finder')) { env.find.open = false; renderFind(null, env); } });
$('find').addEventListener('mousedown', (e) => e.preventDefault());
$('scrim').addEventListener('click', env.on.close);
document.addEventListener('click', (e) => {
  if (e.detail < 2) moved = false;
  else if (moved) { e.preventDefault(); e.stopImmediatePropagation(); }
}, true);
$('corner').addEventListener('click', () => toggleEnded());
$('small-btn').addEventListener('click', () => toggleSmall());
// 點清單外面就收：先記下來（點到的按鈕處理完就被重畫換掉了，那時才問會問不到），那一下沒有重畫到才自己畫。
document.addEventListener('click', (e) => {
  if (!e.target.closest('#ended, #corner')) env.ended.open = false;
  if (!e.target.closest('#small, #small-btn')) env.small = false;
  if (!e.target.closest('.finder')) env.find.open = false;
}, true);
document.addEventListener('click', (e) => {
  if ((!env.ended.open && !$('ended').hidden) || (!env.small && !$('small').hidden) || (!env.find.open && !$('find').hidden)) draw();
  if (!e.target.closest('.dfoot') && closePop()) draw();
  // 按的那顆可能已經被重畫換掉：照按下當時在哪裡算。
  if (env.auto && !e.composedPath().includes($('auto'))) { env.auto = false; draw(); }
});
addEventListener('keydown', (e) => {
  if (e.key === '/' && !e.target.closest('input, textarea, select')) {
    e.preventDefault();
    if (env.openId === null && env.other === null) search.focus();
  }
  // 圖放大時 Esc 只關那張圖；輸入法選字中的不算。
  if (e.key !== 'Escape' || e.isComposing || document.querySelector('dialog[open]')) return;
  if (closePop()) draw();
  else if (env.auto) env.on.auto();
  else if (env.ended.open) toggleEnded(false);
  else if (env.small) toggleSmall(false);
  else if (env.openId !== null || env.other !== null) env.on.close();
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
