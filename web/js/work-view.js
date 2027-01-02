// 新面板的畫法：頂部、三種排法、右側說明、已結束清單。資料怎麼算在 work-data.js，狀態與事件在 work.js。
// 每個會重畫的按鈕帶 data-k：重畫後靠它把鍵盤焦點還回去。
import { fill, h, icon } from './dom.js';
import { toClipboard } from './wrap.js';
import { autoArea, choices, priorityButton, renderAct, reopenRow } from './work-act.js';
import { COLUMN_NAME as COLUMN, COLUMNS, effort, haltText, kidsLine, leadsShown, subsOf, subsShown, visible } from './work-data.js';

const $ = (id) => document.getElementById(id);
const TYPE = { feature: ['功能開發', 'feat'], fix: ['修正錯誤', 'fix'], topic: ['討論與選型', 'disc'], measure: ['量測', 'meas'], document: ['文件', 'docu'] };
const ENDED_SHOWN = 30;
const sep = () => h('i', { class: 'sep' }, '·');
const typeOf = (t) => (Object.hasOwn(TYPE, t ?? '') ? TYPE[t] : null);
const spin = () => icon('w-spin', 'spin');
const tone = (column) => `s${COLUMNS.indexOf(column) + 1}`;

function tag(type) {
  const t = typeOf(type);
  return t && h('span', { class: `tag t-${t[1]}` }, icon(`w-${t[1]}`, ''), t[0]);
}
const age = (a) => a && h('span', { class: `age d${a.level}` }, icon('w-clock', ''), a.text);

// 按過〔做到好〕的標示；沒按過的不畫。停下來的換圖示、多寫一句，才不會以為它還會自己往下走。
const THROUGH = { on: ['w-through', '做到好'], stopped: ['w-pause', '做到好，停下來了'] };
function through(c) {
  const t = THROUGH[c.through];
  return t && h('span', { class: `through ${c.through}` }, icon(t[0], ''), t[1]);
}

// 狀態那句：新的、看過還沒回、執行中、停了幾天、等待中各一種樣子；卡片、清單、說明共用（c 要帶 turn）。
function state(c) {
  if (c.kind === 'need' && c.turn === 'seen') return h('span', { class: 'seen' }, '看過還沒回', sep(), c.val, sep(), effort(c.ask));
  if (c.kind === 'need') return h('span', { class: 'need' }, c.say, sep(), c.val);
  const halt = Number.isFinite(c.halt);
  if (c.kind === 'run' && halt && !c.off) return h('span', { class: 'halt' }, icon('w-pause', ''), haltText(c));
  // 轉圈那種接在後面的：AI 多久前有動靜（moved），另一個 AI 在查停下原因的寫最晚幾點有結果（val）。
  const after = c.spin ? c.moved ?? c.val : null;
  if (c.kind === 'run') return h('span', { class: `runl${c.spin ? '' : ' off'}` }, c.spin ? spin() : null, c.say, halt ? h('span', { class: 'moved' }, haltText(c)) : after ? h('span', { class: 'moved' }, after) : null);
  return h('span', { class: 'why' }, icon(c.kind === 'done' ? 'w-check' : `w-${c.icon}`, ''), c.say, c.val ? h('span', { class: 'v' }, c.val) : null);
}

function shell(c, base, env, ...children) {
  const cls = [base, c.kind === 'need' ? `is-${c.turn}` : `is-${c.kind}`, env.openId === c.id ? 'pin' : ''].filter(Boolean).join(' ');
  return h('button', { class: cls, type: 'button', 'data-id': c.id, 'data-k': `job:${c.id}`, on: { click: () => env.on.open(c.id) } }, ...children);
}
// 新的在名稱前加〔新〕。
const newb = (c) => (c.turn === 'new' ? h('span', { class: 'newb' }, '新') : null);
// 標了優先的編號包進白底黑字的框、前面加「優先」（格式說明「`card`」的 `priority`），卡片、清單那列、詳細面板共用。
// 編號本身照舊是 .id（找卡片編號的都認它），框是外面那層。
const code = (c) => {
  const id = h('span', { class: 'id' }, c.code);
  return c.priority ? h('span', { class: 'urgent' }, icon('w-up', ''), h('span', { class: 'uw' }, '優先'), id) : id;
};
const head = (c) => h('span', { class: 'c1' }, h('span', { class: 'ttl' }, newb(c), c.name), code(c));
// 截止日框（剩 3 天以內紅底）與「後面 N 件在等它」；卡片、清單那列共用，小卡只放截止日。
const due = (c) => c.due && h('span', { class: `dline${c.due.soon ? ' soon' : ''}` }, icon('w-cal', ''), c.due.text);
const behind = (c) => (c.behind ? h('span', { class: 'behind' }, icon('w-link', ''), `後面 ${c.behind} 件在等它`) : null);
function card(c, env) {
  const end = c.through || c.step;
  const foot = c.due || c.behind || c.age || typeOf(c.type) || end;
  return shell(c, 'card', env, head(c), h('span', { class: 'c2' }, state(c)),
    foot ? h('span', { class: 'c3' }, due(c), behind(c), age(c.age), tag(c.type), end ? h('span', { class: 'fin' }, through(c), c.step ? h('span', { class: 'step' }, c.step) : null) : null) : null);
}
function mini(c, env) {
  const t = typeOf(c.type);
  return shell(c, 'mini', env, head(c), h('span', { class: 'm2' }, state(c), c.due || c.through || t ? h('span', { class: 'fin' }, due(c), through(c), t ? h('span', { class: `tdot t-${t[1]}`, title: t[0] }, icon(`w-${t[1]}`, '')) : null) : null));
}
function row(c, env) {
  const at = COLUMNS.indexOf(c.column);
  const chain = COLUMNS.map((name, i) => h('span', { class: `stg s${i + 1} ${i < at ? 'past' : i === at ? 'now' : 'next'}` },
    h('span', { class: 'pill' }, h('i', { class: 'dot' }), COLUMN[name], i === at && c.step ? [sep(), c.step] : null), i < 3 ? h('i', { class: 'arr' }) : null));
  return shell(c, 'lrow', env, code(c), h('span', { class: 'nmc' }, h('span', { class: 'ttl' }, newb(c), c.name), tag(c.type), through(c)),
    h('span', { class: 'chain' }, chain), h('span', { class: 'stc' }, state(c), due(c), behind(c), c.age ? h('span', { class: `waited d${c.age.level}` }, c.age.text) : null));
}

// 等待中、暫停：平常收合，收著時不畫裡面的卡（以後再做的可能有上百件）。搜尋到的從搜尋清單打開，不在這裡自動打開。
function folds(where, cards, env, draw) {
  return [['wait', '等待中'], ['paused', '暫停']].map(([kind, name]) => {
    const mine = cards.filter((c) => c.kind === kind);
    if (!mine.length) return null;
    const key = `${env.layout}:${where}:${kind}`;
    const open = env.folds.has(key);
    const soon = mine.filter((c) => c.due?.soon).length;
    return h('div', { class: `fold f-${kind}` },
      h('button', { class: 'fold-h', type: 'button', 'aria-expanded': String(open), 'data-k': `fold:${key}`, on: { click: () => env.on.fold(key) } }, icon('w-right', ''), name, h('span', { class: 'n' }, mine.length),
        soon ? h('span', { class: 'soon-n' }, `・${soon} 件快到期`) : null),
      open ? h('div', { class: 'wlist' }, mine.map((c) => draw(c, env))) : null);
  });
}
const upper = (cards) => cards.filter((c) => c.kind === 'need' || c.kind === 'run');

function columnHead(name, i, cards, cls) {
  const need = cards.filter((c) => c.turn === 'new').length;
  const seen = cards.filter((c) => c.turn === 'seen').length;
  const wait = cards.length - upper(cards).length;
  const yours = [need ? [sep(), h('span', { class: 'hs' }, `需要你處理 ${need}`)] : null, seen ? [sep(), h('span', { class: 'hs2' }, `看過還沒回 ${seen}`)] : null];
  return h('header', { class: `${cls}${need ? ' has-need' : ''}` }, icon(`w-${name}`, 'ph'), h('span', { class: 'no' }, `0${i + 1}`), h('h2', { class: 'nm' }, COLUMN[name]),
    h('span', { class: 'cnt' }, h('b', {}, cards.length), need || seen ? yours : wait ? [sep(), h('span', {}, `等待中 ${wait}`)] : null));
}

// 指揮線那排：一條一格，點了打開它的說明（上一件、下一件與焦點還原跟卡片同一套）。一條都沒有時整排不畫。
// 篩著只看它底下的那一格加 on；「等底下的工作做完」是平常的樣子，不寫。
function leadsRow(model, env) {
  const shown = leadsShown(model, env.pick);
  if (!shown.length) return null;
  return h('div', { class: 'leadbar', role: 'group', 'aria-label': '指揮線' }, h('span', { class: 'rowname' }, '指揮線'), shown.map((l) => {
    const el = shell(l, 'lead', env, h('span', { class: 'ttl' }, newb(l), l.name), h('span', { class: 'id' }, l.code), h('span', { class: 'ld-k' }, kidsLine(l.kids)),
      l.st.say === '等底下的工作做完' ? null : h('span', { class: 'ld-s' }, state({ ...l.st, turn: l.turn })), age(l.age));
    if (env.pick.lead === l.id) el.classList.add('on');
    return el;
  }));
}

// 子專案那排：選了一個有登記子專案的專案時才有，一個一顆、照登記先後，沒有工作的也在。點了疊加、再點拿掉。
// 「已完成」手機上藏起來（work.css 720px 那段），只寫未結束。
const done = (s) => h('span', { class: 'sb-d' }, sep(), `已完成 ${s.done}`);
function subsRow(model, env) {
  const shown = subsShown(model, env.pick);
  if (!shown) return null;
  const picked = env.pick.subs ?? new Set();
  return h('div', { class: 'subbar', role: 'group', 'aria-label': '子專案' }, h('span', { class: 'rowname' }, '子專案'), shown.map((s) => {
    const on = picked.has(s.id);
    return h('button', { class: `sub${on ? ' on' : ''}`, type: 'button', 'aria-pressed': String(on), 'data-k': `sub:${s.id}`, on: { click: () => env.on.sub(s.id) } },
      h('span', { class: 'ttl' }, s.name), h('span', { class: 'sb-n' }, `未結束 ${s.open}`, done(s)));
  }));
}

// 分組清單的組：有子專案的專案照子專案分（沒分到的歸專案名那組，選了子專案時不畫），其他一個專案一組，照上面那排的順序。
function groupsOf(model, cards, env) {
  const picked = env.pick.subs ?? new Set();
  return model.projects.flatMap(({ name }) => {
    const mine = cards.filter((c) => c.project === name);
    const subs = subsOf(model, name);
    if (!subs?.length) return [{ key: name, title: name, cards: mine }];
    // 上面那排沒出（〔全部〕、只看要你處理、只看指揮線底下）時會跨專案，組名連專案一起寫，兩個專案都有「後台」才分得開。
    const all = !subsShown(model, env.pick);
    const parts = subs.filter((s) => !picked.size || picked.has(s.id)).map((s) => ({ key: s.id, title: all ? `${name}・${s.name}` : s.name, cards: mine.filter((c) => c.sub === s.id), sub: s }));
    if (!picked.size) parts.push({ key: name, title: name, cards: mine.filter((c) => !c.sub) });
    return parts;
  }).map((g) => ({ ...g, meta: [`未結束 ${g.cards.length}`, g.sub ? done(g.sub) : null] }));
}

export function renderBoard(model, env) {
  const cards = visible(model.cards, env.pick);
  const leads = [subsRow(model, env), leadsRow(model, env)];
  const none = { new: '現在沒有要你處理的工作。', seen: '沒有看過還沒回的工作。' };
  const empty = cards.length || (env.pick.turn && leads[1]) ? null : h('p', { class: 'empty' }, none[env.pick.turn] ?? '這裡沒有還沒結束的工作。');
  let body;
  if (env.layout === '2') {
    body = h('div', { class: 'L L2' }, leads, empty, groupsOf(model, cards, env).map((g) => (g.cards.length ? h('section', { class: 'grp', 'data-project': g.key },
      h('header', { class: 'g-h' }, icon('w-down', ''), h('h2', { class: 'g-n' }, g.title), h('span', { class: 'g-m' }, g.meta)),
      upper(g.cards).map((c) => row(c, env)), folds(g.key, g.cards, env, row)) : null)));
  } else {
    const one = env.layout === '1';
    const boxes = COLUMNS.map((name, i) => {
      const mine = cards.filter((c) => c.column === name);
      const inside = [upper(mine).map((c) => card(c, env)), folds(name, mine, env, mini)];
      return h('section', { class: one ? 'tray' : 'band', 'data-col': name }, columnHead(name, i, mine, one ? 'tray-h' : 'band-h'), one ? inside : h('div', { class: 'band-g' }, inside));
    });
    body = h('div', { class: `L L${env.layout}` }, leads, empty, h('div', { class: one ? 'board' : 'bands' }, boxes));
  }
  fill($('main'), body);
}

// 上方〔避免再犯〕那個入口與等你決定的件數；沒有就只有字。
export function renderPrevent(snapshot, env) {
  const n = snapshot?.prevent?.open;
  $('to-prevent').setAttribute('href', env.prevent());
  $('prevent-n').hidden = !(n > 0);
  fill($('prevent-n'), n > 0 ? n : null);
}

export function renderTop(model, env) {
  const seg = (key, name, n) => {
    const on = !env.pick.turn && env.pick.project === key;
    return h('button', { class: `seg${on ? ' on' : ''}`, type: 'button', 'aria-pressed': String(on), 'data-k': `project:${key}`, on: { click: () => env.on.project(key) } }, name, h('span', { class: 'n' }, n));
  };
  fill($('scope'), h('span', { class: 'thumb', 'aria-hidden': 'true' }),
    h('button', { class: 'needbtn', type: 'button', id: 'only-need', 'aria-pressed': String(env.pick.turn === 'new'), 'data-k': 'need', on: { click: () => env.on.turn('new') } }, h('i', { class: 'dot' }), '需要你處理', h('span', { class: 'n' }, model.need)),
    // 0 件時照樣在，位置才不會跳。
    h('button', { class: `seg seenbtn${env.pick.turn === 'seen' ? ' on' : ''}`, type: 'button', id: 'only-seen', 'aria-pressed': String(env.pick.turn === 'seen'), 'data-k': 'seen', on: { click: () => env.on.turn('seen') } }, '看過還沒回', h('span', { class: 'n' }, model.seen)),
    h('i', { class: 'vr', 'aria-hidden': 'true' }),
    seg(null, '全部', model.open), model.projects.map((p) => seg(p.name, p.name, p.n)));
  placeThumb();
  for (const b of document.querySelectorAll('[data-go]')) b.setAttribute('aria-pressed', String(b.dataset.go === env.layout));
}
// 選著的專案底下那塊底色：位置照按鈕現在在哪（多到換行時跟著到第二行）。
export function placeThumb() {
  const thumb = document.querySelector('.thumb');
  const on = document.querySelector('.seg.on');
  if (!thumb) return;
  thumb.hidden = !on;
  if (!on) return;
  thumb.style.width = `${on.offsetWidth}px`;
  thumb.style.transform = `translate(${on.offsetLeft}px,${on.offsetTop}px)`;
}

// 頁尾：額度、換新版。foot 是 work.js 的 draw 組好的 {quota, fresh}。
export function renderFoot(model, foot, env) {
  fill($('counts'),
    model && foot.quota.length ? quotaLine(foot.quota) : null,
    foot.fresh ? [model && foot.quota.length ? sep() : null, h('button', { type: 'button', id: 'fresh', 'data-k': 'fresh', on: { click: env.on.reload } }, '網頁換新版了，按這裡重新整理')] : null);
  $('corner').hidden = !model;
  $('corner').setAttribute('aria-expanded', String(env.ended.open));
  if (model) fill($('corner'), '已結束 ', h('span', { class: 'n' }, model.ended.length));
}

// 「額度　work@example.com　5 小時用了 11%、7 天用了 67%」，帳號之間空開；停用那句黃色（跟〔等額度〕同色）。
function quotaLine(quota) {
  return h('span', { class: 'quota', id: 'quota' }, h('b', {}, '額度'), quota.map((a) => h('span', { class: 'qa', 'data-account': a.name },
    h('span', { class: 'qn' }, a.name),
    h('span', {}, a.spans.map((u, i) => [i ? '、' : '', `${u.label}用了 ${u.used}%`, u.reset ? `（${u.reset}）` : ''])),
    a.stop ? h('span', { class: 'qs' }, a.stop) : null, a.stale ? h('span', {}, a.stale) : null)));
}

// 面板最上面的提醒：一則一塊、全文。原文裡用反引號包起來的那段畫成程式字；避免再犯那則整句連到那一頁。
// 系統提醒、換新版沒換成右邊有〔複製〕（複製整則：指令沒有分開的欄位，硬切會切錯）；連不上那則有〔重新整理〕。
const COPIED_MS = 2_000;
const copied = new Map(); // 那則的 key → 複製的結果那句，兩秒後拿掉；重畫時照它寫
export function renderAlerts(lines, env) {
  fill($('alerts'), lines.map((l) => {
    const words = l.text.split(/`([^`]+)`/).map((part, i) => (i % 2 ? h('code', {}, part) : part));
    const body = l.link ? h('a', { href: env.prevent(), 'data-k': `alert-link:${l.kind}` }, words) : words;
    const said = l.key ? copied.get(l.key) : null;
    return h('div', { class: 'alert', role: 'status', 'data-sys': l.kind },
      icon('w-bell', ''),
      h('p', { class: 'at' }, h('b', {}, l.bold), ' ', body),
      h('span', { class: 'ab' },
        l.key && !l.link ? h('button', { class: 'go', type: 'button', 'data-k': `copy:${l.key}`, on: { click: () => copy(l, env) } }, said ?? '複製') : null,
        l.refresh ? h('button', { class: 'go', type: 'button', 'data-k': `refresh:${l.kind}`, on: { click: env.on.retry } }, '重新整理') : null));
  }));
}
// 複製不了 navigator.clipboard（手機從別台用 http 連進來）時 toClipboard 改用暫時的文字格。
// 結果那句兩秒後拿掉；同一則兩秒內再按，從這次重算。不是使用者點出來的重畫走 repaint（按住時先不畫）。
const timers = new Map();
async function copy(line, env) {
  const ok = await toClipboard(`${line.bold}${line.text}`);
  copied.set(line.key, ok ? '複製好了' : '複製不了，請自己選取');
  env.on.repaint();
  clearTimeout(timers.get(line.key));
  timers.set(line.key, setTimeout(() => { copied.delete(line.key); timers.delete(line.key); env.on.repaint(); }, COPIED_MS));
}

// 搜尋框下面那張清單。found 是 findOf 的結果，null 時收起來；env.find.at 是選著那列的工作編號。
// 焦點一直留在搜尋框（上下鍵換列、Enter 打開），所以選著那列靠 aria-activedescendant 告訴讀螢幕軟體。
export function renderFind(found, env) {
  const box = $('find');
  const input = $('search');
  box.hidden = !found;
  input.setAttribute('aria-expanded', String(!!found));
  const at = found?.rows.some((r) => r.id === env.find.at) ? env.find.at : null;
  if (at === null) input.removeAttribute('aria-activedescendant');
  else input.setAttribute('aria-activedescendant', `find-${at}`);
  const [fh, list, more] = [box.querySelector('.fh'), $('find-list'), box.querySelector('.fm')];
  if (!found) return fill(list);
  // 件數那句放在一直都在的那一格，字變了才換：讀螢幕軟體念的是這格的變化，連按上下鍵不重念。
  const say = found.rows.length ? `找到 ${found.rows.length + found.more} 件，含已結束的` : `找不到「${found.query}」。已結束的也搜過了；舊看板的工作不在這裡，要到 now 網頁找。`;
  if (fh.dataset.say !== say) {
    fill(fh, h('b', {}, say), found.rows.length ? h('span', {}, '點一列就打開') : null);
    fh.dataset.say = say;
  }
  const top = box.scrollTop;
  const name = (r) => (r.mark ? [r.name.slice(0, r.mark[0]), h('mark', {}, r.name.slice(...r.mark)), r.name.slice(r.mark[1])] : r.name);
  // 按下時不讓搜尋框失去焦點，由 work.js 在整個清單上擋；這裡放開才打開，點到一半移開就不算。
  fill(list, found.rows.map((r) => h('div', {
    class: `fr${r.id === at ? ' on' : ''}`, role: 'option', id: `find-${r.id}`, 'aria-selected': String(r.id === at), 'data-k': `find:${r.id}`,
    on: { click: () => env.on.open(r.id, { from: 'find' }) },
  }, h('span', { class: 'id' }, r.code), h('span', { class: 'fnm' }, name(r)), h('span', { class: 'fst' }, r.status))));
  more.hidden = !found.more;
  more.textContent = found.more ? `還有 ${found.more} 件沒列出來，多打幾個字縮小範圍` : '';
  box.scrollTop = top;
  // 選著那列捲進看得到的地方：只捲清單自己，不用 scrollIntoView（會連整頁一起捲）。上面留標題列的高度。
  const on = box.querySelector('.fr.on');
  const head = box.querySelector('.fh').offsetHeight;
  if (on && on.offsetTop - head < box.scrollTop) box.scrollTop = on.offsetTop - head;
  else if (on && on.offsetTop + on.offsetHeight > box.scrollTop + box.clientHeight) box.scrollTop = on.offsetTop + on.offsetHeight - box.clientHeight;
}

// 第一次就拿不到資料：看板的位置寫原因，不畫空的四欄。
export function renderNone(line, env) {
  fill($('scope'));
  for (const b of document.querySelectorAll('[data-go]')) b.setAttribute('aria-pressed', String(b.dataset.go === env.layout));
  fill($('main'), h('div', { class: 'none', role: 'status' }, h('p', {}, h('b', {}, line.bold), ` ${line.text}`), h('button', { class: 'go', type: 'button', 'data-k': 'reload', on: { click: env.on.reload } }, '重新整理')));
}

export function renderEnded(model, env) {
  const box = $('ended');
  const top = box.scrollTop;
  box.hidden = !env.ended.open;
  if (!env.ended.open) return fill(box);
  fill(box, h('header', {}, h('b', {}, '已結束'), h('span', {}, `最近 ${Math.min(ENDED_SHOWN, model.ended.length)} 件`)), model.ended.slice(0, ENDED_SHOWN).map((e) => {
    const d = h('details', { name: 'ended', 'data-ended': e.id, on: { toggle: () => env.on.ended(e.id, d.open) } },
      h('summary', { 'data-k': `ended:${e.id}` }, h('span', { class: 'en' }, e.name), h('span', {}, e.day), h('span', {}, e.code)), h('p', {}, e.out), env.ended.id === e.id ? env.reopen(e.id, reopenRow) : null);
    d.open = env.ended.id === e.id;
    return d;
  }));
  box.scrollTop = top;
}

export const renderAuto = (view, env) => fill($('auto'), autoArea(view, env.auto, env));

// 內容分頁：分頁列與現在那頁；左右鍵換頁。內容畫壞（後端給了格式外的值）只壞這一塊。
export function sheet(view, tab, env) {
  const keys = view.tabs.map((t) => t.key);
  const go = (e) => {
    const step = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
    if (!step) return;
    e.preventDefault();
    env.on.tab(keys[(keys.indexOf(tab) + step + keys.length) % keys.length]);
  };
  let body;
  try { body = view.body(tab); } catch (e) { body = h('p', {}, `這一頁畫不出來：${String(e?.message ?? e)}`); }
  return h('section', { class: 'sheet' },
    keys.length > 1 ? h('div', { class: 'tabs', role: 'tablist', 'aria-label': '內容分頁', on: { keydown: go } }, view.tabs.map((t) => h('button', { type: 'button', role: 'tab', id: `wtab-${t.key}`, 'aria-selected': String(t.key === tab), 'aria-controls': 'sheet-body', tabindex: t.key === tab ? 0 : -1, 'data-k': `tab:${t.key}`, on: { click: () => env.on.tab(t.key) } }, t.label))) : null,
    h('div', { class: `sb t-${tab}`, id: 'sheet-body', role: keys.length > 1 ? 'tabpanel' : null, 'aria-labelledby': keys.length > 1 ? `wtab-${tab}` : null }, body));
}

// 指揮線說明裡的〔在看板只看底下沒結束的 N 件〕；已經在篩時是〔不只看底下的〕。
// 底下全部結束後還篩著時也要留著，不然會停在空的看板、沒地方按回來。
function underBtn(it, env) {
  const on = env.pick.lead === it.job.id;
  if (it.job.kind !== 'umbrella' || !(it.under > 0 || on)) return null;
  return h('div', { class: 'left' }, h('button', { class: 'go', type: 'button', 'data-k': 'under', on: { click: () => env.on.lead(it.job.id) } }, on ? '不只看底下的' : `在看板只看底下沒結束的 ${it.under} 件`));
}

// 右側說明。d 是 detailOf 的結果；it 是 {job, view, tab, under}（那件、views.js 的內容、現在的分頁、看板上掛在它底下的張數）；nav 是 {prev, next}（上一件、下一件的編號或 undefined）；enter 是剛打開（滑進來）。
export function renderDrawer(d, it, nav, env, enter) {
  const box = $('drawer');
  const top = box.querySelector('.cards')?.scrollTop ?? 0;
  const old = box.querySelector('.drawer')?.dataset.job;
  $('scrim').hidden = !d;
  if (!d) return fill(box);
  const ib = (k, name, cls, fn, text = null, off = false) => h('button', { class: `ib${cls}`, type: 'button', 'aria-label': text ? null : name, disabled: off, 'data-k': `bar:${k}`, on: { click: fn } }, icon(`w-${k}`, ''), text);
  const need = d.status.kind === 'need';
  const line = (r) => h('div', { class: r.key === 'todo' ? 'do' : null, 'data-row': r.key }, h('dt', {}, r.label), h('dd', {}, r.key === 'todo' && need ? h('strong', {}, r.text) : r.text));
  fill(box, h('aside', { class: `drawer${env.wide ? ' wide' : ''}${enter ? ' enter' : ''}`, role: 'dialog', 'aria-label': d.name, 'data-job': d.id },
    h('div', { class: 'dbar' }, ib('prev', '上一件', '', () => env.on.open(nav.prev, { keep: true }), null, nav.prev === undefined), ib('next', '下一件', '', () => env.on.open(nav.next, { keep: true }), null, nav.next === undefined),
      ib('big', '展開', ' sp', env.on.wide, env.wide ? '還原' : '展開'), ib('close', '關閉', '', env.on.close)),
    h('div', { class: 'dh' }, h('h3', {}, d.name), code(d), priorityButton(it.job, it.view)),
    h('div', { class: 'brief' }, d.change ? h('p', {}, d.change) : null,
      h('div', { class: 'm' }, d.project ? h('span', {}, d.project) : null, tag(d.type), h('span', { class: `ph2 ${tone(d.column)}` }, icon(`w-${d.column}`, 'ph'), COLUMN[d.column]), d.incomplete ? h('span', {}, '資料不完整') : null,
        d.from ? h('button', { class: 'from', type: 'button', title: d.from.title, 'data-k': 'from', on: { click: () => env.on.open(d.from.id) } }, `從 ${d.from.code} 來`) : null),
      d.track ? h('div', { class: 'sts' }, d.track.names.map((n, i) => h('span', { class: `${tone(d.track.columns[i])} ${i < d.track.at ? 'past' : i === d.track.at ? 'cur' : ''}` }, n))) : null),
    h('div', { class: 'cards' }, h('section', { class: `story${need ? ' mine' : ''}` },
      h('div', { class: 'now-h' }, state({ ...d.status, turn: d.turn }), age(d.age)), h('dl', {}, d.rows.map(line)),
      d.left ? h('div', { class: 'left' }, h('button', { class: 'go', type: 'button', 'data-k': 'left', on: { click: () => env.on.other('wrap') } }, '看剩下的事')) : null, underBtn(it, env), choices(it.job, env),
      d.note ? h('div', { class: 'memo', 'data-row': 'note' }, h('span', {}, '備註'), h('p', {}, d.note)) : null), sheet(it.view, it.tab, env)),
    renderAct(it.job, it.view, it.tab, env)));
  if (old === String(d.id)) box.querySelector('.cards').scrollTop = top;
}
