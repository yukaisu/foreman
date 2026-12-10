// 右側面板的外框：表頭（麵包屑、〔關閉〕／手機的〔← 回總表〕）、分頁、內容、底部按鈕區。裡面放什麼由呼叫的人給。
// 打開時 #lay 加 open：左欄收成只剩圖示與件數的窄條、總表變窄、右邊出現面板；寬 640 以下面板佔滿全寬、總表收起。
//   openPanel({key, crumbs, tabs, tab, body, foot, back, refresh})
//     key     這個面板是誰（例 job:412、rev:3、pick），選中那列照它加框
//     crumbs  麵包屑字串陣列，最後一個是標題
//     tabs    [{key, label}]；只有一個時不畫分頁列
//     body、foot  (tab) => 元素；foot 回 null 不畫底部
//     back    {label, onClick} 或 null：例如規劃中的〔回到挑選〕
//     refresh () => 新的 spec：畫面重畫（按鈕有了結果）時照它重組；沒給就照舊的畫
//   closePanel()、panelKey()、showTab(key)、redrawPanel()
import { h, fill } from './dom.js';

const $ = (id) => document.getElementById(id);
let cur = null;
let onChange = () => {};

// main.js 交進來：面板開關之後要重畫總表（選中那列的框、左欄窄條）。
export function setupPanel(fn) {
  onChange = fn;
}

export function panelKey() {
  return cur?.key ?? null;
}

export function openPanel(spec) {
  const same = cur?.key === spec.key;
  const tab = spec.tab ?? (same ? cur.tab : null);
  cur = { ...spec, tab: (spec.tabs ?? []).some((t) => t.key === tab) ? tab : spec.tabs?.[0]?.key ?? null };
  draw();
  if (!same) {
    onChange();
    $('panel').scrollTop = 0;
    // 手機寬度總表收起：把面板捲到看得到。
    if (window.matchMedia('(max-width: 640px)').matches) window.scrollTo(0, 0);
  }
}

export function closePanel() {
  if (!cur) return;
  const key = cur.key;
  cur = null;
  $('lay').classList.remove('open');
  const el = $('panel');
  el.hidden = true;
  el.replaceChildren();
  onChange();
  // 焦點還給選中的那列的〔看摘要〕，鍵盤使用者不會掉到頁首。
  const id = key.split(':')[1];
  document.querySelector(`[data-job="${id}"] [data-button="B10"], [data-rev="${id}"] [data-button="B10"]`)?.focus();
}

export function showTab(key) {
  if (!cur) return;
  cur.tab = key;
  draw();
}

// 畫面重畫時呼叫：照 refresh 重組內容，分頁不變。
export function redrawPanel() {
  if (!cur) return;
  if (cur.refresh) {
    const next = cur.refresh();
    if (!next) return closePanel();
    cur = { ...cur, ...next, tab: (next.tabs ?? []).some((t) => t.key === cur.tab) ? cur.tab : next.tabs?.[0]?.key ?? null };
  }
  draw();
}

// 面板黏在頁頂下面：頁頂高度跟著系統橫條變，量了設給 CSS。
function stickTop() {
  const top = document.querySelector('header.top')?.offsetHeight ?? 56;
  document.documentElement.style.setProperty('--toph', `${top}px`);
}

function draw() {
  const el = $('panel');
  stickTop();
  $('lay').classList.add('open');
  el.hidden = false;
  const crumbs = cur.crumbs ?? [];
  const title = crumbs.at(-1) ?? '';
  const tabs = cur.tabs ?? [];
  const head = h('div', { class: 'ph' },
    h('button', { class: 'btn ghost sm back', type: 'button', 'data-button': 'B50', on: { click: closePanel } }, '← 回總表'),
    h('h2', { class: 'tl', id: 'panel-title' }, crumbs.slice(0, -1).map((c) => [h('span', { class: 'up' }, c), ' › ']), title),
    cur.back ? h('button', { class: 'btn ghost sm', type: 'button', on: { click: cur.back.onClick } }, cur.back.label) : null,
    h('button', { class: 'btn ghost sm close', type: 'button', 'data-button': 'B50', on: { click: closePanel } }, '關閉'));
  const tabRow = tabs.length > 1
    ? h('div', { class: 'ptabs', role: 'tablist', 'aria-label': '面板分頁' }, tabs.map((t) =>
      h('button', {
        type: 'button', role: 'tab', class: t.key === cur.tab ? 'on' : null, 'aria-selected': String(t.key === cur.tab), 'data-tab': t.key,
        on: { click: () => showTab(t.key) },
      }, t.label)))
    : null;
  const body = typeof cur.body === 'function' ? cur.body(cur.tab) : cur.body;
  const foot = typeof cur.foot === 'function' ? cur.foot(cur.tab) : cur.foot;
  el.setAttribute('aria-labelledby', 'panel-title');
  el.dataset.panel = cur.key;
  fill(el, head, tabRow, h('div', { class: 'pb', role: tabRow ? 'tabpanel' : null }, body), foot ? h('div', { class: 'pf' }, foot) : null);
}
