// 挑選欄：規劃中右側面板的內容。三個分頁：還沒決定、以後兩種工作，加上記下的事。
// 工作卡按〔→ 本週〕（B39）放進本週；也可以把卡拖進左邊的總表，放下等於按那張卡的〔→ 本週〕。
// 記下的事每則照它自己的按鈕清單畫〔變成工作〕〔併進…〕〔以後〕〔刪掉〕（B48），「你說過還沒說定的」多〔就照現在這樣〕（B53）。
// 搜尋框打字時跟總表一起濾。外框（表頭、分頁、關閉）在 panel.js。
import { h, fill, icon } from './dom.js';
import { matches } from './board.js';
import { button, rowState, whyLine } from './rows.js';
import { resultFor } from './act.js';
import { monthDay, NOTE_SOURCE } from './text.js';
import { openPanel, panelKey, redrawPanel } from './panel.js';
import { currentQuery, onSearch } from './table.js';
import { openJobPanel } from './views.js';

const KEY = 'pick';
const TABS = [
  { key: 'undecided', name: '還沒決定' },
  { key: 'later', name: '以後' },
  { key: 'notes', name: '記下的事' },
];

let view = null;
let timeZone = 'Asia/Taipei';
let dragging = null;
// 哪幾張工作卡的〔⋯〕攤開著（工作編號字串）。
const opened = new Set();

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
const ctxOf = () => ({ up: view.transport === 'up', snapshot: view.snapshot, now: view.now, tz: timeZone });

// 每個分頁要列的：工作照去處、記下的事整份；都照搜尋字濾（記下的事比那句話）。
function itemsOf(tab) {
  const q = currentQuery().trim().toLowerCase();
  if (tab === 'notes') return objects(view.snapshot.notes).filter((n) => !q || String(n.text ?? '').toLowerCase().includes(q));
  return objects(view.snapshot.jobs).filter((j) => Number.isFinite(j.id) && j.place === tab && matches(j, q)).sort((a, b) => a.id - b.id);
}

function jobCard(job, tab) {
  const ctx = ctxOf();
  const rs = rowState(job.id);
  // data-item：重畫後焦點找回同一張卡的同一顆（面板只認 data-button 會跳到第一張卡、捲回最上面）。
  const item = { 'data-item': String(job.id) };
  const go = button(ctx, rs, job, 'B39', '→ 本週', { cls: '', attrs: item });
  // 〔⋯〕：跟左欄清單一樣在卡片下攤開〔對話〕；開關記在 opened，重畫挑選欄後照舊開著。
  const k = String(job.id);
  const more = button(ctx, rs, job, 'B36', null, {
    attrs: { class: 'more', 'aria-label': '更多：對話', 'aria-expanded': String(opened.has(k)), ...item },
    onClick: () => {
      if (opened.has(k)) opened.delete(k);
      else opened.add(k);
      redrawPanel();
    },
  });
  if (more) more.append(icon('dots', 'more-ic'));
  const area = more && opened.has(k)
    ? h('div', { class: 'exp pick' }, h('button', { class: 'btn ghost sm', type: 'button', 'data-item': `${job.id}-chat`, on: { click: () => openJobPanel(job, 'chat') } }, '對話'))
    : null;
  const card = h('div', {
    class: 'card', 'data-job': job.id, 'data-place': tab, draggable: go && !go.disabled ? 'true' : null,
    on: {
      dragstart: (e) => {
        dragging = job.id;
        e.dataTransfer?.setData('text/plain', String(job.id));
      },
      dragend: () => { dragging = null; },
    },
  },
  icon(tab === 'later' ? 'later' : 'q', 'q'),
  h('div', {},
    h('div', { class: 'hd' }, job.title ?? ''),
    h('div', { class: 'l2' }, h('span', { class: 'tx' }, job.stream ?? job.project ? h('span', { class: 'tag' }, job.stream ?? job.project) : null, `${monthDay(job.created_at, timeZone)} 建立`)),
    h('div', { class: 'r' }, go, button(ctx, rs, job, 'B10', '看摘要', { attrs: item, onClick: () => openJobPanel(job) }), whyLine(rs), rs.res),
    area),
  more ?? h('span'));
  return card;
}

// 〔併進…〕：選項是本週與還沒決定的工作，預選 AI 猜的那件；選了再按〔併進〕送。
function mergeInto(note, ctx, rs, onOk) {
  const targets = objects(view.snapshot.jobs).filter((j) => Number.isFinite(j.id) && (j.place === 'this_week' || j.place === 'undecided')).sort((a, b) => a.id - b.id);
  const guess = Number.isFinite(note.guess?.id) ? note.guess.id : null;
  const sel = h('select', { class: 'sel', 'aria-label': '併進哪一件' },
    h('option', { value: '', selected: guess === null }, '併進哪一件…'),
    targets.map((j) => h('option', { value: String(j.id), selected: guess === j.id }, `#${j.id} ${j.title ?? ''}`)));
  const go = button(ctx, rs, null, 'B48', '併進', {
    cls: 'line', list: note.buttons ?? {}, scope: `note:${note.id}`, action: 'note_merge_into', key: 'note_merge_into', attrs: { 'data-item': `${note.id}-note_merge_into` },
    input: () => {
      if (sel.value !== '') return { note: note.id, into: Number(sel.value) };
      fill(rs.res, '先選要併進哪一件');
      return null;
    },
    onOk,
  });
  if (!go) return null;
  sel.disabled = go.disabled;
  return [sel, go];
}

// 記下的事一則（挑選欄與左欄「記下的事」清單共用）；row 給了加 data-row="<row>:<編號>"（清單的件數檢查數它）；
// onOk(action) 是任何一顆送出成功後再做的事（清單拿來在最上面寫結果字）。
export function noteCard(note, { row = null, onOk = null } = {}) {
  const ctx = ctxOf();
  const scope = `note:${note.id}`;
  const rs = rowState(scope);
  const ok = onOk ? (action) => () => onOk(action) : () => undefined;
  const b = (code, label, action, input, cls = 'line') => button(ctx, rs, null, code, label, { cls, list: note.buttons ?? {}, scope, action, key: action, attrs: { 'data-item': `${note.id}-${action}` }, input: () => input, onOk: ok(action) });
  const acts = [
    b('B48', '變成工作', 'note_to_job', { note: note.id }, ''),
    mergeInto(note, ctx, rs, ok('note_merge_into')),
    b('B48', '以後', 'note_later', { note: note.id }),
    b('B48', '刪掉', 'note_delete', { note: note.id }),
    note.source === 'said' ? b('B53', '就照現在這樣', 'said_confirm', { said: note.id }) : null,
  ].flat().filter(Boolean);
  // 一則記下的事只能有一個去處：任何一顆在送，整則的按鈕與下拉都停用，不會同時刪掉又變成工作。
  if (resultFor(scope)?.phase === 'pending') for (const el of acts) el.disabled = true;
  const source = typeof note.source === 'string' && Object.hasOwn(NOTE_SOURCE, note.source) ? NOTE_SOURCE[note.source] : '記下的';
  return h('div', { class: 'card note', 'data-note': note.id, 'data-row': row ? `${row}:${note.id}` : null },
    icon('note', 'q'),
    h('div', {},
      h('div', { class: 'src' }, note.stream ? `${source}・${note.stream}` : source),
      h('div', { class: 'tx' }, note.text ?? ''),
      h('div', { class: 'l2' }, h('span', { class: 'n' }, `${monthDay(note.at, timeZone)} 記下`)),
      h('div', { class: 'r' }, acts, whyLine(rs), rs.res)),
    h('span'));
}

function body(tab) {
  const list = itemsOf(tab);
  const empty = currentQuery().trim() ? '沒有符合搜尋的。' : tab === 'notes' ? '沒有記下的事。' : '這裡沒有工作。';
  return [
    tab === 'notes' ? h('p', { class: 'hint' }, '每則選一個去處：變成工作、併進某件、放到以後或刪掉。') : h('p', { class: 'hint' }, '拉進左邊的總表，或按〔→ 本週〕。'),
    list.length ? list.map((x) => (tab === 'notes' ? noteCard(x) : jobCard(x, tab))) : h('p', { class: 'hint' }, empty),
  ];
}

function spec() {
  return {
    key: KEY,
    crumbs: ['挑選欄'],
    tabs: TABS.map((t) => ({ key: t.key, label: `${t.name} ${itemsOf(t.key).length}` })),
    body,
    foot: () => null,
    back: null,
    refresh: () => spec(),
  };
}

// 打開挑選欄（規劃中頁面一打開、按左欄〔週規劃〕時）。
// 頁面一打開就自動開的那次（auto）不搶焦點：面板會把焦點移到標題，那是給按了按鈕的鍵盤使用者的。
export function openPicker({ auto = false } = {}) {
  if (!view || view.snapshot?.mode !== 'planning') return;
  openPanel(spec());
  if (auto && document.activeElement?.id === 'panel-title') document.activeElement.blur();
}

// 給工作面板的〔回到挑選〕：規劃中回按鈕的字與動作，其他模式回 null。
export function pickerBack(v = view) {
  return v?.snapshot?.mode === 'planning' ? { label: '回到挑選', onClick: openPicker } : null;
}

// main.js 呼叫一次：記住整包、接上搜尋、讓總表收得下拖過來的卡。
export function setupPicker(v, tz) {
  view = v;
  timeZone = tz;
  onSearch(() => {
    if (panelKey() === KEY) redrawPanel();
  });
  const board = document.getElementById('board');
  board.addEventListener('dragover', (e) => {
    if (dragging === null) return;
    e.preventDefault();
    board.classList.add('drop');
  });
  board.addEventListener('dragleave', (e) => {
    if (!board.contains(e.relatedTarget)) board.classList.remove('drop');
  });
  board.addEventListener('drop', (e) => {
    board.classList.remove('drop');
    if (dragging === null) return;
    e.preventDefault();
    const id = dragging;
    dragging = null;
    // 放下等於按那張卡的〔→ 本週〕；停用的不送（卡上已寫停用原因）。
    const go = document.querySelector(`#panel [data-job="${id}"] [data-button="B39"]`);
    if (go && !go.disabled) go.click();
  });
}
