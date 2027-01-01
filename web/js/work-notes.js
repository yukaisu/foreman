// 新面板〔還沒開成工作的事〕：記下來、還沒開成工作的事照專案分組，當場記一句、劃掉、三天內拿回來。
// 一則長什麼樣照格式說明「記下的事」；規則以後端（store/notes.rs）為準，這裡只擋沒寫字（超過字數由後端回不收）。
// 按完的結果句都寫在最上面同一格（scope 'notes'）：劃掉、拿回來之後那一列會換到別段，寫在列上就跟著不見。
import { h, icon } from './dom.js';
import { draft, setDraft } from './act.js';
import { button, draftSelect, isEnter, rowState, tell, whyLine } from './rows.js';
import { monthDay } from './text.js';
import { NOT_YET } from './topbar.js';
import { NO_PROJECT } from './work-new.js';

const SCOPE = 'notes';
const TEXT = 'note:text';
const WHERE = 'note:project';
// 選單裡「不分專案」的值：專案名不會有 tab；空字串不行，draftSelect 會當成沒選、退回預設的專案。
const NONE = '\t';
// 攤開的組先列幾條，其餘收在「下面還有 N 條」。
export const FIRST = 4;
// 結果句裡引用那一句最多幾個字。
const QUOTE_MAX = 40;

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
const str = (v) => (typeof v === 'string' ? v : '');
const projectOf = (n) => (str(n.project).trim() ? n.project : null);
const nameOf = (project) => project ?? NO_PROJECT;
// 入口寫的件數：跟清單同一套過濾（壞掉的那則不算）。
export const noteCount = (snapshot) => objects(snapshot?.notes).length;
export const lineOf = (n) => str(n.title).trim() || str(n.text);
const quote = (v) => {
  const s = [...v.replace(/\s+/g, ' ').trim()];
  return s.length > QUOTE_MAX ? `${s.slice(0, QUOTE_MAX).join('')}…` : s.join('');
};

// 收合狀態只記在這一頁：重新整理回預設。鍵是組的專案名（不分專案是 NONE），值是使用者自己開關過的樣子。
const folds = new Map();
const more = new Set();
let droppedOpen = false;

// 照專案分組：[{project, name, items, open}]。組照件數多到少、同數照名字，不分專案（project 是 null）最後；組內新記的在前。
// open：預設攤開哪一組，是看板正選的那個專案；選〔全部〕或那個專案沒有記下的事時是第一組。
export function noteGroupsOf(snapshot, pick) {
  const by = new Map();
  for (const n of objects(snapshot?.notes)) {
    const p = projectOf(n);
    if (!by.has(p)) by.set(p, []);
    by.get(p).push(n);
  }
  const groups = [...by].map(([project, items]) => ({ project, name: nameOf(project), items: items.sort((a, b) => (Number(b.at) || 0) - (Number(a.at) || 0)) }));
  groups.sort((a, b) => (a.project === null) - (b.project === null) || b.items.length - a.items.length || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
  const want = groups.find((g) => g.project !== null && g.project === pick?.project) ?? groups[0];
  return groups.map((g) => ({ ...g, open: g === want }));
}

// 選單的專案：〔新增工作〕那張表的專案名單加「不分專案」；new_job 是 null（步驟表都沒發布）時只有不分專案。
export function placesOf(snapshot) {
  const names = objects(snapshot?.new_job?.projects).map((p) => p.name).filter((n) => typeof n === 'string' && n);
  return [...names.map((n) => [n, n]), [NONE, NO_PROJECT]];
}

// 送出的 input：沒寫字回 null；選不分專案時不帶 project（帶了「不分專案」這幾個字，後端會回專案沒登記）。
export function noteInput(text, place) {
  const t = text.trim();
  if (!t) return null;
  return place && place !== NONE ? { text: t, project: place } : { text: t };
}

// 記下成功之後：那一組攤開（剛記的那句看得到）；輸入格只在還是送出的那句時清空，
// 送出中接著打的下一句要留著（所以不用 draftKeys：它不看內容、整格清掉）。
export function afterAdd(sent) {
  if (!sent) return;
  folds.set(sent.project ?? NONE, true);
  if (draft(TEXT).trim() === sent.text) setDraft(TEXT, '');
}

// 新面板右側那一份（work-other.js 的 otherView 用）。
export function notesView(view, tz, env) {
  return { title: '還沒開成工作的事', tabs: [{ key: 'sum' }], foot: () => null, body: () => renderNotes({ ...view, tz }, env) };
}

function renderNotes(view, env) {
  const s = view.snapshot;
  if (!('notes' in s)) return h('p', {}, `記下的事${NOT_YET}。`);
  const ctx = { up: view.transport === 'up', snapshot: s };
  const groups = noteGroupsOf(s, env.pick);
  const gone = objects(s.notes_dropped);
  return [
    addRow(ctx, env),
    groups.length ? groups.map((g) => groupBox(g, ctx, view)) : h('p', { class: 'nt-none' }, '沒有還沒開成工作的事。想到什麼，在上面記一句。'),
    gone.length ? droppedBox(gone, ctx, view) : null,
  ];
}

// 最上面那列：輸入格、放在哪個專案、〔記下〕，結果句寫在下面。
function addRow(ctx, env) {
  const rs = rowState(SCOPE);
  const places = placesOf(ctx.snapshot);
  const def = places.some(([v]) => v === env.pick?.project) ? env.pick.project : NONE;
  let sent = null;
  const read = () => {
    sent = noteInput(draft(TEXT), draft(WHERE) || def);
    if (!sent) tell(rs, '先寫一句再按記下');
    return sent;
  };
  const send = button(ctx, rs, null, 'B01', '記下', {
    cls: '', scope: SCOPE, input: read, attrs: { 'data-k': 'note:add' },
    okText: (_r, i) => `完成：記下了「${quote(i.text)}」（${nameOf(i.project ?? null)}）`,
    onOk: () => afterAdd(sent),
  });
  if (!send) return null;
  // 連不上、沒配對、按鈕沒開時〔記下〕掛著原因（title），輸入格跟著停用；送出中不停用，可以接著打下一句。
  const text = h('input', {
    class: 'nw-in', type: 'text', autocomplete: 'off', 'aria-label': '記一句', placeholder: '想到什麼先記一句', value: draft(TEXT), 'data-draft': TEXT, disabled: Boolean(send.title),
    on: { input: (e) => setDraft(TEXT, e.target.value), keydown: (e) => { if (isEnter(e) && !e.repeat) { e.preventDefault(); send.click(); } } },
  });
  const where = draftSelect(WHERE, '放在哪個專案', places, { def });
  where.classList.add('nw-in');
  return h('div', { class: 'nt-add' }, h('div', { class: 'nt-in' }, text, h('div', { class: 'nt-go' }, where, send)), h('p', { class: 'nt-res' }, whyLine(rs), rs.res));
}

// 一組：組頭可收合、寫幾條；攤開先列 FIRST 條，其餘收在「下面還有 N 條」。
function groupBox(g, ctx, view) {
  const key = g.project ?? NONE;
  const el = h('details', { class: 'nt-g', 'data-group': g.name },
    h('summary', {}, icon('w-right', ''), h('b', {}, g.name), h('span', { class: 'n' }, `${g.items.length} 條`)),
    h('ul', { class: 'it' }, g.items.slice(0, FIRST).map((n) => noteRow(n, ctx, view))),
    g.items.length > FIRST ? moreBox(key, g.items.slice(FIRST), ctx, view) : null);
  el.open = folds.get(key) ?? g.open;
  el.addEventListener('toggle', () => folds.set(key, el.open));
  return el;
}

function moreBox(key, rest, ctx, view) {
  const el = h('details', { class: 'nt-more' },
    h('summary', {}, h('span', { class: 'mo' }, `下面還有 ${rest.length} 條`), h('span', { class: 'less' }, `收起下面 ${rest.length} 條`)),
    h('ul', { class: 'it' }, rest.map((n) => noteRow(n, ctx, view))));
  el.open = more.has(key);
  el.addEventListener('toggle', () => { if (el.open) more.add(key); else more.delete(key); });
  return el;
}

// 一條：一句看得懂的、第二行誰幾號記的，右邊〔劃掉〕。
function noteRow(n, ctx, view) {
  const rs = rowState();
  const line = lineOf(n);
  const drop = button(ctx, rs, null, 'B48', '劃掉', {
    cls: 'line', list: n.buttons ?? {}, action: 'note_delete', scope: SCOPE, key: `note_delete:${n.id}`, input: { note: n.id }, attrs: { 'data-note': String(n.id) },
    okText: () => `完成：劃掉了「${quote(line)}」，三天內可以在最下面「最近劃掉的」拿回來`,
  });
  const when = Number.isFinite(n.at) ? monthDay(n.at, view.tz) : null;
  const who = when ? `${n.source === 'mine' ? '你 ' : ''}${when} 記的` : null;
  return h('li', { 'data-note': n.id }, h('div', { class: 'wt' }, h('b', {}, line), who ? h('span', {}, who) : null), whyLine(rs), drop);
}

// 最近劃掉的：三天內的，每條〔拿回來〕。
function droppedBox(gone, ctx, view) {
  const el = h('details', { class: 'nt-g nt-gone', 'data-group': 'dropped' },
    h('summary', {}, icon('w-right', ''), h('b', {}, '最近劃掉的'), h('span', { class: 'n' }, `${gone.length} 條`)),
    h('ul', { class: 'it' }, gone.map((n) => goneRow(n, ctx, view))));
  el.open = droppedOpen;
  el.addEventListener('toggle', () => { droppedOpen = el.open; });
  return el;
}

function goneRow(n, ctx, view) {
  const rs = rowState();
  const line = lineOf(n);
  const back = button(ctx, rs, null, 'B48', '拿回來', {
    cls: 'line', list: n.buttons ?? {}, action: 'note_restore', scope: SCOPE, key: `note_restore:${n.id}`, input: { note: n.id }, attrs: { 'data-note': String(n.id) },
    okText: () => `完成：拿回來了「${quote(line)}」（${nameOf(projectOf(n))}）`,
  });
  const when = Number.isFinite(n.dropped_at) ? `${monthDay(n.dropped_at, view.tz)} 劃掉的${projectOf(n) ? `，原本在 ${n.project}` : ''}` : null;
  return h('li', { 'data-note': n.id }, h('div', { class: 'wt' }, h('b', {}, line), when ? h('span', {}, when) : null), whyLine(rs), back);
}
