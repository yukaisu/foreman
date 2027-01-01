// 總表上面的摘要行：今天早會稿一行；規劃中、回顧中多一行寫那個模式的內容。
// 數字怎麼算在 week.js、句子怎麼組在 text.js，這裡只把結果放上畫面。summaryRows 可以重複呼叫（按鈕成功後重畫）。
import { h, fill, icon } from './dom.js';
import { button, isEnter, rowState, whyLine } from './rows.js';
import { planLine, reviewLine, staleLater, standupParts, standupText } from './week.js';
import {
  CHECK_KIND, monthDay, planSentence, whyText, reviewSentence, RULE_LABEL, standupHead, STANDUP_PART, unpickedNote,
} from './text.js';
import { draft, press, setDraft } from './act.js';
import { openList } from './lists.js';
import { NOT_YET } from './topbar.js';

// 畫面自己的狀態：早會稿攤開沒、正在改哪一句。
const ui = { open: false, editing: null };

// 模式那行按鈕的停用原因：上面的句子真的寫了「還有幾件沒選」時，那句不再寫一次；其他原因照寫。
const modeActs = (rs, said) => {
  if (said) rs.whys.delete(whyText('needs_pick'));
  return h('div', { class: 'acts' }, whyLine(rs), rs.res);
};
// onStrong：粗字那段變成按得動的（回顧中「還有 N 件沒選去處」點了總表只看那幾件）。
const sentence = ({ lead, strong, tail }, cls, onStrong = null) => h('span', { class: 'say' }, lead,
  strong ? (onStrong ? h('button', { class: `lk ${cls}`, type: 'button', 'data-only-pick': 'unpicked', title: '總表只看這幾件', on: { click: onStrong } }, strong) : h('b', { class: cls }, strong)) : null, tail);

// env：{view, tz, ctx, redraw, reveal, setOnly}。reveal(jobId) 在總表找那件並捲過去，找不到回 false；setOnly(條件) 總表只看某幾件。
export function summaryRows(env) {
  const s = env.view.snapshot;
  const rows = [standupRow(env)];
  if (s.mode === 'planning') rows.push(planningRow(env));
  if (s.mode === 'review') rows.push(reviewRow(env));
  return rows;
}

// ---- 今天早會稿 ----

function standupRow(env) {
  const { ctx, tz } = env;
  const st = ctx.snapshot.standup;
  const toggle = st
    ? button(ctx, null, null, 'B05', ui.open ? '收起' : '展開', { always: true, attrs: { 'aria-expanded': String(ui.open) }, onClick: () => { ui.open = !ui.open; stopEditing(); env.redraw(); } })
    : null;
  return h('div', { class: 'sumrow', 'data-sum': 'standup' },
    h('div', { class: 'sh' }, h('b', {}, '今天早會稿'), h('span', { class: 'n' }, 'standup' in ctx.snapshot ? standupHead(st, tz) : NOT_YET), h('span', { class: 'btns' }, toggle)),
    st && ui.open ? standupBody(env, st) : null);
}

function standupBody(env, st) {
  const { ctx } = env;
  const copyRes = h('span', { class: 'res', 'aria-live': 'polite' });
  const copy = h('button', { class: 'btn ghost sm', type: 'button', 'data-act': 'copy', on: { click: async () => {
    try {
      await navigator.clipboard.writeText(standupText(st));
      fill(copyRes, '複製好了');
      copyRes.className = 'res ok';
    } catch {
      fill(copyRes, '沒成功：瀏覽器不讓複製');
      copyRes.className = 'res bad';
    }
  } } }, '複製');
  const pageRs = rowState(null);
  const parts = standupParts(st).map((sec) => h('div', { class: 'sus', 'data-stream': sec.stream },
    h('div', { class: 'sut' }, sec.stream),
    sec.parts.map((p) => h('div', { class: 'sup' },
      h('div', { class: 'n' }, STANDUP_PART[p.part] ?? '其他'),
      p.lines.map((l) => standupLine(env, st, l, pageRs))))));
  return h('div', { class: 'exp sub' },
    h('div', { class: 'acts' }, copy, copyRes, whyLine(pageRs)),
    parts);
}

// 正在改的那句收起：打到一半的字一起清掉，下次〔改〕從後端的原句開始。
function stopEditing() {
  if (ui.editing) setDraft(ui.editing, '');
  ui.editing = null;
}

function standupLine(env, st, l, pageRs) {
  const { ctx } = env;
  // 鍵帶那份早會稿的編號：明天換一份新稿，昨天沒存的字不會跑進同號的句子。
  const key = `line:${st.id}:${l.n}`;
  const rs = rowState(key);
  const where = h('span', { class: 'res', 'aria-live': 'polite' });
  if (ui.editing === key) {
    // 打到一半的字存在 act.js（重畫時照鍵填回）；存好了收起輸入框。Enter 等於按〔存〕。
    const save = button(ctx, rs, null, 'B06', '存', {
      cls: '', action: 'standup_edit', key: 'standup_edit', scope: key, draftKeys: [key], input: () => ({ line: l.n, text: box.value }),
      onOk: () => { ui.editing = null; },
    });
    const box = h('input', {
      class: 'fld', value: draft(key) || (l.text ?? ''), 'aria-label': `改第 ${l.n} 句`, 'data-draft': key,
      on: { input: (e) => setDraft(key, e.target.value), keydown: (e) => isEnter(e) && save && !save.disabled && save.click() },
    });
    const cancel = h('button', { class: 'btn ghost sm', type: 'button', on: { click: () => { stopEditing(); env.redraw(); } } }, '取消');
    return h('div', { class: 'sul', 'data-line': l.n, 'data-to': l.job ?? null }, h('div', { class: 'ln' }, box, save, cancel, rs.res));
  }
  // 〔改〕只在畫面上換成輸入框，按〔存〕才送：能不能按照 B06，按了不送。
  const probe = button(ctx, rs, null, 'B06', '改', { action: 'standup_edit' });
  const editBtn = probe ? h('button', { class: probe.className, type: 'button', 'data-button': 'B06', 'data-action': 'standup_edit', disabled: probe.disabled, on: { click: () => {
    stopEditing();
    ui.editing = key;
    env.redraw();
    document.querySelector(`[data-sum="standup"] [data-draft="${key}"]`)?.focus();
  } } }, '改') : null;
  const drop = button(ctx, rs, null, 'B06', '不放', { action: 'standup_drop_line', key: 'standup_drop_line', scope: key, input: () => ({ line: l.n }) });
  for (const w of rs.whys) pageRs.whys.add(w);
  const say = Number.isFinite(l.job)
    ? h('button', { class: 'lt', type: 'button', title: '在總表找這件', on: { click: () => { fill(where, env.reveal(l.job) ? '' : '這件不在本週總表'); } } }, l.text ?? '')
    : h('span', { class: 'lt' }, l.text ?? '');
  return h('div', { class: 'sul', 'data-line': l.n, 'data-to': l.job ?? null }, say, h('span', { class: 'acts' }, editBtn, drop, rs.res, where));
}

// ---- 規劃中 ----

function planningRow(env) {
  const { ctx, tz } = env;
  const s = ctx.snapshot;
  const line = planLine(s);
  const rs = rowState('mode');
  const btns = [
    button(ctx, rs, null, 'B40', '先存著', { action: 'week_plan_save', scope: 'mode' }),
    button(ctx, rs, null, 'B41', '全部開始', { cls: '', action: 'week_start_all', scope: 'mode' }),
    button(ctx, rs, null, 'B42', '排好，先不開工', { action: 'week_plan_done', scope: 'mode' }),
  ];
  const note = unpickedNote(line);
  return h('div', { class: 'sumrow mode', 'data-sum': 'mode' },
    h('div', { class: 'sh' }, h('b', {}, '規劃中'), sentence(planSentence(line, tz), 'hl'), h('span', { class: 'btns' }, btns)),
    note ? h('div', { class: 'warn', 'data-warn': 'unpicked' }, note) : null,
    modeActs(rs, !!note),
    s.week ? goalEditor(env) : null);
}

// 在目標框按 Enter 送出：送出中框會停用、焦點掉到頁面最外層，送完（不論成敗）還給同一格；那段時間使用者去了別處就不還。
let refocusGoal = null;

function goalEditor(env) {
  const { ctx } = env;
  const goals = (Array.isArray(ctx.snapshot.week?.goals) ? ctx.snapshot.week.goals : []).filter((g) => g && Number.isFinite(g.id));
  const rows = goals.map((g) => {
    const scope = `goal:${g.id}`;
    const same = (v) => !v.trim() || v === (g.text ?? '');
    const rs = rowState(scope);
    const del = button(ctx, rs, null, 'B43', '刪掉', { action: 'goal_remove', key: 'goal_remove', scope, input: () => ({ goal: g.id }) });
    // 改字：按〔存〕或 Enter 才送，離開框不送（離開就送會把下一下點擊與 Tab 後打的字吃掉）。
    // 〔存〕只在字跟原本不一樣、也不是空白時出現（空白按了不會送）；打到一半的字存在 act.js，送成功才清。
    const save = button(ctx, rs, null, 'B43', '存', {
      action: 'goal_edit', key: 'goal_edit', scope, draftKeys: [scope], input: () => (box.value.trim() && box.value !== (g.text ?? '') ? { goal: g.id, text: box.value } : null),
    });
    const box = h('input', {
      class: 'fld', value: draft(scope) || (g.text ?? ''), 'aria-label': '本週目標', 'data-draft': scope, disabled: !del || del.disabled || !save || save.disabled,
      on: {
        input: (e) => {
          setDraft(scope, e.target.value);
          if (save) save.hidden = same(e.target.value);
        },
        keydown: (e) => {
          if (isEnter(e) && save && !save.disabled && !save.hidden) {
            refocusGoal = scope;
            // 送出中使用者按了別的鍵（Tab 走開）或點了別處：送完就不還焦點。這次 Enter 的事件已經過了
            // document 那一層，掛上去只會接到下一下。重畫會換掉整頁的元素，不能靠送完時焦點在哪判斷。
            const forget = () => {
              if (refocusGoal === scope) refocusGoal = null;
            };
            document.addEventListener('keydown', forget, { capture: true, once: true });
            document.addEventListener('pointerdown', forget, { capture: true, once: true });
            save.click();
          }
        },
      },
    });
    if (save) save.hidden = same(box.value);
    if (refocusGoal === scope && !box.disabled) {
      refocusGoal = null;
      queueMicrotask(() => box.isConnected && box.focus());
    }
    return h('div', { class: 'gl', 'data-goal': g.id }, icon('goal'), box, save, del, rs.res);
  });
  const rs = rowState('goal:new');
  const box = h('input', {
    class: 'fld', placeholder: '再寫一個目標（一週 3～5 個）', 'aria-label': '再寫一個目標', value: draft('goal:new'), 'data-draft': 'goal:new',
    on: { input: (e) => setDraft('goal:new', e.target.value) },
  });
  const add = button(ctx, rs, null, 'B43', '加上', { action: 'goal_add', scope: 'goal:new', draftKeys: ['goal:new'], input: () => (box.value.trim() ? { text: box.value.trim() } : null) });
  if (add?.disabled) box.disabled = true;
  rows.push(h('div', { class: 'gl' }, icon('goal'), box, add, rs.res));
  return h('div', { class: 'exp goals' }, rows, whyLine(rs));
}

// ---- 回顧中 ----

function reviewRow(env) {
  const { ctx, tz } = env;
  const s = ctx.snapshot;
  const rs = rowState('mode');
  const close = button(ctx, rs, null, 'B45', '收工', { cls: '', action: 'week_review_close', scope: 'mode' });
  const line = reviewLine(s);
  const items = [];
  if (s.week) items.push(summaryItem(env));
  for (const c of Array.isArray(s.checks) ? s.checks : []) if (c && typeof c === 'object') items.push(checkItem(env, c));
  const stale = staleLater(s, env.view.now);
  if (stale > 0) {
    const r = rowState(null);
    items.push(h('div', { class: 'xi', 'data-item': 'stale-later' }, icon('later'),
      h('div', {},
        h('div', { class: 'l1' }, h('span', { class: 'hd' }, `延後裡放超過四週的 ${stale} 件`)),
        h('div', { class: 'l2' }, h('span', { class: 'tx' }, '一樣每件選去處：留在延後、放進本週或放棄。')),
        h('div', { class: 'acts' }, button(ctx, r, null, 'B10', '檢視摘要', { always: true, onClick: () => openList('later', { fresh: true }) }), r.res))));
  }
  return h('div', { class: 'sumrow rv', 'data-sum': 'mode' },
    h('div', { class: 'sh' }, h('b', {}, '回顧中'), sentence(reviewSentence(line, tz), 'hl', env.setOnly ? () => env.setOnly({ kind: 'unpicked' }) : null), h('span', { class: 'btns' }, close)),
    modeActs(rs, line?.unpicked > 0),
    items.length ? h('div', { class: 'exp' }, items) : null);
}

function summaryItem(env) {
  const { ctx } = env;
  const rs = rowState('B46');
  const b = button(ctx, rs, null, 'B46', '存', { action: 'week_summary_edit', scope: 'B46', draftKeys: ['B46'], input: () => ({ text: box.value }) });
  // 按〔存〕才送，離開框不送；打到一半的字存在 act.js，送成功才清。
  const box = h('textarea', {
    class: 'fld sumtext', 'aria-label': '本週摘要', 'data-draft': 'B46', disabled: !b || b.disabled,
    on: { input: (e) => setDraft('B46', e.target.value) },
  }, draft('B46') || (ctx.snapshot.week.summary ?? ''));
  return h('div', { class: 'xi', 'data-item': 'summary' }, icon('note'),
    h('div', {},
      h('div', { class: 'l1' }, h('span', { class: 'hd' }, '本週摘要'), h('span', { class: 'right n' }, '系統先寫好，直接改')),
      box,
      h('div', { class: 'acts' }, b, whyLine(rs), rs.res)));
}

// 檢討建議、試行規則一項（回顧中那段與左欄「檢討與試行」清單共用）。inList 為 true 時是清單裡那份：
// 不畫〔檢視摘要〕（它就是打開這份清單）、標題不寫種類（清單的段標寫了）、加 data-row="checks:<編號>"。
// onOk(action) 是任何一顆送出成功後再做的事（清單拿來在最上面寫結果字）。
export function checkItem(env, c, { inList = false, onOk = null } = {}) {
  const { ctx, tz } = env;
  const scope = `check:${c.id}`;
  const rs = rowState(scope);
  const list = c.buttons && typeof c.buttons === 'object' ? c.buttons : {};
  const btns = [];
  const ok = (a) => (onOk ? () => onOk(a) : undefined);
  if (c.kind === 'suggestion') {
    btns.push(button(ctx, rs, null, 'B27', '標示已讀', { cls: '', list, scope, action: 'suggestion_seen', input: () => ({ item: c.id }), onOk: ok('suggestion_seen') }));
    btns.push(button(ctx, rs, null, 'B54', '變成工作', { cls: 'line', list, scope, action: 'suggestion_to_job', key: 'suggestion_to_job', input: () => ({ item: c.id }), onOk: ok('suggestion_to_job') }));
  } else {
    for (const a of Array.isArray(c.actions) ? c.actions : []) {
      if (!Object.hasOwn(RULE_LABEL, a)) continue;
      btns.push(button(ctx, rs, null, 'B47', RULE_LABEL[a], { cls: a === 'rule_enforce' ? '' : 'line', list, scope, action: a, key: a, input: () => ({ rule: c.id }), onOk: ok(a) }));
    }
  }
  if (!inList) btns.push(button(ctx, rs, null, 'B10', '檢視摘要', { always: true, onClick: () => openList('checks', { fresh: true }) }));
  const kind = Object.hasOwn(CHECK_KIND, c.kind) ? CHECK_KIND[c.kind] : '檢討與試行';
  return h('div', { class: `xi${inList ? ' card' : ''}`, 'data-check': c.id, 'data-kind': c.kind, 'data-row': inList ? `checks:${c.id}` : null },
    icon('check'),
    h('div', {},
      h('div', { class: 'l1' }, h('span', { class: 'hd' }, inList ? c.title ?? '' : `${kind}：${c.title ?? ''}`),
        Number.isFinite(c.until) ? h('span', { class: 'right' }, h('span', { class: 'n' }, `記錄到 ${monthDay(c.until, tz)}`)) : null),
      c.text ? h('div', { class: 'l2' }, h('span', { class: 'tx' }, c.text)) : null,
      h('div', { class: 'acts' }, btns.filter(Boolean), whyLine(rs), rs.res)));
}
