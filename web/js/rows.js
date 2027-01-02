// 總表的一列怎麼畫。資料怎麼變句子在 text.js、能不能按在 rules.js、分到哪組在 board.js、按了怎麼送在 act.js，這裡只把結果放上畫面。
// 會改東西的按鈕照 pressable 畫成能按或停用，按了經 act.js 的 press() 送出，結果字照 resultFor() 寫在那一列與那件的面板底部；
// 只在畫面上動的（LOCAL_ONLY）照樣能按：〔檢視摘要〕打開右側面板、〔⋯〕在列下攤開、攤開收起。
// 面板裡的按鈕也用這裡的 button()、checkbox()：rs.below 是原因框這類按第一下才跳出來、浮在按鈕排旁邊的東西。
import { h, fill, icon, okLink } from './dom.js';
import { fromLeftover, kindOf, slotOf } from './board.js';
import { isNew, LOCAL_ONLY, pressable } from './rules.js';
import {
  AGO, answerHeld, CHECKING_SAY, checkingDue, answerLeft, answerLine, askedQuestion, blockedLabel, retryLast, retrySentence, childLine, clock, GLOBAL_WHY, headline, heldText, idleFrom, kidsText, KIND_LABEL, mergeHeld, pickResult, planTip, prText, REVIEW_PICK, snoozeChoices, snoozeText, throughSince, throughStopText, throughSure, TRACKS, UNDECIDED_WHERE, waitsText, whyText, withCodes,
} from './text.js';
import { canPick, unpicked } from './week.js';
import { NEED_REASON, confirmLabel, disarm, draft, dropFilled, fillDraft, foldArmed, hint, isArmed, isPending, needsConfirm, press, reasonKey, resultFor, setDraft } from './act.js';
import { NOT_YET } from './topbar.js';
import { quizArea, quizOf } from './quiz.js';

// 〔重新開始〕只回報：畫面出現它時，控制程式已經在請那個 AI 收、收掉自動重派同一步（格式說明 B34 那列）。
export const RESTART_OK = '完成：系統正在結束原執行程序，結束後自動重新執行同一步驟；若無法結束，會停在「執行失敗」，請按〔重試〕';

// 格式外的值不讓整張總表畫不出來：陣列只留物件、查表只認自己的鍵。
const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
export const handItems = (job) => objects(job.you?.detail?.items);

// 按 Enter 等於按旁邊那顆；輸入法還在選字時的 Enter 不算。
export const isEnter = (e) => e.key === 'Enter' && !e.isComposing && e.keyCode !== 229;

// 結果字：完成綠、沒成功紅粗、處理中照一般字。
export function resultSpan(r) {
  // 收掉的字（phase 是 gone）看不見、但位置留著：按第一下時旁邊的按鈕才不會跟著動。
  const look = r?.look ?? r?.phase;
  const cls = look === 'ok' ? ' ok' : look === 'bad' ? ' bad' : '';
  return h('span', { class: `res${cls}`, 'aria-live': 'polite', 'data-result': r?.phase ?? null, 'data-room': r?.was ?? null }, r?.text ?? '');
}

// 一列（或一個面板底部）的「結果字」「停用原因」「按第一下才跳出來的」三格。結果字照那件（或 scope）最後一次按的結果。
export function rowState(key = null) {
  return { res: resultSpan(key === null ? null : resultFor(key)), whys: new Set(), below: [] };
}

// 沒送出、只提醒一句。面板底部的（rs.job 有值）記下來，重畫後還在；列上那種寫在結果字那格，重畫就沒了。
export function tell(rs, text, box = null) {
  if (rs.job) hint(rs.job, text, box);
  else fill(rs.res, text);
}

// 列上的按鈕排：按第一下才跳出來的（原因框、〔做到好〕那句）浮在下面，不推動下面幾列。
function rowActs(rs, ...acts) {
  const rows = acts.filter(Boolean);
  if (!rows.length) return rs.below;
  if (rs.below.length) {
    rows.at(-1).classList.add('over', 'down');
    rows.at(-1).append(...rs.below);
  }
  return rows;
}

// 框預設在按鈕下面；那一列貼著畫面最下緣、下面放不下時改放上面。不用捲的：捲了滑鼠底下會變成〔取消〕。
// 每次先放回下面再量：總表重畫時還沒捲回原高度，那時量的不算數，不放回來的話開著的框會跳到上面。
// up：重畫前框放在上面的那件（boxUp）。那件的框在上面仍整個看得到就留著：捲過之後別件進來，框才不會跳到下面。
export const boxUp = () => document.querySelector('.over[data-up] > :is(.reason, .pop)')?.closest('[data-job]')?.dataset.job ?? null;
export function fitBoxes(up = null) {
  for (const box of document.querySelectorAll('.over:is(.down, [data-up]) > :is(.reason, .pop)')) {
    const row = box.parentElement;
    row.classList.add('down');
    let above = box.getBoundingClientRect().bottom > innerHeight;
    if (!above && up !== null && box.closest('[data-job]')?.dataset.job === up) {
      row.classList.remove('down');
      const r = box.getBoundingClientRect();
      above = r.top >= document.querySelector('.top').getBoundingClientRect().bottom && r.bottom <= innerHeight;
    }
    row.classList.toggle('down', !above);
    row.toggleAttribute('data-up', above);
  }
}

// 送出時帶的東西。opts 見 button()。
function meOf(job, code, list, opts) {
  return {
    code, action: opts.action, variant: opts.variant, key: opts.key, job, check: list[code]?.check ?? null,
    input: opts.input, reason: opts.reason, scope: opts.scope, draftKeys: opts.draftKeys, onOk: opts.onOk, onBad: opts.onBad, okText: opts.okText, swapped: opts.swapped,
  };
}

// 停用原因是連不上、沒配對、按鈕沒開這三種時，頁頂已經寫過一次，各列不再寫：只掛在灰掉的那顆上，滑過看得到。
// 回 true＝這次是全域原因（已經掛上 title）；其他原因照舊收進那列的停用原因。
function noteWhy(rs, el, state) {
  if (!state || state.can) return false;
  if (Object.hasOwn(GLOBAL_WHY, state.why)) {
    el.title = whyText(state.why);
    return true;
  }
  rs?.whys.add(whyText(state.why));
  return false;
}

// 寫原因的格子（放棄、退回去修）：打的字存在 act.js，重畫時照填回；按 Enter 等於再按一下那顆。〔取消〕收起。
function reasonBox(me, label) {
  const key = reasonKey(me);
  return h('div', { class: 'reason' },
    h('input', {
      class: 'fld', type: 'text', 'aria-label': `${label}的原因`, placeholder: '請輸入原因（必填）', value: draft(key), 'data-draft': key,
      on: { input: (e) => setDraft(key, e.target.value), keydown: (e) => isEnter(e) && !e.repeat && press(me) },
    }),
    h('button', { class: 'btn ghost sm', type: 'button', on: { click: () => disarm(me) } }, '取消'));
}

// 按住 Enter 時瀏覽器會一直重送「按下」：要按兩下的那幾顆不收重送的，按住不放不會變成第二下。
const noHold = { keydown: (e) => { if (e.repeat && e.key === 'Enter') e.preventDefault(); } };

// 一顆按鈕。job 是 null 時看整包的頁面層按鈕。回 null＝這顆沒列、不畫。
// opts：cls 樣式、attrs 多的屬性；
//   只在畫面動的：onClick 自己的動作、always 沒列也畫；
//   會改東西的：action 動作名（那顆有好幾個動作時必給）、variant 同一顆的哪個選擇（兩次確認照它分）、key 同一顆好幾個選項時分開、
//   input 送出的 input（函式回 null 不送）、reason 先出原因框、scope 頁面層結果字的鍵、list 代替 job.buttons 查能不能按與 check、
//   draftKeys 成功後清掉的打字格、onOk 成功後再做的事、okText(reply, input) 成功時取代「完成」的那句、
//   local 不送出改做這件事（例如〔稍後提醒〕攤開選項）。
export function button(ctx, rs, job, code, label, opts = {}) {
  const list = opts.list ?? (job ? job.buttons ?? {} : ctx.snapshot.buttons ?? {});
  const attrs = { class: `btn sm ${opts.cls ?? 'ghost'}`, type: 'button', 'data-button': code, ...(opts.attrs ?? {}) };
  if (LOCAL_ONLY.has(code)) {
    if (!opts.always && !(code in list)) return null;
    return h('button', { ...attrs, on: { click: opts.onClick ?? (() => fill(rs.res, NOT_YET)) } }, label);
  }
  const state = pressable({ up: ctx.up, snapshot: ctx.snapshot, button: list[code] });
  if (state === null) return null;
  if (opts.local) {
    const el = h('button', { ...attrs, disabled: !state.can, on: { click: opts.local } }, label);
    noteWhy(rs, el, state);
    return el;
  }
  const me = meOf(job, code, list, opts);
  // 上次替他填好的原因，這張卡已經不該填了就收掉：留著的話，這次會帶著一句對不上的原因送出去。
  if (opts.reason && !opts.fill) dropFilled(reasonKey(me));
  const armed = state.can && isArmed(me);
  if (armed && opts.reason) {
    const box = reasonBox(me, typeof label === 'string' ? label : '');
    // 「請輸入原因」寫在浮著的框裡：寫在按鈕下面會多一行，整排往上移。
    if (rs.res.textContent === NEED_REASON) {
      const room = rs.res.dataset.room ?? null;
      delete rs.res.dataset.room;
      box.append(rs.res);
      rs.res = h('span', { class: 'res bad', 'data-room': room });
    }
    box.forCode = code; // 新面板照它決定原因框跟著哪顆
    rs.below.push(box);
  }
  const red = armed && needsConfirm(me);
  const el = h('button', {
    ...attrs, class: `${attrs.class}${red ? ' confirm' : ''}`, disabled: !state.can || isPending(me),
    on: { click: () => { if (opts.fill && !armed && !draft(reasonKey(me))) fillDraft(reasonKey(me), opts.fill); press(me); }, ...(needsConfirm(me) ? noHold : {}) },
  }, red ? confirmLabel(me, label) : label);
  // 先照第二下的字〔確定…？〕留寬度：第一下之後按鈕不變寬，旁邊的不會被擠到下一行。
  if (needsConfirm(me) && typeof label === 'string') el.dataset.room = confirmLabel(me, label);
  noteWhy(rs, el, state);
  return el;
}

// 停用原因：同一列好幾顆停用時只寫一次。
export function whyLine(rs) {
  return rs.whys.size ? h('span', { class: 'res why' }, [...rs.whys].join('；')) : null;
}

// 〔取消〕按完就不見了：焦點放回同一個勾選框，用鍵盤的人不用從頁首重找。
function cancelOff(me) {
  disarm(me);
  // 原本首頁在 #panel，新面板在 #drawer；總表列上的同一顆不算。
  document.querySelector(`:is(#panel, #drawer) input[data-button="${me.code}"]`)?.focus({ preventScroll: true });
}

// 授權的勾選框：勾不勾照後端給的；按了先彈回原樣再送 {on: 相反}，成功後照回來的那件重畫。
// opts.sure：勾上收不回的那格（B25）給的一句話；勾上要按兩下，第一下之後旁邊出紅色〔確定啟用？〕與這句，取消勾照舊一下。
// opts.off：反過來，取消勾才要按兩下的（B76）：{word 紅色那顆的字, sure 每行一句, wait 現在還不能取消勾的原因}。
//   等第二下時再點勾選框是收起，旁邊多一顆〔取消〕；只有紅色那顆會送出。
export function checkbox(ctx, rs, job, code, label, checked, opts = {}) {
  const list = opts.list ?? job.buttons ?? {};
  const state = pressable({ up: ctx.up, snapshot: ctx.snapshot, button: list[code] });
  if (state === null) return null;
  const off = checked === true ? opts.off : undefined;
  const me = meOf(job, code, list, { ...opts, variant: off ? off.word : !opts.sure ? undefined : checked === true ? '取消勾' : '啟用', input: { on: checked !== true } });
  // opts.wait：現在還不能勾上的原因（面板上還是上一版的字）；取消勾不擋，off 另外給的才擋。
  const wait = state.can ? (checked === true ? off?.wait : opts.wait) ?? null : null;
  if (wait) rs.whys.add(wait);
  const input = h('input', { type: 'checkbox', 'data-button': code, checked: checked === true, disabled: !state.can || !!wait || isPending(me) });
  input.addEventListener('change', () => {
    input.checked = checked === true;
    if (off && isArmed(me)) foldArmed(me);
    else press(me);
  });
  const el = h('label', { class: 'chk' }, input, label);
  if (noteWhy(rs, el, state)) input.title = el.title;
  if (!(off ?? opts).sure || !state.can || wait || !isArmed(me)) return el;
  const word = off ? off.word : '啟用';
  // data-option：跟勾選框分得開，重畫後焦點才找得回這一顆。
  return h('div', { class: 'r over' }, el, h('div', { class: 'pop' },
    h('button', { class: 'btn sm confirm', type: 'button', 'data-button': code, 'data-option': word, on: { click: () => press(me), ...noHold } }, confirmLabel(me, word)),
    off ? h('button', { class: 'btn ghost sm', type: 'button', on: { click: () => cancelOff(me) } }, '取消') : null,
    off ? h('div', { class: 'sure' }, ...off.sure.map((t) => h('div', {}, t))) : h('span', {}, opts.sure)));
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
  const mine = goals.some((g) => g.id === job.goal) ? job.goal : null;
  const me = { code: 'B35', action: 'goal_assign', job, check: b?.check ?? null };
  const sel = h('select', { ...attrs, disabled: !state?.can || isPending(me) },
    goals.map((g) => h('option', { value: String(g.id), selected: mine === g.id }, g.text)),
    h('option', { value: '', selected: mine === null }, '不掛目標'));
  noteWhy(rs, sel, state);
  sel.addEventListener('change', () => press({ ...me, input: () => ({ goal: sel.value === '' ? null : Number(sel.value) }) }));
  return sel;
}

// 選去處那排：那件的 buttons 有 B44 才畫（回顧中每件沒做完的、規劃中上週沒選去處的），跟「還有 N 件沒選」同一個範圍。
// 四顆都送 review_pick {to}；〔放棄〕另指到動作表「B44 放棄」那列（要按兩下、寫原因，原因框進 rs.below）。
// 選了的那顆上色（下週繼續綠、其他黃）、後面接結果字；還沒選的四顆都不上色，後面黃字「還沒選去處」。
// 送出後的處理中、完成、沒成功寫在那一列原本的結果字。
function pickRow(job, ctx, rs) {
  if (!canPick(job)) return null;
  const picked = typeof job.review_pick === 'string' && Object.hasOwn(REVIEW_PICK, job.review_pick) ? job.review_pick : null;
  const btns = Object.entries(REVIEW_PICK).map(([to, label]) => {
    const on = picked === to;
    return button(ctx, rs, job, 'B44', label, {
      cls: on ? `on ${to === 'keep' ? 'keep' : 'held'}` : 'line',
      action: 'review_pick',
      key: to,
      input: () => ({ to }),
      ...(to === 'dropped' ? { variant: '放棄', reason: true } : {}),
      attrs: { 'data-to': to, 'aria-pressed': String(on) },
    });
  });
  return h('div', { class: 'acts pick' }, btns, h('span', { class: `res ${unpicked(job) ? 'ask' : 'ok'}`, 'data-pick': picked ?? '' }, pickResult(job.review_pick)));
}

// 下拉：值存在 act.js 的打字格（鍵 key），重畫時照選回；first 是沒選時那一項。
export function draftSelect(key, label, choices, { first = null, disabled = false, onPick = null, def = null } = {}) {
  const cur = draft(key) || def || '';
  return h('select', {
    class: 'sel', 'aria-label': label, 'data-draft': key, disabled,
    on: { change: (e) => { setDraft(key, e.target.value); onPick?.(e.target.value); } },
  },
  first ? h('option', { value: '', selected: cur === '' }, first) : null,
  choices.map(([v, text]) => h('option', { value: v, selected: v === cur }, text)));
}

const ICON = {
  you: ['wait', 'wait'], snoozed: ['wait', 'wait'], working: ['run', 'run'], waiting: ['clock', 'clock'],
  not_started: ['todo', 'todo'], finished: ['done', 'done'], ai_gone: ['stall', 'stall'], fail: ['fail', 'fail'],
};
export function stateIcon(job, slot) {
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
  const label = done ? '已完成' : notYet ? null : names[at];
  return h('span', { class: 'pg', title: names.join('・') },
    h('span', { class: `p5${tone ? ' ' + tone : ''}${p.track === 'topic' ? ' t' : ''}`, role: 'img', 'aria-label': done ? '都走完' : notYet ? '未開始' : `走到：${names[at]}` }, cells),
    label ? h('span', { class: 'pn' }, label) : null);
}

// 統籌工作底下幾件的小條：做完綠、放棄空框、沒結束灰，後面接件數。超過 10 件改成三段照比例的長條，總寬不變，手機才放得下。
// 不是統籌工作、底下一件都沒有回 null。
const KIDS_CELLS = 10;
export function kidsBar(job) {
  const text = job.kind === 'umbrella' ? kidsText(job.children) : null;
  if (!text) return null;
  const { done = 0, cancelled = 0, total } = job.children;
  const parts = [['ok', done], ['no', cancelled], [null, total - done - cancelled]].filter(([, n]) => n > 0);
  const long = total > KIDS_CELLS;
  const cells = parts.flatMap(([cls, n]) => {
    if (!long) return Array.from({ length: n }, () => h('i', { class: cls }));
    const part = h('i', { class: cls });
    part.style.flexGrow = n;
    return [part];
  });
  return h('span', { class: 'pg kids' }, h('span', { class: `p5${long ? ' long' : ''}`, role: 'img', 'aria-label': text }, cells), h('span', { class: 'pn' }, text));
}

// 目標下拉＋進度格（統籌工作是底下幾件的小條）。有下拉但沒進度格時補一格空的（桌機寬進度格固定寬），各卡的下拉才對齊；沒下拉的卡不補。
// 小條比進度格寬：有下拉時進度格那格照樣留空、小條自己一行（now.css 的 .kids），下拉才跟其他卡對齊。
function goalAndProgress(ctx, rs, job, slot) {
  const sel = goalSelect(ctx, rs, job);
  const kids = kidsBar(job);
  const pg = kids ? null : progress(job, slot);
  return [sel, pg ?? (sel ? h('span', { class: 'pg', 'aria-hidden': 'true' }) : null), kids];
}

// 〔顯示題目〕：打開或收起列下（面板裡是按鈕上面）那題；作答那塊見 quiz.js 的 quizArea。
export function quizToggle(ctx, rs, job) {
  const k = `quiz:${job.id}`;
  const on = ctx.isOpen(k);
  return button(ctx, rs, job, 'B28', on ? '收起題目' : '顯示題目', { cls: 'line', attrs: { 'aria-expanded': String(on) }, local: () => ctx.toggle(k) });
}

export function prBadge(job) {
  const p = prText(job.pr);
  return p ? prTag(job, p, p.text) : null;
}
// PR 那段字：GitHub 的網址點了在新分頁開，其他網址（或沒給）照舊是純字。
export function prTag(job, p, text) {
  const attrs = { class: `pr ${p.cls}`, title: p.title };
  return okLink(job.pr?.url) ? h('a', { ...attrs, href: job.pr.url }, text) : h('span', attrs, text);
}
// 跟著時間走的字：「已等待 3 小時」「40 分鐘沒動」。算不出來回 null（不畫那一格）。
function agoTag(kind, from, now) {
  const text = AGO[kind](from, now);
  return text === null ? null : h('span', { class: 'n', 'data-ago': from, 'data-ago-kind': kind }, text);
}

// 授權膠囊：滑過說它是你哪時勾的、會怎樣（勾選框名稱照畫面上的〔計畫審查通過後直接執行〕〔檢查通過後自動合併〕）。
export const GRANT_TIP = {
  plan: planTip,
  merge: '你勾過「檢查通過後自動合併」：檢查都通過就自動合併，不再問你；你在〔對話〕說的話還沒有 AI 照做、或沒有人看過談定了沒時會先停下',
};
function grantPills(job) {
  const g = job.grants ?? {};
  return [
    g.plan === true ? h('span', { class: 'auth', title: GRANT_TIP.plan(job), 'data-grant': 'plan' }, '已放行') : null,
    // 做到好開著時不看這個勾，照它自己那幾種情況停：留著標示會以為檢查過就一定合。
    g.merge === true && !job.through ? h('span', { class: 'auth', title: GRANT_TIP.merge, 'data-grant': 'merge' }, '已同意合併') : null,
  ];
}

// 麵包屑「上一層 › 這一件」的箭頭；讀螢幕的人聽到「底下的」。
export function chev() {
  return h('svg', { class: 'chev', role: 'img', 'aria-label': '底下的' }, h('use', { href: 'assets/icons.svg#i-chev' }));
}

// 子線前面的「指揮線 ›」：點了總表捲到那件指揮線並亮一下（ctx.reveal；沒給的地方照舊只是字）。
function crumbOf(job, ctx) {
  if (!job.parent?.title) return null;
  if (!ctx?.reveal || !Number.isFinite(job.parent.id)) return h('span', { class: 'crumb' }, job.parent.title, chev());
  return [h('button', { class: 'crumb', type: 'button', title: '在總表找這件指揮線', 'data-crumb-to': job.parent.id, on: { click: () => ctx.reveal(job.parent.id) } }, job.parent.title), chev()];
}

export function tagOf(job) {
  const t = job.stream ?? job.project;
  return t ? h('span', { class: 'tag' }, t) : null;
}

export const JUST_STARTED = '剛開始，AI 還沒回報在做什麼';

// 這件有沒有在重試（`ai.retry` 是物件、第幾次是數字）；後端給的形狀不對就當沒有，照平常畫。
export const retryOf = (job) => {
  const r = job.ai?.retry;
  return r && typeof r === 'object' && Number.isFinite(r.attempt) ? r : null;
};

// 第二行那一句。
export function sentence(job, slot, ctx) {
  const title = job.title ?? '';
  if (slot === 'snoozed') return `${title ? `${title}，` : ''}需要處理（${snoozeText(job.snooze, ctx.tz)}）`;
  if (slot === 'you') return title;
  if (job.state === 'ai_gone') return `上次在做：${job.ai?.doing ?? title}`;
  // 停下了、另一個 AI 還在查原因（查完要你決定才會移到等你組）。
  if (job.state === 'checking') return CHECKING_SAY;
  // 被額度或叫 AI 前的檢查擋住：第二行寫原因（後端給的原文，含幾點自己接著做或怎麼補）。
  if (slot === 'working' && typeof job.ai?.blocked?.raw === 'string') return withCodes(job.ai.blocked.raw);
  // 控制程式自己那格一直回錯、正在重試：寫做哪件事卡住、試了幾次、下次幾點（格式說明「### `ai`」的 `retry`）。
  if (slot === 'working' && retryOf(job)) return retrySentence(job.ai.retry, ctx.now, ctx.tz);
  if (slot === 'waiting') return waitsText(job.waits_for, ctx.tz, job.card?.wait);
  if (slot === 'not_started') return job.approved_waiting_start === true ? '計畫已經核准，要你按〔開始實作〕才動手。' : '';
  if (slot === 'finished') return '';
  // 統籌工作：件數在旁邊的小條，標題已經在第一行，都不重寫。
  if (kidsBar(job)) return job.ai?.doing ?? '';
  const kids = childLine(job.children);
  // 剛開始、AI 還沒回報在做什麼：不再把標題重寫一次（標題已經在第一行）。
  const doing = job.ai?.doing ?? (kids ? '' : JUST_STARTED);
  return kids ? `${kids}。${doing}` : doing;
}

// 第一行右側：等了多久／多久沒動、授權、PR 號、〔⋯〕。
function rightSide(job, slot, ctx, rs) {
  const bits = [];
  if (slot === 'you' || slot === 'snoozed') bits.push(agoTag('waited', job.you?.since, ctx.now));
  else if (job.state === 'ai_gone') bits.push(h('span', { class: 'red' }, 'AI 已停止'));
  else if (slot === 'working' || slot === 'not_started') {
    bits.push(...grantPills(job));
    // 被擋住時還沒叫 AI，「幾分鐘沒動」沒有意義，換成〔等待額度〕／〔AI 未啟動〕。
    const blocked = slot === 'working' ? job.ai?.blocked : null;
    if (blocked && typeof blocked === 'object') bits.push(h('span', { class: 'auth hold', 'data-blocked': blocked.why ?? '' }, blockedLabel(blocked.why)));
    // 重試中：程式一直在動，「幾分鐘沒動」沒有意義，換成〔重試中・第 N 次〕。
    else if (slot === 'working' && retryOf(job)) bits.push(h('span', { class: 'auth retry' }, `重試中・第 ${job.ai.retry.attempt} 次`));
    // AI 正在調查停止原因：做事的 AI 本來就停了，「幾分鐘沒動」沒有意義，換成預計最晚幾點產生結果。
    else if (job.state === 'checking') bits.push(checkingDue(job, ctx.now, ctx.tz));
    else if (slot === 'working') bits.push(agoTag('idle', idleFrom(job.ai), ctx.now));
    if (job.approved_waiting_start === true) bits.push('等待手動開始');
  }
  const moreKey = `more:${job.id}`;
  const more = button(ctx, rs, job, 'B36', null, { attrs: { class: 'more', 'aria-label': '更多：對話、補充模型', 'aria-expanded': String(ctx.isOpen(moreKey)) }, onClick: () => ctx.toggle(moreKey) });
  if (more) more.append(icon('dots', 'more-ic'));
  return h('span', { class: 'right' },
    bits.filter(Boolean).map((b) => (typeof b === 'string' ? h('span', { class: 'n' }, b) : b)),
    prBadge(job), more);
}

// 補資料：是非兩顆；數字、文字一格加〔送出〕。數字只收整數，不是整數不送、旁邊寫一句。
export function factInputs(job, ctx, rs) {
  const d = job.you?.detail ?? {};
  if (d.type === 'bool') {
    return [true, false].map((v) => button(ctx, rs, job, 'B59', v ? '是' : '否', { cls: 'line', key: String(v), input: { value: v }, attrs: { 'data-option': String(v) } }));
  }
  const key = `fact:${job.id}`;
  const isInt = d.type === 'int';
  const value = () => {
    const raw = draft(key).trim();
    if (!raw) return null;
    if (!isInt) return { value: raw };
    if (!/^-?\d+$/.test(raw)) {
      tell(rs, '請輸入整數，例如 3', key);
      return null;
    }
    return { value: Number(raw) };
  };
  const send = button(ctx, rs, job, 'B59', '送出', { cls: '', input: value, draftKeys: [key] });
  if (!send) return [];
  const field = h('input', {
    class: 'fld', type: 'text', inputmode: isInt ? 'numeric' : null, 'aria-label': `需補充的${d.fact ?? '資料'}`,
    placeholder: isInt ? '請輸入數字' : '請輸入內容', value: draft(key), 'data-draft': key, disabled: send.disabled,
    on: { input: (e) => setDraft(key, e.target.value), keydown: (e) => isEnter(e) && send.click() },
  });
  return [field, send];
}

// 等你的各類按鈕（不含〔檢視摘要〕〔稍後提醒〕）。
function youButtons(job, ctx, rs, open) {
  switch (kindOf(job)) {
    case 'choose':
      return objects(askedQuestion(job)?.options).map((o) =>
        button(ctx, rs, job, 'B12', o.recommended ? [o.text, h('em', {}, '建議')] : o.text, { cls: o.recommended ? 'rec' : 'line', key: o.key, input: { key: o.key }, okText: () => `完成：已選擇「${o.text}」`, attrs: { 'data-option': o.key } }));
    case 'missing_fact':
      return factInputs(job, ctx, rs);
    case 'report':
      return [button(ctx, rs, job, 'B27', '標示已讀', { cls: '', action: 'report_seen' }), quizToggle(ctx, rs, job)];
    case 'by_hand': {
      const items = handItems(job);
      if (items.length > 1) {
        const key = `list:${job.id}`;
        return [button(ctx, rs, job, 'B30', open(key) ? '收起清單' : `展開清單（${items.length} 件）`, { always: true, attrs: { 'aria-expanded': String(open(key)) }, onClick: () => ctx.toggle(key) })];
      }
      return [button(ctx, rs, job, 'B29', '標示完成', { cls: '', input: { n: items[0]?.n ?? null } })];
    }
    default:
      return [];
  }
}

export function directionLabel(job) {
  return job.touches_ui === true ? '確認方向，製作示意圖' : job.touches_ui === false ? '確認方向，撰寫計畫' : '確認方向，繼續';
}

// 要你親手做的清單：每件一小列，做好的綠勾；每件的〔標示完成〕送那件的 n。
export function byHandList(job, ctx, rs) {
  return h('div', { class: 'exp' }, handItems(job).map((it) =>
    h('div', { class: `xi${it.done ? ' ok' : ''}` },
      it.done ? icon('done', 'done') : icon('todo', 'todo'),
      h('div', {},
        h('div', { class: 'l2' }, h('span', { class: 'tx' }, it.text), it.done ? h('span', { class: 'n' }, '標示完成') : button(ctx, rs, job, 'B29', '標示完成', { cls: '', key: String(it.n), input: { n: it.n }, attrs: { 'data-item': it.n } }))))));
}

// 〔稍後提醒〕攤開：幾個時間，晚點提醒中的多〔取回〕。不擋住 AI 的（合併、看回報、要你親手做）多「有新動靜再說」：
// 擋住 AI 的照格式說明只收時間（後端也擋），不然 AI 一直停著、這件又不會再變，就永遠回不來。
// fromChange：從晚點提醒那件的〔變更時間〕打開（〔取回〕已經在旁邊，不重複放）；onSet：選好時間成功後再做的事。
export function snoozeArea(job, ctx, rs, { fromChange = false, onSet = null } = {}) {
  const onNews = job.you?.blocks_ai === false;
  const close = () => ctx.isOpen(`snooze:${job.id}`) && ctx.toggle(`snooze:${job.id}`);
  const picks = snoozeChoices(ctx.now, ctx.tz, onNews).map((c, i) =>
    button(ctx, rs, job, 'B11', c.label, {
      cls: 'line', action: 'snooze_set', key: `t${i}`, input: { until: c.until, on_news: c.on_news },
      okText: () => `完成：${snoozeText({ until: c.until, on_news: c.on_news }, ctx.tz)}`, onOk: () => { close(); onSet?.(); },
    }));
  const back = job.state === 'snoozed' && !fromChange ? button(ctx, rs, job, 'B11', '取回', { cls: '', action: 'snooze_clear', key: 'clear', okText: () => '完成：已取回', onOk: close }) : null;
  return h('div', { class: 'exp pick' }, h('span', { class: 'n' }, '稍後提醒時間：'), picks, back);
}

// 〔⋯〕攤開：〔對話〕打開面板的對話分頁；還沒指定模型的多〔補充模型〕（下拉＋〔送出〕）。
function moreArea(job, ctx, rs) {
  const chat = h('button', { class: 'btn ghost sm', type: 'button', on: { click: () => ctx.openJob(job, 'chat') } }, '對話');
  return h('div', { class: 'exp pick' }, chat, modelPick(job, ctx, rs));
}
// 〔補充模型〕：下拉加〔送出〕；沒列 B56 回 null。
export function modelPick(job, ctx, rs) {
  if (!job.buttons?.B56) return null;
  const key = `model:${job.id}`;
  const send = button(ctx, rs, job, 'B56', '送出', { cls: '', input: () => (draft(key) ? { model: draft(key) } : null), draftKeys: [key] });
  return [h('span', { class: 'n' }, '補充模型'), draftSelect(key, '選擇模型', [['sonnet', 'sonnet'], ['opus', 'opus']], { first: '請選擇', disabled: send?.disabled }), send];
}

// 指揮線攤開處：子工作小列，最後寫幾件在上面等你、在晚點提醒。
function childArea(job, ctx) {
  const kids = ctx.children[job.id] ?? [];
  const above = ctx.above[job.id] ?? { you: 0, snoozed: 0 };
  const lines = [];
  if (above.you) lines.push(h('div', { class: 'xi' }, icon('wait', 'wait'), h('div', {}, h('span', { class: 'hd' }, `${above.you} 件在上面「需要處理」`))));
  if (above.snoozed) lines.push(h('div', { class: 'xi' }, icon('wait', 'wait'), h('div', {}, h('span', { class: 'hd' }, `${above.snoozed} 件在稍後提醒`))));
  return h('div', { class: 'exp' }, kids.map((k) => childRow(k, ctx, job)), lines);
}

function hasKids(job, ctx) {
  const a = ctx.above[job.id];
  return (ctx.children[job.id]?.length ?? 0) > 0 || (a && (a.you || a.snoozed));
}

// 不是等你的工作底下那排：開始、開始寫程式、重新開始、授權勾選框。面板底部也用。
export function workButtons(job, slot, ctx, rs) {
  const btns = [];
  if (job.state === 'ai_gone') btns.push(button(ctx, rs, job, 'B34', '重新開始', { cls: '', okText: () => RESTART_OK }));
  else if (slot === 'not_started') {
    if (job.approved_waiting_start === true) btns.push(button(ctx, rs, job, 'B63', '開始實作', { cls: '' }));
    else btns.push(button(ctx, rs, job, 'B33', '開始', { cls: '' }), checkbox(ctx, rs, job, 'B15', '計畫審查通過後直接執行', job.grants?.plan));
  }
  return btns;
}

// 〔做到好〕（B83）：沒開時一顆，按第一下跳出一句寫會發生什麼（浮在按鈕排下面，不推動下一列）；開著時換成「做到好進行中」與〔停止〕。
// 〔停止〕排在那段字後面：送出後原位置變成字，手滑再點一下不會按到它。停下的原因由 throughHeld 寫在按鈕排上面。
export function throughArea(job, ctx, rs) {
  const since = throughSince(job, ctx.tz);
  if (since) {
    const stop = button(ctx, rs, job, 'B83', '停止', { cls: 'line', variant: '停', input: { on: false }, okText: () => '已停止：工作繼續執行，後續各階段仍會等待核准' });
    return [job.through.stopped ? null : h('span', { class: 'thru' }, `做到好進行中（${since}）`), stop];
  }
  const go = button(ctx, rs, job, 'B83', '做到好', { cls: 'line', variant: '做到好', input: { on: true } });
  if (go?.classList.contains('confirm')) {
    const say = h('div', { class: 'due pop' }, throughSure(job));
    say.forCode = 'B83';
    rs.below.push(say);
  }
  return [go];
}

// 做到好停下來的原因：一般列與子工作的小列都用這一句；沒停下回 null。
export function throughHeld(job) {
  return job.through?.stopped ? h('div', { class: 'due' }, h('span', { class: 'thru' }, `做到好已停止：${throughStopText(job.through.stopped)}`)) : null;
}

// 這十類要你拍板的，〔檢視摘要〕寫明點進去要做什麼、改成實心藍；其他照舊〔檢視摘要〕。
// 〔確認方向〕與小修的〔開始〕不放在列上：按下去記成同意的是整份方向全文，要先打開看過才按。只用在總表的列（含晚點提醒裡的）。
export const OPEN_LABEL = { approve_plan: '檢視後核准', merge: '檢視後合併', mockup: '檢視示意圖', first_take: '檢視 AI 回覆', conclusion: '檢視結論', confirm_direction: '檢視後確認', confirm_start: '檢視後開始', scope: '檢視停止原因', ci_files: '檢視後推送', all_done: '檢視後結束' };

// 一件工作的列。slot 是它落在哪一組（board.slotOf；等你組裡是 'you'）。
export function jobRow(job, slot, ctx) {
  const rs = rowState(job.id);
  const open = (k) => ctx.isOpen(k);
  const isYou = slot === 'you' || slot === 'snoozed';
  const kind = isYou ? kindOf(job) : null;
  const l1 = h('div', { class: 'l1' },
    kind ? h('span', { class: `kind${kind === 'failed' || kind === 'unreadable' ? ' f' : ''}` }, KIND_LABEL[kind]) : null,
    h('span', { class: 'hd' }, isYou ? headline(job) : job.title),
    rightSide(job, slot, ctx, rs));
  const l2 = h('div', { class: 'l2' },
    h('span', { class: 'tx' }, tagOf(job), crumbOf(job, ctx), sentence(job, slot, ctx)),
    ...goalAndProgress(ctx, rs, job, slot));
  const extra = [];
  const q = kind === 'choose' ? askedQuestion(job) : null;
  if (q?.due && Number.isFinite(q.due.at)) {
    const def = objects(q.options).find((o) => o.key === q.due.default)?.text;
    extra.push(h('div', { class: 'due' }, q.due.undoable === true && def ? `${clock(q.due.at, ctx.tz)} 前未回覆，將採用「${def}」。` : `${clock(q.due.at, ctx.tz)} 前未回覆會再次提醒，並持續等待。`));
  }
  if (kind === 'choose') extra.push(...answerWaits(job, ctx, rs));
  if (kind === 'missing_fact' && job.you?.detail?.why) extra.push(h('div', { class: 'due' }, job.you.detail.why));
  if (slot === 'working' && retryOf(job)) {
    const r = job.ai.retry;
    // 原文很長（上千字、帶換行）時列上只留三行，全文在〔檢視摘要〕的「阻礙」。
    extra.push(h('div', { class: 'was rt' }, h('span', { class: 'k' }, '錯誤原文'), h('code', { class: 'raw', title: String(r.raw ?? '') }, String(r.raw ?? ''))));
    extra.push(h('div', { class: 'was rt' }, h('span', { class: 'k' }, '最晚'), h('span', {}, retryLast(r, ctx.now, ctx.tz))));
  }
  if (slot === 'finished') {
    if (job.intended) extra.push(h('div', { class: 'was' }, h('span', { class: 'k' }, '原定目標'), h('span', {}, job.intended)));
    if (job.delivered) extra.push(h('div', { class: 'got' }, h('span', { class: 'k' }, '成果'), h('span', {}, job.delivered)));
  }

  const btns = [];
  if (isYou) btns.push(...youButtons(job, ctx, rs, open));
  else btns.push(...workButtons(job, slot, ctx, rs));
  const kidsKey = `kids:${job.id}`;
  if (hasKids(job, ctx)) btns.push(button(ctx, rs, job, 'B30', open(kidsKey) ? '收起子工作' : '展開子工作', { always: true, attrs: { 'aria-expanded': String(open(kidsKey)) }, onClick: () => ctx.toggle(kidsKey) }));
  if (job.kind === 'umbrella' && slot !== 'finished') {
    btns.push(checkbox(ctx, rs, job, 'B16', '子工作計畫審查通過後直接執行', job.grants?.children_plan), checkbox(ctx, rs, job, 'B55', '子工作審查通過後自動合併', job.grants?.children_merge));
  }
  const openLabel = kind && Object.hasOwn(OPEN_LABEL, kind) ? OPEN_LABEL[kind] : null;
  btns.push(button(ctx, rs, job, 'B10', openLabel ?? '檢視摘要', { cls: openLabel ? '' : 'ghost', onClick: () => ctx.openJob(job) }));
  btns.push(...throughArea(job, ctx, rs));
  extra.push(throughHeld(job));
  const snoozeKey = `snooze:${job.id}`;
  const expand = (label) => button(ctx, rs, job, 'B11', label, { cls: 'line', attrs: { 'aria-expanded': String(open(snoozeKey)) }, local: () => ctx.toggle(snoozeKey) });
  // 晚點提醒裡的那件：直接給〔取回〕〔變更時間〕，不用先攤開才找得到。
  const snoozed = slot === 'snoozed';
  const tail = snoozed
    ? [button(ctx, rs, job, 'B11', '取回', { cls: '', action: 'snooze_clear', key: 'clear', okText: () => '完成：已取回' }), expand('變更時間')]
    : isYou ? [expand('稍後提醒')] : [];
  const tails = tail.filter(Boolean);
  const shown = btns.filter(Boolean);
  const pick = pickRow(job, ctx, rs);
  const acts = shown.length || tails.length || rs.whys.size
    ? h('div', { class: 'acts' }, shown, whyLine(rs), rs.res, h('span', { class: 'sp' }), tails)
    : null;
  if (!acts) l1.querySelector('.right').prepend(rs.res);

  const below = [];
  const timeBtn = tails.at(-1);
  if (timeBtn && timeBtn.dataset.button === 'B11' && !timeBtn.disabled && open(snoozeKey)) below.push(snoozeArea(job, ctx, rs, { fromChange: snoozed }));
  if (open(`more:${job.id}`)) below.push(moreArea(job, ctx, rs));
  if (kind === 'by_hand' && handItems(job).length > 1 && open(`list:${job.id}`)) below.push(byHandList(job, ctx, rs));
  if (hasKids(job, ctx) && open(kidsKey)) below.push(childArea(job, ctx));
  if (kind === 'report' && open(`quiz:${job.id}`)) below.push(quizArea({ button, whyLine, ctx, job, rs: rowState(`quiz:${quizOf(ctx.snapshot, job)?.id}`), close: () => ctx.toggle(`quiz:${job.id}`) }));

  return h('div', {
    class: `row${isNew(job, ctx.snapshot) ? ' new' : ''}${ctx.sel === `job:${job.id}` ? ' sel' : ''}${unpicked(job) ? ' need' : ''}`,
    'data-job': job.id, 'data-kind': slot === 'you' ? kind : null, 'data-slot': slot,
  }, stateIcon(job, slot), h('div', {}, l1, l2, extra, rowActs(rs, acts, pick), below));
}

// 指揮線攤開處的一小列：沒有目標下拉；孫工作寫「上一層 › 這一件」；有去處鈕時多一排。後端列了〔做到好〕的（統籌工作底下的）跟一般列同一顆，停下的原因也寫。
function childRow(job, ctx, root) {
  const rs = rowState(job.id);
  const slot = slotOf(job);
  const right = [];
  if (job.state === 'ai_gone') right.push(h('span', { class: 'red' }, 'AI 已停止'));
  else if (job.state === 'checking') right.push(checkingDue(job, ctx.now, ctx.tz));
  else if (slot === 'working') right.push(agoTag('idle', idleFrom(job.ai), ctx.now));
  const say = slot === 'finished'
    ? (job.delivered ? `成果：${job.delivered}` : job.intended ? `原定目標：${job.intended}` : '')
    : sentence(job, slot, ctx);
  const btns = [];
  if (job.state === 'ai_gone') btns.push(button(ctx, rs, job, 'B34', '重新開始', { cls: '', okText: () => RESTART_OK }));
  else if (slot === 'not_started') btns.push(job.approved_waiting_start === true ? button(ctx, rs, job, 'B63', '開始實作', { cls: '' }) : button(ctx, rs, job, 'B33', '開始', { cls: '' }));
  btns.push(...throughArea(job, ctx, rs));
  const shown = btns.filter(Boolean);
  const pick = pickRow(job, ctx, rs);
  return h('div', { class: `xi${isNew(job, ctx.snapshot) ? ' new' : ''}${unpicked(job) ? ' need' : ''}`, 'data-job': job.id, 'data-slot': slot },
    stateIcon(job, slot),
    h('div', {},
      h('div', { class: 'l1' },
        h('span', { class: 'hd' }, job.parent && job.parent.id !== root.id ? [job.parent.title, chev(), job.title] : job.title),
        h('span', { class: 'right' }, right.filter(Boolean).map((b) => (typeof b === 'string' ? h('span', { class: 'n' }, b) : b)), prBadge(job), shown.length ? null : rs.res)),
      h('div', { class: 'l2' }, h('span', { class: 'tx' }, say), kidsBar(job) ?? progress(job, slot)),
      throughHeld(job),
      rowActs(rs, shown.length ? h('div', { class: 'acts' }, shown, whyLine(rs), rs.res) : null, pick)));
}

// 改版報告：一份一列，插在等你組的讀不出來與合併之間；不是工作，沒有主線標籤、進度格、目標下拉、〔稍後提醒〕。
export function revisionRow(rev, ctx) {
  const rs = rowState(`rev:${rev.id}`);
  const n = Number.isFinite(rev.count) ? rev.count : '幾';
  return h('div', { class: `row${ctx.sel === `rev:${rev.id}` ? ' sel' : ''}`, 'data-rev': rev.id, 'data-kind': 'revision' },
    icon('wait', 'wait'),
    h('div', {},
      h('div', { class: 'l1' },
        h('span', { class: 'kind' }, KIND_LABEL.revision),
        h('span', { class: 'hd' }, `步驟表「${typeof rev.title === 'string' && rev.title ? rev.title : rev.table}」更新：${n} 件進行中的工作需更新`),
        h('span', { class: 'right' }, agoTag('waited', rev.since, ctx.now))),
      h('div', { class: 'l2' }, h('span', { class: 'tx' }, `${typeof rev.summary === 'string' && rev.summary.trim() ? `${rev.summary.trim().replace(/。$/, '')}。` : ''}編輯器中的 AI 會代為處理，也可自行操作；處理前，這 ${n} 件沿用舊版執行。`)),
      h('div', { class: 'acts' }, button(ctx, rs, null, 'B10', '檢視摘要', { always: true, onClick: () => ctx.openRev(rev) }), rs.res)));
}

// 沒有所屬工作的系統通知（改版換完寫的那種）：排在等你組「看回報」那類，〔檢視全文〕〔標示已讀〕。
// 〔標示已讀〕跟左欄回報清單那顆同一個身分（scope report:編號），兩處的處理中與結果字一致。
export function noticeRow(note, ctx) {
  const scope = `report:${note.id}`;
  const rs = rowState(scope);
  const full = h('button', { class: 'btn ghost sm', type: 'button', 'data-item': `${note.id}-full`, on: { click: () => ctx.openReport(note.id) } }, '檢視全文');
  const seen = button(ctx, rs, null, 'B27', '標示已讀', { cls: '', list: note.buttons ?? {}, scope, action: 'notice_seen', attrs: { 'data-item': `${note.id}-seen` } });
  return h('div', { class: `row${ctx.sel === scope ? ' sel' : ''}`, 'data-report': note.id, 'data-kind': 'report' },
    icon('wait', 'wait'),
    h('div', {},
      h('div', { class: 'l1' },
        h('span', { class: 'kind' }, KIND_LABEL.report),
        h('span', { class: 'hd' }, typeof note.title === 'string' && note.title ? note.title : `回報 ${note.id}`),
        h('span', { class: 'right' }, agoTag('waited', note.at, ctx.now))),
      typeof note.gist === 'string' && note.gist ? h('div', { class: 'l2' }, h('span', { class: 'tx' }, note.gist)) : null,
      h('div', { class: 'acts' }, full, seen, whyLine(rs), rs.res)));
}

// 新工作的兩格標籤（B32，跟 B31 一起送）：[送出的代號, 畫面上的字]。格式說明「懂多少、要懂到多深」那段的第二份（format-sync 比）。
export const KNOW = [['none', '不熟悉'], ['some', '略有了解'], ['full', '熟悉']];
export const DEPTH = [['skip', '不需了解'], ['gist', '了解重點'], ['edit', '能自行修改'], ['deep', '完整掌握']];
export const KNOW_DEFAULT = 'some';
export const DEPTH_DEFAULT = 'gist';

// 併進可以選哪幾件：本週、還沒決定、以後、暫停的工作，自己除外。
function mergeTargets(job, ctx) {
  return (ctx.snapshot.jobs ?? []).filter((j) => j && j.id !== job.id && ['this_week', 'undecided', 'later', 'paused'].includes(j.place)).map((j) => [String(j.id), j.title]);
}

// 從剩事來的工作按〔放棄〕是「不再執行」時寫的那句（面板的 dropNotes 也用）。
export const DROP_SETTLES = '放棄表示不再執行，「收尾」中對應的遺留事項會一併標記為不處理。';
// 新工作那排〔放棄〕旁邊寫的：從剩事來的才寫，沒有這顆就不寫。
export const newJobNote = (job, snapshot) => (job.buttons?.B31 && fromLeftover(snapshot, job) ? DROP_SETTLES : null);

// 新工作那排：兩格標籤、〔排入本週〕〔延後〕、選要併進哪件的下拉加〔併入〕、〔放棄〕（寫原因，不按兩下）。
// 按了〔併入〕先等 10 秒（後端計時，見格式說明「held」）：這段時間整排換成「8 秒後併入「…」」〔復原〕。
// opts.onOk(action)：成功後再做的事（左欄清單拿來寫「移到哪」）。
export function newJobActs(job, ctx, rs, opts = {}) {
  const wait = mergeHeld(job);
  if (wait) return mergeWait(job, wait, ctx, rs);
  const kKey = `know:${job.id}`;
  const dKey = `depth:${job.id}`;
  const intoKey = `into:${job.id}`;
  const tags = () => ({ know: draft(kKey) || KNOW_DEFAULT, depth: draft(dKey) || DEPTH_DEFAULT });
  const keys = [kKey, dKey, intoKey];
  const done = (action) => `完成：${UNDECIDED_WHERE[action]}`;
  const b31 = (label, action, extra = {}) => button(ctx, rs, job, 'B31', label, { cls: label === '排入本週' ? '' : 'line', action, key: action, input: tags, draftKeys: keys, okText: () => done(action), onOk: () => opts.onOk?.(action), attrs: { 'data-item': String(job.id) }, ...extra });
  const go = b31('排入本週', 'place_this_week');
  const later = b31('延後', 'place_later');
  const drop = b31('放棄', 'place_drop', { variant: '放棄', reason: true });
  const any = go ?? later ?? drop;
  const note = drop && newJobNote(job, ctx.snapshot);
  let into = null;
  if (any) {
    // 先在下拉選要併進哪件（只記下，不送），再按旁邊的〔併入〕才送；沒選時〔併入〕停用。
    // data-item：清單裡有好幾件新工作時，重畫後焦點找回同一件的鈕（面板只認 data-button 會跳到第一件）。
    const pickInto = draftSelect(intoKey, '併入的工作', mergeTargets(job, ctx), {
      first: '請選擇要併入的工作…', disabled: any.disabled,
      onPick: () => {
        if (send) send.disabled = any.disabled || !draft(intoKey);
      },
    });
    pickInto.dataset.item = String(job.id);
    pickInto.dataset.into = 'pick';
    // 沒成功就把下拉退回沒選，同一件才能再選一次。
    const send = b31('併入', 'job_merge_into', {
      input: () => (draft(intoKey) ? { into: Number(draft(intoKey)), ...tags() } : null),
      onOk: () => opts.onOk?.('job_merge_into'),
      onBad: () => setDraft(intoKey, ''),
    });
    if (send && !draft(intoKey)) send.disabled = true;
    into = [pickInto, send];
  }
  return [
    h('span', { class: 'n' }, '目前熟悉程度'), draftSelect(kKey, '目前熟悉程度', KNOW, { def: KNOW_DEFAULT, disabled: any?.disabled }),
    h('span', { class: 'n' }, '希望了解程度'), draftSelect(dKey, '希望了解程度', DEPTH, { def: DEPTH_DEFAULT, disabled: any?.disabled }),
    go, later, into, drop, note ? h('span', { class: 'dropnote' }, note) : null,
  ];
}

// 等你決定去留的新工作：攤開處一小列，標題、建立日期、主線標籤、兩格標籤、〔排入本週〕〔延後〕〔併入…〕〔放棄〕。
export function newJobRow(job, ctx) {
  const rs = rowState(job.id);
  const acts = newJobActs(job, ctx, rs);
  return h('div', { class: `xi${isNew(job, ctx.snapshot) ? ' new' : ''}`, 'data-job': job.id, 'data-slot': 'new' },
    icon('q', 'q'),
    h('div', {},
      h('div', { class: 'l1' }, h('span', { class: 'hd' }, job.title), h('span', { class: 'right' }, h('span', { class: 'n' }, `${clock(job.created_at, ctx.tz)} 開的`))),
      h('div', { class: 'l2' }, h('span', { class: 'tx' }, tagOf(job))),
      rowActs(rs, h('div', { class: 'acts' }, acts, whyLine(rs), rs.res))));
}

// 選了題目選項、還在等 10 秒的那幾筆：每筆一行「已選擇「X」（題目），8 秒後送出〔復原〕」（總表那列與面板共用）。
// 倒數字每秒由 main.js 照 data-until 換；按鈕清單沒有 B74（例如網頁按鈕關著）時只剩字。
// key 用那筆的編號：兩題同時在等時兩顆〔復原〕各自記送出狀態，焦點也找得回同一顆。
export function answerWaits(job, ctx, rs) {
  return answerHeld(job).map((x) => {
    const { pick, question } = answerLine(job, x);
    return h('div', { class: 'due', 'data-held-id': String(x.id) },
      `已選擇「${pick}」（${question}），`,
      h('span', { class: 'undo' },
        h('span', { class: 'held', 'data-until': String(x.until), 'data-held': 'answer' }, answerLeft(x.until, ctx.now)),
        button(ctx, rs, job, 'B74', '復原', { cls: 'line', key: String(x.id), input: { held: x.id }, attrs: { 'data-item': `${job.id}-undo-${x.id}` }, okText: () => '完成：已復原，可重新選擇' })));
  });
}

// 〔併入〕還在等 10 秒的那件：倒數的字（每秒由 main.js 照 data-until 換）與〔復原〕。
// 要併進的那件從整包找標題；找不到寫編號。
function mergeWait(job, wait, ctx, rs) {
  const id = wait.input?.into;
  const into = (ctx.snapshot.jobs ?? []).find((j) => j?.id === id)?.title ?? `#${id}`;
  return [
    h('span', { class: 'held', 'data-until': String(wait.until), 'data-into': into }, heldText(wait.until, ctx.now, into)),
    button(ctx, rs, job, 'B66', '復原', { cls: 'line', attrs: { 'data-item': `${job.id}-undo` }, okText: () => '完成：已復原，未併入' }),
  ];
}
