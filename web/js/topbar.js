// 頁頂、系統橫條與配對列。資料怎麼變句子在 text.js、按鈕能不能按在 rules.js，這裡只把結果放上畫面。
import { h, fill } from './dom.js';
import { later } from './hold.js';
import { connText, dayLabel, DOWN_TEXT, LOCKED_TEXT, pairText, sysLines, whyText } from './text.js';
import { pressable } from './rules.js';
import { isPending, press, resultFor } from './act.js';

const $ = (id) => document.getElementById(id);
export const NOT_YET = '尚未支援';

// main.js 在 bindTop 交進來：送配對碼（source.js 的 pair）、原地重抓整包再重畫。沒交時（單元測試）配對列照畫、按了沒反應。
let deps = { pair: null, refresh: null };
// 最近一次畫頁頂的資料與時區：B03 開合、配對列換字時重畫整個頁頂用。
let last = { view: null, tz: null };

// ---- 〔重新整理〕 ----
// 「資料停在幾分鐘前」那行的〔重新整理〕原地重抓＋重畫，手上那包留著；網頁換新版、拿不到資料（開場就沒畫出總表）照舊整頁重載。
// 按下後的字記在這裡：redraw() 會重建系統橫條，直接寫在按鈕旁會被洗掉。重抓成功（連上了）就清掉。
let staleNote = '';
async function refreshStale() {
  if (staleNote === '處理中…') return; // 還在重抓：連按不再發一次
  staleNote = '處理中…';
  renderAgain();
  try {
    await deps.refresh();
  } catch {}
  const still = last.view?.error?.kind === 'unreadable' ? '仍無法讀取' : '仍無法連線';
  staleNote = last.view?.transport === 'up' ? '' : still;
  renderAgain();
  // 重畫換掉了那顆：焦點還給新的那顆（連上了那行就不在，焦點留在原處）。
  document.querySelector('[data-sys="stale"] [data-button="B02"]')?.focus();
}
function refreshButton(kind) {
  const inPlace = kind === 'stale' && deps.refresh;
  return h('button', { class: 'btn sm', type: 'button', 'data-button': 'B02', on: { click: inPlace ? refreshStale : () => location.reload() } }, '重新整理');
}

// ---- 提醒收起 ----
// 換新版沒換成、系統提醒可以〔收起〕：收起的記在這個分頁（鍵是 sysLines 給的 key），重新整理會再攤開（後端不記）。
// 收起後連線燈右邊剩「N 則提醒」，點了全部攤開。新進來的提醒鍵不在這裡，照樣攤開。
const folded = new Set();

function foldLine(key) {
  folded.add(key);
  renderAgain();
  document.querySelector('#rems button')?.focus();
}
function unfoldAll() {
  folded.clear();
  renderAgain();
  document.querySelector('#sys [data-fold]')?.focus();
}

const sysText = (line) => [h('b', {}, line.bold), line.text ? ` ${line.text}` : null];

function renderSys(view) {
  const lines = sysLines(view);
  // 已經不在的提醒不留著（同一則之後再出現時照樣攤開）。
  const live = new Set(lines.map((l) => l.key).filter(Boolean));
  for (const k of folded) if (!live.has(k)) folded.delete(k);
  const rows = lines.filter((l) => !(l.key && folded.has(l.key))).map((line) =>
    h('div', { class: 'sys', role: 'status', 'data-sys': line.kind },
      h('span', { class: 'tx' }, ...sysText(line)),
      line.refresh ? refreshButton(line.kind) : null,
      line.kind === 'stale' && staleNote ? h('span', { class: 'res', 'aria-live': 'polite', 'data-refresh': 'note' }, staleNote) : null,
      line.key ? h('button', { class: 'btn ghost sm', type: 'button', 'data-fold': line.kind, on: { click: () => foldLine(line.key) } }, '收起') : null));
  fill($('sys'), rows);
  const n = lines.filter((l) => l.key && folded.has(l.key)).length;
  fill($('rems'), n ? h('button', { class: 'rem', type: 'button', 'aria-label': `已收起 ${n} 則提醒，按此展開`, on: { click: unfoldAll } }, `${n} 則提醒`) : null);
}

// ---- 配對列 ----
// 沒配對、後端的網頁按鈕開著就畫一條，只寫一次：「還沒配對。會改東西的按鈕先不能按，看東西照常。〔輸入配對碼〕」
// （各列不再寫「還沒配對，先不能按」）。按〔輸入配對碼〕（B03）在同一條展開輸入格與〔配對〕，再按收起。
// 放在頁頂裡獨立的 #pairbar，不在 #sys：系統橫條每次重畫都整個重建，輸入框放那裡打到一半的字會不見。
// 照 now 的 pairSig：簽名沒變整列不重建，輸入框的字與焦點都留著；失敗那句只改列上那個 span 的字。
let pairOpen = false;
let pairSig = null;
let pairMsg = { text: '', bad: false };
let pairBusy = false;

// 收到「沒配對」時由 act.js 叫：打開配對列。
export function openPair() {
  pairOpen = true;
}

function pairMsgSpan() {
  return document.querySelector('#pairbar [data-pair="msg"]');
}
function showPairMsg() {
  const el = pairMsgSpan();
  if (!el) return;
  el.className = `res${pairMsg.bad ? ' bad' : ''}`;
  el.textContent = pairMsg.text;
}

async function submitPair(input, btn) {
  if (pairBusy || !deps.pair) return;
  const code = input.value.trim();
  pairBusy = true;
  btn.disabled = true;
  pairMsg = { text: '處理中…', bad: false };
  showPairMsg();
  let said;
  try {
    said = pairText(await deps.pair(code));
  } catch {
    said = { ok: false, text: DOWN_TEXT };
  }
  pairBusy = false;
  btn.disabled = false;
  if (said.ok) {
    pairMsg = { text: '', bad: false };
    // 重抓整包：這次帶著剛拿到的鑰匙，後端會回「配過了」。
    await deps.refresh?.();
    return;
  }
  pairMsg = { text: said.text, bad: true };
  showPairMsg();
}

function pairStrip() {
  const toggle = h('button', { class: `btn sm${pairOpen ? ' ghost' : ''}`, type: 'button', 'data-button': 'B03', 'aria-expanded': String(pairOpen), on: { click: togglePair } }, pairOpen ? '收起配對碼' : '輸入配對碼');
  const head = h('span', { class: 'tx' }, h('b', {}, '尚未配對。'), ` ${LOCKED_TEXT}`);
  if (!pairOpen) return h('div', { class: 'sys pairs', 'data-pair': 'strip' }, head, toggle);
  const input = h('input', {
    class: 'fld pc', type: 'text', inputmode: 'numeric', maxlength: 8, autocomplete: 'off', 'aria-label': '配對碼', placeholder: '8 位數字', 'data-pair': 'code',
  });
  const btn = h('button', { class: 'btn sm', type: 'submit', 'data-pair': 'go' }, '配對');
  // 用 form：按 Enter 等於按〔配對〕；送出中按鈕停用時焦點留在輸入框。
  const form = h('form', { class: 'pairf', 'data-pair': 'form', on: { submit: (e) => { e.preventDefault(); submitPair(input, btn); } } }, input, btn);
  return h('div', { class: 'sys pairs', 'data-pair': 'strip', 'data-open': 'yes' },
    head, toggle,
    h('div', { class: 'pairin' },
      h('span', { class: 'tx' }, '請在自己的終端機取得 8 位數配對碼並輸入，即可啟用此瀏覽器的按鈕。配對碼僅供本人瀏覽器使用，請勿提供給 Claude。'),
      form,
      h('span', { class: `res${pairMsg.bad ? ' bad' : ''}`, 'aria-live': 'polite', 'data-pair': 'msg' }, pairMsg.text)));
}

function renderPair(view) {
  const s = view.snapshot;
  const show = !!s && s.paired !== true && s.buttons_open === true;
  const sig = `${!!s}|${s?.paired === true}|${s?.buttons_open === true}|${pairOpen}`;
  if (sig === pairSig) return;
  pairSig = sig;
  // 配好了或收起輸入格：下次打開時不留上一次的失敗字。
  if (!show || !pairOpen) pairMsg = { text: '', bad: false };
  fill($('pairbar'), show ? pairStrip() : null);
}

// 新面板只用配對這一條（頁頂別的東西它沒有）：重畫時叫 renderPairOnly，開頁時叫一次 bindPair。
export function renderPairOnly(view) {
  last = { view, tz: null, pairOnly: true };
  renderPair(view);
}
export function bindPair({ pair, refresh }) {
  deps = { pair, refresh };
}

function renderConn(view) {
  const up = view.transport === 'up';
  const conn = $('conn');
  conn.dataset.conn = up ? 'ok' : 'unstable';
  const stalled = up && Number.isFinite(view.snapshot?.stalled_since);
  $('lamp').classList.toggle('y', !up || stalled);
  fill($('conn-text'), connText(up, stalled));
  // 右上只寫狀態；沒配對時〔輸入配對碼〕在頁頂那條（按鈕沒開時系統橫條寫「網頁按鈕沒開」，也不出輸入格）。
  const pair = $('pair');
  const paired = view.snapshot?.paired === true;
  pair.dataset.paired = paired ? 'yes' : 'no';
  fill(pair, h('span', { class: 'n' }, paired ? '已配對' : '未配對'));
}

// B03：展開或收起配對那條的輸入格，整條重畫；焦點：展開時進輸入格，收起時還給新畫的那顆 B03（鍵盤操作的人焦點不掉）。
function togglePair() {
  pairOpen = !pairOpen;
  renderAgain();
  if (pairOpen) document.querySelector('#pairbar [data-pair="code"]')?.focus();
  else document.querySelector('#pairbar [data-button="B03"]')?.focus();
}

function renderAgain() {
  if (!last.view || later('top', renderAgain)) return;
  if (last.pairOnly) renderPair(last.view);
  else renderTop(last.view, last.tz);
}

// 〔記下〕送出時的那筆：輸入框的字在按下那刻讀。
const capture = (view) => ({ code: 'B01', job: null, scope: 'B01', check: view.snapshot?.buttons?.B01?.check ?? null });

function renderCapture(view) {
  const btn = $('cap-btn');
  const res = $('cap-res');
  const state = pressable({ up: view.transport === 'up', snapshot: view.snapshot, button: view.snapshot?.buttons?.B01 });
  // 整包沒有 notes 那欄＝後端還沒接上：照樣畫、停用，旁邊寫「還沒接上」（比沒配對、連不上先寫：配了也還是記不了）。
  const wired = !view.snapshot || 'notes' in view.snapshot;
  btn.hidden = wired && state === null;
  btn.disabled = !wired || (state !== null && (!state.can || isPending(capture(view))));
  btn.dataset.button = 'B01';
  const r = resultFor('B01');
  // 沒配對、連不上：輸入框一起停用，原因寫在框裡（頁頂那條已經說過一次，旁邊不再寫）；其他原因照舊寫在按鈕旁。
  const input = $('cap-text');
  const locked = wired && state && !state.can && (state.why === 'unpaired' || state.why === 'offline') ? state.why : null;
  input.disabled = !wired || !!locked;
  input.placeholder = locked === 'unpaired' ? '尚未配對，暫時無法記錄' : locked === 'offline' ? '連線中斷，暫時無法記錄' : '記一句：想到什麼先記下，之後再整理';
  if (locked) btn.title = whyText(locked);
  else btn.removeAttribute('title');
  const why = !wired ? NOT_YET : state && !state.can && !locked ? whyText(state.why) : null;
  res.className = `res${why ? '' : r?.phase === 'ok' ? ' ok' : r?.phase === 'bad' ? ' bad' : ''}`;
  fill(res, why ?? r?.text ?? '');
}

// 時間過了、資料沒變時只換橫條裡的字：「資料停在 N 分鐘前」「（N 分鐘前開始）」跟著時間走。
// 只換字、不重建那幾行，焦點在〔重新整理〕〔收起〕上時不會被搶走；行數或種類跟畫面上的對不上（不該發生）才整條重畫。
export function tickSys(view) {
  const lines = sysLines(view).filter((l) => !(l.key && folded.has(l.key)));
  const rows = [...document.querySelectorAll('#sys > .sys')];
  if (rows.length !== lines.length || rows.some((row, i) => row.dataset.sys !== lines[i].kind)) {
    renderSys(view);
    return;
  }
  lines.forEach((line, i) => {
    const tx = rows[i].querySelector('.tx');
    const want = line.bold + (line.text ? ` ${line.text}` : '');
    if (tx && tx.textContent !== want) fill(tx, sysText(line));
  });
}

// 日期那格單獨換：開著過了半夜也對。
export function renderToday(view, timeZone) {
  fill($('today'), dayLabel(view.now, timeZone));
}

export function renderTop(view, timeZone) {
  last = { view, tz: timeZone };
  // 連上了就不留「還是連不上」。
  if (view.transport === 'up') staleNote = '';
  renderToday(view, timeZone);
  renderConn(view);
  renderCapture(view);
  renderPair(view);
  renderSys(view);
}

// 畫畫面時出錯（後端給了格式外的值）：頁頂下面寫一行，不留一頁空殼。
export function renderBroken(message) {
  fill($('sys'),
    h('div', { class: 'sys', role: 'status', 'data-sys': 'broken' },
      h('span', { class: 'tx' }, h('b', {}, '畫面發生錯誤。'), ` ${message}`),
      refreshButton('broken')));
}

// 頁頂高度給 CSS（--toph）：左欄與右側面板黏在頁頂下面。系統橫條換行、配對列出現、視窗變寬窄都會改頁頂高度，
// 用 ResizeObserver 跟著量。在 bindTop 裡掛、不寫在模組最上層：node 單元測試會經 rows.js 載入這支，那裡沒有 document。
function watchTop() {
  const top = document.querySelector('header.top');
  if (!top) return;
  const set = () => document.documentElement.style.setProperty('--toph', `${top.offsetHeight}px`);
  set();
  if (typeof ResizeObserver === 'function') new ResizeObserver(set).observe(top);
}

// getView：拿當下那份資料（整包換過也拿得到新的）；onMenu：按〔選單〕做的事（打開整個左欄），沒給寫「還沒接上」；
// pair：送配對碼（回後端的回應）；refresh：原地重抓整包再重畫（配對成功、資料停在幾分鐘前按〔重新整理〕用）。
export function bindTop(getView, { onMenu = null, pair = null, refresh = null } = {}) {
  deps = { pair, refresh };
  watchTop();
  $('cap').addEventListener('submit', (e) => {
    e.preventDefault();
    // 按 Enter 也會走到這裡：沒畫出來（hidden）或停用的〔記下〕都不送；空白不送。
    const btn = $('cap-btn');
    const text = $('cap-text').value.trim();
    if (btn.hidden || btn.disabled || !text) return;
    // 成功後只在框裡還是送出那句時清空：處理中又打的字留著。
    press({ ...capture(getView()), input: () => ({ text }), onOk: () => { if ($('cap-text').value.trim() === text) $('cap-text').value = ''; } });
  });
  $('menu').addEventListener('click', () => (onMenu ? onMenu() : fill($('menu-res'), NOT_YET)));
}
