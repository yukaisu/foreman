// 新面板的〔新增工作〕（B92）那張表，與〔開指揮線〕（B91）的輸入框。指揮線在程式裡叫統籌工作。
// 能選什麼照整包的 `new_job`；規則以後端（store/lane.rs）為準，這裡先擋的只有沒填、太長、沒選。
// 表開著時不整張重建：只更新選項、錯誤與按鈕，打到一半的字與游標才不會不見。關掉再打開字還在，重新整理就沒了。
// 〔尚未建立工作的事項〕的〔建立工作〕也打開這張（openFromNote）：先填好那條的內容，送出時多帶 note，後端開好同一筆把那條記成開成這件。
import { fill, h, icon } from './dom.js';
import { draft, isPending, resultFor, setDraft } from './act.js';
import { button, isEnter, rowState, tell, whyLine } from './rows.js';
import { GLOBAL_WHY } from './text.js';
import { jobCode } from './work-data.js';

// store/lane.rs 的 TITLE_MAX、PURPOSE_MAX 的第二份（work-new.test.mjs 比）。
export const TITLE_MAX = 100;
export const PURPOSE_MAX = 2000;
export const NO_PROJECT = '不分專案';
const TYPES = [['feature', '功能開發'], ['fix', '修正錯誤'], ['topic', '討論與選型'], ['measure', '量測'], ['document', '文件']];
// 會改程式的類型：專案要能開工作才選得到。
const CODING = new Set(['feature', 'fix']);
const SCOPE = 'job_new';

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
const size = (s) => [...s.trim()].length;
const tooLong = (s, max) => (size(s) > max ? `最多 ${max} 個字，目前 ${size(s)} 個` : null);

// stream：選了「不分專案（某條主線）」時那條；under：選的子專案掛的主線；note：從哪一條記下的事開的（{id, line}），一般開的是 null。
export const emptyForm = () => ({ title: '', purpose: '', type: null, project: '', stream: null, parent: null, under: null, note: null });

// 〔新增工作〕開得了嗎（有開得了的類型）：入口與〔建立工作〕都看這個。
export const canNew = (snapshot) => typesOf(snapshot?.new_job ?? null).length > 0;

// 從一條記下的事填好的表：要做什麼用看得懂的那句（沒有用全文第一行，超過 TITLE_MAX 截掉），為什麼用全文，專案照那條（不分專案留空給你選）。
// 類型照原本選的，指揮線不帶。
export function noteForm(form, n) {
  const text = typeof n.text === 'string' ? n.text.trim() : '';
  const line = (typeof n.title === 'string' && n.title.trim()) || text.split('\n')[0].trim();
  const project = typeof n.project === 'string' && n.project.trim() ? n.project : '';
  return { ...emptyForm(), type: form.type, title: [...line].slice(0, TITLE_MAX).join(''), purpose: text, project, note: { id: n.id, line } };
}

// 打開表之前表裡有沒有別的、沒送出的字：有就先問，不直接蓋掉。原本就是從同一條開的不算。
export const dirty = (form, n) => Boolean(form.title.trim() || form.purpose.trim()) && form.note?.id !== n.id;

export const typesOf = (choices) => TYPES.filter(([k]) => Array.isArray(choices?.types) && choices.types.includes(k));

const linesOf = (choices) => (Array.isArray(choices?.mainlines) ? choices.mainlines.filter((m) => typeof m === 'string') : []);

// 選項的值：一般專案是專案名；「不分專案（某條主線）」是不分專案接一個 tab 再接主線名（專案名不會有 tab，後端不收）。
export const keyOf = (p) => (p.stream ? `${p.name}\t${p.stream}` : p.name);
export function fromKey(key) {
  const at = key.indexOf('\t');
  return at < 0 ? { project: key, stream: null } : { project: key.slice(0, at), stream: key.slice(at + 1) };
}
// 存回表單的兩個值；空字串是還沒選。
const chosen = (key) => (key ? fromKey(key) : { project: '', stream: null });

// 這種類型的專案選單：[{name, stream, why}]，why 有值是現在選不到的原因。
// 主線名單不空時「不分專案」一條主線一項，沒對到主線的專案每種類型都選不到（line）。
// 選的子專案掛著名單上的主線時不看 line：主線跟著子專案。先後抄後端 store/mainline.rs 的 pick（明寫 → 上面那件 → 專案）。
export function projectsOf(choices, type, under = null) {
  const all = objects(choices?.projects).filter((p) => typeof p.name === 'string');
  const lines = linesOf(choices);
  const line = (p) => (under !== null && lines.includes(under) ? null : p.line ?? null);
  if (CODING.has(type)) return all.map((p) => ({ name: p.name, stream: null, why: line(p) ?? p.why ?? null }));
  const none = lines.length ? lines.map((m) => ({ name: NO_PROJECT, stream: m, why: null })) : [{ name: NO_PROJECT, stream: null, why: null }];
  return [...all.map((p) => ({ name: p.name, stream: null, why: line(p) })), ...none];
}

// 現在算選了哪一項（回選項的值）；換了類型、或那項變成選不到，就當成還沒選。
export function projectNow(form, choices) {
  const key = keyOf({ name: form.project, stream: form.stream });
  return projectsOf(choices, form.type, form.under).some((p) => keyOf(p) === key && !p.why) ? key : '';
}

// 選了指揮線就把專案帶成它的，「不分專案」的指揮線連主線一起帶；那項選不到就留空給使用者選。
export function withLead(form, lead, choices) {
  const next = { ...form, parent: lead?.id ?? null, under: lead?.stream ?? null };
  if (!lead) return next;
  const stream = lead.project === NO_PROJECT && linesOf(choices).includes(lead.stream) ? lead.stream : null;
  return { ...next, ...chosen(projectNow({ ...next, project: lead.project, stream }, choices)) };
}

// 剛打開時先選好的：類型是第一種；看板正篩著一個專案、只看一條指揮線底下時照帶。使用者填過的不動。
export function prefill(form, choices, leads, pick) {
  const type = typesOf(choices).some(([k]) => k === form.type) ? form.type : typesOf(choices)[0]?.[0] ?? null;
  let next = { ...form, type };
  if (form.title.trim() || form.purpose.trim() || form.project || form.parent !== null) return next;
  if (pick?.project) next = { ...next, ...chosen(projectNow({ ...next, project: pick.project, stream: null }, choices)) };
  const lead = pick?.lead == null ? null : leads.find((l) => l.id === pick.lead);
  return lead ? withLead(next, lead, choices) : next;
}

// 填好的表 → {input}（要送的那包，還差 start）或 {bad: {格子: 原因}}。
export function readForm(form, choices) {
  const bad = {};
  const project = projectNow(form, choices);
  const title = form.title.trim() ? tooLong(form.title, TITLE_MAX) : '請輸入工作名稱';
  const purpose = form.purpose.trim() ? tooLong(form.purpose, PURPOSE_MAX) : '請輸入目的，供 AI 判斷方向';
  if (title) bad.title = title;
  if (purpose) bad.purpose = purpose;
  if (!project) bad.project = '請選擇專案';
  if (Object.keys(bad).length) return { bad };
  // note 一律帶（沒連是 null）：動作表每次送出的欄名要剛好一樣，跟 parent 一樣。
  return { input: { title: form.title.trim(), purpose: form.purpose.trim(), ...fromKey(project), type: form.type, parent: form.parent, note: form.note?.id ?? null } };
}

// ---- 表 ----

let form = emptyForm();
let bad = {};
let now = null; // {view, choices, leads, env}：最近一次重畫拿到的
let open = null; // 開著的那張：{box, parts, seen, focus}
let told = null; // 最近一次在開著的表裡畫出來過的結果
let asking = null; // 〔建立工作〕遇到表裡有別的字：等待選擇是否取代的那項記下的事
// 打開時已經有的結果，哪些算舊的、不用再寫：成功的，與畫給使用者看過的「操作失敗」。
// 關著的時候才到的「操作失敗」要寫出來；送出中的也照寫，結果到了才接得上。
export const oldResult = (r, shown) => (r?.phase === 'ok' || (r?.phase === 'bad' && r === shown) ? r : null);
const $ = (id) => document.getElementById(id);

// 每次重畫叫一次：入口在不在、開著的表跟著更新。model 是 modelOf 的結果，還沒拿到資料是 null。
export function renderNew(view, model, env) {
  const choices = view.snapshot?.new_job ?? null;
  now = { view, choices, leads: model?.leads ?? [], env };
  const entry = $('new-open');
  entry.hidden = !typesOf(choices).length;
  entry.onclick = show;
  if (open) paint();
}

// 〔建立工作〕：把表換成那條的內容再打開；表裡有別的沒送出的字就照原本的打開，說明那行問你換不換。
export function openFromNote(n) {
  if (!now || !typesOf(now.choices).length) return;
  if (dirty(form, n)) asking = n;
  else {
    form = noteForm(form, n);
    asking = null;
    if (open) refill();
  }
  if (open) paint();
  else show();
}

function show() {
  if (open || !typesOf(now.choices).length) return;
  form = prefill(form, now.choices, now.leads, now.env.pick);
  bad = {};
  now.env.on.moved();
  build();
  open.box.showModal();
  open.parts.title.focus();
}
function hide() {
  asking = null;
  now.env.on.moved();
  gone();
}
// 自己拿掉，不等瀏覽器晚一拍才來的 close 事件：不然那一拍裡再按入口會沒反應。
function gone() {
  asking = null;
  if (!open) return;
  const { box } = open;
  open = null;
  box.close();
  box.remove();
}

const FIELDS = ['title', 'purpose', 'project'];
// 改了那一格，那格的錯誤就先收掉；按送出才再查一次。
function change(key, value) {
  form = key === 'parent' ? withLead(form, now.leads.find((l) => String(l.id) === value), now.choices)
    : key === 'project' ? { ...form, ...chosen(value) } : { ...form, [key]: value };
  delete bad[key];
  if (form.project) delete bad.project;
  paint();
}

function build() {
  const say = (key) => h('p', { class: 'nw-bad', id: `nw-${key}-bad`, 'aria-live': 'polite' });
  const field = (key, label, control, more = null) => h('div', { class: 'nw-f' }, h('label', { for: `nw-${key}` }, label), control, FIELDS.includes(key) ? parts[`${key}Bad`] : null, more);
  const parts = { titleBad: say('title'), purposeBad: say('purpose'), projectBad: say('project') };
  const attrs = (key, on) => ({ id: `nw-${key}`, class: 'nw-in', 'aria-describedby': `nw-${key}-bad`, on: { [on]: (e) => change(key, e.target.value) } });
  parts.title = h('input', { ...attrs('title', 'input'), type: 'text', autocomplete: 'off', value: form.title });
  parts.purpose = h('textarea', { ...attrs('purpose', 'input'), rows: 4 });
  parts.purpose.value = form.purpose;
  parts.types = h('div', { class: 'nw-types' });
  parts.project = h('select', attrs('project', 'change'));
  parts.parent = h('select', { ...attrs('parent', 'change'), 'aria-describedby': null });
  parts.whys = h('ul', { class: 'nw-whys' });
  parts.foot = h('div', { class: 'nw-foot' });
  parts.note = h('div', { class: 'nw-note', 'aria-live': 'polite' });
  // 送出中整張停用：成功後會清空，這時打的字會不見。
  parts.all = h('fieldset', { class: 'nw-body' },
    field('title', '工作名稱', parts.title), field('purpose', '目的', parts.purpose),
    h('div', { class: 'nw-f', role: 'radiogroup', 'aria-labelledby': 'nw-type' }, h('span', { id: 'nw-type' }, '工作類型'), parts.types),
    h('div', { class: 'nw-two' }, field('project', '專案', parts.project), field('parent', '指揮線（選填）', parts.parent)), parts.whys);
  const box = h('dialog', { class: 'drawer enter nw', 'aria-labelledby': 'nw-name' },
    h('header', { class: 'dbar' }, h('h2', { id: 'nw-name' }, '新增工作'), h('button', { class: 'ib sp', type: 'button', 'aria-label': '關閉', on: { click: hide } }, icon('w-close', ''))),
    parts.note, parts.all, parts.foot);
  // 點表外面就關。在表裡按下、拖到外面才放開（選字）的不算。
  const outside = (e) => e.target === box && e.clientX < box.getBoundingClientRect().left;
  let from = false;
  box.addEventListener('pointerdown', (e) => { from = outside(e); });
  box.addEventListener('click', (e) => { if (from && outside(e)) hide(); });
  // 表開著時，頁面的 `/` 搜尋與 Esc 清搜尋不要一起動。輸入法選字中的 Esc 不算。
  box.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key !== 'Escape' || e.isComposing) return;
    e.preventDefault();
    hide();
  });
  // 不經過上面那幾條的關法（例如手機的返回）。
  box.addEventListener('close', () => { if (open?.box === box) gone(); });
  open = { box, parts, seen: oldResult(resultFor(SCOPE), told), keys: {}, last: null };
  $('new-work').append(box);
  paint();
}

// 內容一樣就不重建：重建會把打開的下拉選單關掉、弄丟焦點。
function once(name, value, make) {
  const key = JSON.stringify(value);
  if (open.keys[name] === key) return;
  open.keys[name] = key;
  make();
}

function paint() {
  const { parts } = open;
  const { view, choices, leads, env } = now;
  const types = typesOf(choices);
  once('types', types, () => fill(parts.types, types.map(([key, name]) => h('label', { class: 'nw-type' },
    h('input', { type: 'radio', name: 'nw-type', value: key, checked: key === form.type, on: { change: () => change('type', key) } }), h('span', {}, name)))));
  const projects = projectsOf(choices, form.type, form.under);
  once('projects', projects, () => {
    const label = (p) => `${p.stream ? `${p.name}（${p.stream}）` : p.name}${p.why ? '（無法選擇）' : ''}`;
    fill(parts.project, h('option', { value: '' }, '請選擇'), projects.map((p) => h('option', { value: keyOf(p), disabled: !!p.why }, label(p))));
    fill(parts.whys, projects.filter((p) => p.why).map((p) => h('li', {}, p.why)));
  });
  parts.project.value = projectNow(form, choices);
  // 選好的指揮線後來結束了：留著寫明，不默默變成沒選。
  const gone = form.parent !== null && !leads.some((l) => l.id === form.parent) ? [{ id: form.parent, name: `${jobCode(view.snapshot?.jobs?.find((j) => j.id === form.parent) ?? { id: form.parent })}（已結束，請重新選擇）` }] : [];
  once('leads', [...leads.map((l) => [l.id, l.name]), gone], () => fill(parts.parent, h('option', { value: '' }, '不指定指揮線'), [...leads, ...gone].map((l) => h('option', { value: l.id }, l.name))));
  parts.parent.value = form.parent ?? '';
  for (const key of FIELDS) {
    fill(parts[`${key}Bad`], bad[key] ?? null);
    parts[key].setAttribute('aria-invalid', String(!!bad[key]));
  }
  noteLine(view);
  foot(view, env);
}

// 表頭下面那行：從哪一條記下的事開的、〔取消關聯〕；或表裡有別的字時問換不換；或連的那條已經不在清單上。
function noteLine(view) {
  const notes = Array.isArray(view.snapshot?.notes) ? view.snapshot.notes : null;
  const busy = ['start', 'hold'].some((key) => isPending({ code: 'B92', scope: SCOPE, key }));
  // 表開著時那條被別處處理掉（AI 劃掉、另一個分頁開成別件）：不自己拿掉連結，不然接著送出就多開一件；
  // 照樣連著讓後端決定（別件就整筆退回，剛才那一送其實開好了就回原本那件），這行寫明，要當一般工作送出由你按〔取消關聯〕。送出中不算：這一送本來就會讓它離開清單。
  const missing = Boolean(form.note && notes && !busy && !notes.some((n) => n?.id === form.note.id));
  if (asking && notes && !notes.some((n) => n?.id === asking.id)) asking = null;
  const unlink = () => act('取消關聯', 'unlink', () => { form = { ...form, note: null }; paint(); });
  const act = (label, key, onClick) => h('button', { class: 'btn sm line', type: 'button', 'data-k': `new:note:${key}`, on: { click: onClick } }, label);
  const say = (text, ...acts) => [h('p', {}, text), acts.length ? h('div', { class: 'nw-note-acts' }, acts) : null];
  const line = asking ? say(`表單中有尚未送出的內容。是否取代為「${short(noteForm(form, asking).note.line)}」？`,
    act('取代', 'swap', () => { form = noteForm(form, asking); asking = null; bad = {}; open.keys = {}; refill(); paint(); }),
    act('保留原內容', 'keep', () => { asking = null; paint(); }))
    : missing ? say(`關聯的「${short(form.note.line)}」已不在清單上（已移除、已建立為其他工作，或先前送出時實際上已建立），送出可能遭退回；如要以一般工作送出，請按〔取消關聯〕`, unlink())
      : form.note ? say(`此表單由記下的事項建立：「${short(form.note.line)}」，送出後該項目將從清單移除`, unlink()) : null;
  once('note', [asking?.id ?? null, form.note?.id ?? null, missing], () => fill(open.parts.note, line));
  open.parts.note.hidden = !line;
}

// 換成別條記下的事之後，把打好的字放回輸入格（平常表開著不重建，字由使用者自己打）。
function refill() {
  open.parts.title.value = form.title;
  open.parts.purpose.value = form.purpose;
}

const short = (v) => {
  const s = [...String(v).replace(/\s+/g, ' ').trim()];
  return s.length > 24 ? `${s.slice(0, 24).join('')}…` : s.join('');
};

function foot(view, env) {
  const { parts, box } = open;
  const focused = document.activeElement?.dataset?.k;
  if (focused?.startsWith('new:')) open.last = focused;
  const rs = rowState(SCOPE);
  const ctx = { up: view.transport === 'up', snapshot: view.snapshot };
  // 只寫這次打開之後的結果：上一件的「完成」不留到下一張。
  const r = resultFor(SCOPE);
  const said = r && r !== open.seen ? rs.res : null;
  if (said) told = r;
  const read = (start) => () => {
    const got = readForm(form, now.choices);
    bad = got.bad ?? {};
    if (got.input) return { ...got.input, start };
    paint();
    parts[FIELDS.find((k) => bad[k])].focus();
    return null;
  };
  const send = (key, label, start, pri) => {
    const el = button(ctx, rs, null, 'B92', label, {
      list: { B92: { can: true } }, scope: SCOPE, key, input: read(start), attrs: { 'data-k': `new:${key}` },
      onOk: (reply) => {
        form = { ...emptyForm(), type: form.type };
        gone();
        if (Number.isFinite(reply.job?.id)) env.on.open(reply.job.id);
      },
    });
    el.className = `go${pri ? ' pri' : ''}`;
    return el;
  };
  const both = [send('start', '新增並開始', true, true), send('hold', '加入等待中', false, false)];
  // 一顆送出中，另一顆也不能按：兩顆會各開一件。
  const busy = ['start', 'hold'].some((key) => isPending({ code: 'B92', scope: SCOPE, key }));
  if (busy) for (const el of both) el.disabled = true;
  parts.all.disabled = busy;
  const locked = Object.values(GLOBAL_WHY).find((why) => both[0].title === why);
  fill(parts.foot,
    said?.textContent ? h('p', { class: 'nw-said' }, said) : null,
    locked ? h('p', { class: 'nw-said' }, locked, locked === GLOBAL_WHY.unpaired && env.on.pair ? h('button', { class: 'go', type: 'button', on: { click: () => { hide(); env.on.pair(); } } }, '輸入配對碼') : null) : whyLine(rs),
    h('div', { class: 'nw-acts' }, both));
  // 送出中按鈕停用會丟掉焦點：沒成功時放回剛按的那顆。
  const lost = !document.activeElement || document.activeElement === document.body || document.activeElement === box;
  if (lost && open.last && !busy) both.find((el) => el.dataset.k === open.last)?.focus();
}

// ---- 開指揮線 ----

// 放進右側說明的一格：指揮線的名字加一顆按鈕。ctx、rs 同 rows.js 的 button；這件不能放進新的指揮線時回 null。
export function wrapForm(job, ctx, rs) {
  const key = `wrap:${job.id}`;
  const read = () => {
    const title = draft(key).trim();
    const why = title ? tooLong(title, TITLE_MAX) : '請輸入指揮線名稱';
    if (why) tell(rs, why, key);
    return why ? null : { title };
  };
  const send = button(ctx, rs, job, 'B91', '開指揮線', { cls: '', input: read, draftKeys: [key], okText: (_r, i) => `完成：已建立指揮線「${i.title}」，並將此工作加入其中` });
  if (!send) return null;
  const id = `wrap-${job.id}`;
  const name = h('input', {
    class: 'nw-in', id, type: 'text', autocomplete: 'off', value: draft(key), 'data-draft': key, disabled: send.disabled,
    on: { input: (e) => setDraft(key, e.target.value), keydown: (e) => { if (isEnter(e) && !e.repeat) { e.preventDefault(); send.click(); } } },
  });
  return h('div', { class: 'nw-wrap' }, h('label', { for: id }, '指揮線名稱'), h('div', { class: 'nw-row' }, name, send),
    h('p', {}, '建立指揮線並將此工作加入其中，工作會繼續執行。日後子工作有變化或停滯過久時，AI 會檢查一次，每次數分鐘。'));
}
