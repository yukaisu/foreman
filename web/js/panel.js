// 右側面板的外框：表頭（麵包屑、〔關閉〕／手機的〔← 回總表〕）、分頁、內容、底部按鈕區。裡面放什麼由呼叫的人給。
// 打開時 #lay 加 open：左欄收成只剩圖示與件數的窄條、總表變窄、右邊出現面板；寬 640 以下面板佔滿全寬、總表收起。
//   openPanel({key, crumbs, tabs, tab, body, foot, back, refresh})
//     key     這個面板是誰（例 job:412、rev:3、pick），選中那列照它加框
//     crumbs  麵包屑陣列，最後一個是標題；每項是字串，或 {text, onClick}（點得回上一層，例：清單裡點進一件時的「以後」）
//     tabs    [{key, label}]；只有一個時不畫分頁列
//     body、foot  (tab) => 元素；foot 回 null 不畫底部
//     back    {label, onClick} 或 null：例如規劃中的〔回到挑選〕
//     refresh () => 新的 spec：畫面重畫（按鈕有了結果）時照它重組；沒給就照舊的畫
//     origin  從左欄哪一類清單點進來的（例 later）：關掉時焦點還給左欄那一項，左欄那一項照樣框著
//   closePanel()、panelKey()、panelOrigin()、showTab(key)、redrawPanel()
import { h, fill } from './dom.js';
import { later } from './hold.js';

const $ = (id) => document.getElementById(id);
let cur = null;
let toTop = false; // 欠著的那次換了分頁：補畫時從最上面開始
let opens = 0; // 打開過幾次：欠著的關面板，等到時又打開過就不關
let onChange = () => {};

// main.js 交進來：面板開關之後要重畫總表（選中那列的框、左欄窄條）。
export function setupPanel(fn) {
  onChange = fn;
  // 送出中使用者自己點了別處或捲動：送完不把焦點搶回那顆鈕。
  const forget = () => {
    lost = null;
  };
  document.addEventListener('pointerdown', forget, true);
  document.addEventListener('wheel', forget, { capture: true, passive: true });
}

export function panelKey() {
  return cur?.key ?? null;
}

// 這個面板是從左欄哪一類清單點進來的；不是回 null。
export function panelOrigin() {
  return cur?.origin ?? null;
}

const hasTab = (spec, key) => (spec.tabs ?? []).some((t) => t.key === key);

// 要的分頁還沒有（內容還在讀）：先停在第一個，記著 want，內容回來有那個分頁時再切過去。
function pickTab(spec, want) {
  if (want && hasTab(spec, want)) return { tab: want, want: null };
  return { tab: spec.tabs?.[0]?.key ?? null, want: want ?? null };
}

export function openPanel(spec) {
  opens++;
  const same = cur?.key === spec.key;
  const want = spec.tab ?? (same ? cur.want ?? cur.tab : null);
  cur = { ...spec, ...pickTab(spec, want) };
  draw({ keepScroll: false });
  if (!same) {
    onChange();
    // 手機寬度總表收起：把面板捲到看得到。
    if (window.matchMedia('(max-width: 640px)').matches) window.scrollTo(0, 0);
    // 鍵盤使用者：焦點移到面板標題。
    document.getElementById('panel-title')?.focus();
  }
}

export function closePanel() {
  if (!cur) return;
  const key = cur.key;
  // 等放開才關；那一下若打開了別的面板，就不關。
  const n = opens;
  if (later('close', () => opens === n && closePanel())) return;
  const origin = cur.origin ?? null;
  cur = null;
  lost = null;
  $('lay').classList.remove('open');
  const el = $('panel');
  el.hidden = true;
  el.replaceChildren();
  onChange();
  // 焦點還給打開它的地方，鍵盤使用者不會掉到頁首：左欄清單、從清單點進去的一件還給左欄那一項
  // （寬 640 以下左欄看不到，還給〔選單〕），其他還給選中那列的〔檢視摘要〕。
  const [kind, id] = key.split(':');
  if (kind === 'list' || kind === 'menu' || origin) {
    const entry = document.querySelector(`#side [data-entry="${CSS.escape(origin ?? id ?? '')}"]`);
    (entry && entry.getClientRects().length ? entry : document.getElementById('menu'))?.focus();
    return;
  }
  document.querySelector(`[data-job="${id}"] [data-button="B10"], [data-rev="${id}"] [data-button="B10"]`)?.focus();
}

// 換分頁：只收這個面板有的分頁；使用者自己換過就不再等之前想去的那個。
export function showTab(key) {
  if (!cur || !hasTab(cur, key)) return;
  cur.tab = key;
  cur.want = null;
  // 送出成功後也會自己切分頁，那時可能正按著別顆。
  toTop = later('panel', redrawPanel);
  if (!toTop) draw({ keepScroll: false });
}

// 畫面重畫時呼叫：照 refresh 重組內容，分頁不變。
export function redrawPanel() {
  if (!cur || later('panel', redrawPanel)) return;
  if (cur.refresh) {
    const next = cur.refresh();
    if (!next) return closePanel();
    const merged = { ...cur, ...next };
    const picked = cur.want && hasTab(merged, cur.want) ? { tab: cur.want, want: null } : { tab: hasTab(merged, cur.tab) ? cur.tab : merged.tabs?.[0]?.key ?? null, want: cur.want };
    const moved = picked.tab !== cur.tab;
    cur = { ...merged, ...picked };
    return draw({ keepScroll: !moved });
  }
  draw({ keepScroll: true });
}

// 重畫前焦點在面板裡哪一顆（分頁、按鈕、選項），重畫後找回來；打字格由 main.js 的 redraw 還。
function focusKey(el) {
  if (!el || !$('panel').contains(el) || el.dataset.draft) return null;
  const d = el.dataset;
  if (d.tab) return `[data-tab="${d.tab}"]`;
  if (el.id === 'panel-title') return '#panel-title';
  if (el.classList.contains('back')) return '.ph .back';
  if (el.classList.contains('close')) return '.ph .close';
  if (d.crumb) return `[data-crumb="${CSS.escape(d.crumb)}"]`;
  if (d.denied) return `[data-denied="${d.denied}"]`;
  // 內文裡的產出檔名：同一頁重畫回到那個字；點下去換到〔產出〕後找不到，落到面板標題（同〔打開〕）。
  if (d.file) return `[data-file="${CSS.escape(d.file)}"]`;
  if (!d.button) return null;
  return `[data-button="${d.button}"]${d.option ? `[data-option="${CSS.escape(d.option)}"]` : ''}${d.item ? `[data-item="${CSS.escape(d.item)}"]` : ''}`;
}

// 按下的那顆送出中會停用，焦點掉到頁面最外層：記著是哪顆，送完重畫時那顆能按了再還回去。
let lost = null;

function draw({ keepScroll = true } = {}) {
  const el = $('panel');
  const active = document.activeElement;
  const focus = focusKey(active) ?? (!active || active === document.body ? lost : null);
  const scroll = keepScroll && !toTop ? el.querySelector('.pb')?.scrollTop ?? 0 : 0;
  toTop = false;
  $('lay').classList.add('open');
  el.hidden = false;
  const crumbs = cur.crumbs ?? [];
  const title = textOf(crumbs.at(-1) ?? '');
  const tabs = cur.tabs ?? [];
  const head = h('div', { class: 'ph' },
    h('button', { class: 'btn ghost sm back', type: 'button', 'data-button': 'B50', on: { click: closePanel } }, '← 回總表'),
    h('h2', { class: 'tl', id: 'panel-title', tabindex: -1 }, crumbs.slice(0, -1).map((c) => [crumb(c), ' › ']), title),
    cur.back ? h('button', { class: 'btn ghost sm', type: 'button', on: { click: cur.back.onClick } }, cur.back.label) : null,
    h('button', { class: 'btn ghost sm close', type: 'button', 'data-button': 'B50', on: { click: closePanel } }, '關閉'));
  const tabRow = tabs.length > 1
    ? h('div', { class: 'ptabs', role: 'tablist', 'aria-label': '面板分頁', on: { keydown: tabKeys } }, tabs.map((t) =>
      h('button', {
        type: 'button', role: 'tab', id: `ptab-${t.key}`, class: t.key === cur.tab ? 'on' : null, 'aria-selected': String(t.key === cur.tab),
        'aria-controls': 'panel-body', tabindex: t.key === cur.tab ? 0 : -1, 'data-tab': t.key,
        on: { click: () => showTab(t.key) },
      }, t.label)))
    : null;
  // 內容畫壞（後端給了格式外的值）不留半套：面板裡寫一行，按鈕區不畫。
  let body;
  let foot;
  try {
    body = typeof cur.body === 'function' ? cur.body(cur.tab) : cur.body;
    foot = typeof cur.foot === 'function' ? cur.foot(cur.tab) : cur.foot;
  } catch (e) {
    body = h('p', { class: 'miss' }, `這一頁畫不出來：${String(e?.message ?? e)}`);
    foot = null;
  }
  el.setAttribute('aria-labelledby', 'panel-title');
  el.dataset.panel = cur.key;
  const pb = h('div', { class: 'pb', id: 'panel-body', role: tabRow ? 'tabpanel' : null, 'aria-labelledby': tabRow ? `ptab-${cur.tab}` : null }, body);
  fill(el, head, tabRow, pb, foot ? h('div', { class: 'pf' }, foot) : null);
  pb.scrollTop = scroll;
  const back = focus ? el.querySelector(focus) : null;
  // 捲動位置上面已經還回去，還焦點不再捲。
  if (back && !back.disabled) back.focus({ preventScroll: true });
  // 按的那顆送完不見了（例：回報全文按〔標示已讀〕、考題送出後按鈕收掉）：焦點落在頁面最外層，移到面板標題，
  // 鍵盤使用者不會掉到頁首。清單另有更貼切的去處（最上面那行結果字），它會在這之後再移一次。
  else if (focus && !back && document.activeElement === document.body) document.getElementById('panel-title')?.focus({ preventScroll: true });
  lost = back?.disabled ? focus : null;
}

// 麵包屑的一項：字串畫成灰字；{text, onClick} 畫成點得回去的按鈕。
const textOf = (c) => (typeof c === 'string' ? c : c?.text ?? '');
function crumb(c) {
  if (typeof c === 'string' || !c?.onClick) return h('span', { class: 'up' }, textOf(c));
  return h('button', { class: 'up', type: 'button', 'data-crumb': c.text, on: { click: c.onClick } }, c.text);
}

// 分頁列：左右鍵換分頁（照常見的分頁按法）。
function tabKeys(e) {
  if (!cur || !['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) return;
  const keys = (cur.tabs ?? []).map((t) => t.key);
  const i = keys.indexOf(cur.tab);
  const next = e.key === 'Home' ? 0 : e.key === 'End' ? keys.length - 1 : (i + (e.key === 'ArrowRight' ? 1 : keys.length - 1)) % keys.length;
  e.preventDefault();
  showTab(keys[next]);
  document.getElementById(`ptab-${keys[next]}`)?.focus();
}
