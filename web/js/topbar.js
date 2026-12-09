// 頁頂與系統橫條。資料怎麼變句子在 text.js、按鈕能不能按在 rules.js，這裡只把結果放上畫面。
import { h, fill } from './dom.js';
import { dayLabel, sysLines, whyText } from './text.js';
import { pressable } from './rules.js';

const $ = (id) => document.getElementById(id);
const NOT_YET = '還沒接上';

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

function renderCapture(view) {
  const btn = $('cap-btn');
  const res = $('cap-res');
  const state = pressable({ up: view.transport === 'up', snapshot: view.snapshot, button: view.snapshot?.buttons?.B01 });
  btn.hidden = state === null;
  btn.disabled = state !== null && !state.can;
  btn.dataset.button = 'B01';
  fill(res, state && !state.can ? whyText(state.why) : '');
}

export function renderTop(view, timeZone) {
  fill($('today'), dayLabel(view.now, timeZone));
  renderConn(view);
  renderCapture(view);
  renderSys(view);
}

export function bindTop() {
  $('cap').addEventListener('submit', (e) => {
    e.preventDefault();
    if (!$('cap-btn').disabled) fill($('cap-res'), NOT_YET);
  });
  $('menu').addEventListener('click', () => fill($('menu-res'), NOT_YET));
}
