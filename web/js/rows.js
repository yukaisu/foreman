// 總表的一列怎麼畫。資料怎麼變句子在 text.js、能不能按在 rules.js、分到哪組在 board.js，這裡只把結果放上畫面。
// 按鈕這一版只畫不送：會改東西的照 pressable 畫成能按或停用，能按的按了在那一列寫「還沒接上」；
// 只在畫面上動的（LOCAL_ONLY）照樣能按：攤開收起真的會動，〔看摘要〕〔⋯〕的面板是之後的改動，按了也寫「還沒接上」。
import { h, fill, icon } from './dom.js';
import { kindOf, slotOf } from './board.js';
import { isNew, LOCAL_ONLY, pressable } from './rules.js';
import { childLine, clock, headline, idle, KIND_LABEL, pickResult, prText, REVIEW_PICK, snoozeText, TRACKS, waited, waitsText, whyText } from './text.js';
import { canPick, unpicked } from './week.js';
import { NOT_YET } from './topbar.js';
import { press, resultFor } from './act.js';

// 格式外的值不讓整張總表畫不出來：陣列只留物件、查表只認自己的鍵。
const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
const handItems = (job) => objects(job.you?.detail?.items);
const firstQuestion = (job) => objects(job.you?.detail?.questions)[0] ?? null;

// 每列的「結果字」與「停用原因」兩格；按鈕按了寫進結果字。
export function rowState() {
  return { res: h('span', { class: 'res', 'aria-live': 'polite' }), whys: new Set() };
}

// 一顆按鈕。job 是 null 時看整包的頁面層按鈕。回 null＝這顆沒列、不畫。
// opts：cls 樣式、onClick 只在畫面動的按鈕自己的動作、attrs 多的屬性、always 沒列也畫（只給只在畫面動的）；
//   會改東西的按鈕另收 action（一顆按鈕有好幾個動作時必給）、input（() => 物件，回 null 不送）、reason、variant、
//   list（代替 job.buttons／snapshot.buttons，記下的事與檢討試行那一則用）、scope（頁面層結果字的鍵）。送出走 act.js 的 press。
export function button(ctx, rs, job, code, label, opts = {}) {
  const list = opts.list ?? (job ? job.buttons ?? {} : ctx.snapshot.buttons ?? {});
  const attrs = { class: `btn sm ${opts.cls ?? 'ghost'}`, type: 'button', 'data-button': code, 'data-action': opts.action ?? null, ...(opts.attrs ?? {}) };
  if (LOCAL_ONLY.has(code)) {
    if (!opts.always && !Object.hasOwn(list, code)) return null;
    return h('button', { ...attrs, on: { click: opts.onClick ?? (() => fill(rs.res, NOT_YET)) } }, label);
  }
  const b = Object.hasOwn(list, code) ? list[code] : undefined;
  const state = pressable({ up: ctx.up, snapshot: ctx.snapshot, button: b });
  if (state === null) return null;
  if (!state.can) rs.whys.add(whyText(state.why));
  const click = () => {
    press({ code, action: opts.action, variant: opts.variant, job, check: b?.check ?? null, input: opts.input, reason: opts.reason, label, scope: opts.scope });
    fill(rs.res, resultFor(job ?? opts.scope));
  };
  return h('button', { ...attrs, disabled: !state.can, on: { click } }, label);
}

// 停用原因：同一列好幾顆停用時只寫一次。
export function whyLine(rs) {
  return rs.whys.size ? h('span', { class: 'res why' }, [...rs.whys].join('；')) : null;
}

// 授權的勾選框：勾不勾照後端給的；按了先彈回原樣再寫「還沒接上」。
function checkbox(ctx, rs, job, code, label, checked) {
  const state = pressable({ up: ctx.up, snapshot: ctx.snapshot, button: job.buttons?.[code] });
  if (state === null) return null;
  if (!state.can) rs.whys.add(whyText(state.why));
  const input = h('input', { type: 'checkbox', 'data-button': code, checked: checked === true, disabled: !state.can });
  input.addEventListener('change', () => {
    input.checked = checked === true;
    fill(rs.res, NOT_YET);
  });
  return h('label', { class: 'chk' }, input, label);
}

// 新工作那兩格標籤還沒有資料，照舊停用。
function tagSelect(label) {
  return h('select', { class: 'sel', disabled: true, 'aria-label': label, 'data-button': 'B32' }, h('option', { selected: true }, NOT_YET));
}

// 掛到哪個目標：本週目標加「不掛目標」，選中那件掛的；能不能按照 B35，改了送 {goal}（「不掛目標」送 null）。
// B35 沒列在那件的 buttons 就不畫；還沒有本週目標時畫停用的、寫「還沒有本週目標」。
function goalSelect(ctx, rs, job) {
  const b = job.buttons && Object.hasOwn(job.buttons, 'B35') ? job.buttons.B35 : undefined;
  if (b === undefined) return null;
  const goals = objects(ctx.snapshot.week?.goals).filter((g) => Number.isFinite(g.id));
  const attrs = { class: 'sel', 'aria-label': '掛到哪個目標', 'data-button': 'B35' };
  if (!goals.length) return h('select', { ...attrs, disabled: true }, h('option', { selected: true }, '還沒有本週目標'));
  const state = pressable({ up: ctx.up, snapshot: ctx.snapshot, button: b });
  if (state && !state.can) rs.whys.add(whyText(state.why));
  const mine = goals.some((g) => g.id === job.goal) ? job.goal : null;
  const sel = h('select', { ...attrs, disabled: !state?.can },
    goals.map((g) => h('option', { value: String(g.id), selected: mine === g.id }, g.text)),
    h('option', { value: '', selected: mine === null }, '不掛目標'));
  sel.addEventListener('change', () => {
    press({ code: 'B35', action: 'goal_assign', job, check: b?.check ?? null, input: () => ({ goal: sel.value === '' ? null : Number(sel.value) }), label: '掛到哪個目標' });
    fill(rs.res, resultFor(job));
  });
  return sel;
}

// 選去處那排：那件的 buttons 有 B44 才畫（回顧中每件沒做完的、規劃中上週沒選去處的），跟「還有 N 件沒選」同一個範圍。
// 四顆都送 review_pick {to}；〔放棄〕另指到動作表「B44 放棄」那列（要按兩下、寫原因）。
// 選了的那顆上色（下週繼續綠、其他黃）、後面接結果字；還沒選的四顆都不上色，後面黃字「還沒選去處」。
function pickRow(job, ctx) {
  if (!canPick(job)) return null;
  const rs = rowState();
  const picked = typeof job.review_pick === 'string' && Object.hasOwn(REVIEW_PICK, job.review_pick) ? job.review_pick : null;
  const btns = Object.entries(REVIEW_PICK).map(([to, label]) => {
    const on = picked === to;
    return button(ctx, rs, job, 'B44', label, {
      cls: on ? `on ${to === 'keep' ? 'keep' : 'held'}` : 'line',
      action: 'review_pick',
      input: () => ({ to }),
      ...(to === 'dropped' ? { variant: '放棄', reason: true } : {}),
      attrs: { 'data-to': to, 'aria-pressed': String(on) },
    });
  });
  const said = h('span', { class: `res ${unpicked(job) ? 'ask' : 'ok'}`, 'data-pick': picked ?? '' }, pickResult(job.review_pick));
  return h('div', { class: 'acts pick' }, btns, said, whyLine(rs), rs.res);
}

const ICON = {
  you: ['wait', 'wait'], snoozed: ['wait', 'wait'], working: ['run', 'run'], waiting: ['clock', 'clock'],
  not_started: ['todo', 'todo'], finished: ['done', 'done'], ai_gone: ['stall', 'stall'], fail: ['fail', 'fail'],
};
function stateIcon(job, slot) {
  if ((slot === 'you' || slot === 'snoozed') && (kindOf(job) === 'failed' || kindOf(job) === 'unreadable')) return icon(...ICON.fail);
  if (job.state === 'ai_gone') return icon(...ICON.ai_gone);
  return icon(...(ICON[slot] ?? ICON.working));
}

// 進度格＋目前那格的名字；目前那格依狀態上色（在做藍、等你黃、失敗紅、做完全綠）。
function progress(job, slot) {
  const p = job.progress;
  const names = typeof p?.track === 'string' && Object.hasOwn(TRACKS, p.track) ? TRACKS[p.track] : null;
  if (!names || !Number.isInteger(p.at)) return null;
  const at = Math.min(Math.max(p.at, 0), names.length - 1);
  const done = slot === 'finished';
  const notYet = slot === 'not_started';
  const tone = done ? 'd' : job.state === 'failed' || job.state === 'ai_gone' ? 'f' : slot === 'you' || slot === 'snoozed' ? 'w' : '';
  const cells = names.map((_, i) => h('i', { class: done ? null : i < at ? 'on' : i === at && !notYet ? 'cur' : null }));
  const label = done ? '做完' : notYet ? null : names[at];
  return h('span', { class: 'pg', title: names.join('・') },
    h('span', { class: `p5${tone ? ' ' + tone : ''}${p.track === 'topic' ? ' t' : ''}`, role: 'img', 'aria-label': done ? '都走完' : notYet ? '還沒開始' : `走到：${names[at]}` }, cells),
    label ? h('span', { class: 'pn' }, label) : null);
}

function prBadge(job) {
  const p = prText(job.pr);
  return p ? h('span', { class: `pr ${p.cls}`, title: p.title }, p.text) : null;
}

function grantPills(job) {
  const g = job.grants ?? {};
  return [g.plan === true ? h('span', { class: 'auth' }, '已放行') : null, g.merge === true ? h('span', { class: 'auth' }, '已同意合併') : null];
}

// 麵包屑「上一層 › 這一件」的箭頭；讀螢幕的人聽到「底下的」。
function chev() {
  return h('svg', { class: 'chev', role: 'img', 'aria-label': '底下的' }, h('use', { href: 'assets/icons.svg#i-chev' }));
}

function crumbOf(job) {
  if (!job.parent?.title) return null;
  return h('span', { class: 'crumb' }, job.parent.title, chev());
}

function tagOf(job) {
  const t = job.stream ?? job.project;
  return t ? h('span', { class: 'tag' }, t) : null;
}

// 第二行那一句。
function sentence(job, slot, ctx) {
  const title = job.title ?? '';
  if (slot === 'snoozed') return `${title ? `${title}，` : ''}等你（${snoozeText(job.snooze, ctx.tz)}）`;
  if (slot === 'you') return title;
  if (job.state === 'ai_gone') return `上次在做：${job.ai?.doing ?? title}`;
  if (slot === 'waiting') return waitsText(job.waits_for, ctx.tz);
  if (slot === 'not_started') return job.approved_waiting_start === true ? '計畫已經核准，要你按〔開始寫程式〕才動手。' : '';
  if (slot === 'finished') return '';
  const kids = childLine(job.children);
  const doing = job.ai?.doing ?? (kids ? '' : title);
  return kids ? `${kids}。${doing}` : doing;
}

// 第一行右側：等了多久／多久沒動、授權、PR 號、〔⋯〕。
function rightSide(job, slot, ctx, rs) {
  const bits = [];
  if (slot === 'you' || slot === 'snoozed') bits.push(waited(job.you?.since, ctx.now));
  else if (job.state === 'ai_gone') bits.push(h('span', { class: 'red' }, 'AI 沒在跑'));
  else if (slot === 'working' || slot === 'not_started') {
    bits.push(...grantPills(job));
    if (slot === 'working') bits.push(idle(job.ai?.last_output_at, ctx.now));
    if (job.approved_waiting_start === true) bits.push('等你按開始');
  }
  const more = button(ctx, rs, job, 'B36', null, { attrs: { class: 'more', 'aria-label': '更多：改去處、對話' } });
  if (more) more.append(icon('dots', 'more-ic'));
  return h('span', { class: 'right' },
    bits.filter(Boolean).map((b) => (typeof b === 'string' ? h('span', { class: 'n' }, b) : b)),
    prBadge(job), more);
}

// 等你的各類按鈕（不含〔看摘要〕〔晚點提醒〕）。
function youButtons(job, ctx, rs, open) {
  const d = job.you?.detail ?? {};
  switch (kindOf(job)) {
    case 'choose': {
      return objects(firstQuestion(job)?.options).map((o) =>
        button(ctx, rs, job, 'B12', o.recommended ? [o.text, h('em', {}, '建議')] : o.text, { cls: o.recommended ? 'rec' : 'line', attrs: { 'data-option': o.key } }));
    }
    case 'confirm_direction': {
      const label = job.touches_ui === true ? '方向對，先做示意圖' : job.touches_ui === false ? '方向對，開始寫計畫' : '方向對，往下走';
      return [button(ctx, rs, job, 'B57', label, { cls: '' })];
    }
    case 'missing_fact': {
      if (d.type === 'bool') return [button(ctx, rs, job, 'B59', '是', { cls: 'line', attrs: { 'data-option': 'true' } }), button(ctx, rs, job, 'B59', '否', { cls: 'line', attrs: { 'data-option': 'false' } })];
      const send = button(ctx, rs, job, 'B59', '送出', { cls: '' });
      if (!send) return [];
      const field = h('input', { class: 'fld', type: d.type === 'int' ? 'number' : 'text', 'aria-label': `要你補的${d.fact ?? '資料'}`, disabled: send.disabled });
      return [field, send];
    }
    case 'report':
      return [button(ctx, rs, job, 'B27', '看完了', { cls: '' }), button(ctx, rs, job, 'B28', '附 1 題', { cls: 'line' })];
    case 'by_hand': {
      const items = handItems(job);
      if (items.length > 1) {
        const key = `list:${job.id}`;
        return [button(ctx, rs, job, 'B30', open(key) ? '收起清單' : `攤開清單（${items.length} 件）`, { always: true, attrs: { 'aria-expanded': String(open(key)) }, onClick: () => ctx.toggle(key) })];
      }
      return [button(ctx, rs, job, 'B29', '做好了', { cls: '' })];
    }
    default:
      return [];
  }
}

// 要你親手做的清單攤開：每件一小列，做好的綠勾。
function byHandList(job, ctx, rs) {
  return h('div', { class: 'exp' }, handItems(job).map((it) =>
    h('div', { class: `xi${it.done ? ' ok' : ''}` },
      it.done ? icon('done', 'done') : icon('todo', 'todo'),
      h('div', {},
        h('div', { class: 'l2' }, h('span', { class: 'tx' }, it.text), it.done ? h('span', { class: 'n' }, '做好了') : button(ctx, rs, job, 'B29', '做好了', { cls: '', attrs: { 'data-item': it.n } }))))));
}

// 指揮線攤開處：子工作小列，最後寫幾件在上面等你、在晚點提醒。
function childArea(job, ctx) {
  const kids = ctx.children[job.id] ?? [];
  const above = ctx.above[job.id] ?? { you: 0, snoozed: 0 };
  const lines = [];
  if (above.you) lines.push(h('div', { class: 'xi' }, icon('wait', 'wait'), h('div', {}, h('span', { class: 'hd' }, `${above.you} 件在上面等你`))));
  if (above.snoozed) lines.push(h('div', { class: 'xi' }, icon('wait', 'wait'), h('div', {}, h('span', { class: 'hd' }, `${above.snoozed} 件在晚點提醒`))));
  return h('div', { class: 'exp' }, kids.map((k) => childRow(k, ctx, job)), lines);
}

function hasKids(job, ctx) {
  const a = ctx.above[job.id];
  return (ctx.children[job.id]?.length ?? 0) > 0 || (a && (a.you || a.snoozed));
}

// 一件工作的列。slot 是它落在哪一組（board.slotOf；等你組裡是 'you'）。
export function jobRow(job, slot, ctx) {
  const rs = rowState();
  const open = (k) => ctx.isOpen(k);
  const isYou = slot === 'you' || slot === 'snoozed';
  const kind = isYou ? kindOf(job) : null;
  const l1 = h('div', { class: 'l1' },
    kind ? h('span', { class: `kind${kind === 'failed' || kind === 'unreadable' ? ' f' : ''}` }, KIND_LABEL[kind]) : null,
    h('span', { class: 'hd' }, isYou ? headline(job) : job.title),
    rightSide(job, slot, ctx, rs));
  const l2 = h('div', { class: 'l2' },
    h('span', { class: 'tx' }, tagOf(job), crumbOf(job), sentence(job, slot, ctx)),
    goalSelect(ctx, rs, job), progress(job, slot));
  const extra = [];
  const q = kind === 'choose' ? firstQuestion(job) : null;
  if (q?.due && Number.isFinite(q.due.at)) {
    const def = objects(q.options).find((o) => o.key === q.due.default)?.text;
    extra.push(h('div', { class: 'due' }, q.due.undoable === true && def ? `${clock(q.due.at, ctx.tz)} 前不回，就照「${def}」做。` : `${clock(q.due.at, ctx.tz)} 前沒回會再提醒，一直等你。`));
  }
  if (kind === 'missing_fact' && job.you?.detail?.why) extra.push(h('div', { class: 'due' }, job.you.detail.why));
  if (slot === 'finished') {
    if (job.intended) extra.push(h('div', { class: 'was' }, h('span', { class: 'k' }, '原本想做'), h('span', {}, job.intended)));
    if (job.delivered) extra.push(h('div', { class: 'got' }, h('span', { class: 'k' }, '做出了'), h('span', {}, job.delivered)));
  }

  const btns = [];
  if (isYou) btns.push(...youButtons(job, ctx, rs, open));
  else if (job.state === 'ai_gone') btns.push(button(ctx, rs, job, 'B34', '重新開始', { cls: '' }));
  else if (slot === 'not_started') {
    if (job.approved_waiting_start === true) btns.push(button(ctx, rs, job, 'B63', '開始寫程式', { cls: '' }));
    else btns.push(button(ctx, rs, job, 'B33', '開始', { cls: '' }), checkbox(ctx, rs, job, 'B15', '計畫審過就直接做', job.grants?.plan));
  }
  const kidsKey = `kids:${job.id}`;
  if (hasKids(job, ctx)) btns.push(button(ctx, rs, job, 'B30', open(kidsKey) ? '收起子線' : '攤開子線', { always: true, attrs: { 'aria-expanded': String(open(kidsKey)) }, onClick: () => ctx.toggle(kidsKey) }));
  if (job.kind === 'umbrella' && slot !== 'finished') {
    btns.push(checkbox(ctx, rs, job, 'B16', '子線計畫審過就直接做', job.grants?.children_plan), checkbox(ctx, rs, job, 'B55', '子線審過就自己合', job.grants?.children_merge));
  }
  btns.push(button(ctx, rs, job, 'B10', '看摘要'));
  const tail = isYou ? button(ctx, rs, job, 'B11', '晚點提醒', { cls: 'line' }) : null;
  const shown = btns.filter(Boolean);
  const acts = shown.length || tail || rs.whys.size
    ? h('div', { class: 'acts' }, shown, whyLine(rs), rs.res, h('span', { class: 'sp' }), tail)
    : null;
  if (!acts) l1.querySelector('.right').prepend(rs.res);

  const below = [];
  if (kind === 'by_hand' && handItems(job).length > 1 && open(`list:${job.id}`)) below.push(byHandList(job, ctx, rs));
  if (hasKids(job, ctx) && open(kidsKey)) below.push(childArea(job, ctx));

  return h('div', {
    class: `row${isNew(job, ctx.snapshot) ? ' new' : ''}${unpicked(job) ? ' need' : ''}`,
    'data-job': job.id, 'data-kind': slot === 'you' ? kind : null, 'data-slot': slot,
  }, stateIcon(job, slot), h('div', {}, l1, l2, extra, acts, pickRow(job, ctx), below));
}

// 指揮線攤開處的一小列：沒有目標下拉；孫工作寫「上一層 › 這一件」。
function childRow(job, ctx, root) {
  const rs = rowState();
  const slot = slotOf(job);
  const right = [];
  if (job.state === 'ai_gone') right.push(h('span', { class: 'red' }, 'AI 沒在跑'));
  else if (slot === 'working') right.push(idle(job.ai?.last_output_at, ctx.now));
  const say = slot === 'finished'
    ? (job.delivered ? `做出了：${job.delivered}` : job.intended ? `原本想做：${job.intended}` : '')
    : sentence(job, slot, ctx);
  const btns = [];
  if (job.state === 'ai_gone') btns.push(button(ctx, rs, job, 'B34', '重新開始', { cls: '' }));
  else if (slot === 'not_started') btns.push(job.approved_waiting_start === true ? button(ctx, rs, job, 'B63', '開始寫程式', { cls: '' }) : button(ctx, rs, job, 'B33', '開始', { cls: '' }));
  const shown = btns.filter(Boolean);
  return h('div', { class: `xi${isNew(job, ctx.snapshot) ? ' new' : ''}${unpicked(job) ? ' need' : ''}`, 'data-job': job.id, 'data-slot': slot },
    stateIcon(job, slot),
    h('div', {},
      h('div', { class: 'l1' },
        h('span', { class: 'hd' }, job.parent && job.parent.id !== root.id ? [job.parent.title, chev(), job.title] : job.title),
        h('span', { class: 'right' }, right.filter(Boolean).map((b) => (typeof b === 'string' ? h('span', { class: 'n' }, b) : b)), prBadge(job), shown.length ? null : rs.res)),
      h('div', { class: 'l2' }, h('span', { class: 'tx' }, say), progress(job, slot)),
      shown.length ? h('div', { class: 'acts' }, shown, whyLine(rs), rs.res) : null,
      pickRow(job, ctx)));
}

// 改版報告：一份一列，插在等你組的讀不出來與合併之間；不是工作，沒有主線標籤、進度格、目標下拉、〔晚點提醒〕。
export function revisionRow(rev, ctx) {
  const rs = rowState();
  const n = Number.isFinite(rev.count) ? rev.count : '幾';
  return h('div', { class: 'row', 'data-rev': rev.id, 'data-kind': 'revision' },
    icon('wait', 'wait'),
    h('div', {},
      h('div', { class: 'l1' },
        h('span', { class: 'kind' }, KIND_LABEL.revision),
        h('span', { class: 'hd' }, `步驟表換新版：${n} 件做到一半的工作要換過去`),
        h('span', { class: 'right' }, h('span', { class: 'n' }, waited(rev.since, ctx.now)))),
      h('div', { class: 'l2' }, h('span', { class: 'tx' }, `${typeof rev.summary === 'string' && rev.summary.trim() ? `${rev.summary.trim().replace(/。$/, '')}。` : ''}你按之前，這 ${n} 件照舊版繼續走。`)),
      h('div', { class: 'acts' }, button(ctx, rs, null, 'B10', '看摘要', { always: true }), rs.res)));
}

// 等你決定去留的新工作：攤開處一小列，標題、建立日期、主線標籤、兩格標籤下拉、〔本週做〕〔以後〕〔併進…〕〔放棄〕。
export function newJobRow(job, ctx) {
  const rs = rowState();
  const b31 = (label) => button(ctx, rs, job, 'B31', label, { cls: label === '本週做' ? '' : 'line' });
  const choices = ['本週做', '以後', '併進…', '放棄'].map(b31).filter(Boolean);
  return h('div', { class: `xi${isNew(job, ctx.snapshot) ? ' new' : ''}`, 'data-job': job.id, 'data-slot': 'new' },
    icon('q', 'q'),
    h('div', {},
      h('div', { class: 'l1' }, h('span', { class: 'hd' }, job.title), h('span', { class: 'right' }, h('span', { class: 'n' }, `${clock(job.created_at, ctx.tz)} 開的`))),
      h('div', { class: 'l2' }, h('span', { class: 'tx' }, tagOf(job))),
      h('div', { class: 'acts' },
        tagSelect('你現在懂多少'), tagSelect('要懂到多深'),
        choices, whyLine(rs), rs.res)));
}
