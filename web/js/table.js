// 摘要行、本週總表的標題列與各組。分組與排法在 board.js，一列怎麼畫在 rows.js。
// 標題列只在第一次畫（搜尋框不被換掉，打字時游標不會跑掉）；之後切分組、攤開、搜尋都只重畫 #groups，
// 按鈕有了結果（refreshTable）再多重畫摘要行 #sums 與標題列那幾顆按鈕。
import { h, fill, icon } from './dom.js';
import { byStream, classify, GROUP_ORDER, tabCount } from './board.js';
import { button, jobRow, mergedRow, newJobRow, revisionRow, rowState, whyLine } from './rows.js';
import { snoozeText } from './text.js';
import { NOT_YET } from './topbar.js';
import { panelKey } from './panel.js';
import { openJobPanel, openRevisionPanel } from './views.js';

const $ = (id) => document.getElementById(id);
const TITLES = { you: '等你', working: '在做', waiting: '在等', not_started: '還沒開始', finished: '做完' };

// 畫面自己的狀態：分組方式、搜尋字、攤開了哪些（key 例：finished、new、snoozed、kids:430、list:419、more:418、snooze:412）、
// 剛按〔併進…〕併掉的新工作（留一小列給〔復原〕）。
const ui = { by: 'state', query: '', allOpen: false, open: new Set(), closed: new Set(), merged: new Set() };
// 只跟著這一列的小攤開（〔⋯〕、〔晚點提醒〕）不跟〔全部攤開〕、搜尋一起攤。
const SMALL = /^(more|snooze):/;
let view;
let timeZone;
let els;

const searching = () => ui.query.trim() !== '';

// 剛按〔併進…〕併掉的新工作：在新工作那塊留一小列（併到哪、〔復原〕）。
export function markMerged(id) {
  ui.merged.add(id);
}

// 預設攤開：搜尋時全部攤開；回顧中做完組攤開。
function isOpen(key) {
  if (SMALL.test(key)) return ui.open.has(key);
  if (ui.closed.has(key)) return false;
  return ui.allOpen || ui.open.has(key) || searching() || (key === 'finished' && view.snapshot.mode === 'review');
}

function toggle(key) {
  if (isOpen(key)) {
    ui.open.delete(key);
    ui.closed.add(key);
  } else {
    ui.closed.delete(key);
    ui.open.add(key);
  }
  draw();
}

function ctxFor(c) {
  return {
    up: view.transport === 'up', snapshot: view.snapshot, now: view.now, tz: timeZone, isOpen, toggle, children: c.children, above: c.above,
    sel: panelKey(), openJob: (job, tab) => openJobPanel(job, tab), openRev: (rev) => openRevisionPanel(rev), markMerged,
  };
}

// 組頭右邊的〔攤開〕〔收起〕。
function toggleButton(key, label) {
  const on = isOpen(key);
  return h('button', { class: 'btn ghost sm', type: 'button', 'data-button': 'B30', 'aria-expanded': String(on), on: { click: () => toggle(key) } }, on ? '收起' : label);
}

function section(key, title, n, rows, { you = false, tool = null } = {}) {
  return h('section', { class: `grp${you ? ' you' : ''}`, 'aria-label': title, 'data-group': key },
    h('div', { class: 'gh' }, h('h3', {}, title), h('span', { class: 'n' }, `${n} 件`), h('span', { class: 'sp' }), tool),
    rows);
}

// 等你組最下面兩行（一般列）：新工作等你決定去留、晚點提醒。
function bottomLines(c, cx) {
  const lines = [];
  const merged = (view.snapshot.jobs ?? []).filter((j) => j && ui.merged.has(j.id) && j.merged_into);
  if (c.newJobs.length || merged.length) {
    const open = isOpen('new');
    lines.push(h('div', { class: 'row', 'data-line': 'new' }, icon('q', 'q'),
      h('div', {},
        h('div', { class: 'l1' }, h('span', { class: 'hd' }, c.newJobs.length ? `${c.newJobs.length} 件新工作等你決定去留` : '新工作都決定好了'), h('span', { class: 'right' }, toggleButton('new', '攤開'))),
        h('div', { class: 'l2' }, h('span', { class: 'tx' }, '還沒決定要不要做，攤開逐件選。')),
        open ? h('div', { class: 'exp' }, c.newJobs.map((j) => newJobRow(j, cx)), merged.map((j) => mergedRow(j, cx))) : null)));
  }
  if (c.snoozed.length) {
    const open = isOpen('snoozed');
    const first = c.snoozed[0];
    const more = c.snoozed.length > 1 ? `；還有 ${c.snoozed.length - 1} 件` : '';
    lines.push(h('div', { class: 'row', 'data-line': 'snoozed' }, icon('wait', 'wait'),
      h('div', {},
        h('div', { class: 'l1' }, h('span', { class: 'hd' }, `晚點提醒 ${c.snoozed.length} 件`), h('span', { class: 'right' }, toggleButton('snoozed', '攤開'))),
        h('div', { class: 'l2' }, h('span', { class: 'tx' }, `${first.stream ?? first.project}・${first.title}，${snoozeText(first.snooze, timeZone)}${more}`)),
        open ? h('div', { class: 'exp' }, c.snoozed.map((j) => jobRow(j, 'snoozed', cx))) : null)));
  }
  return lines;
}

function waitingRows(items, cx) {
  return items.map((w) => (w.type === 'rev' ? revisionRow(w.rev, cx) : jobRow(w.job, 'you', cx)));
}

function byStateGroups(c, cx) {
  const out = [];
  const tail = bottomLines(c, cx);
  if (c.waiting.length || tail.length) out.push(section('you', TITLES.you, c.waiting.length, [...waitingRows(c.waiting, cx), ...tail], { you: true }));
  for (const g of GROUP_ORDER) {
    const list = c.groups[g];
    if (!list.length) continue;
    // 做完組平常摺起，只有表頭與〔攤開〕；其他組一直攤著。
    const folded = g === 'finished' && !isOpen('finished');
    out.push(section(g, TITLES[g], list.length, folded ? [] : list.map((j) => jobRow(j, g, cx)), { tool: g === 'finished' ? toggleButton('finished', '攤開') : null }));
  }
  return out;
}

function byStreamGroups(c, cx) {
  const out = byStream(c).map((g) =>
    section(g.key === 'revisions' ? 'revisions' : `stream:${g.key}`, g.label, g.items.length,
      g.items.map((it) => (it.rev ? revisionRow(it.rev, cx) : jobRow(it.job, it.slot, cx)))));
  const tail = bottomLines(c, cx);
  if (tail.length) out.push(section('tail', '新工作與晚點提醒', c.newJobs.length + c.snoozed.length, tail, { you: true }));
  return out;
}

function draw() {
  if (!els) return;
  const c = classify(view.snapshot, { query: ui.query, flat: ui.by === 'stream' });
  const cx = ctxFor(c);
  fill(els.count, `${c.count} 件`);
  for (const [b, by] of [[els.byState, 'state'], [els.byStream, 'stream']]) {
    b.classList.toggle('on', ui.by === by);
    b.setAttribute('aria-pressed', String(ui.by === by));
  }
  fill(els.openAll, ui.allOpen ? '全部收起' : '全部攤開');
  const groups = ui.by === 'stream' ? byStreamGroups(c, cx) : byStateGroups(c, cx);
  if (!groups.length) groups.push(h('p', { class: 'empty' }, searching() ? `沒有符合「${ui.query.trim()}」的工作。` : '這週還沒有工作。'));
  fill(els.groups, groups);
}

// 摘要行（早會稿、規劃中、回顧中）：每週功能那件接上內容；這裡先寫還沒接上。
function sumRows(s) {
  const sums = [h('div', { class: 'sumrow', 'data-sum': 'standup' }, h('div', { class: 'sh' }, h('b', {}, '今天早會稿'), h('span', {}, NOT_YET)))];
  if (s.mode === 'planning' || s.mode === 'review') {
    sums.push(h('div', { class: `sumrow ${s.mode === 'planning' ? 'mode' : 'rv'}`, 'data-sum': 'mode' },
      h('div', { class: 'sh' }, h('b', {}, s.mode === 'planning' ? '規劃中' : '回顧中'), h('span', {}, `內容${NOT_YET}`))));
  }
  return sums;
}

// 標題列上的頁面層按鈕（〔全部看過〕）與它的停用原因、結果字（排在〔全部攤開〕後面）。
function pageTools() {
  const rs = rowState('B08');
  const seenAll = button(ctxFor({ children: {}, above: {} }), rs, null, 'B08', '全部看過', { scope: 'B08' });
  fill(els.tools, seenAll);
  fill(els.toolRes, whyLine(rs), rs.res);
}

// 分頁標題：等你組幾項（不含最下面兩行）；搜尋時不變，所以拿沒有搜尋字的那份算。
function tabTitle(s) {
  const n = tabCount(classify(s));
  document.title = n ? `${n} 件等你 · now` : 'now';
}

export function renderTable(v, tz) {
  view = v;
  timeZone = tz;
  const s = v.snapshot;
  tabTitle(s);
  els = {
    count: h('span', { class: 'n' }),
    sums: h('div', { id: 'sums' }),
    tools: h('span', { class: 'tools' }),
    toolRes: h('span', { class: 'tools' }),
    byState: h('button', { type: 'button', 'data-button': 'B07', on: { click: () => setBy('state') } }, '依狀態'),
    byStream: h('button', { type: 'button', 'data-button': 'B07', on: { click: () => setBy('stream') } }, '依主線'),
    openAll: h('button', { class: 'btn ghost sm', type: 'button', 'data-button': 'B09', on: { click: toggleAll } }),
    groups: h('div', { id: 'groups' }),
  };
  fill(els.sums, sumRows(s));
  pageTools();
  const search = h('input', { class: 'search', type: 'search', 'aria-label': '搜尋工作', placeholder: '搜尋工作', on: { input: (e) => { ui.query = e.target.value; draw(); } } });
  fill($('board'), els.sums,
    h('div', { class: 'bh' },
      h('h2', {}, '本週總表'), els.count, search,
      h('span', { class: 'seg', role: 'group', 'aria-label': '分組' }, els.byState, els.byStream),
      els.tools, els.openAll, els.toolRes),
    els.groups);
  draw();
}

// 按鈕有了結果、整包換過之後重畫：摘要行、標題列的頁面層按鈕、各組；搜尋框與搜尋字不動。
export function refreshTable(v = view) {
  if (!els || !v?.snapshot) return;
  view = v;
  tabTitle(v.snapshot);
  fill(els.sums, sumRows(v.snapshot));
  pageTools();
  draw();
}

function setBy(by) {
  ui.by = by;
  draw();
}

// 〔全部收起〕連預設攤開的（回顧中的做完組）也收起，跟按鈕的字一致。只在回顧中記：
// 平常做完組本來就摺起，記了反而讓之後搜尋時做完組攤不開。
function toggleAll() {
  ui.allOpen = !ui.allOpen;
  ui.open.clear();
  ui.closed.clear();
  if (!ui.allOpen && view.snapshot.mode === 'review') ui.closed.add('finished');
  draw();
}
