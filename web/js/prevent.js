// 「避免再犯」那一頁（prevent.html）的進入點：拿資料、記住畫面現在的樣子、畫、接事件。資料怎麼算在 prevent-data.js，
// 按鈕怎麼送在 act.js（跟新面板同一套：沒配對、連不上時按不動，結果字寫在按鈕旁邊）。
// 打到一半的字存在 act.js 的草稿裡，重畫、切到別筆再回來都還在；重畫後把焦點與游標還給原本那一格。
import { draft, isPending, press, resultFor, setDraft, setupAct } from './act.js';
import { fill, h, icon } from './dom.js';
import { later, setupHold } from './hold.js';
import { badgeOf, decidedOf, groupsOf, lastOf, MAKE, monthDay, needsProject, owedOf, pageOf, placesOf, ruleTrouble, sentence, TABS, waitedDays } from './prevent-data.js';
import { pressable } from './rules.js';
import { act, file, load, merged, nowMs, pair, panel, scenarioOf, viewNow, watch, webVersionChanged } from './source.js';
import { GLOBAL_WHY, LOCKED_TEXT, sysLines } from './text.js';
import { bindPair, openPair, renderPairOnly } from './topbar.js';
import { openZoom } from './views.js';
import { toClipboard } from './wrap.js';

const TZ = 'Asia/Taipei';
const TICK_MS = 60_000;
const TOP_UP_MS = 120_000;
const $ = (id) => document.getElementById(id);
const search = $('search');
const view = { transport: 'down', now: 0, snapshot: null, error: null, versionChanged: false };
const fake = new URLSearchParams(location.search).get('f') === null ? null : scenarioOf(location.search);
const phone = matchMedia('(max-width:720px)');

// 這一頁的內容，與讀不到時的原因。
let page = null;
let missed = null;
const pick = { tab: 'open', project: null, query: '' };
// openId：選著哪一筆；null 是還沒選（選第一筆），false 是手機上自己收起來了。how：展開哪一種決定（check、rule、no）。
let openId = null;
let how = null;
const at = { rule: 'project' }; // 規則寫到哪
const project = new Map(); // 哪一筆選了做在哪個專案
let said = null; // 剛決定完的那一句
let copied = null;

function here(job = null) {
  const q = new URLSearchParams();
  if (job !== null) q.set('job', job);
  if (fake) q.set('f', fake);
  return `./${q.size ? `?${q}` : ''}`;
}
const jobLink = (job) => h('a', { href: here(job.id), 'data-k': `job:${job.id}` }, job.code);

// ---- 按鈕 ----

function button(code, label, o) {
  const me = { code, action: o.action, job: null, check: o.check, input: o.input ?? null, scope: o.scope, key: o.key ?? null, draftKeys: o.draftKeys, onOk: o.onOk };
  const can = pressable({ up: view.transport === 'up', snapshot: view.snapshot, button: { can: true } });
  const off = !can.can || isPending(me) || o.off === true;
  // 要送的字按下去那一刻才拿：輸入法組字到一半就按，字是這時才定下來的，畫面還沒重畫。
  const send = () => press(typeof o.input === 'function' ? { ...me, input: o.input() } : me);
  return h('button', { class: `go${o.pri ? ' pri' : ''}`, type: 'button', 'data-button': code, 'data-k': `${code}:${o.scope}:${o.key ?? ''}`, title: can.can ? null : GLOBAL_WHY[can.why], disabled: off, on: { click: send } }, label);
}
function result(scope) {
  const r = resultFor(scope);
  return r?.text ? h('p', { class: `res ${r.phase}`, role: 'status' }, r.text) : null;
}
const plain = (k, label, fn, cls = '') => h('button', { class: `go${cls}`, type: 'button', 'data-k': k, on: { click: fn } }, label);

function decided(i, text) {
  return () => {
    said = { id: i.id, text };
    how = null;
    openId = null;
  };
}

// 選做在哪個專案；只在一個專案發生過的不用選。
function projectPick(i, label) {
  if (!needsProject(i)) return null;
  const now = project.get(i.id) ?? '';
  const id = `at-${i.id}`;
  return h('div', { class: 'fld-row' }, h('label', { for: id }, label),
    h('select', { class: 'sel', id, 'data-k': id, on: { change: (e) => { project.set(i.id, e.target.value); draw(); } } },
      h('option', { value: '', selected: !now }, '選一個'), (page.projects ?? []).map((p) => h('option', { value: p, selected: p === now }, p))));
}
const projectOf = (i) => (needsProject(i) ? project.get(i.id) || null : i.projects[0]);

// 正在用輸入法組字的那一格（注音打到一半）。這時換掉它，組到一半的字會變成好幾份留在格子裡，所以 draw 先不畫，組完再補。
let composing = null;
function box(key, rows, max = null) {
  const keep = (e) => setDraft(key, e.target.value);
  return h('textarea', { rows, id: key, 'data-draft': key, 'aria-describedby': `${key}-why`, maxlength: max, on: {
    compositionstart: (e) => { composing = e.target; },
    input: (e) => { keep(e); draw(); },
    compositionend: (e) => { composing = null; keep(e); repaint(); },
  } });
}
// 打字格的值要另外放：textarea 沒有 value 屬性。
function typed(key, rows, start = '') {
  const el = box(key, rows);
  if (!started.has(key)) {
    started.add(key);
    if (start) setDraft(key, start);
  }
  el.value = draft(key);
  return el;
}
const started = new Set();

function choose(i) {
  const scope = `prevent:${i.id}`;
  const check = { item: i.id, rev: i.rev };
  const cancel = plain('cancel', '取消', () => { how = null; draw(); });
  const where = projectOf(i);
  if (how === 'check') {
    return h('div', { class: 'ask' },
      h('p', {}, `會直接開一件工作：「做成檢查：${i.title}」${where ? `，專案 ${where}` : ''}。做完並證明擋得住，這一筆才結案。`),
      projectPick(i, '做在哪個專案'),
      h('div', { class: 'acts' }, button('B101', '確定，開這件工作', { pri: true, scope, key: 'check', action: 'prevent_check', check, off: !where, input: { project: where }, onOk: decided(i, '開了工作，在「已決定」寫「還在做」。') }), cancel));
  }
  if (how === 'rule') {
    const key = `rule:${i.id}`;
    const text = typed(key, 3, i.proposal);
    const bad = ruleTrouble(draft(key), page.rule_max);
    const one = (value, label) => h('label', { class: 'radio' }, h('input', { type: 'radio', name: 'rule-at', value, checked: at.rule === value, 'data-k': `at:${value}`, on: { change: () => { at.rule = value; draw(); } } }), h('span', {}, label));
    const needs = at.rule === 'project' && !where;
    return h('div', { class: 'ask' },
      h('label', { class: 'ask-h', for: key }, '要寫的那一句（可以改）'), text,
      h('p', { class: 'bad', id: `${key}-why`, 'aria-live': 'polite' }, bad),
      h('p', { class: 'ask-h' }, '寫到哪裡'),
      h('div', { role: 'radiogroup', 'aria-label': '寫到哪裡' },
        one('project', needsProject(i) ? '只有一個專案用得到：寫進那個專案的規則' : `只有 ${i.projects[0]} 用得到：寫進 ${i.projects[0]} 專案的規則`),
        one('all', '每個專案都用得到：寫進每次派 AI 都附上的那份')),
      at.rule === 'project' ? projectPick(i, '哪個專案') : null,
      h('div', { class: 'acts' }, button('B101', '寫進去', { key: 'rule', action: 'prevent_rule',
        pri: true, scope, check, off: !!bad || needs, draftKeys: [key],
        input: () => ({ text: draft(key), at: at.rule, project: at.rule === 'project' ? where : null }),
        onOk: () => { started.delete(key); decided(i, at.rule === 'all' ? '寫好了，之後派的每一個 AI 都會收到。' : '開了一件小修把那一句加進去，合進去之後才算寫好。')(); },
      }), cancel));
  }
  if (how === 'no') {
    const key = `no:${i.id}`;
    const text = typed(key, 3);
    return h('div', { class: 'ask' },
      h('label', { class: 'ask-h', for: key }, '為什麼不要（一定要寫，之後查得到）'), text,
      h('div', { class: 'acts' }, button('B101', '不要，留下理由', { pri: true, scope, key: 'no', action: 'prevent_no', check, off: !/[\p{L}\p{N}]/u.test(draft(key)), draftKeys: [key], input: () => ({ why: draft(key) }), onOk: decided(i, '理由留在「已決定」，之後查得到。') }), cancel));
  }
  return null;
}

// ---- 一筆的內容 ----

// 當證據的檔：圖放大，文字在這一頁打開。
async function openFile(f, say, from) {
  if (/\.(png|jpe?g|gif|webp)$/i.test(f.name)) {
    openZoom([{ name: say, url: `api/file?job=${f.job}&name=${encodeURIComponent(f.name)}&raw=1` }], 0, '證據', from);
    return;
  }
  const got = await file(f.job, f.name).catch(() => null);
  const text = got?.ok === true && typeof got.text === 'string' ? got.text : `打不開這個檔：${got?.raw ?? '連不上'}`;
  const close = h('button', { class: 'go', type: 'button', on: { click: () => win.close() } }, '關閉');
  const win = h('dialog', { class: 'reader', 'aria-label': say }, h('header', {}, h('b', {}, say), close), h('pre', { tabindex: 0 }, text), got?.cut ? h('p', {}, '檔太長，只放前面這一段。') : null);
  win.addEventListener('close', () => { win.remove(); if (from?.isConnected) from.focus(); });
  win.addEventListener('click', (e) => { if (e.target === win) win.close(); });
  document.body.append(win);
  win.showModal();
}

function evidence(list, key) {
  const one = (e, n) => {
    if (e.url) return h('a', { href: e.url }, e.say);
    if (Number.isFinite(e.job)) return h('a', { href: here(e.job), 'data-k': `ev:${key}:${n}` }, e.say);
    if (e.file) return h('button', { class: 'link', type: 'button', 'data-k': `ev:${key}:${n}`, on: { click: (ev) => openFile(e.file, e.say, ev.currentTarget) } }, e.say);
    return h('span', {}, e.gone ? `${e.say}（檔不在了）` : e.say);
  };
  const all = Array.isArray(list) ? list : [];
  return all.length ? [' 證據：', all.map((e, n) => [n ? '、' : null, one(e, n)])] : null;
}

const makeTag = (i) => h('span', { class: `mk mk-${i.make}` }, `建議：${MAKE[i.make]}`);
const seenIn = (s) => (s.job ? jobLink(s.job) : h('span', {}, s.from ? `舊看板 ${s.from}` : '直接送進來的'));

function detail(i) {
  const scope = `prevent:${i.id}`;
  const part = (title, ...body) => h('section', {}, h('h3', {}, title), h('p', {}, ...body));
  const choice = (key, label) => h('button', { class: `go${how === key ? ' on' : how === null && key === 'check' ? ' pri' : ''}`, type: 'button', 'aria-expanded': String(how === key), 'data-k': `how:${key}`, on: { click: () => { how = how === key ? null : key; draw(); } } }, label);
  const rows = i.seen.map((s) => h('li', { 'data-seen': s.id },
    h('span', { class: 'when' }, monthDay(s.at, TZ)), h('span', { class: 'who' }, seenIn(s)),
    h('details', {}, h('summary', { 'data-k': `seen:${s.id}` }, s.title), h('p', {}, s.happened, evidence(s.evidence, s.id)))));
  return h('article', { class: 'detail', 'data-item': i.id, 'aria-label': i.title },
    h('div', { class: 'body' },
      phone.matches ? null : h('header', {}, h('h2', {}, i.title), h('p', { class: 'meta' }, makeTag(i), h('span', {}, `第 ${i.times} 次`), h('span', {}, placesOf(i).join('、')), h('span', {}, waitedDays(i.waiting_since, view.now)))),
      i.note ? h('p', { class: 'note' }, i.note) : null,
      part('這次發生了什麼', i.happened, evidence(i.evidence, `i${i.id}`)),
      part('以後哪裡會再犯', i.again),
      part(`建議：${MAKE[i.make]}`, i.proposal),
      h('section', {}, h('h3', {}, `每一次在哪裡發生（${i.times} 次）`), h('ul', { class: 'seen' }, rows))),
    h('footer', {}, h('div', { class: 'three' }, choice('check', '做成檢查'), choice('rule', '寫成規則'), choice('no', '不要')), choose(i), result(scope)));
}

const times = (i) => h('span', { class: `times${i.times > 2 ? ' many' : ''}` }, h('b', {}, i.times), '次');

function openList(p, now) {
  if (!p.items.length) return h('div', { class: 'nothing' }, h('h2', {}, p.all ? '沒有對得上的' : '現在沒有等你決定的'), h('p', {}, p.all ? '換個字，或清掉搜尋與專案篩選。' : '下一件工作結束時，有值得防的事會出現在這裡。決定過的在「已決定」。'));
  const row = (i) => {
    const on = now?.id === i.id;
    return h('li', { class: on ? 'on' : null },
      h('button', { type: 'button', class: 'pick', 'aria-pressed': String(on), 'data-item': i.id, 'data-k': `item:${i.id}`, on: { click: () => { openId = on && phone.matches ? false : i.id; how = null; draw(); } } },
        times(i), h('span', { class: 'txt' }, h('span', { class: 'ttl' }, i.title), h('span', { class: 'meta' }, makeTag(i), h('span', {}, placesOf(i).join('、')), h('span', {}, lastOf(i, TZ))))),
      on && phone.matches ? detail(i) : null);
  };
  return [h('div', { class: 'left' }, h('section', { class: 'panel list' }, h('h2', {}, '次數多的排前面'), h('ul', {}, p.items.map(row))), owedBox(p.owed)),
    now && !phone.matches ? h('div', { class: 'panel right' }, detail(now)) : null];
}

function owedBox(owed) {
  if (!owed.length) return null;
  return h('section', { class: 'panel owed' }, h('h2', {}, `沒補答到 ${owed.length}`), h('ul', {}, owed.map((o) => {
    const [title, rest] = owedOf(o);
    const scope = `owed:${o.job.id}`;
    return h('li', { 'data-owed': o.job.id }, h('p', {}, h('b', {}, title), rest),
      h('div', { class: 'acts' }, button('B102', '再補答一次', { scope, key: 'again', action: 'prevent_again', check: { owed: o.job.id } }), button('B102', '不用補', { scope, key: 'waive', action: 'prevent_waive', check: { owed: o.job.id } })), result(scope));
  })));
}

function decidedList(p) {
  if (!p.items.length) return h('div', { class: 'nothing' }, h('h2', {}, p.all ? '沒有對得上的' : '還沒有決定過的'), h('p', {}, p.all ? '換個字，或清掉搜尋與專案篩選。' : '你決定過的會分三段放在這裡，理由與證明都查得到。'));
  const row = (i) => {
    const [before, job, after] = decidedOf(i, TZ);
    const [word, tone] = badgeOf(i);
    const scope = `prevent:${i.id}`;
    const d = i.decided ?? {};
    return h('li', { 'data-item': i.id }, times(i),
      h('div', { class: 'txt' }, h('span', { class: 'ttl' }, i.title), h('p', {}, before, job ? jobLink(job) : null, after),
        d.by_ai ? h('p', { class: 'by' }, h('span', { class: 'mk' }, 'AI 代你記的'), d.said ? ` 你說：「${d.said}」` : null) : null,
        i.state === 'job' ? h('p', {}, '放棄那件工作就會回來。') : null,
        i.back ? h('div', { class: 'acts' }, button('B101', '拿回來', { scope, key: 'back', action: 'prevent_back', check: { item: i.id, rev: i.rev }, onOk: () => { said = { id: i.id, text: '拿回來了，在「等你決定」。' }; } })) : null, result(scope)),
      h('span', { class: `badge b-${tone}` }, word));
  };
  return h('div', { class: 'groups' }, groupsOf(p.items).map((g) => h('section', { class: 'panel', 'data-group': g.key }, h('h2', {}, `${g.name} ${g.items.length}`), h('ul', {}, g.items.map(row)))));
}

// ---- 上面那幾排 ----

async function copy(n) {
  const text = sentence(n, view.snapshot?.discuss);
  copied = { text, ok: await toClipboard(text) };
  draw();
}

function top(p) {
  const n = p?.count.open ?? view.snapshot?.prevent?.open ?? 0;
  fill($('count'), n || null);
  $('count').hidden = !n;
  const seg = (name, label, count) => h('button', { class: `seg${(p?.project ?? null) === name ? ' on' : ''}`, type: 'button', 'aria-pressed': String((p?.project ?? null) === name), 'data-k': `project:${name}`, on: { click: () => { pick.project = name; draw(); } } }, label, h('span', { class: 'n' }, count));
  fill($('scope'), p ? [seg(null, '全部', p.all), p.projects.map((x) => seg(x.name, x.name, x.n))] : null);
}

function lines() {
  const out = [];
  if (view.snapshot && view.transport !== 'up') for (const l of sysLines(view, TZ).slice(0, 1)) out.push(h('p', { class: 'warn', role: 'status' }, h('b', {}, l.bold), l.text));
  if (view.snapshot && view.snapshot.buttons_open !== true) out.push(h('p', { class: 'warn' }, h('b', {}, '網頁按鈕沒開。'), view.snapshot.buttons_off_raw ?? LOCKED_TEXT));
  if (view.versionChanged) out.push(h('p', { class: 'warn' }, '網頁換新版了。', plain('fresh', '重新整理', () => location.reload())));
  return out;
}

function bodyOf() {
  if (!page) {
    const why = missed ?? sysLines(view, TZ)[0]?.text ?? '連不上。';
    return h('div', { class: 'nothing' }, h('h2', {}, '拿不到資料'), h('p', {}, why), plain('reload', '重新整理', () => location.reload()));
  }
  const p = pageOf(page, pick);
  if (openId && !p.items.some((i) => i.id === openId)) { openId = null; how = null; }
  const now = openId === false ? null : p.items.find((i) => i.id === openId) ?? p.items[0] ?? null;
  const tabs = h('div', { class: 'tabs2', role: 'group', 'aria-label': '等你決定或已決定' }, TABS.map(([key, name]) => h('button', { class: `ptab${pick.tab === key ? ' on' : ''}`, type: 'button', 'aria-pressed': String(pick.tab === key), 'data-k': `tab:${key}`, on: { click: () => { pick.tab = key; how = null; said = null; draw(); } } }, h('span', { class: 'ptab-n' }, name), h('span', { class: 'ptab-m' }, p.count[key]))));
  const talk = pick.tab === 'open' && p.count.open ? h('button', { class: 'go pri', type: 'button', id: 'talk', 'data-k': 'talk', on: { click: () => copy(p.count.open) } }, `帶我討論這 ${p.count.open} 筆`) : null;
  return [
    h('div', { class: 'intro' }, h('p', {}, '每件工作結束前交來的「以後怎麼防」。你決定了才會離開這裡，不會自己過期。'), talk),
    copied ? h('p', { class: `copied${copied.ok ? '' : ' bad'}`, role: 'status' }, copied.ok ? '已複製，貼到新對話' : ['瀏覽器不讓複製，自己選起來：', h('code', {}, copied.text)]) : null,
    tabs,
    said ? h('p', { class: 'said', role: 'status' }, said.text) : null,
    h('div', { class: `area ${pick.tab}` }, pick.tab === 'open' ? openList(p, now) : decidedList(p), pick.tab === 'open' && !p.items.length ? owedBox(p.owed) : null),
  ];
}

// ---- 重畫 ----

const find = (attr, v) => [...document.querySelectorAll(`[data-${attr}]`)].find((e) => e.dataset[attr] === v);
function remember() {
  const el = document.activeElement;
  const { draft: d, k } = el?.dataset ?? {};
  const span = d ? [el.selectionStart, el.selectionEnd] : null;
  return () => {
    const now = d ? find('draft', d) : k ? find('k', k) : null;
    if (!now || now === document.activeElement) return;
    now.focus({ preventScroll: true });
    if (span) now.setSelectionRange(...span);
  };
}
// 展開著的那幾次發生，重畫後照樣展開。
const opened = () => new Set([...document.querySelectorAll('[data-seen] details[open]')].map((e) => e.closest('[data-seen]').dataset.seen));

let last = '';
function draw({ auto = false } = {}) {
  if (composing?.isConnected) return;
  view.now = viewNow();
  // 自己重抓回來的內容跟上次一樣就不動畫面：正在選字、捲到一半不會被打斷。
  const looks = JSON.stringify([page, missed, view.transport, view.snapshot?.paired, view.snapshot?.buttons_open, view.versionChanged, Math.floor(view.now / 86_400_000)]);
  if (auto && looks === last) return;
  last = looks;
  const back = remember();
  const open = opened();
  const y = scrollY;
  top(page ? pageOf(page, pick) : null);
  if (view.snapshot) renderPairOnly(view);
  fill($('main'), lines(), bodyOf());
  for (const li of document.querySelectorAll('[data-seen]')) if (open.has(li.dataset.seen)) li.querySelector('details').open = true;
  scrollTo(0, y);
  back();
}
function redraw() {
  if (!later('prevent', redraw)) draw({ auto: true });
}
function repaint() {
  if (!later('prevent', repaint)) draw();
}

// 同一時間只抓一次：抓到一半又有人要，抓完再抓一次。抓不到時留著手上那份。
let running = null;
let again = false;
function reload() {
  again = true;
  running ??= (async () => {
    try {
      while (again) {
        again = false;
        const v = await load(location.search).catch(() => ({ transport: 'down', snapshot: null, error: { kind: 'unreachable' } }));
        Object.assign(view, merged(view, v), v.snapshot ? { versionChanged: webVersionChanged(v.snapshot) } : {});
        const got = await panel({ prevent: 1 }).catch(() => null);
        if (got?.ok === true && got.prevent) { page = got.prevent; missed = null; } else if (got) missed = got.raw ?? null;
      }
    } finally {
      running = null;
    }
  })();
  return running;
}
async function catchUp() {
  await reload();
  redraw();
}

setupHold(document, window);
setupAct({ send: act, redraw: repaint, reload, now: nowMs, getView: () => view, openPair });
bindPair({ pair, refresh: async () => { await reload(); repaint(); } });
$('board').setAttribute('href', here());
search.addEventListener('input', () => { pick.query = search.value; draw(); });
phone.addEventListener('change', () => draw());
addEventListener('keydown', (e) => {
  if (e.key === '/' && !e.target.closest('input, textarea, select')) {
    e.preventDefault();
    search.focus();
  }
  if (e.key !== 'Escape' || e.isComposing || document.querySelector('dialog[open]')) return;
  if (how !== null) { how = null; draw(); } else if (search.value) { search.value = ''; pick.query = ''; draw(); }
});

try {
  await catchUp();
} catch (e) {
  fill($('main'), h('div', { class: 'nothing' }, h('h2', {}, '畫面出錯'), h('p', {}, String(e?.message ?? e))));
}
watch(catchUp);
setInterval(redraw, TICK_MS);
setInterval(catchUp, TOP_UP_MS);
document.body.dataset.ready = 'yes';
