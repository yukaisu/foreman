// 頁頂、系統橫條與配對列。資料怎麼變句子在 text.js、按鈕能不能按在 rules.js，這裡只把結果放上畫面。
import { h, fill } from './dom.js';
import { dayLabel, DOWN_TEXT, pairText, sysLines, whyText } from './text.js';
import { pressable } from './rules.js';
import { isPending, press, resultFor } from './act.js';

const $ = (id) => document.getElementById(id);
export const NOT_YET = '還沒接上';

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
  staleNote = last.view?.transport === 'up' ? '' : '還是連不上';
  renderAgain();
  // 重畫換掉了那顆：焦點還給新的那顆（連上了那行就不在，焦點留在原處）。
  document.querySelector('[data-sys="stale"] [data-button="B02"]')?.focus();
}
function refreshButton(kind) {
  const inPlace = kind === 'stale' && deps.refresh;
  return h('button', { class: 'btn sm', type: 'button', 'data-button': 'B02', on: { click: inPlace ? refreshStale : () => location.reload() } }, '重新整理');
}

function renderSys(view) {
  const rows = sysLines(view).map((line) =>
    h('div', { class: 'sys', role: 'status', 'data-sys': line.kind },
      h('span', { class: 'tx' }, h('b', {}, line.bold), line.text ? ` ${line.text}` : null),
      line.refresh ? refreshButton(line.kind) : null,
      line.kind === 'stale' && staleNote ? h('span', { class: 'res', 'aria-live': 'polite', 'data-refresh': 'note' }, staleNote) : null));
  fill($('sys'), rows);
}

// ---- 配對列 ----
// 沒配對、後端的網頁按鈕開著、列是打開的（預設打開，B03 切換）才畫。放在頁頂裡獨立的 #pairbar，不在 #sys：
// 系統橫條每次重畫都整個重建，輸入框放那裡打到一半的字會不見。照 now 的 pairSig：簽名沒變整列不重建，輸入框的字與焦點都留著；
// 失敗那句只改列上那個 span 的字。
let pairOpen = true;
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
    // 重抓整包：開發時 source.js 看到手上有鑰匙就當配過；真後端照帶來的鑰匙給 paired。
    await deps.refresh?.();
    return;
  }
  pairMsg = { text: said.text, bad: true };
  showPairMsg();
}

function pairStrip() {
  const input = h('input', {
    class: 'fld pc', type: 'text', inputmode: 'numeric', maxlength: 8, autocomplete: 'off', 'aria-label': '配對碼', placeholder: '8 位數字', 'data-pair': 'code',
  });
  const btn = h('button', { class: 'btn sm', type: 'submit', 'data-pair': 'go' }, '配對');
  // 用 form：按 Enter 等於按〔配對〕；送出中按鈕停用時焦點留在輸入框。
  const form = h('form', { class: 'pairf', 'data-pair': 'form', on: { submit: (e) => { e.preventDefault(); submitPair(input, btn); } } }, input, btn);
  return h('div', { class: 'sys pairs', 'data-pair': 'strip' },
    h('span', { class: 'tx' }, h('b', {}, '輸入配對碼。'),
      ' 打開網頁的那個終端機會印一組 8 位數字，填進來，這個瀏覽器的按鈕就按得動。這組數字只給你自己的瀏覽器用，不要貼給 Claude。'),
    form,
    h('span', { class: `res${pairMsg.bad ? ' bad' : ''}`, 'aria-live': 'polite', 'data-pair': 'msg' }, pairMsg.text));
}

function renderPair(view) {
  const s = view.snapshot;
  const show = !!s && s.paired !== true && s.buttons_open === true && pairOpen;
  const sig = `${!!s}|${s?.paired === true}|${s?.buttons_open === true}|${pairOpen}`;
  if (sig === pairSig) return;
  pairSig = sig;
  // 配好了或收起來：下次打開時不留上一次的失敗字。
  if (!show) pairMsg = { text: '', bad: false };
  fill($('pairbar'), show ? pairStrip() : null);
}

function renderConn(view) {
  const up = view.transport === 'up';
  const conn = $('conn');
  conn.dataset.conn = up ? 'ok' : 'unstable';
  $('lamp').classList.toggle('y', !up);
  fill($('conn-text'), up ? '連線正常' : '連線不穩');
  const pair = $('pair');
  if (view.snapshot?.paired === true) {
    pair.dataset.paired = 'yes';
    fill(pair, h('span', { class: 'n' }, '已配對'));
  } else {
    pair.dataset.paired = 'no';
    // 按鈕沒開時不出輸入格（系統橫條寫「網頁按鈕沒開」），B03 照舊畫但只寫原因。
    const res = h('span', { class: 'res', 'aria-live': 'polite' });
    const canPair = view.snapshot?.buttons_open === true;
    fill(pair,
      h('button', {
        class: 'btn ghost sm', type: 'button', 'data-button': 'B03', 'aria-expanded': canPair ? String(pairOpen) : null,
        on: { click: () => (canPair ? togglePair() : fill(res, '網頁按鈕沒開')) },
      }, canPair && pairOpen ? '收起配對碼' : '輸入配對碼'),
      res);
  }
}

// B03：打開或收起配對列，整個頁頂（含這顆的字）重畫；焦點還給新畫的那顆 B03（鍵盤操作的人焦點不掉）。
function togglePair() {
  pairOpen = !pairOpen;
  renderAgain();
  document.querySelector('#pair [data-button="B03"]')?.focus();
}

function renderAgain() {
  if (last.view) renderTop(last.view, last.tz);
}

// 〔記下〕送出時的那筆：輸入框的字在按下那刻讀。
const capture = (view) => ({ code: 'B01', job: null, scope: 'B01', check: view.snapshot?.buttons?.B01?.check ?? null });

function renderCapture(view) {
  const btn = $('cap-btn');
  const res = $('cap-res');
  const state = pressable({ up: view.transport === 'up', snapshot: view.snapshot, button: view.snapshot?.buttons?.B01 });
  btn.hidden = state === null;
  btn.disabled = state !== null && (!state.can || isPending(capture(view)));
  btn.dataset.button = 'B01';
  const r = resultFor('B01');
  res.className = `res${state && !state.can ? '' : r?.phase === 'ok' ? ' ok' : r?.phase === 'bad' ? ' bad' : ''}`;
  fill(res, state && !state.can ? whyText(state.why) : r?.text ?? '');
}

export function renderTop(view, timeZone) {
  last = { view, tz: timeZone };
  // 連上了就不留「還是連不上」。
  if (view.transport === 'up') staleNote = '';
  fill($('today'), dayLabel(view.now, timeZone));
  renderConn(view);
  renderCapture(view);
  renderPair(view);
  renderSys(view);
}

// 畫畫面時出錯（後端給了格式外的值）：頁頂下面寫一行，不留一頁空殼。
export function renderBroken(message) {
  fill($('sys'),
    h('div', { class: 'sys', role: 'status', 'data-sys': 'broken' },
      h('span', { class: 'tx' }, h('b', {}, '畫面出錯。'), ` ${message}`),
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
