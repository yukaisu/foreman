// 新面板右側說明的按鈕區：主要那顆、要求修改、做到好、暫不處理、更多、到編輯器處理，與單選題、結果那一行。
// 有哪些按鈕、什麼時候按不動、說明句都由 views.js 的 footParts 算（跟原本的首頁同一份），這裡只決定放在哪一堆。
import { h, icon } from './dom.js';
import { pressable } from './rules.js';
import { askedQuestion, GLOBAL_WHY, HELD_BY, monthDay, resumedText, throughSince, unreadWords, whyText } from './text.js';
import { draft, resultFor, setDraft } from './act.js';
import { answerWaits, button, draftSelect, isEnter, modelPick, resultSpan, rowState, tell, throughArea, throughHeld, whyLine } from './rows.js';
import { dropNotes, loadJob } from './views.js';
import { jobCode } from './work-data.js';

const DAY = 86_400_000;
const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);

// 後端給了、這裡卻不畫成按鈕的：每顆寫理由。別的沒畫出來，測試會紅。
export const NOT_DRAWN = new Map([
  ['B10', '看摘要：說明已經開著'],
  ['B35', '掛本週目標：屬於每週規劃，在原本的首頁按'],
  ['B36', '原本首頁攤開更多用的，裡面的補模型、對話這裡直接看得到'],
  ['B37', '對話的送出：在〔對話〕分頁'],
  ['B44', '每週回顧選去處：在原本的首頁按'],
  ['B71', '改完成條件：在內容裡完成條件旁邊'],
  ['B91', '開指揮線：畫在〔更多〕最後的 data-slot="wrap"'],
  ['B97', '標優先：畫在詳細面板標題的編號旁（priorityButton）'],
]);

// 內容沒讀到（或抓不到）時也按不動的：併回 main、這次照樣審完合併。這裡打開就看得到按鈕，手快會沒看就送出。
export const WAITS = new Set(['B51', 'B73']);

// 每種停下的主要那顆：由左到右第一個有的。出錯停下的照 footParts 標成主要的那顆，單選題自己畫。
const MAIN = {
  approve_plan: ['B14'], mockup: ['B17'], confirm_direction: ['B57'], confirm_start: ['B57'], first_take: ['B19'], conclusion: ['B95'],
  child_cancelled: ['B60'], all_done: ['B85'], report: ['B27'], by_hand: ['B29'], unreadable: ['B23'], other: ['B73', 'B72'],
  scope: ['B73', 'B22'], ci_files: ['B73'],
};
const FREE = ['B88', 'B33', 'B63', 'B34', 'B38', 'B39', 'B90'];
const REVISE = new Set(['B70', 'B58', 'B26', 'B20', 'B18', 'B77', 'B96']);

export const codeOf = (el) => el?.dataset?.button ?? el?.querySelector?.('[data-button]')?.dataset.button ?? null;
const has = (el, cls) => el?.classList?.contains(cls) === true;
const flat = (xs) => xs.flat(Infinity).filter(Boolean);

function mainOf(kind, line, job) {
  if (kind === 'choose' || kind === 'missing_fact') return null;
  if (kind === 'failed') return line.find((el) => has(el, 'btn') && !has(el, 'line') && !has(el, 'ghost')) ?? line.find((el) => ['B24', 'B77', 'B21'].includes(codeOf(el))) ?? null;
  const order = kind === 'merge' ? (unreadWords(job).length ? ['B26'] : ['B24', 'B51']) : kind === null ? FREE : MAIN[kind] ?? [];
  for (const code of order) {
    const el = line.find((x) => codeOf(x) === code);
    if (el) return el;
  }
  return null;
}

// footParts 的東西分堆：main 主要那顆、fields 補資料的格子、above 按鈕列上面、revise 要求修改、pause 暫停、rest 更多；says 是說明句的分堆。
export function splitParts(parts, job, drops = []) {
  const { kind } = parts;
  const line = flat(parts.line);
  const main = mainOf(kind, line, job);
  const mainCode = codeOf(main);
  const out = { main, fields: [], above: [], fresh: [], revise: [], pause: null, rest: [], says: { above: [], revise: [], pause: [], rest: [] } };
  for (const el of line) {
    const code = codeOf(el);
    if (el === main || code === 'B12') continue;
    if (code === 'B59' || String(el.dataset?.draft ?? '').startsWith('fact:')) out.fields.push(el);
    else if (code === null || code === 'B31' || code === 'B66') out.fresh.push(el);
    else if (REVISE.has(code)) out.revise.push(el);
    else if (code === 'B22') out.pause = el;
    else out.rest.push(el);
  }
  for (const el of flat(parts.more)) {
    const code = codeOf(el);
    if (el.dataset?.draft) (REVISE.has(mainCode) ? out.above : out.revise).push(el);
    else if (has(el, 'crit-edit') || code === 'B74' || code === 'B28' || code === 'B29' || has(el, 'due') || has(el, 'quiz')) out.above.push(el);
    else out.rest.push(el);
  }
  // 按了第一下才跳出來的（原因框、做到好那句）：跟著它的按鈕走。
  for (const box of flat(parts.rs.below)) {
    const code = box.forCode ?? null;
    if (code === mainCode || code === 'B83' || code === 'B31') out.above.push(box);
    else if (REVISE.has(code)) out.revise.push(box);
    else out.rest.push(box);
  }
  const names = out.revise.map((el) => (has(el, 'btn') ? `〔${el.textContent.replace(/^確定|？$/g, '')}〕` : null)).filter(Boolean);
  for (const text of parts.notes) {
    if (drops.includes(text)) out.says[mainCode === 'B23' ? 'above' : 'rest'].push(text);
    else if (names.some((n) => text.startsWith(n))) out.says.revise.push(text);
    else if (out.pause && text.startsWith(`〔${out.pause.textContent}〕`)) out.says.pause.push(text);
    else out.says.above.push(text);
  }
  return out;
}

// ---- 單選題 ----

const picks = new Map(); // 「工作:題號」→ 選了哪個；換題、換件都不留舊的
export function pickedOf(job, q) {
  const key = `${job.id}:${q.id}`;
  const options = objects(q.options);
  const mine = options.find((o) => o.key === picks.get(key));
  return mine ?? options.find((o) => o.recommended === true) ?? null;
}
// 選了之後會去哪，寫在確定那顆上。沒寫去向（含舊題目）是交回 AI；認不得的只寫確定。
export function goLabel(option) {
  const goes = option?.goes;
  if (goes === null || goes === undefined) return '確定，交回 AI';
  if (goes.to === 'pause') return '確定，收進暫停';
  if (goes.to === 'end') return '確定，移到已結束';
  return ['outside', 'notice', 'date', 'job'].includes(goes.to) ? '確定，收進等待中' : '確定';
}
export function choices(job, env) {
  const q = job.you?.kind === 'choose' ? askedQuestion(job) : null;
  if (!q || !objects(q.options).length) return null;
  const now = pickedOf(job, q);
  return h('div', { class: 'ops', role: 'radiogroup', 'aria-label': String(q.text ?? '選一個') }, objects(q.options).map((o) => {
    const on = o === now;
    return h('button', { class: `op${on ? ' on' : ''}`, type: 'button', role: 'radio', 'aria-checked': String(on), 'data-k': `op:${o.key}`, on: { click: () => { picks.set(`${job.id}:${q.id}`, o.key); env.on.redraw(); } } },
      h('i', {}), h('b', {}, o.text, o.recommended ? h('em', {}, '建議') : null), h('span', {}, o.outcome ?? '選了會怎樣，AI 沒寫'));
  }));
}
function confirmPick(job, ctx, rs) {
  const q = askedQuestion(job);
  if (!q) return null;
  const o = pickedOf(job, q);
  const el = button(ctx, rs, job, 'B12', goLabel(o), { cls: '', key: o?.key, input: o ? { key: o.key } : () => null, okText: () => `完成：你選了「${o.text}」`, attrs: { 'data-option': 'go' } });
  if (el && !o) el.disabled = true;
  return el;
}

// ---- 暫不處理 ----

export const WHAT_MAX = 60;
const WAYS = [
  ['outside', 'ext', '等待外部', '等其他人或外部單位', '等誰，例如 DevOps'],
  ['notice', 'bell', '等你通知', '你說一聲才繼續', '等到什麼時候，例如：主管看過'],
  ['date', 'cal', '等到某日', '到了那天自己恢復', ''],
  ['job', 'link', '等另一件', '另一件做完就恢復', '工作編號，例如 C1004'],
];
const waitKey = (job, kind) => `wait:${kind}:${job.id}`;
// 台北那天的 0 點（毫秒）；格式不對是 NaN。
const midnight = (day) => (/^\d{4}-\d{2}-\d{2}$/.test(day) ? Date.parse(`${day}T00:00:00+08:00`) : NaN);
const dayOf = (ms) => new Date(ms + 8 * 3_600_000).toISOString().slice(0, 10);

// 格子裡的字 → {input}（要送的那包）或 {why}（還不能送的原因）。
export function waitInput(kind, text, { job, jobs, now }) {
  const v = text.trim().replace(/\s+/g, ' ');
  const base = { kind, what: null, until: null, job: null };
  if (kind === 'outside' || kind === 'notice') {
    if (!v) return { why: kind === 'outside' ? '先寫等誰' : '先寫等到什麼時候' };
    return [...v].length > WHAT_MAX ? { why: `最多 ${WHAT_MAX} 個字` } : { input: { ...base, what: v } };
  }
  if (kind === 'date') {
    const at = midnight(v);
    if (!Number.isFinite(at)) return { why: '先選一天' };
    return at < midnight(dayOf(now + DAY)) ? { why: '最早只能選明天' } : { input: { ...base, until: at } };
  }
  // 編號（C1004）或內部數字（27、#27）都收。
  const code = /^[a-z][1-9]\d*$/i.test(v) ? v.toUpperCase() : null;
  const id = Number(/^#?(\d+)$/.exec(v)?.[1] ?? NaN);
  if (!code && !Number.isFinite(id)) return { why: '寫工作編號，例如 C1004' };
  const other = objects(jobs).find((j) => (code ? j.code === code : j.id === id));
  if ((other?.id ?? id) === job.id) return { why: '不能等自己' };
  if (!other) return { why: `找不到 ${code ?? `#${id}`}` };
  if (['done', 'dropped'].includes(other.place) || other.state === 'finished') return { why: `${jobCode(other)} 已經結束了` };
  return { input: { ...base, job: other.id } };
}
const waitSaid = (i, tz, jobs) => `完成：收進等待中，${{ outside: `等${i.what}`, notice: `等到${i.what}`, date: `等到 ${monthDay(i.until, tz)}`, job: `等 ${jobCode(objects(jobs).find((j) => j.id === i.job) ?? { id: i.job })}` }[i.kind]}`;

function waitMenu(job, ctx, rs, pause, says, env) {
  const state = pressable({ up: ctx.up, snapshot: ctx.snapshot, button: job.buttons?.B87 });
  const item = (el, ic, name, why) => {
    el.className = `mi${ui.way === ic ? ' on' : ''}`;
    el.replaceChildren(icon(`w-${ic}`, ''), h('b', {}, name), h('span', {}, why));
    return el;
  };
  const rows = [];
  // 正在等底下工作做完的統籌，再叫它等另一件後端不收。
  const waitsKids = job.kind === 'umbrella' && job.children && job.children.done + job.children.cancelled < job.children.total;
  for (const [kind, ic, name, why, hint] of state ? WAYS : []) {
    if (kind === 'job' && waitsKids) continue;
    rows.push(item(h('button', { type: 'button', disabled: !state.can, 'aria-expanded': String(ui.way === ic), 'data-k': `way:${kind}`, on: { click: () => { ui.way = ui.way === ic ? null : ic; env.on.redraw(); env.on.focus(waitKey(job, kind)); } } }), ic, name, why));
    if (ui.way !== ic || !state.can) continue;
    const key = waitKey(job, kind);
    const read = () => {
      const got = waitInput(kind, draft(key), { job, jobs: ctx.snapshot.jobs, now: ctx.now });
      if (got.why) tell(rs, got.why, key);
      return got.input ?? null;
    };
    const send = button(ctx, rs, job, 'B87', '確定', { cls: '', key: kind, input: read, draftKeys: [key], okText: (_r, i) => waitSaid(i, ctx.tz, ctx.snapshot.jobs), attrs: { 'data-option': kind } });
    const field = h('input', {
      class: 'fld', type: kind === 'date' ? 'date' : 'text', 'aria-label': `${name}：${hint || '哪一天'}`, placeholder: hint || null, value: draft(key), 'data-draft': key, maxlength: kind === 'date' ? null : WHAT_MAX,
      on: { input: (e) => setDraft(key, e.target.value), change: (e) => setDraft(key, e.target.value), keydown: (e) => { if (isEnter(e) && !e.repeat) { e.preventDefault(); send.click(); } } },
    });
    if (kind === 'date') field.min = dayOf(ctx.now + DAY);
    rows.push(h('div', { class: 'ask' }, field, send));
  }
  if (pause) {
    const label = pause.textContent;
    const asking = job.you?.kind === 'choose';
    rows.push(item(pause, 'pause', label, asking ? '這題不留，回來時 AI 從這一步重做' : label === '暫停' ? '沒有恢復時間' : '移到暫停，在編輯器裡接著做'));
    if (asking && state) says = [...says, '要留著這題，選〔等你通知〕。'];
  }
  return rows.length ? [rows, says.map((t) => h('p', { class: 'foot-note' }, t))] : null;
}

// ---- 改類型、重新開啟、到編輯器處理 ----

const TYPES = [['feature', '功能開發'], ['fix', '修正錯誤'], ['topic', '討論與選型'], ['measure', '量測'], ['document', '文件']];
function typePick(job, ctx, rs) {
  if (!job.buttons?.B89) return null;
  const key = `type:${job.id}`;
  const now = job.card?.type ?? '';
  const send = button(ctx, rs, job, 'B89', '改類型', { input: () => (draft(key) && draft(key) !== now ? { type: draft(key) } : null), draftKeys: [key], okText: (_r, i) => `完成：改成「${TYPES.find(([k]) => k === i.type)?.[1] ?? i.type}」` });
  const idle = () => !draft(key) || draft(key) === now;
  const off = send.disabled;
  if (idle()) send.disabled = true;
  return [h('span', { class: 'n' }, '類型'), draftSelect(key, '工作類型', TYPES, { first: now ? null : '選一個', def: now, disabled: off, onPick: () => { send.disabled = off || idle(); } }), send];
}
// 重新開啟：接回原本那件，或另開一件；回來的那件就是接下來要看的。
const carried = new Map(); // 新的那件 → 從哪件另開的（給人看的編號）
export const reopenButton = (job, ctx, rs, env, opts = {}) => button(ctx, rs, job, 'B90', '重新開啟', {
  cls: '', okText: (r) => (r.job?.id === job.id ? '完成：重新開啟了，回到原本的位置' : `完成：另開了 ${jobCode(r.job)}`), ...opts,
  onOk: (r) => {
    if (!Number.isFinite(r.job?.id)) return;
    if (r.job.id !== job.id) carried.set(r.job.id, jobCode(job));
    env.on.open(r.job.id);
  },
});

// 原本在指揮線底下的，重新開啟不會放進去。放棄的有些會接回原本那件、還在底下（store/reopen.rs 的 `never_began`），
// 網頁分不出是哪種，所以只講另開的會怎樣。指揮線也結束了的不用講。
export function laneNote(job, snapshot) {
  if (!job.buttons?.B90 || !Number.isFinite(job.parent?.id)) return null;
  const lane = objects(snapshot?.jobs).find((j) => j.id === job.parent.id);
  if (lane?.kind !== 'umbrella' || ['done', 'dropped'].includes(lane.place) || lane.state === 'finished') return null;
  const again = job.place === 'dropped' ? '重新開啟後如果是另開一件，就不會放在它底下' : '重新開啟會另開一件，不會放在它底下';
  return `原本在指揮線「${lane.card?.name || lane.title || jobCode(lane)}」底下；${again}。`;
}

let copied = null; // {id, text, more, alone}；more 是暫停的另外要講的那句，照現在的內容重寫，見 copiedText
// 貼到編輯器對話裡的那一句。有編號寫編號；沒有的寫內部數字，讀的那道指令兩種都收。
export const sessionText = (job) => `接手 ${job.code ?? job.id}`;
// 暫停、沒設等待的才會在編輯器改程式；設了等待的，條件到了由 foreman 接著做。
const handsOver = (job) => job.place === 'paused' && !job.card?.wait;
// 要在編輯器改程式的，另外按〔摘要〕裡那顆（views.js 的 pausedBlock）；那裡不會有那顆的（沒開過分支、看不出來）不提。
// PR 已經合併的也不提：`job takeover` 讀到的是「不會再改，要改請另開一件」，兩邊要講一樣的。
function fetchNote(job, data) {
  const at = handsOver(job) && job.pr?.state !== 'merged' ? data?.paused_work?.state : null;
  const press = '到〔摘要〕按〔複製給編輯器的 AI〕';
  if (at === 'ready') return `要把程式抓回編輯器改：${press}`;
  return at === 'stopping' ? `要把程式抓回編輯器改：等 AI 停好（約半分鐘），再${press}` : '';
}
// 停好了不會有通知：說明開著、手上那份還是「正在停下」時，隔一會兒自己重抓，〔摘要〕才會換成抓回來那行與〔複製給編輯器的 AI〕。
// 後端按了暫停後 40 秒內都回正在停下（paused_work.rs 的 SETTLING），10 秒是最多晚這麼久；SETTLING 改了、或嫌重抓太密時再調。
export const SETTLE_MS = 10_000;
let settle = null;
function watchSettle(job, view) {
  // 還在抓的不排、排好的也收掉：後端慢時請求才不會疊起來。抓完會重畫，那時再排。
  if (!handsOver(job) || view.state === 'loading' || view.data?.paused_work?.state !== 'stopping') {
    clearTimeout(settle);
    settle = null;
  } else settle ??= setTimeout(() => { settle = null; loadJob(job); }, SETTLE_MS);
}
function copiedText(job, view) {
  if (copied.alone) return copied.text; // 要自己選的那句後面不接別的字，才不會多選
  // 重抓的途中先留著上一句；已經離開暫停的（剛按〔繼續〕）不留，那顆按鈕不在了。
  if (view.state !== 'loading' || !handsOver(job)) copied.more = fetchNote(job, view.state === 'ok' ? view.data : null);
  return `${copied.text}${copied.more ? `。${copied.more}` : ''}`;
}
async function openSession(job, env) {
  const text = sessionText(job);
  try {
    await navigator.clipboard.writeText(text);
    copied = { id: job.id, text: '已複製，貼到編輯器的對話' };
  } catch {
    copied = { id: job.id, text: `複製不了，請自己選起來：${text}`, alone: true };
  }
  env.on.redraw();
}

// ---- 整塊按鈕區 ----

const ui = { job: null, pop: null, way: null, seen: null };
// 收起開著的浮框；有收到回 true。
export function closePop() {
  const was = ui.pop !== null;
  ui.pop = null;
  ui.way = null;
  return was;
}
// 換一件或關掉說明：上一件的浮框與複製的字不留。
export function forgetJob() {
  closePop();
  clearTimeout(settle);
  settle = null;
  ui.job = null;
  copied = null;
}

const row = (...xs) => { const all = flat(xs); return all.length ? h('div', { class: 'r' }, all) : null; };
const note = (t) => h('p', { class: 'foot-note' }, t);
// 這一筆成功後，可以按哪顆回到之前。選項的復原另有倒數（answerWaits），不在這裡。
const BACK = { B87: ['B88', '不再等待'], B22: ['B38', '繼續', (r) => `完成：${resumedText(r.job)}`] };

export function renderAct(job, view, tab, env) {
  if (ui.job !== job.id) { forgetJob(); ui.job = job.id; ui.seen = resultFor(job.id); }
  // 送成功了：開著的浮框收起來，結果寫在按鈕列上面。
  const r = resultFor(job.id);
  if (r?.phase === 'ok' && r !== ui.seen) closePop();
  ui.seen = r;
  watchSettle(job, view);
  if (tab === 'chat') return h('div', { class: 'dfoot' }, h('div', { class: 'fa' }, view.foot('chat') ?? h('p', { class: 'foot-note' }, '這件現在不收對話。')));
  const { ctx } = view;
  const parts = view.parts();
  const { rs } = parts;
  // 這幾顆原本首頁畫在別處，或還沒有的。
  if (job.buttons?.B88) parts.line.unshift(button(ctx, rs, job, 'B88', '不再等待', { cls: '' }));
  if (job.buttons?.B90) parts.line.push(reopenButton(job, ctx, rs, env));
  const through = flat(throughArea(job, ctx, rs));
  const cut = splitParts(parts, job, dropNotes(job, ctx));
  // 停在方向、示意圖、核准計畫、合併的也停得掉；原本的首頁那幾種卡沒有這顆，這裡自己畫。
  if (!cut.pause && job.buttons?.B22) cut.pause = button(ctx, rs, job, 'B22', '暫停', { okText: () => '完成：移到「暫停」' });
  const main = parts.kind === 'choose' ? confirmPick(job, ctx, rs) : cut.main;
  const dress = (el, pri) => { el.className = `go${pri ? ' pri' : ''}${has(el, 'confirm') ? ' confirm' : ''}`; return el; };
  // 改完成條件的框開著時，先把條件存好：主要那顆照樣按得到，但不搶眼。
  if (main) dress(main, !cut.above.some((el) => has(el, 'crit-edit')));
  const pops = {
    revise: cut.revise.some((el) => codeOf(el)) ? [flat(cut.revise).filter((el) => !has(el, 'btn')), row(cut.revise.filter((el) => has(el, 'btn'))), cut.says.revise.map(note)] : null,
    wait: job.buttons?.B87 || cut.pause ? waitMenu(job, ctx, rs, cut.pause, cut.says.pause, env) : null,
    more: null,
  };
  const model = modelPick(job, ctx, rs);
  const type = typePick(job, ctx, rs);
  const buttons = cut.rest.filter((el) => has(el, 'btn'));
  const others = cut.rest.filter((el) => !has(el, 'btn'));
  const wrap = job.buttons?.B91 ? env.wrapForm?.(job, ctx, rs) ?? null : null;
  if (model || type || cut.rest.length || job.buttons?.B91) {
    // 原因框排在按鈕那排上面：浮框貼著底部往上長，排在下面會把按鈕往上推，原地按第二下就按空。
    pops.more = [others.filter((el) => !has(el, 'reason')), row(type), row(model), others.filter((el) => has(el, 'reason')), row(buttons), cut.says.rest.map(note), h('div', { 'data-slot': 'wrap' }, wrap)];
    // 〔開指揮線〕的輸入框還沒接上、又沒有別的：不畫一個空的〔更多〕。
    if (!model && !type && !cut.rest.length && !wrap) pops.more = null;
  }
  if (ui.pop && !pops[ui.pop]) closePop();
  const toggle = (key, label) => pops[key] && h('button', { class: 'go', type: 'button', 'aria-expanded': String(ui.pop === key), 'data-k': `pop:${key}`, on: { click: () => { const open = ui.pop === key; closePop(); if (!open) ui.pop = key; env.on.redraw(); } } }, label, icon('w-down', ''));

  const back = r?.phase === 'ok' && Object.hasOwn(BACK, r.code) ? button(ctx, rs, job, BACK[r.code][0], BACK[r.code][1], { cls: 'line', okText: BACK[r.code][2], attrs: { 'data-option': 'back' } }) : null;
  const said = rs.res.textContent || rs.res.dataset.room ? rs.res : null;
  const from = carried.get(job.id);
  const lane = laneNote(job, ctx.snapshot);
  const all = !ctx.up ? 'offline' : ctx.snapshot.paired !== true ? 'unpaired' : ctx.snapshot.buttons_open !== true ? 'buttons_off' : null;
  const any = main || cut.fields.length || through.length || Object.values(pops).some(Boolean);
  const above = [
    cut.above, throughHeld(job), cut.fresh.length ? h('div', { class: 'r fresh' }, cut.fresh) : null,
    cut.says.above.map(note),
    all && any ? row(h('span', { class: 'res why' }, whyText(all)), all === 'unpaired' ? h('button', { class: 'btn sm line', type: 'button', 'data-k': 'to-pair', on: { click: env.on.pair } }, '輸入配對碼') : null) : null,
    row(whyLine(rs)),
    from !== undefined ? note(`從 ${from} 另開的${job.state === 'not_started' ? '，按〔開始〕才會動' : ''}。`) : null,
    lane ? note(lane) : null,
    row(said, back), parts.tip ? row(resultSpan(parts.tip)) : null,
    copied?.id === job.id ? note(copiedText(job, view)) : null,
  ];
  const has1 = flat(above).length;
  // 做到好開著（或停下）時（跟 throughArea 換成〔停〕用同一個判斷）「做到好中」與〔停〕靠右：子工作一起開始時〔開始〕會消失，留在原位〔停〕會滑到剛才按的那顆上。
  const thr = through.map((el) => (codeOf(el) ? dress(el, false) : el));
  // 做到好停下、後端又沒給〔停〕時（暫停、已結束）沒東西可搬，不畫空的靠右框。
  const thrOn = thr.length > 0 && Boolean(throughSince(job, ctx.tz));
  return h('div', { class: 'dfoot' },
    has1 ? h('div', { class: 'fa' }, above) : null,
    ui.pop ? h('div', { class: `pop p-${ui.pop}`, role: 'group', 'aria-label': { revise: '要求修改', wait: '暫不處理', more: '更多' }[ui.pop] }, pops[ui.pop]) : null,
    h('div', { class: 'acts' }, main, cut.fields, toggle('revise', '要求修改'), thrOn ? null : thr, toggle('wait', '暫不處理'), toggle('more', '更多'), thrOn ? h('span', { class: 'thr-on' }, thr) : null,
      h('button', { class: 'go end', type: 'button', 'data-k': 'session', on: { click: () => openSession(job, env) } }, icon('w-term', ''), '到編輯器處理')));
}

// ---- 詳細面板標題旁的〔標優先〕／〔取消優先〕（B97）----
// 結果字跟其他按鈕寫在同一處（按鈕列上面）。
export function priorityButton(job, view) {
  if (!job?.buttons?.B97 || !view?.ctx) return null;
  const on = job.card?.priority === true;
  const el = button(view.ctx, rowState(job.id), job, 'B97', on ? '取消優先' : '標優先', {
    cls: 'line', input: { on: !on },
    okText: () => (on ? '完成：取消優先，回到照編號排' : '完成：標成優先，大家在等電腦時它先跑'),
  });
  if (el) el.classList.add('prio');
  return el;
}

// ---- 已結束清單裡的〔重新開啟〕----
export function reopenRow(job, ctx, env) {
  if (!job?.buttons?.B90) return null;
  const rs = rowState(job.id);
  const el = reopenButton(job, ctx, rs, env, { cls: 'line', attrs: { 'data-option': 'ended' } });
  const all = Object.keys(GLOBAL_WHY).find((k) => el.title === GLOBAL_WHY[k]);
  const lane = laneNote(job, ctx.snapshot);
  return h('div', {}, lane ? h('p', {}, lane) : null, h('div', { class: 'r' }, el, all ? h('span', { class: 'res why' }, whyText(all)) : whyLine(rs), rs.res));
}

// ---- 頁面層的開關：自動開始兩個、工具自己合一個 ----
// 開關那一列的樣子：名稱、一句說明、右邊的滑塊；按下去送相反的值。
function switchRow(ctx, rs, scope, code, on, name, why) {
  const el = button(ctx, rs, null, code, name, { scope, input: { on: !on } });
  if (!el) return null;
  el.className = `sw${on ? ' on' : ''}`;
  el.setAttribute('role', 'switch');
  el.setAttribute('aria-checked', String(on));
  el.replaceChildren(h('b', {}, name), h('span', {}, why), h('i', { 'aria-hidden': 'true' }));
  return el;
}
// 條件到了被擋著的是哪幾件、被什麼擋。擋著的原因控制程式只算一次、每件都一樣，取第一件的。
// blind 是下面另外寫了「讀不到用量」那行：這裡就不再講一次。
function heldLine(jobs, blind) {
  const held = objects(jobs).filter((j) => j.card?.wait?.held_by);
  if (!held.length) return null;
  const by = held[0].card.wait.held_by;
  const known = Object.hasOwn(HELD_BY, by) && !(by === 'pace_unknown' && blind) ? HELD_BY[by] : null;
  const why = by === 'pace_turn' && held.length > 1 ? known.replace('就輪到它', '就接著輪') : known;
  return h('p', {}, `有 ${held.length} 件條件到了、還沒開始：${held.map(jobCode).join('、')}。${why ? `${why}。` : ''}`);
}
export function autoArea(view, open, env) {
  const s = view.snapshot;
  const w = s?.when_met;
  if (!w || typeof w !== 'object') return null;
  const ctx = { up: view.transport === 'up', snapshot: s };
  const rs = rowState('when_met');
  const sw = (...a) => switchRow(ctx, rs, 'when_met', ...a);
  const all = !ctx.up ? 'offline' : s.paired !== true ? 'unpaired' : s.buttons_open !== true ? 'buttons_off' : null;
  const blind = typeof w.pace?.why === 'string' && w.pace.why ? w.pace.why : null;
  return [
    h('button', { class: 'go', type: 'button', id: 'auto-btn', 'aria-expanded': String(open), 'data-k': 'auto', on: { click: () => env.on.auto('auto') } }, `自動開始：${w.on === true ? '開' : '關'}`, icon('w-down', '')),
    open ? h('div', { class: 'autop', role: 'group', 'aria-label': '自動開始' },
      sw('B93', w.on === true, '條件到了自己開始', '關掉後，等到了也會停著，由你按〔不再等待〕'),
      sw('B94', w.ignore_pace === true, '不管每天額度', '打開後，超過每天進度也照樣開始'),
      heldLine(s.jobs, blind),
      blind ? h('p', {}, `讀不到用量：${blind}`) : null,
      all ? h('p', {}, whyText(all)) : row(whyLine(rs), rs.res.textContent ? rs.res : null)) : null,
  ];
}
// 〔工具自己合〕（B103）：標成自己的工具的專案，審過、檢查過就自己合。管哪幾個專案照後端給的列，不寫死。
export function ownArea(view, open, env) {
  const s = view.snapshot;
  const o = s?.own_merge;
  if (!o || typeof o !== 'object') return null;
  const ctx = { up: view.transport === 'up', snapshot: s };
  const rs = rowState('own_merge');
  const names = Array.isArray(o.projects) ? o.projects.filter((p) => typeof p === 'string') : [];
  const n = ['', '一', '兩', '三'][names.length] ?? `${names.length} `;
  const these = names.length ? `管 ${names.join('、')} ${n}個專案。` : '還沒有標成自己的工具的專案。';
  const all = !ctx.up ? 'offline' : s.paired !== true ? 'unpaired' : s.buttons_open !== true ? 'buttons_off' : null;
  return [
    h('button', { class: 'go', type: 'button', id: 'own-btn', 'aria-expanded': String(open), 'data-k': 'own', on: { click: () => env.on.auto('own') } }, `工具自己合：${o.on === true ? '開' : '關'}`, icon('w-down', '')),
    open ? h('div', { class: 'autop', role: 'group', 'aria-label': '工具自己合' },
      switchRow(ctx, rs, 'own_merge', 'B103', o.on === true, '改自己的工具，審過就自己合', `關掉後，${names.length === 1 ? '這個專案' : '這些專案'}的工作照舊等你按〔合併〕`),
      h('p', {}, `${these}〔開始〕和核准計畫照舊等你按；放鬆檢查或權限、多做了計畫沒寫的、你的話還沒談定這些，照舊停下等你。`),
      all ? h('p', {}, whyText(all)) : row(whyLine(rs), rs.res.textContent ? rs.res : null)) : null,
  ];
}
