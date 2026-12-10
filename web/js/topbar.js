// 頁頂與系統橫條。資料怎麼變句子在 text.js、按鈕能不能按在 rules.js，這裡只把結果放上畫面。
import { h, fill } from './dom.js';
import { dayLabel, sysLines, whyText } from './text.js';
import { pressable } from './rules.js';
import { isPending, press, resultFor } from './act.js';

const $ = (id) => document.getElementById(id);
export const NOT_YET = '還沒接上';

function refreshButton() {
  return h('button', { class: 'btn sm', type: 'button', 'data-button': 'B02', on: { click: () => location.reload() } }, '重新整理');
}

function renderSys(view) {
  const rows = sysLines(view).map((line) =>
    h('div', { class: 'sys', role: 'status', 'data-sys': line.kind },
      h('span', { class: 'tx' }, h('b', {}, line.bold), line.text ? ` ${line.text}` : null),
      line.refresh ? refreshButton() : null));
  fill($('sys'), rows);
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
    const res = h('span', { class: 'res', 'aria-live': 'polite' });
    fill(pair,
      h('button', { class: 'btn ghost sm', type: 'button', 'data-button': 'B03', on: { click: () => fill(res, NOT_YET) } }, '輸入配對碼'),
      res);
  }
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
  fill($('today'), dayLabel(view.now, timeZone));
  renderConn(view);
  renderCapture(view);
  renderSys(view);
}

// 畫畫面時出錯（後端給了格式外的值）：頁頂下面寫一行，不留一頁空殼。
export function renderBroken(message) {
  fill($('sys'),
    h('div', { class: 'sys', role: 'status', 'data-sys': 'broken' },
      h('span', { class: 'tx' }, h('b', {}, '畫面出錯。'), ` ${message}`),
      refreshButton()));
}

// getView：拿當下那份資料（整包換過也拿得到新的）；onMenu：按〔選單〕做的事（打開整個左欄），沒給寫「還沒接上」。
export function bindTop(getView, { onMenu = null } = {}) {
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
