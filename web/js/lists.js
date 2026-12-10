// 左欄各類清單：左欄點一項，右側面板列出那一類，按鈕按得動；從清單點進一件，標題寫「以後 › 那件」，點「以後」回清單。
// 每類一筆定義（LISTS）：名字、在整包裡看哪一欄、分頁、每個分頁列哪些、一列怎麼畫。
// 左欄件數（countOf）跟面板第一個分頁畫的（firstRows）是同一串，兩邊不會各算各的。
// 外框（表頭、分頁、關閉）在 panel.js；按鈕跟總表同一套（rows.js 的 button），句子怎麼組在 text.js。
import { h, icon } from './dom.js';
import { openPanel, panelKey, panelOrigin } from './panel.js';
import { openJobPanel } from './views.js';
import { button, newJobActs, rowState, tagOf, whyLine } from './rows.js';
import { clock, doneWeekLabel, monthDay, TRACKS, weekStartOf } from './text.js';
import { isStaleLater } from './week.js';
import { pickerBack } from './picker.js';

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
const str = (v) => (typeof v === 'string' && v.trim() ? v : null);
const jobsAt = (s, place) => objects(s?.jobs).filter((j) => Number.isFinite(j.id) && j.place === place);
// 新的在上：照那個時間由晚到早，同時間照編號。
const newest = (at) => (a, b) => (Number.isFinite(b[at]) ? b[at] : -Infinity) - (Number.isFinite(a[at]) ? a[at] : -Infinity) || a.id - b.id;

let deps = { getView: () => null, tz: 'Asia/Taipei', reload: async () => {}, redraw: () => {}, markMerged: () => {} };
export function setupLists(d) {
  deps = { ...deps, ...d };
}

// 每份清單自己的小狀態：上次停在哪個分頁（從一件回來時回到同一頁）、清單最上面那行結果字、〔⋯〕攤開了哪幾件。
const lastTab = new Map();
const listRes = new Map();
const opened = new Set();

// ---- 各類定義 ----
// field：整包裡的哪一欄；整包沒有這一欄（例：後端還沒送）時左欄不寫數、按了寫「還沒接上」。
// tabs(s)：[{key, label}] 或 null（沒有分頁）；rows(s, tab)：那個分頁要列的；draw(env, items, tab)：畫出來。
const PLACE_LIST = (place, name, ic, sortAt) => ({
  name, ic, field: 'jobs',
  tabs: null,
  rows: (s) => jobsAt(s, place).sort(newest(sortAt)),
});

export const LISTS = {
  undecided: { ...PLACE_LIST('undecided', '還沒決定', 'q', 'created_at'), draw: (env, items) => items.map((j) => undecidedRow(env, j)), hint: '剛開、還沒選去處的工作。選好就離開這份清單。' },
  later: { ...PLACE_LIST('later', '以後', 'later', 'place_since'), draw: (env, items) => items.map((j) => laterRow(env, j)) },
  paused: { ...PLACE_LIST('paused', '暫停', 'pause', 'place_since'), draw: (env, items) => items.map((j) => pausedRow(env, j)), foot: '按〔回本週〕放回本週「還沒開始」，再按〔開始〕從停下那一步接著做。' },
  done: { ...PLACE_LIST('done', '做完', 'done', 'place_since'), draw: (env, items) => doneBody(env, items) },
  dropped: { ...PLACE_LIST('dropped', '放棄', 'drop', 'place_since'), draw: (env, items) => items.map((j) => droppedRow(env, j)) },
};

// 第一個分頁（沒有分頁就是整份）要列的；整包沒有那一欄回空陣列。
export function firstRows(snapshot, key) {
  const def = Object.hasOwn(LISTS, key) ? LISTS[key] : null;
  if (!def || !snapshot || !(def.field in snapshot)) return [];
  return def.rows(snapshot, def.tabs?.(snapshot)?.[0]?.key ?? null);
}

// 左欄那一項的件數：跟 firstRows 同一串。不認得的類、整包沒有那一欄回 null（左欄不寫數、按了寫「還沒接上」）。
export function countOf(snapshot, key) {
  const def = Object.hasOwn(LISTS, key) ? LISTS[key] : null;
  if (!def || !snapshot || !(def.field in snapshot)) return null;
  return firstRows(snapshot, key).length;
}

// ---- 打開 ----

// 左欄按一項：打開那類清單。fresh 為 true（從左欄、選單按的）時清掉上次的結果字；從一件點回來的不清。
export function openList(key, { fresh = false } = {}) {
  if (!Object.hasOwn(LISTS, key)) return;
  if (fresh) listRes.delete(key);
  const spec = listSpec(key);
  if (!spec) return;
  openPanel({ ...spec, key: `list:${key}`, tab: lastTab.get(key) ?? null, back: pickerBack(), refresh: () => listSpec(key) });
}

// 現在打開的是哪一類清單（左欄那一項加框用）：清單本身，或從清單點進去的一件；都不是回 null。
export function openListKey() {
  const k = panelKey();
  return k?.startsWith('list:') ? k.slice(5) : panelOrigin();
}

function listSpec(key) {
  const view = deps.getView();
  const s = view?.snapshot;
  if (!s) return null;
  const def = LISTS[key];
  const env = envOf(view, key);
  return {
    crumbs: [def.name],
    tabs: def.tabs?.(s) ?? null,
    body: (tab) => {
      if (tab) lastTab.set(key, tab);
      if (!(def.field in s)) return h('p', { class: 'hint' }, '還沒接上');
      const items = def.rows(s, tab);
      return [
        resLine(key),
        def.hint ? h('p', { class: 'hint' }, def.hint) : null,
        items.length ? def.draw(env, items, tab) : h('p', { class: 'hint', 'data-empty': key }, '這裡沒有東西。'),
        def.foot && items.length ? h('p', { class: 'hint' }, def.foot) : null,
      ];
    },
    foot: () => null,
  };
}

// 清單最上面那行：按了會讓那件離開清單的按鈕（〔→ 本週〕〔回本週〕、新工作那排），結果字寫這裡（那列已經不在了）。
// 按的那顆跟著那列不見了，焦點移到這行（鍵盤使用者不會掉到頁首，螢幕閱讀器念得到這句）；只移一次。
// 這行每次重畫都是新的元素，靠 aria-live 多半念不到，所以靠移焦點。
function resLine(key) {
  const r = listRes.get(key);
  const el = h('p', { class: `res lres${r ? ` ${r.phase}` : ''}`, id: 'list-res', tabindex: -1, 'aria-live': 'polite', 'data-result': r?.phase ?? null }, r?.text ?? '');
  if (r?.focus) {
    r.focus = false;
    queueMicrotask(() => el.isConnected && el.focus({ preventScroll: true }));
  }
  return el;
}

function envOf(view, key) {
  const from = { label: LISTS[key].name, onClick: () => openList(key), key };
  return {
    key, from,
    ctx: {
      up: view.transport === 'up', snapshot: view.snapshot, now: view.now, tz: deps.tz,
      isOpen: (k) => opened.has(k),
      markMerged: (id) => deps.markMerged(id),
    },
    // 那件離開這份清單時，清單最上面寫一句「完成：『那件』移到本週」。
    left: (job, where) => listRes.set(key, { phase: 'ok', text: `完成：「${job.title ?? `#${job.id}`}」${where}`, focus: true }),
    toggle: (k) => {
      if (opened.has(k)) opened.delete(k);
      else opened.add(k);
      deps.redraw();
    },
  };
}

// ---- 一列 ----

// 一般列（卡片）：圖示、粗體標題（右邊時間或〔⋯〕）、一兩行字、按鈕排、按鈕排下面的（原因框、攤開處）。
function card(env, kind, id, ic, icCls, { title, right = null, lines = [], acts = [], rs, more = null, below = [] }) {
  const shown = acts.flat().filter(Boolean);
  return h('div', { class: 'card lc', 'data-row': `${kind}:${id}` },
    icon(ic, icCls),
    h('div', {},
      h('div', { class: 'l1' }, h('span', { class: 'hd' }, title), right ? h('span', { class: 'right' }, right) : null),
      lines.filter(Boolean).map((l) => h('div', { class: 'l2' }, l)),
      shown.length || rs.whys.size || rs.res.textContent ? h('div', { class: 'r acts' }, shown, whyLine(rs), rs.res) : null,
      rs.below, below),
    more ?? h('span'));
}

const n = (t) => h('span', { class: 'n' }, t);
const item = (job) => ({ 'data-item': String(job.id) });

// 〔看摘要〕：打開那件的面板，標題「以後 › 那件」，點「以後」回這份清單。
const summary = (env, job, rs) => button(env.ctx, rs, job, 'B10', '看摘要', { attrs: item(job), onClick: () => openJobPanel(job, null, env.from) });

// 〔⋯〕：跟總表一樣在列下攤開更多動作（對話）。
function moreOf(env, job, rs) {
  const k = `more:${env.key}:${job.id}`;
  const b = button(env.ctx, rs, job, 'B36', null, { attrs: { class: 'more', 'aria-label': '更多：對話', 'aria-expanded': String(env.ctx.isOpen(k)), ...item(job) }, onClick: () => env.toggle(k) });
  if (!b) return { btn: null, area: null };
  b.append(icon('dots', 'more-ic'));
  const area = env.ctx.isOpen(k)
    ? h('div', { class: 'exp pick' }, h('button', { class: 'btn ghost sm', type: 'button', 'data-item': `${job.id}-chat`, on: { click: () => openJobPanel(job, 'chat', env.from) } }, '對話'))
    : null;
  return { btn: b, area };
}

// 還沒決定那排按了之後，清單最上面那句的後半：照送出的動作寫移到哪。
export const UNDECIDED_WHERE = { place_this_week: '移到本週', place_later: '移到以後', place_drop: '移到放棄', job_merge_into: '併進別件，移到放棄' };

function undecidedRow(env, job) {
  const rs = rowState(job.id);
  const acts = job.buttons?.B31 ? newJobActs(job, env.ctx, rs, { onOk: (action) => env.left(job, UNDECIDED_WHERE[action] ?? '換了去處') }) : [];
  return card(env, 'undecided', job.id, 'q', 'q', {
    title: job.title ?? `#${job.id}`, right: n(`${clock(job.created_at, env.ctx.tz)} 開的`), rs,
    lines: [tagOf(job) ? h('span', { class: 'tx' }, tagOf(job)) : null],
    acts: [acts, summary(env, job, rs)],
  });
}

// 以後那列的日期字：「12/3 放進以後」，放超過 28 天加「・超過四週」（跟回顧中那行同一個判斷）。
export const laterNote = (job, now, tz) => `${monthDay(job.place_since, tz)} 放進以後${isStaleLater(job, now) ? '・超過四週' : ''}`;

function laterRow(env, job) {
  const rs = rowState(job.id);
  const m = moreOf(env, job, rs);
  return card(env, 'later', job.id, 'later', 'plain', {
    title: job.title ?? `#${job.id}`, rs, more: m.btn, below: [m.area],
    lines: [h('span', { class: 'tx' }, tagOf(job), n(laterNote(job, env.ctx.now, env.ctx.tz)))],
    acts: [button(env.ctx, rs, job, 'B39', '→ 本週', { cls: '', attrs: item(job), onOk: () => env.left(job, '移到本週') }), summary(env, job, rs)],
  });
}

// 停在哪一格：照進度格的名字（「實作」）；沒有進度格不寫。
export function stoppedAt(job) {
  const p = job.progress;
  const names = typeof p?.track === 'string' && Object.hasOwn(TRACKS, p.track) ? TRACKS[p.track] : null;
  return names && Number.isInteger(p.at) && p.at >= 0 && p.at < names.length ? `，停在「${names[p.at]}」` : '';
}

function pausedRow(env, job) {
  const rs = rowState(job.id);
  const m = moreOf(env, job, rs);
  return card(env, 'paused', job.id, 'pause', 'plain', {
    title: job.title ?? `#${job.id}`, rs, more: m.btn, below: [m.area],
    lines: [h('span', { class: 'tx' }, tagOf(job), n(`${monthDay(job.place_since, env.ctx.tz)} 暫停${stoppedAt(job)}`))],
    acts: [button(env.ctx, rs, job, 'B38', '回本週', { cls: '', attrs: item(job), onOk: () => env.left(job, '回到本週') }), summary(env, job, rs)],
  });
}

// 做完：依放進做完那天所在的週分段（台北時間週一 00:00 起），新的週在上；段標寫週一到週五的日期。
export function doneWeeks(items, tz) {
  const weeks = new Map();
  for (const j of items) {
    const start = weekStartOf(j.place_since, tz);
    if (!weeks.has(start)) weeks.set(start, []);
    weeks.get(start).push(j);
  }
  return [...weeks].sort(([a], [b]) => (b ?? -Infinity) - (a ?? -Infinity)).map(([start, jobs]) => ({ start, jobs }));
}

function doneBody(env, items) {
  return doneWeeks(items, env.ctx.tz).map((w) => [
    h('div', { class: 'lsec', 'data-week': w.start ?? 'unknown' }, doneWeekLabel(w.start, env.ctx.now, env.ctx.tz)),
    w.jobs.map((j) => doneRow(env, j)),
  ]);
}

// 原本想做、做出了：AI 還沒寫時的退路是原本想做寫標題、做出了寫 PR 號（沒有 PR 不寫那行）。
export function doneLines(job) {
  const pr = Number.isFinite(job.pr?.number) ? `PR #${job.pr.number}` : null;
  return { was: str(job.intended) ?? job.title ?? `#${job.id}`, got: str(job.delivered) ?? pr };
}

function doneRow(env, job) {
  const rs = rowState(job.id);
  const { was, got } = doneLines(job);
  return card(env, 'done', job.id, 'done', 'done', {
    title: job.title ?? `#${job.id}`, right: n(clock(job.place_since, env.ctx.tz)), rs,
    lines: [
      h('div', { class: 'was' }, h('span', { class: 'k' }, '原本想做'), h('span', {}, was)),
      got ? h('div', { class: 'got' }, h('span', { class: 'k' }, '做出了'), h('span', {}, got)) : null,
    ],
    acts: [summary(env, job, rs)],
  });
}

// 放棄那列的字：併進別件的 {text: '併進 → 那件', at: 併進時間, target: 整包裡的那件或 null}，
// 其他 {text: '原因：…'（沒寫就寫「沒寫」）, at: 放棄時間, target: null}。
export function droppedSay(job, snapshot) {
  const into = job.merged_into && typeof job.merged_into === 'object' ? job.merged_into : null;
  if (!into) return { text: `原因：${str(job.dropped_reason) ?? '沒寫'}`, at: job.place_since, target: null };
  return { text: `併進 → ${into.title ?? `#${into.id}`}`, at: into.at, target: objects(snapshot?.jobs).find((j) => j.id === into.id) ?? null };
}

// 放棄：併進別件的寫「併進 → 那件（時間）」＋〔看那件〕（那件在整包裡才畫），其他寫「原因：…」。
function droppedRow(env, job) {
  const rs = rowState(job.id);
  const { text, at, target } = droppedSay(job, env.ctx.snapshot);
  const say = h('span', { class: 'tx' }, `${text} `, n(`（${clock(at, env.ctx.tz)}）`));
  const see = target ? h('button', { class: 'btn ghost sm', type: 'button', 'data-item': `${job.id}-into`, on: { click: () => openJobPanel(target, null, env.from) } }, '看那件') : null;
  return card(env, 'dropped', job.id, 'drop', 'drop', {
    title: job.title ?? `#${job.id}`, rs, lines: [say],
    acts: [see, summary(env, job, rs)],
  });
}
