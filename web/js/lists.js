// 左欄各類清單：左欄點一項，右側面板列出那一類，按鈕按得動；從清單點進一件，標題寫「以後 › 那件」，點「以後」回清單。
// 長的東西（回報全文、某天的每日整理）點開時才向後端要（source.js 的 panel），拿不到寫原因與〔重試〕。
// 每類一筆定義（LISTS）：名字、在整包裡看哪一欄、分頁、每個分頁列哪些、一列怎麼畫。
// 左欄件數（countOf）跟面板第一個分頁畫的（firstRows）是同一串，兩邊不會各算各的。
// 外框（表頭、分頁、關閉）在 panel.js；按鈕跟總表同一套（rows.js 的 button），句子怎麼組在 text.js。
import { h, fill, icon } from './dom.js';
import { openPanel, panelKey, panelOrigin, redrawPanel } from './panel.js';
import { AGAIN_TEXT, failLine, loadingNow, openJobPanel } from './views.js';
import { button, newJobActs, rowState, tagOf, whyLine } from './rows.js';
import { panel as getPanel } from './source.js';
import {
  resumedText, CHECK_KIND, clock, courseText, dateLabel, doneWeekLabel, monthDay, quizDoneText, REACTIONS, reactionText, STANDUP_PART, stoppedText, tryText, UNDECIDED_WHERE, weekStartOf,
} from './text.js';
import { isStaleLater, standupParts } from './week.js';
import { noteCard, pickerBack } from './picker.js';
import { checkItem } from './summary.js';
import { forgetRevealed, isRevealed, quizActs } from './quiz.js';
import { draft, markDigestSeen, setDraft } from './act.js';

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
const str = (v) => (typeof v === 'string' && v.trim() ? v : null);
const jobsAt = (s, place) => objects(s?.jobs).filter((j) => Number.isFinite(j.id) && j.place === place);
// 本週已經做完、還沒收工（還沒移到「做完」去處）的：做完清單最上面那段，件數也算進去。照編號排。
export const thisWeekDone = (s) => jobsAt(s, 'this_week').filter((j) => j.state === 'finished').sort((a, b) => a.id - b.id);
// 新的在上：照那個時間由晚到早，同時間照編號。
const newest = (at) => (a, b) => (Number.isFinite(b[at]) ? b[at] : -Infinity) - (Number.isFinite(a[at]) ? a[at] : -Infinity) || a.id - b.id;

// host：內容抓回來時，畫面開著的是不是那一份（key）、是的話怎麼重畫（redraw）。預設是原本首頁的右側面板；
// 新面板交自己的（開著哪一份、重畫整頁），不然抓回來不會重畫（同 views.js 的 host）。
let deps = { getView: () => null, tz: 'Asia/Taipei', reload: async () => {}, catchUp: async () => {}, redraw: () => {}, openMenu: null, host: { key: panelKey, redraw: redrawPanel } };
export function setupLists(d) {
  deps = { ...deps, ...d };
}
const showing = (at) => deps.host.key() === at;

// 每份清單自己的小狀態：上次停在哪個分頁（從一件回來時回到同一頁）、清單最上面那行結果字、〔⋯〕攤開了哪幾件、
// 是不是從手機〔選單〕打開的（標題前面多一段「選單」）。
const lastTab = new Map();
const listRes = new Map();
const opened = new Set();
const viaMenu = new Map();
// 點開才拿的內容：鍵 report:31、digest:2026-12-09；值 {state: 'loading'|'ok'|'bad', data, why}。
const cache = new Map();
const objs = (s, f) => objects(s?.[f]).filter((x) => Number.isFinite(x.id));

// ---- 各類定義 ----
// field：整包裡的哪一欄；整包沒有這一欄（例：後端還沒送）時左欄不寫數、按了寫「還沒接上」。
// tabs(s)：[{key, label}] 或 null（沒有分頁）；rows(s, tab)：那個分頁要列的；draw(env, items, tab)：畫出來。
const PLACE_LIST = (place, name, ic, sortAt) => ({
  name, ic, field: 'jobs', place,
  tabs: null,
  rows: (s) => jobsAt(s, place).sort(newest(sortAt)),
});

export const LISTS = {
  undecided: {
    ...PLACE_LIST('undecided', '未決定', 'q', 'created_at'),
    draw: (env, items) => items.map((j) => undecidedRow(env, j)),
    hint: '剛開、還沒選去處的工作。選好就離開這份清單。',
  },
  later: { ...PLACE_LIST('later', '延後', 'later', 'place_since'), draw: (env, items) => items.map((j) => laterRow(env, j)), find: ['title', 'intended'] },
  paused: { ...PLACE_LIST('paused', '暫停', 'pause', 'place_since'), draw: (env, items) => items.map((j) => pausedRow(env, j)), foot: '按〔繼續〕放回本週「未開始」，再按〔開始〕從停下那一步接著做。' },
  // 做完：最上面「本週（還沒收工）」那段是本週已做完的，下面照週分段是去處「做完」的；件數兩段一起算。
  done: {
    ...PLACE_LIST('done', '已完成', 'done', 'place_since'),
    rows: (s) => [...thisWeekDone(s), ...jobsAt(s, 'done').sort(newest('place_since'))],
    draw: (env, items) => doneBody(env, items),
    find: ['title', 'intended', 'delivered'],
  },
  dropped: { ...PLACE_LIST('dropped', '放棄', 'drop', 'place_since'), draw: (env, items) => items.map((j) => droppedRow(env, j)), find: ['title', 'intended', 'dropped_reason'] },
  // 記下的事：一頁，新的在上；每則照挑選欄的畫法（變成工作、併進、以後、刪掉，你說過的多〔就照現在這樣〕）。
  notes: {
    name: '記下的事', ic: 'note', field: 'notes',
    tabs: null,
    rows: (s) => objs(s, 'notes').sort(newest('at')),
    find: ['text'],
    draw: (env, items) => items.map((x) => noteCard(x, { row: 'notes', onOk: (a) => env.leftIfGone(`notes:${x.id}`, str(x.text) ?? `記下的事 ${x.id}`, DONE_WHERE[a]) })),
    hint: '每則選一個去處：變成工作、併入某件、放到延後或刪掉。',
  },
  // 回報：還沒看、看過的兩頁；看完的離開第一頁。第三頁是過去每天的早會稿（整包有 standups_past 才有）。
  reports: {
    name: '回報', ic: 'report', field: 'reports',
    tabs: (s) => [{ key: 'new', label: `還沒看 ${unseenReports(s).length}` }, { key: 'seen', label: '看過的' }, ...('standups_past' in s ? [{ key: 'past', label: '每天的早會稿' }] : [])],
    rows: (s, tab) => (tab === 'past' ? objs(s, 'standups_past') : (tab === 'seen' ? objs(s, 'reports').filter((r) => r.seen === true) : unseenReports(s)).sort(newest('at'))),
    draw: (env, items, tab) => items.map((r) => (tab === 'past' ? pastRow(env, r) : reportRow(env, r))),
    find: ['title', 'gist', 'date'],
  },
  // 每日整理：分頁是有整理的日期（點開那天才抓內文）；件數是整包給的最新那天的則數。
  digest: {
    name: '每日整理', ic: 'digest', field: 'digest',
    tabs: (s) => digestDays(s).map((d) => ({ key: d, label: dateLabel(d) })),
    rows: (s, tab) => objs(digestEntry(tab ?? s.digest?.date)?.data ?? {}, 'items'),
    count: (s) => (Number.isInteger(s.digest?.count) ? s.digest.count : 0),
    body: (env, s, tab) => digestBody(env, s, tab, 'list:digest'),
  },
  // 考題：還沒答完、答完的兩頁；狀態不認得的放第一頁、寫代號。
  quiz: {
    name: '考題', ic: 'quiz', field: 'quizzes',
    // 按了〔顯示答案〕的那題：後端已經算答完，畫面留在「還沒答」原地展開答案，按〔確認〕或關掉面板才搬走。
    tabs: (s) => [{ key: 'open', label: `還沒答 ${objs(s, 'quizzes').filter(quizOpen).length}` }, { key: 'done', label: '答完的' }],
    rows: (s, tab) => objs(s, 'quizzes').filter((q) => (tab === 'done' ? !quizOpen(q) : quizOpen(q))).sort(newest('at')),
    draw: (env, items) => items.map((q) => quizRow(env, q)),
    find: ['question', 'hint', 'answer'],
    hint: '工作收尾時附的題目，沒答完的留在這裡。用自己的話答，AI 判對錯。',
  },
  // 檢討與試行：一頁兩段（檢討建議、新擋下試行），件數是全部；每項照回顧中的畫法。
  checks: {
    name: '檢討與試行', ic: 'check', field: 'checks',
    tabs: null,
    rows: (s) => objs(s, 'checks').sort(newest('since')),
    find: ['title', 'text'],
    draw: (env, items) => checkSections(items).map(([label, list]) => [h('div', { class: 'lsec' }, label),
      list.map((c) => checkItem({ ctx: env.ctx, tz: env.ctx.tz }, c, { inList: true, onOk: (a) => env.leftIfGone(`checks:${c.id}`, str(c.title) ?? `#${c.id}`, DONE_WHERE[a]) }))]),
  },
  course: {
    name: '可以上的課', ic: 'course', field: 'courses',
    tabs: null,
    rows: (s) => objs(s, 'courses'),
    draw: (env, items) => items.map((c) => courseRow(env, c)),
    find: ['name'],
    foot: '上課指令貼到新的 Claude 分頁就開始上課；筆記位置是這門課的筆記放在哪。',
  },
};

// 記下的事、檢討與試行按完之後那則離開清單時，最上面那句的後半；沒列的寫「處理好了」。
const DONE_WHERE = {
  note_to_job: '變成工作', note_merge_into: '併入那件', note_later: '放到延後', note_delete: '刪掉了', said_confirm: '照現在這樣定了',
  suggestion_seen: '已標示已讀', suggestion_to_job: '變成工作', rule_enforce: '打開，開始擋', rule_retire: '停掉了',
};

const unseenReports = (s) => objs(s, 'reports').filter((r) => r.seen !== true);
const quizOpen = (q) => q.state !== 'done' || isRevealed(q.id);

// 清單超過這麼多件時，最上面多一格搜尋。
export const SEARCH_FROM = 20;
// 清單的搜尋：比那幾欄（def.find，各清單欄名不同所以各寫各的）；沒寫就只比標題（不比去處、專案代號這類看不到的內部代號），
// 不分大小寫；空字串是全部。
export function listMatches(x, fields, query) {
  const q = String(query ?? '').trim().toLowerCase();
  if (!q) return true;
  const hay = (fields ?? ['title']).map((f) => x?.[f]);
  return hay.some((v) => typeof v === 'string' && v.toLowerCase().includes(q));
}

// 檢討與試行分段：檢討建議在前、試行在後，不認得的種類照它的代號另成一段排最後。
export function checkSections(items) {
  const order = Object.keys(CHECK_KIND);
  const groups = new Map();
  for (const c of items) {
    const k = typeof c.kind === 'string' ? c.kind : '';
    if (!groups.has(k)) groups.set(k, []);
    groups.get(k).push(c);
  }
  const rank = (k) => (order.includes(k) ? order.indexOf(k) : order.length);
  return [...groups].sort(([a], [b]) => rank(a) - rank(b)).map(([k, list]) => [Object.hasOwn(CHECK_KIND, k) ? CHECK_KIND[k] : `其他（${k || '沒寫種類'}）`, list]);
}

// 左欄黃點（只算回報、每日整理、考題；去處、記下的事、檢討與試行在 side.js）：
// 回報、考題有一則還沒看（答）而且比上次〔全部看過〕新；每日整理最新那天還沒點開過。
export function listDot(snapshot, key) {
  const seen = Number.isFinite(snapshot?.last_seen_all_at) ? snapshot.last_seen_all_at : -Infinity;
  const after = (x) => Number.isFinite(x.at) && x.at > seen;
  if (key === 'reports') return unseenReports(snapshot).some(after);
  if (key === 'quiz') return objs(snapshot, 'quizzes').some((q) => q.state !== 'done' && after(q));
  if (key === 'digest') return snapshot?.digest?.seen === false;
  return false;
}

// 第一個分頁（沒有分頁就是整份）要列的；整包沒有那一欄回空陣列。每日整理是點開後抓到的那天（還沒抓是空的）。
export function firstRows(snapshot, key) {
  const def = Object.hasOwn(LISTS, key) ? LISTS[key] : null;
  if (!def || !snapshot || typeof snapshot !== 'object' || !(def.field in snapshot)) return [];
  return def.rows(snapshot, def.tabs?.(snapshot)?.[0]?.key ?? null);
}

// 左欄那一項的件數：跟 firstRows 同一串（每日整理例外：內文點開才抓，件數用整包給的那天則數，
// 兩邊一致由 panels.test.mjs 對面板假資料查）。不認得的類、整包沒有那一欄回 null（左欄不寫數、按了寫「還沒接上」）。
export function countOf(snapshot, key) {
  const def = Object.hasOwn(LISTS, key) ? LISTS[key] : null;
  if (!def || !snapshot || typeof snapshot !== 'object' || !(def.field in snapshot)) return null;
  return def.count ? def.count(snapshot) : firstRows(snapshot, key).length;
}

// ---- 打開 ----

// 左欄按一項：打開那類清單。fresh 為 true（從左欄、選單按的）時清掉上次的結果字；從一件點回來的不清。
// fromMenu：從手機〔選單〕點的，標題前面多一段點得回選單的「選單」；從一件點回來時照上次的。
export function openList(key, { fresh = false, fromMenu = false } = {}) {
  if (!Object.hasOwn(LISTS, key)) return;
  let tab = lastTab.get(key) ?? null;
  if (fresh) {
    listRes.delete(key);
    if (key === 'quiz') forgetRevealed();
    viaMenu.set(key, fromMenu);
    // 每日整理從左欄打開就重抓最新那天（頁面開著時後端可能又補了幾則，上次拿不到的也再試一次）；
    // 抓回來前上次的內容與分頁照樣畫。從一件點回來的不重抓；沒抓過的由畫的時候抓。
    const d = deps.getView()?.snapshot?.digest?.date;
    // 一律停在最新那天：停在上次看的那天的話，黃點因為他點開而消失，他看到的卻是舊的。
    if (key === 'digest' && typeof d === 'string') tab = d;
    if (key === 'digest' && typeof d === 'string' && cache.has(`digest:${d}`)) fetchInto(`digest:${d}`, { digest: d }, 'digest_panel', 'list:digest', { redraw: false });
  }
  const spec = listSpec(key);
  if (!spec) return;
  openPanel({ ...spec, key: `list:${key}`, tab, back: pickerBack(), refresh: () => listSpec(key) });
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
  const menu = viaMenu.get(key) && deps.openMenu ? { text: '選單', onClick: () => deps.openMenu() } : null;
  return {
    crumbs: menu ? [menu, def.name] : [def.name],
    tabs: def.tabs?.(s) ?? null,
    body: (tab) => {
      if (tab) lastTab.set(key, tab);
      if (!(def.field in s)) return h('p', { class: 'hint' }, '尚未支援');
      if (def.body) return [resLine(key), def.body(env, s, tab)];
      const all = def.rows(s, tab);
      const r = listRes.get(key);
      if (r?.unless && all.some((x) => `${key}:${x.id}` === r.unless)) listRes.delete(key);
      // 超過 20 件：最上面一格搜尋，打的字存在 act.js（重畫時照鍵填回、焦點與游標由 main.js 還）。每個分頁各記各的。
      const qk = `list-q:${key}${tab ? `:${tab}` : ''}`;
      const searching = all.length > SEARCH_FROM;
      const items = searching ? all.filter((x) => listMatches(x, def.find, draft(qk))) : all;
      const box = searching ? h('input', {
        class: 'search lq', type: 'search', 'aria-label': `搜尋這份清單（${def.name}）`, placeholder: `搜尋這份清單（${all.length} 件）`, value: draft(qk), 'data-draft': qk,
        on: {
          input: (e) => {
            setDraft(qk, e.target.value);
            if (!e.isComposing) deps.redraw();
          },
          compositionend: () => deps.redraw(),
        },
      }) : null;
      return [
        resLine(key),
        def.hint ? h('p', { class: 'hint' }, def.hint) : null,
        box,
        items.length ? def.draw(env, items, tab) : h('p', { class: 'hint', 'data-empty': key }, searching && draft(qk).trim() ? `沒有符合「${draft(qk).trim()}」的。` : '這裡沒有東西。'),
        def.foot && items.length ? h('p', { class: 'hint' }, def.foot) : null,
      ];
    },
    foot: () => null,
  };
}

// 清單最上面那行：按了會讓那件離開清單的按鈕（〔移至本週〕〔繼續〕、新工作那排），結果字寫這裡（那列已經不在了）。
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
  // place：這份清單自己的去處（去處清單才有），從清單打開一件時拿它判斷標題第一段寫清單名還是那件現在的組名。
  // has(id)：那件在不在這份清單（做完清單也列本週做完的，去處不是 done 也算在這份）。
  const from = {
    label: LISTS[key].name, onClick: () => openList(key), key, place: LISTS[key].place ?? null,
    has: (id) => (LISTS[key].tabs ? false : LISTS[key].rows(deps.getView()?.snapshot ?? {}, null).some((x) => x.id === id)),
  };
  return {
    key, from,
    ctx: {
      up: view.transport === 'up', snapshot: view.snapshot, now: view.now, tz: deps.tz,
      isOpen: (k) => opened.has(k),
    },
    // 那件離開這份清單（或這一頁）時，清單最上面寫一句「完成：『那件』移到本週」。
    left: (name, where) => listRes.set(key, { phase: 'ok', text: `完成：「${name}」${where}`, focus: true }),
    // 按完不一定離開清單（例：試行規則〔再記錄〕）：重畫時那列還在就不寫（結果字照舊在那一列），不在了才寫在最上面。
    leftIfGone: (row, name, where) => listRes.set(key, { phase: 'ok', text: `完成：「${name}」${where ?? '處理好了'}`, focus: true, unless: row }),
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
const nameOf = (job) => job.title ?? `#${job.id}`;
const tag = (t) => (t ? h('span', { class: 'tag' }, t) : null);
// 回報、考題所屬的那件：到整包找（送出要它的版本號）；找不到當 null 送，後端回畫面過期。
const jobOf = (env, ref) => (ref && Number.isFinite(ref.id) ? objects(env.ctx.snapshot.jobs).find((j) => j.id === ref.id) ?? null : null);
const item = (job) => ({ 'data-item': String(job.id) });

// 〔檢視摘要〕：打開那件的面板，標題「以後 › 那件」，點「以後」回這份清單。
const summary = (env, job, rs) => button(env.ctx, rs, job, 'B10', '檢視摘要', { attrs: item(job), onClick: () => openJobPanel(job, null, env.from) });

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

// 還沒決定那排按了之後，清單最上面那句的後半：照送出的動作寫移到哪（定義在 text.js，總表那列的結果字也用）。
export { UNDECIDED_WHERE };

function undecidedRow(env, job) {
  const rs = rowState(job.id);
  const acts = job.buttons?.B31 ? newJobActs(job, env.ctx, rs, { onOk: (action) => action !== 'job_merge_into' && env.left(nameOf(job), UNDECIDED_WHERE[action] ?? '換了去處') }) : [];
  return card(env, 'undecided', job.id, 'q', 'q', {
    title: job.title ?? `#${job.id}`, right: n(`${clock(job.created_at, env.ctx.tz)} 開的`), rs,
    lines: [tagOf(job) ? h('span', { class: 'tx' }, tagOf(job)) : null],
    acts: [acts, summary(env, job, rs)],
  });
}

// 以後那列的日期字：「12/3 放進以後」，放超過 28 天加「・超過四週」（跟回顧中那行同一個判斷）。
export const laterNote = (job, now, tz) => `${monthDay(job.place_since, tz)} 放進延後${isStaleLater(job, now) ? '・超過四週' : ''}`;

function laterRow(env, job) {
  const rs = rowState(job.id);
  const m = moreOf(env, job, rs);
  return card(env, 'later', job.id, 'later', 'plain', {
    title: job.title ?? `#${job.id}`, rs, more: m.btn, below: [m.area],
    lines: [h('span', { class: 'tx' }, tagOf(job), n(laterNote(job, env.ctx.now, env.ctx.tz)))],
    acts: [button(env.ctx, rs, job, 'B39', '移至本週', { cls: '', attrs: item(job), okText: () => '完成：已移至本週', onOk: () => env.left(nameOf(job), '移到本週') }), summary(env, job, rs)],
  });
}

// 停在哪一格：照進度格的名字（「實作」）；沒有進度格不寫。
export function stoppedAt(job) {
  const at = stoppedText(job);
  return at ? `，${at}` : '';
}

function pausedRow(env, job) {
  const rs = rowState(job.id);
  const m = moreOf(env, job, rs);
  return card(env, 'paused', job.id, 'pause', 'plain', {
    title: job.title ?? `#${job.id}`, rs, more: m.btn, below: [m.area],
    lines: [h('span', { class: 'tx' }, tagOf(job), n(`${monthDay(job.place_since, env.ctx.tz)} 暫停${stoppedAt(job)}`))],
    acts: [button(env.ctx, rs, job, 'B38', '繼續', { cls: '', attrs: item(job), okText: (r) => `完成：${resumedText(r.job)}`, onOk: (r) => env.left(nameOf(job), resumedText(r.job)) }), summary(env, job, rs)],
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
  const week = items.filter((j) => j.place === 'this_week');
  const rest = items.filter((j) => j.place !== 'this_week');
  return [
    week.length ? [h('div', { class: 'lsec', 'data-week': 'this' }, '本週（還沒收工）'), week.map((j) => doneRow(env, j))] : null,
    doneWeeks(rest, env.ctx.tz).map((w) => [
      h('div', { class: 'lsec', 'data-week': w.start ?? 'unknown' }, doneWeekLabel(w.start, env.ctx.now, env.ctx.tz)),
      w.jobs.map((j) => doneRow(env, j)),
    ]),
  ];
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
    // 本週做完的那段不寫時間：place_since 是放進本週的時間，不是做完的時間。
    title: job.title ?? `#${job.id}`, right: job.place === 'this_week' ? null : n(clock(job.place_since, env.ctx.tz)), rs,
    lines: [
      h('div', { class: 'was' }, h('span', { class: 'k' }, '原定目標'), h('span', {}, was)),
      got ? h('div', { class: 'got' }, h('span', { class: 'k' }, '成果'), h('span', {}, got)) : null,
    ],
    acts: [summary(env, job, rs)],
  });
}

// 放棄那列的字：併進別件的 {text: '併進 → 那件', at: 併進時間, target: 整包裡的那件或 null}，
// 其他 {text: '原因：…'（沒寫就寫「沒寫」）, at: 放棄時間, target: null}。
export function droppedSay(job, snapshot) {
  const into = job.merged_into && typeof job.merged_into === 'object' ? job.merged_into : null;
  if (!into) return { text: `原因：${str(job.dropped_reason) ?? '沒寫'}`, at: job.place_since, target: null };
  return { text: `併入 → ${into.title ?? `#${into.id}`}`, at: into.at, target: objects(snapshot?.jobs).find((j) => j.id === into.id) ?? null };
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

// ---- 點開才拿的內容 ----

// 向後端要一份（q 照 source.js 的 panel），回來後畫面還開著那個面板就重畫。重抓時先留著上次的照樣畫。
// 畫面正在畫的時候呼叫（ensure）不能當場重畫（會畫到一半又整個重畫），所以連不上也只記下、不重畫，由正在畫的那次讀。
async function fetchInto(ck, q, field, panelAt, { redraw = true } = {}) {
  const prev = cache.get(ck);
  if (deps.getView()?.transport !== 'up') {
    cache.set(ck, { state: 'bad', why: '連線中斷，無法取得內容', data: prev?.data ?? null, down: true });
    if (redraw && showing(panelAt)) deps.host.redraw();
    return;
  }
  cache.set(ck, { state: 'loading', data: prev?.data ?? null, busy: prev?.busy === true });
  if (redraw && showing(panelAt)) deps.host.redraw();
  let reply;
  try {
    reply = await getPanel(q);
  } catch {
    reply = null;
  }
  const data = reply?.ok === true ? reply[field] : null;
  cache.set(ck, data && typeof data === 'object'
    ? { state: 'ok', data }
    : { state: 'bad', why: `無法取得內容：${reply ? (reply.error === 'not_found' ? '後端沒有此內容' : str(reply.raw) ?? '回應格式不符') : '連線中斷'}`, data: prev?.data ?? null, down: !reply });
  if (showing(panelAt)) deps.host.redraw();
}

// 還沒拿過才拿（畫的時候用）。
function ensure(ck, q, field, panelAt) {
  if (!cache.has(ck)) fetchInto(ck, q, field, panelAt, { redraw: false });
  return cache.get(ck);
}

// 〔重試〕：按下先寫「讀取中…」；連不上時先重抓整包，連得上了再要。還是連不上改寫另一句（同面板那支 retry）。
async function retry(ck, q, field, panelAt) {
  const prev = cache.get(ck);
  cache.set(ck, { state: 'loading', data: prev?.data ?? null, busy: true });
  if (showing(panelAt)) deps.host.redraw();
  // 重新連上時內容有變就整頁重畫（頁頂的連線燈跟著換），同面板那支。
  if (deps.getView()?.transport !== 'up') await deps.catchUp();
  await fetchInto(ck, q, field, panelAt);
  const now = cache.get(ck);
  if (now?.state === 'bad' && now.down) {
    cache.set(ck, { ...now, why: AGAIN_TEXT });
    if (showing(panelAt)) deps.host.redraw();
  }
}

// 讀取中、拿不到那一行（拿不到時上次的內容照樣畫在下面）。
const loadLine = (entry, again) => (entry?.state === 'bad' ? failLine(entry, again) : loadingNow(entry) ? h('p', { class: 'hint' }, '讀取中…') : null);

// ---- 回報 ----

function reportSeen(env, r, rs, { onOk } = {}) {
  return button(env.ctx, rs, jobOf(env, r.job), 'B27', '標示已讀', {
    cls: '', list: r.buttons ?? {}, scope: `report:${r.id}`, action: r.job ? 'report_seen' : 'notice_seen',
    attrs: { 'data-item': `${r.id}-seen` }, onOk,
  });
}

function reportRow(env, r) {
  const rs = rowState(`report:${r.id}`);
  const full = h('button', { class: 'btn ghost sm', type: 'button', 'data-item': `${r.id}-full`, on: { click: () => openReport(r.id) } }, '檢視全文');
  return card(env, 'reports', r.id, 'report', 'plain', {
    title: r.title ?? `回報 ${r.id}`, right: n(clock(r.at, env.ctx.tz)), rs,
    lines: [h('span', { class: 'tx' }, tag(r.stream), r.gist ?? '')],
    acts: [reportSeen(env, r, rs, { onOk: () => env.left(r.title ?? `回報 ${r.id}`, '移到看過的') }), full],
  });
}

// 一則回報的全文：標題「回報 › 那則」，點「回報」回清單；底下〔標示已讀〕。
export function openReport(id) {
  const ck = `report:${id}`;
  fetchInto(ck, { report: id }, 'report_panel', ck, { redraw: false });
  openPanel({ ...reportSpec(id), key: ck, tab: null, back: null, origin: 'reports', refresh: () => reportSpec(id) });
}

function reportSpec(id) {
  const view = deps.getView();
  const r = objs(view?.snapshot, 'reports').find((x) => x.id === id);
  if (!r) return null;
  const env = envOf(view, 'reports');
  const ck = `report:${id}`;
  const rs = rowState(ck);
  const entry = cache.get(ck);
  return {
    crumbs: [{ text: env.from.label, onClick: env.from.onClick }, r.title ?? `回報 ${id}`],
    tabs: null,
    body: () => [
      loadLine(entry, () => retry(ck, { report: id }, 'report_panel', ck)),
      h('div', { class: 'kv' }, h('span', { class: 'k' }, '出自'), h('div', { class: 'v' }, `${r.job ? r.job.title ?? `#${r.job.id}` : '系統通知'}（${clock(r.at, env.ctx.tz)}）`)),
      str(entry?.data?.text) ? h('div', { class: 'doc' }, entry.data.text) : null,
    ],
    foot: () => {
      const seen = reportSeen(env, r, rs);
      return seen || rs.res.textContent || rs.whys.size ? h('div', { class: 'r' }, seen, whyLine(rs), rs.res) : null;
    },
  };
}

// ---- 每日整理 ----

const digestEntry = (date) => (typeof date === 'string' ? cache.get(`digest:${date}`) : undefined);

// 分頁：最新那天抓回來的 days（新的在前、最多 7 天，一定含最新那天）；還沒抓回來只有最新那天。
function digestDays(s) {
  const latest = s?.digest?.date;
  if (typeof latest !== 'string') return [];
  const days = (digestEntry(latest)?.data?.days ?? []).filter((d) => typeof d === 'string');
  return days.includes(latest) ? days.slice(0, 7) : [latest, ...days.filter((d) => d !== latest).slice(0, 6)];
}

function digestBody(env, s, tab, at) {
  const say = (t) => (str(t) ? h('p', { 'data-note': 'digest' }, t) : null);
  // 找不到放每日整理的資料夾：沒有日期，只有那一句。
  if (!s.digest || typeof s.digest.date !== 'string') return say(s.digest?.note) ?? h('p', { class: 'hint', 'data-empty': 'digest' }, '尚無每日整理。');
  const date = tab ?? s.digest.date;
  const ck = `digest:${date}`;
  const entry = ensure(ck, { digest: date }, 'digest_panel', at);
  const items = objs(entry?.data ?? {}, 'items');
  const again = () => retry(ck, { digest: date }, 'digest_panel', at);
  const note = say(entry?.data?.note);
  // 真的有一則畫出來了才算看過：讀取中、拿不到、那天的檔壞掉都不送（壞掉時送了，檔修好後就不會再送，黃點消不掉）。
  if (entry?.state === 'ok' && entry.data.date === date && items.length) markDigestSeen(date);
  return [
    date === s.digest.date ? say(s.digest.note) : null,
    loadLine(entry, again),
    note,
    items.length ? items.map((it) => digestRow(env, it, date, at)) : entry?.state === 'ok' && !note ? h('p', { class: 'hint', 'data-empty': 'digest' }, '當日沒有內容。') : null,
  ];
}

// 〔現在就想試〕按完那句：新開的說放在哪；加進那天已有的那件（同一天按的攢成一件一起談）說加進哪件。
const nowDone = (reply) => (reply.joined ? `已併入當日的工作（#${reply.job?.id ?? '?'}），與當日其他項目一併討論` : reply.job ? '已放到「延後」，按〔開始〕才會查' : null);

function digestRow(env, it, date, at) {
  const scope = `digest:${it.id}`;
  const rs = rowState(scope);
  const list = it.buttons ?? {};
  // 按了成功：重抓那天，反應以後端記的為準。〔變成工作〕沒開成也重抓：「有空再看」可能已經記下了。
  const refetch = () => fetchInto(`digest:${date}`, { digest: date }, 'digest_panel', at);
  const on = (k) => (k === 'fun' || k === 'known' ? it[k] === true : it.reaction === k);
  const reacts = REACTIONS.map(([k, label]) => button(env.ctx, rs, null, 'B49', label, {
    cls: on(k) ? 'rec' : 'ghost', list, scope, action: 'digest_react', key: k, input: { item: it.id, reaction: k, on: !on(k) }, onOk: refetch,
    // 〔現在就想試〕會順手開一件工作：真的新開了才說放在哪；反應記下、工作沒開成時重抓，那顆照實亮著。
    ...(k === 'now' ? { okText: nowDone, onBad: refetch } : {}),
    attrs: { 'aria-pressed': String(on(k)), 'data-item': `${it.id}-${k}` },
  }));
  const taken = it.taken && typeof it.taken === 'object' ? it.taken : null;
  const toJob = taken ? null : button(env.ctx, rs, null, 'B54', '變成工作', { cls: 'line', list, scope, action: 'digest_to_job', key: 'digest_to_job', input: { item: it.id }, onOk: refetch, onBad: refetch, attrs: { 'data-item': `${it.id}-job` } });
  return card(env, 'digest', it.id, 'digest', 'plain', {
    title: it.title ?? `#${it.id}`, right: n(it.source ?? ''), rs,
    lines: [
      h('span', { class: 'tx' }, it.text ?? ''),
      str(it.url) ? h('span', { class: 'tx path' }, it.url) : null,
      reactionText(it) ? h('span', { class: 'tx' }, n(reactionText(it))) : null,
      taken ? h('span', { class: 'tx' }, `已變成工作：${taken.title ?? `#${taken.id}`}`) : null,
    ],
    acts: [reacts, toJob],
  });
}

// 新面板的〔每日整理〕：同一份畫法，at 是新面板認得的那一份（抓回來時它開著才重畫）。
// 整包沒有 digest 這一欄是後端還沒接上。
export function digestSheet(view, tab, at) {
  const s = view?.snapshot;
  if (!s) return null;
  if (!('digest' in s)) return h('p', { class: 'hint' }, '尚未支援');
  return digestBody(envOf(view, 'digest'), s, tab, at);
}
// 打開時重抓最新那天（頁面開著時後端可能又補了幾則），同原本首頁從左欄打開；沒抓過的由畫的時候抓。
export function digestFresh(date, at) {
  if (typeof date === 'string' && cache.has(`digest:${date}`)) fetchInto(`digest:${date}`, { digest: date }, 'digest_panel', at, { redraw: false });
}
// 那天抓到哪裡了：新面板比「跟上次一樣就不重畫」用。
export const digestState = (date) => digestEntry(date)?.state ?? null;

// ---- 考題 ----

function quizRow(env, q) {
  const rs = rowState(`quiz:${q.id}`);
  const job = jobOf(env, q.job);
  const { box, acts } = quizActs({ button, ctx: env.ctx, q, job, rs, onDone: (where) => env.left(q.question ?? `考題 ${q.id}`, where), redraw: deps.redraw });
  const shown = isRevealed(q.id);
  const state = shown ? null : quizDoneText(q);
  return card(env, 'quiz', q.id, 'quiz', 'plain', {
    title: q.question ?? `考題 ${q.id}`, right: n(monthDay(q.at, env.ctx.tz)), rs,
    lines: [
      q.job ? h('span', { class: 'tx' }, n('出自'), q.job.title ?? `#${q.job.id}`) : null,
      state ? h('span', { class: 'tx' }, state) : null,
      objects(q.tries).map((t) => h('div', { class: 'tx' }, tryText(t))),
      str(q.hint) ? h('span', { class: 'tx' }, `提示：${q.hint}`) : null,
      str(q.answer) && !shown ? h('span', { class: 'tx' }, `參考答案：${q.answer}`) : null,
      box,
    ],
    acts,
  });
}

// ---- 可以上的課 ----

function courseRow(env, c) {
  const res = h('span', { class: 'res', 'aria-live': 'polite' });
  const copy = (text, label, cls, item) => h('button', { class: `btn sm ${cls}`, type: 'button', 'data-item': `${c.id}-${item}`, on: { click: async () => {
    try {
      await navigator.clipboard.writeText(text);
      res.className = 'res ok';
      fill(res, '複製好了');
    } catch {
      res.className = 'res bad';
      fill(res, '沒成功：瀏覽器不讓複製，自己選起來複製');
    }
  } } }, label);
  const t = courseText(c);
  const rs = { res, whys: new Set(), below: [] };
  return card(env, 'course', c.id, 'course', 'plain', {
    title: c.name ?? `#${c.id}`, right: n(t.right), rs,
    lines: t.lines.map((l) => h('span', { class: 'tx' }, l)),
    acts: [str(c.cmd) ? copy(c.cmd, '複製上課指令', '', 'cmd') : null, c.notes_exists === true && str(c.notes) ? copy(c.notes, '複製筆記位置', 'ghost', 'notes') : null],
  });
}

// ---- 過去的早會稿 ----

// 回報第三頁的一列：「12/8 的早會稿・6 句」＋〔檢視全文〕。
function pastRow(env, p) {
  const rs = rowState(null);
  const full = h('button', { class: 'btn ghost sm', type: 'button', 'data-item': `${p.id}-standup`, on: { click: () => openStandup(p.id) } }, '檢視全文');
  return card(env, 'standup', p.id, 'report', 'plain', {
    title: `${dateLabel(p.date)} 的早會稿`, right: n(Number.isInteger(p.count) ? `${p.count} 句` : ''), rs,
    acts: [full],
  });
}

// 過去某天的早會稿全文：唯讀，照今天那份的分段（主線 › 昨天做完／現在在做／今天等我處理）畫；標題「回報 › 12/8 的早會稿」。
export function openStandup(id) {
  const ck = `standup:${id}`;
  fetchInto(ck, { standup: id }, 'standup', ck, { redraw: false });
  openPanel({ ...standupSpec(id), key: ck, tab: null, back: null, origin: 'reports', refresh: () => standupSpec(id) });
}

function standupSpec(id) {
  const view = deps.getView();
  const p = objs(view?.snapshot, 'standups_past').find((x) => x.id === id);
  if (!p) return null;
  const env = envOf(view, 'reports');
  const ck = `standup:${id}`;
  const entry = cache.get(ck);
  const st = entry?.data ?? null;
  return {
    crumbs: [{ text: env.from.label, onClick: () => { lastTab.set('reports', 'past'); openList('reports'); } }, `${dateLabel(p.date)} 的早會稿`],
    tabs: null,
    body: () => [
      loadLine(entry, () => retry(ck, { standup: id }, 'standup', ck)),
      st ? standupParts(st).map((sec) => h('div', { class: 'sus', 'data-stream': sec.stream },
        h('div', { class: 'sut' }, sec.stream),
        sec.parts.map((part) => h('div', { class: 'sup' },
          h('div', { class: 'n' }, STANDUP_PART[part.part] ?? '其他'),
          part.lines.map((l) => h('div', { class: 'tx' }, `・${l.text ?? ''}`)))))) : null,
    ],
    foot: () => null,
  };
}
