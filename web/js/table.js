// 摘要行、本週總表的標題列與各組。分組與排法在 board.js，一列怎麼畫在 rows.js。
// 標題列只在第一次畫（搜尋框不被換掉，打字時游標不會跑掉）；之後切分組、攤開、搜尋都只重畫 #groups，
// 按鈕有了結果（refreshTable）再多重畫摘要行 #sums 與標題列那幾顆按鈕。
import { h, fill, icon } from './dom.js';
import { later } from './hold.js';
import { byStream, classify, GROUP_ORDER, revealKeys, slotOf, tabCount } from './board.js';
import { boxUp, button, fitBoxes, jobRow, newJobRow, noticeRow, revisionRow, rowState, whyLine } from './rows.js';
import { goalDone, leftoverCounts, snoozeText } from './text.js';
import { goalCounts, ungoaled, unpicked } from './week.js';
import { summaryRows } from './summary.js';
import { panelKey } from './panel.js';
import { openJobPanel, openRevisionPanel } from './views.js';
import { openReport } from './lists.js';
import { nowMs } from './source.js';
import { wrapOf, wrapRows } from './wrap.js';

const $ = (id) => document.getElementById(id);
const TITLES = { you: '需要處理', working: '執行中', waiting: '等待中', not_started: '未開始', finished: '已完成', leftover: '上週沒選去處' };

// 畫面自己的狀態：分組方式、搜尋字、攤開了哪些（key 例：finished、new、snoozed、kids:430、list:419、more:418、snooze:412）、
// 只看某幾件（null、{kind: 'goal', id} 掛在某個本週目標底下的、
// {kind: 'unpicked'} 回顧中還沒選去處的）。
const ui = { by: 'state', query: '', allOpen: false, open: new Set(), closed: new Set(), only: null };
// 只跟著這一列的小攤開（〔⋯〕、〔稍後提醒〕）不跟〔全部攤開〕、搜尋一起攤。
const SMALL = /^((more|snooze|quiz):|wrap-)/;   // 只有自己點才攤開：〔全部攤開〕與搜尋不打開它們
let view;
let wrap = null; // 上面「收尾」「剛做完」兩區這次畫的（wrap.js）
let timeZone;
let els;

const searching = () => ui.query.trim() !== '';
// 有搜尋字或只看某幾件：子工作攤平、做完組與晚點提醒自動攤開（不然篩出來了卻看不到）。
const filtering = () => searching() || ui.only !== null;

// 只看某幾件：同一個條件再給一次是取消（左欄同一個目標再點一次）；給 null 回到全部。左欄跟著重畫（目標那格框不框）。
const onlyHooks = [];
export const currentOnly = () => ui.only;
export function onOnly(fn) {
  onlyHooks.push(fn);
}
const sameOnly = (a, b) => a?.kind === b?.kind && a?.id === b?.id;
export function setOnly(f) {
  ui.only = f && !sameOnly(f, ui.only) ? { ...f } : null;
  draw();
  onlyHooks.forEach((fn) => fn());
}
const goalsOf = (s) => (Array.isArray(s?.week?.goals) ? s.week.goals : []).filter((g) => g && Number.isFinite(g.id));
// 只看的條件換成 classify 收的函式。掛目標的只算本週的（跟左欄「共 y」同一個範圍）。
function onlyTest(o) {
  if (o?.kind === 'goal') return (j) => j.goal === o.id && j.place === 'this_week';
  if (o?.kind === 'unpicked') return unpicked;
  return null;
}

// 搜尋字給挑選欄用：它跟總表一起濾。
const searchHooks = [];
export const currentQuery = () => ui.query;
export function onSearch(fn) {
  searchHooks.push(fn);
}
const searched = () => searchHooks.forEach((fn) => fn());

// 預設攤開：搜尋時全部攤開；回顧中做完組攤開。搜尋時做完組一律攤開（收起過也一樣，不然搜得到卻看不到）。
function isOpen(key) {
  if (SMALL.test(key)) return ui.open.has(key);
  if (key === 'finished' && filtering()) return true;
  if (ui.closed.has(key)) return false;
  return ui.allOpen || ui.open.has(key) || filtering() || (key === 'finished' && view.snapshot.mode === 'review');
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

// 自己會開關的那幾段（收尾的「現在不用你的」）：只記下來，不重畫。
function keep(key, on) {
  if (on) ui.open.add(key);
  else ui.open.delete(key);
}

function ctxFor(c) {
  return {
    up: view.transport === 'up', snapshot: view.snapshot, now: view.now, tz: timeZone, isOpen, toggle, keep, children: c.children, above: c.above,
    sel: panelKey(), openJob: (job, tab) => openJobPanel(job, tab), openRev: (rev) => openRevisionPanel(rev), openReport: (id) => openReport(id), reveal,
  };
}

// 組頭右邊的〔攤開〕〔收起〕。
function toggleButton(key, label) {
  const on = isOpen(key);
  return h('button', { class: 'btn ghost sm', type: 'button', 'data-button': 'B30', 'aria-expanded': String(on), on: { click: () => toggle(key) } }, on ? '收起' : label);
}

function section(key, title, n, rows, { you = false, tool = null, note = null } = {}) {
  return h('section', { class: `grp${you ? ' you' : ''}`, 'aria-label': title, 'data-group': key },
    h('div', { class: 'gh' }, h('h3', {}, title), n === null ? null : h('span', { class: 'n' }, `${n} 件`), note ? h('span', { class: 'n' }, note) : null, h('span', { class: 'sp' }), tool),
    rows);
}

// 等你組最下面兩行（一般列）：新工作等你決定去留、晚點提醒。
function bottomLines(c, cx) {
  const lines = [];
  if (c.newJobs.length) {
    const open = isOpen('new');
    lines.push(h('div', { class: 'row', 'data-line': 'new' }, icon('q', 'q'),
      h('div', {},
        h('div', { class: 'l1' }, h('span', { class: 'hd' }, `${c.newJobs.length} 件新工作待決定去處`), h('span', { class: 'right' }, toggleButton('new', '攤開'))),
        h('div', { class: 'l2' }, h('span', { class: 'tx' }, view.snapshot.mode === 'planning' ? '也列在右邊挑選欄的「未決定」。' : '還沒決定要不要做，攤開逐件選。')),
        open ? h('div', { class: 'exp' }, c.newJobs.map((j) => newJobRow(j, cx))) : null)));
  }
  if (c.snoozed.length) {
    const open = isOpen('snoozed');
    const first = c.snoozed[0];
    const more = c.snoozed.length > 1 ? `；還有 ${c.snoozed.length - 1} 件` : '';
    lines.push(h('div', { class: 'row', 'data-line': 'snoozed' }, icon('wait', 'wait'),
      h('div', {},
        h('div', { class: 'l1' }, h('span', { class: 'hd' }, `稍後提醒 ${c.snoozed.length} 件`), h('span', { class: 'right' }, toggleButton('snoozed', '攤開'))),
        h('div', { class: 'l2' }, h('span', { class: 'tx' }, `${first.stream ?? first.project}・${first.title}，${snoozeText(first.snooze, timeZone)}${more}`)),
        open ? h('div', { class: 'exp' }, c.snoozed.map((j) => jobRow(j, 'snoozed', cx))) : null)));
  }
  return lines;
}

function waitingRows(items, cx) {
  return items.map((w) => (w.type === 'rev' ? revisionRow(w.rev, cx) : w.type === 'note' ? noticeRow(w.note, cx) : jobRow(w.job, 'you', cx)));
}

// 做完組攤開時依本週目標分段：照 week.goals 的順序，段標「目標名 做完 x／共 y」，沒掛目標（或掛到不認得的）的放最後「不掛目標」。
// 沒有本週目標時不分段；沒有做完列的目標不畫段標（左欄本週目標那段照樣寫件數）。
function finishedRows(list, cx) {
  const goals = (Array.isArray(view.snapshot.week?.goals) ? view.snapshot.week.goals : []).filter((g) => g && Number.isFinite(g.id));
  if (!goals.length) return list.map((j) => jobRow(j, 'finished', cx));
  const counts = goalCounts(view.snapshot);
  const known = new Set(goals.map((g) => g.id));
  const parts = [
    ...goals.map((g) => ({ id: g.id, name: g.text, count: counts.get(g.id), jobs: list.filter((j) => j.goal === g.id) })),
    { id: 'none', name: '不掛目標', count: ungoaled(view.snapshot), jobs: list.filter((j) => !known.has(j.goal)) },
  ];
  return parts.filter((p) => p.jobs.length).flatMap((p) => [
    h('div', { class: 'goalsec', 'data-goal': p.id }, h('b', {}, p.name), h('span', { class: 'n' }, goalDone(p.count))),
    ...p.jobs.map((j) => jobRow(j, 'finished', cx)),
  ]);
}

function byStateGroups(c, cx) {
  const out = [];
  const tail = bottomLines(c, cx);
  if (c.waiting.length || tail.length) out.push(section('you', TITLES.you, c.waiting.length, [...waitingRows(c.waiting, cx), ...tail], { you: true }));
  // 規劃中「上週沒選去處」：等你組下面，組名後寫幾件已選、幾件還沒選；每列照它原本的狀態畫，多一排去處鈕。
  if (c.leftover.length) {
    const open = c.leftover.filter(unpicked).length;
    out.push(section('leftover', TITLES.leftover, c.leftover.length, c.leftover.map((j) => jobRow(j, slotOf(j), cx)), { note: leftoverCounts(c.leftover.length - open, open) }));
  }
  for (const g of GROUP_ORDER) {
    const list = c.groups[g];
    if (!list.length) continue;
    // 做完組平常摺起，只有表頭與〔攤開〕；其他組一直攤著。
    const folded = g === 'finished' && !isOpen('finished');
    const rows = folded ? [] : g === 'finished' ? finishedRows(list, cx) : list.map((j) => jobRow(j, g, cx));
    out.push(section(g, TITLES[g], list.length, rows, { tool: g === 'finished' ? toggleButton('finished', '攤開') : null }));
  }
  return out;
}

function byStreamGroups(c, cx) {
  const out = byStream(c, goalsOf(view.snapshot)).map((g) =>
    section(g.key === 'revisions' || g.key === 'notices' ? g.key : `stream:${g.key}`, g.label, g.items.length,
      g.items.map((it) => (it.rev ? revisionRow(it.rev, cx) : it.note ? noticeRow(it.note, cx) : jobRow(it.job, it.slot, cx)))));
  const tail = bottomLines(c, cx);
  // 這組裝的是兩行摘要（各自寫了件數），組頭不寫「N 件」：新工作不算總表件數，加起來對不上任何一處。
  if (tail.length) out.push(section('tail', '新工作與稍後提醒', null, tail, { you: true }));
  return out;
}

// 只看的那格：「只看：找書：新版搜尋週四上正式站」加一顆 ×。目標已經不在本週目標裡就清掉條件。
function onlyLabel() {
  const o = ui.only;
  if (o?.kind === 'goal') {
    const g = goalsOf(view.snapshot).find((x) => x.id === o.id);
    return g ? `只看：${g.text ?? `目標 ${g.id}`}` : null;
  }
  return o?.kind === 'unpicked' ? '只看：還沒選去處' : null;
}

function draw() {
  if (!els) return;
  let label = onlyLabel();
  if (ui.only && label === null) ui.only = null;
  const classed = () => classify(view.snapshot, { query: ui.query, flat: ui.by === 'stream', only: onlyTest(ui.only), hide: wrap?.jobs });
  let c = classed();
  // 只看還沒選去處：選完最後一件自動回到全部。有搜尋字時 0 件是搜不到，不算選完。
  if (ui.only?.kind === 'unpicked' && c.count === 0 && !searching()) {
    ui.only = null;
    label = null;
    c = classed();
    queueMicrotask(() => onlyHooks.forEach((fn) => fn()));
  }
  const cx = ctxFor(c);
  fill(els.count, `${c.count} 件`);
  fill(els.only, label ? [h('span', { class: 'ot' }, label), h('button', { class: 'x', type: 'button', 'aria-label': '不再只看', title: '不再只看', on: { click: () => setOnly(null) } }, '×')] : null);
  els.only.hidden = !label;
  for (const [b, by] of [[els.byState, 'state'], [els.byStream, 'stream']]) {
    b.classList.toggle('on', ui.by === by);
    b.setAttribute('aria-pressed', String(ui.by === by));
  }
  fill(els.openAll, ui.allOpen ? '全部收起' : '全部攤開');
  const groups = ui.by === 'stream' ? byStreamGroups(c, cx) : byStateGroups(c, cx);
  if (!groups.length) groups.push(h('p', { class: 'empty' }, searching() ? `沒有符合「${ui.query.trim()}」的工作。` : ui.only ? '只看的這幾件都不在了。' : c.count ? '這週的工作都在上面「收尾」。' : '這週還沒有工作。'));
  const up = boxUp();
  fill(els.groups, groups);
  fitBoxes(up);
  applyFlash();
}

// 某一行亮一下（例：面板裡選好晚點提醒，總表「晚點提醒 N 件」那行）。亮的那 3 秒內整張總表重畫，新畫的那行接著同一段動畫亮，
// 不會從頭再亮一次，也不會被重畫洗掉。
let flashing = null; // {sel, at, scrolled}
const FLASH_MS = 3000;
export function flashLine(line) {
  flashing = { sel: `[data-line="${line}"]`, at: nowMs(), scrolled: false };
  if (!later('table', draw)) draw();
}
function applyFlash() {
  if (!flashing) return;
  const gone = nowMs() - flashing.at;
  if (gone >= FLASH_MS) {
    flashing = null;
    return;
  }
  const el = $('board').querySelector(flashing.sel);
  if (!el) return;
  if (!flashing.scrolled) {
    el.scrollIntoView({ block: 'center' });
    flashing.scrolled = true;
  }
  el.style.animationDelay = `-${gone}ms`;
  el.classList.add('flash');
  // 時間到拿掉：減少動畫的設定下亮框不淡出，不拿掉會一直亮著。3 秒內同一列又亮一次時，舊的計時器只認自己那一次，不提早熄掉新的。
  const mine = flashing;
  setTimeout(() => {
    if (flashing === mine || !flashing) el.classList.remove('flash');
  }, FLASH_MS - gone);
}

// 摘要行（早會稿、規劃中、回顧中）：內容在 summary.js；早會稿攤開收起、改一句時只重畫這裡與各組。
function sumRows() {
  return summaryRows({ view, tz: timeZone, ctx: ctxFor({ children: {}, above: {} }), redraw: () => refreshTable(), reveal, setOnly });
}

// 標題列上的頁面層按鈕（〔全部看過〕）與它的停用原因、結果字（緊接在它後面，〔全部攤開〕前面）。
function pageTools() {
  const rs = rowState('B08');
  const seenAll = button(ctxFor({ children: {}, above: {} }), rs, null, 'B08', '全部看過', { scope: 'B08' });
  fill(els.tools, seenAll);
  fill(els.toolRes, whyLine(rs), rs.res);
}

// 最上面兩區。先算好再畫總表：draw() 照 wrap.jobs 不重複列。
function drawWrap() {
  wrap = wrapOf(view.snapshot);
  fill(els.wrap, wrapRows(wrap, ctxFor({ children: {}, above: {} })));
}

// 分頁標題：等你組幾項（不含最下面兩行）加上收尾要你的；搜尋時不變，所以拿沒有搜尋字的那份算。
// 那份不藏收尾的工作，所以只加收尾裡不是工作的那幾件。
function tabTitle(s) {
  const n = tabCount(classify(s), wrap ? wrap.count - wrap.jobs.size : 0);
  document.title = n ? `${n} 件需要處理 · now` : 'now';
}

export function renderTable(v, tz) {
  view = v;
  timeZone = tz;
  const s = v.snapshot;
  els = {
    count: h('span', { class: 'n' }),
    only: h('span', { class: 'only', 'data-only': 'yes', hidden: true }),
    sums: h('div', { id: 'sums' }),
    wrap: h('div', { id: 'wrap' }),
    tools: h('span', { class: 'tools' }),
    toolRes: h('span', { class: 'tools' }),
    byState: h('button', { type: 'button', 'data-button': 'B07', on: { click: () => setBy('state') } }, '依狀態'),
    byStream: h('button', { type: 'button', 'data-button': 'B07', on: { click: () => setBy('stream') } }, '依主線'),
    openAll: h('button', { class: 'btn ghost sm', type: 'button', 'data-button': 'B09', on: { click: toggleAll } }),
    groups: h('div', { id: 'groups' }),
  };
  fill(els.sums, sumRows());
  drawWrap();
  tabTitle(s);
  pageTools();
  const search = h('input', { class: 'search', type: 'search', 'aria-label': '搜尋工作', placeholder: '搜尋工作', on: { input: (e) => { ui.query = e.target.value; draw(); searched(); } } });
  fill($('board'), els.sums, els.wrap,
    h('div', { class: 'bh' },
      h('h2', {}, '本週總表'), els.count, els.only, search,
      // 右邊四樣包成一組：放不下時整組一起換到下一行、靠左，不會只掉〔全部攤開〕一顆。
      h('span', { class: 'bt' },
        h('span', { class: 'seg', role: 'group', 'aria-label': '分組' }, els.byState, els.byStream),
        els.tools, els.toolRes, els.openAll)),
    els.groups);
  draw();
}

// 按鈕有了結果、整包換過之後重畫：摘要行、標題列的頁面層按鈕、各組；搜尋框與搜尋字不動。
export function refreshTable(v = view) {
  if (!els || !v?.snapshot) return;
  view = v;
  drawWrap();
  tabTitle(v.snapshot);
  fill(els.sums, sumRows());
  pageTools();
  draw();
}

// 點早會稿一句、點子線前面的指揮線名字：在總表找那件、捲到眼前並亮一下。被收起的先攤開（做完組、晚點提醒、新工作、指揮線底下），
// 被搜尋濾掉的先清掉搜尋字，被「只看」濾掉的也回到全部。不在本週總表回 false。
export function reveal(id) {
  const find = () => $('board').querySelector(`[data-job="${Number(id)}"]`);
  let el = find();
  if (!el) {
    if (searching()) {
      ui.query = '';
      const box = document.querySelector('#board input.search');
      if (box) box.value = '';
      searched();
    }
    if (ui.only) {
      ui.only = null;
      onlyHooks.forEach((fn) => fn());
    }
    if (ui.by !== 'state') ui.by = 'state';
    const keys = revealKeys(classify(view.snapshot, { hide: wrap?.jobs }), Number(id));
    if (keys === null) return false;
    for (const k of keys) {
      ui.closed.delete(k);
      ui.open.add(k);
    }
    draw();
    el = find();
  }
  if (!el) return false;
  el.scrollIntoView({ block: 'center' });
  // 亮 3 秒（見 flashLine）：這段時間裡按鈕有了結果、整張重畫，新畫的那列接著亮。
  $('board').querySelectorAll('.flash').forEach((x) => x.classList.remove('flash'));
  void el.offsetWidth;
  flashing = { sel: `[data-job="${Number(id)}"]`, at: nowMs(), scrolled: true };
  applyFlash();
  return true;
}

function setBy(by) {
  ui.by = by;
  draw();
}

// 〔全部收起〕連預設攤開的（回顧中的做完組）也收起，跟按鈕的字一致。只在回顧中記：
// 平常做完組本來就摺起，記了反而讓之後搜尋時做完組攤不開。
function toggleAll() {
  ui.allOpen = !ui.allOpen;
  for (const k of [...ui.open]) if (!k.startsWith('wrap-')) ui.open.delete(k);
  ui.closed.clear();
  if (!ui.allOpen && view.snapshot.mode === 'review') ui.closed.add('finished');
  draw();
}

// 重畫前記下滑鼠指著的那一列（沒有就是畫面裡第一列），重畫後捲回原來的高度：別件剛進到「等你」時，正要按的那列才不會往下跑。
// 那一列自己換了組就不跟著捲；最上面還沒捲過、也沒指著哪一列時照舊。
export function holdRow() {
  const rows = [...$('board').querySelectorAll('[data-job], [data-report], [data-rev], li[data-item]')];
  const from = document.querySelector('.top').getBoundingClientRect().bottom;
  const shown = (e) => { const r = e.getBoundingClientRect(); return r.height > 0 && r.bottom > from && r.top < innerHeight; };
  // 手機點過一列再捲走，那列還算「指著」：不在畫面裡的不算。
  const row = rows.findLast((e) => e.matches(':hover') && shown(e)) ?? (scrollY > 0 ? rows.find((e) => shown(e) && e.getBoundingClientRect().top >= from) : null);
  if (!row) return () => {};
  // 系統通知、改版報告、「收尾」的列沒有 data-slot：有哪些記號就用哪些找回同一列。
  const same = row.localName + ['job', 'slot', 'report', 'rev', 'item'].filter((k) => row.dataset[k] !== undefined).map((k) => `[data-${k}="${CSS.escape(row.dataset[k])}"]`).join('');
  const top = row.getBoundingClientRect().top;
  return () => {
    const now = $('board').querySelector(same);
    if (now?.getClientRects().length) scrollBy(0, now.getBoundingClientRect().top - top);
  };
}
