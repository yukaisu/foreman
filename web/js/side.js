// 左欄：最上面本週目標（每個做完幾件）；各類幾件（件數都由 lists.js 的 countOf 算）、有新的加黃點；
// 每週那段的〔週規劃〕〔週回顧〕在整包列了 B68、B69 時是會送出的按鈕，今天該亮的那個加黃點，在那個模式裡時框起來。
// 寬 640 以下左欄收起，〔選單〕上的黃點代替；按〔選單〕右側面板打開整個左欄（openMenu），點一項換成那類清單。
// 每一項按了在右側面板打開那類清單（lists.js），件數跟清單第一個分頁同一串算；整包沒有那類的欄位時不寫數、按了寫「還沒接上」。
import { h, fill, icon } from './dom.js';
import { isNew, pressable } from './rules.js';
import { goalCounts, goalShorts } from './week.js';
import { ago, goalDone, resetLabel, spanLabel, whenLabel, whyText } from './text.js';
import { press, resultFor } from './act.js';
import { NOT_YET } from './topbar.js';
import { countOf, listDot, openList, openListKey } from './lists.js';
import { closePanel, openPanel } from './panel.js';

const $ = (id) => document.getElementById(id);
// 額度那塊寫時刻用的時區：renderSide 每次從 main.js 帶進來；手機〔選單〕那份沿用上次的。
let zone = 'Asia/Taipei';

const SECTIONS = [
  ['去處', [
    { place: 'undecided', name: '還沒決定', short: '未定', ic: 'q' },
    { place: 'later', name: '以後', short: '以後', ic: 'later' },
    { place: 'paused', name: '暫停', short: '暫停', ic: 'pause' },
    { place: 'done', name: '做完', short: '做完', ic: 'done' },
    { place: 'dropped', name: '放棄', short: '放棄', ic: 'drop' },
    { key: 'notes', name: '記下的事', short: '記下', ic: 'note', list: 'notes', at: 'at' },
  ]],
  ['看過的東西', [{ key: 'reports', name: '回報', short: '回報', ic: 'report' }, { key: 'digest', name: '每日整理', short: '整理', ic: 'digest' }]],
  ['學的', [{ key: 'quiz', name: '考題', short: '考題', ic: 'quiz' }, { key: 'course', name: '可以上的課', short: '課程', ic: 'course' }]],
  ['檢討與試行', [{ key: 'checks', name: '檢討與試行', short: '檢討', ic: 'check', list: 'checks', at: 'since' }]],
  ['每週', [
    { key: 'plan', name: '週規劃', short: '規劃', ic: 'plan', mode: 'planning', modeText: '規劃中', code: 'B68', action: 'week_plan_open', nudge: 'plan' },
    { key: 'review', name: '週回顧', short: '回顧', ic: 'retro', mode: 'review', modeText: '回顧中', code: 'B69', action: 'week_review_open', nudge: 'review' },
  ]],
];

// 哪幾個去處有一件「新的」。
export function placesWithNew(snapshot) {
  const out = new Set();
  for (const j of snapshot?.jobs ?? []) if (j && isNew(j, snapshot)) out.add(j.place);
  return out;
}

const list = (s, key) => (Array.isArray(s?.[key]) ? s[key].filter((x) => x && typeof x === 'object') : []);

// 記下的事、檢討與試行：有一則比上次〔全部看過〕新的就加黃點。
function freshIn(s, key, at) {
  const seen = Number.isFinite(s.last_seen_all_at) ? s.last_seen_all_at : -Infinity;
  return list(s, key).some((x) => Number.isFinite(x[at]) && x[at] > seen);
}

// 規劃中按〔週規劃〕：打開挑選欄（挑選欄那邊註冊；沒註冊就什麼都不做）。
let onPlanEntry = null;
export function setPlanEntry(fn) {
  onPlanEntry = fn;
}

const dot = (label = '有新的') => h('span', { class: 'dot', role: 'img', 'aria-label': label });
// 左欄收成窄條時取代圖示的兩個字（平常藏起來；讀螢幕的人照樣聽名稱，這格不念）。
const short = (text) => h('span', { class: 'sh', 'aria-hidden': 'true' }, text);

// 點本週目標：總表只看那個目標的工作（main.js 交進來；current() 是現在只看的條件，toggle(id) 切換）。
let goalFilter = { current: () => null, toggle: null };
export function setGoalFilter(f) {
  goalFilter = { ...goalFilter, ...f };
}

// 左欄的內容（本週目標、各段各項、最下面那行結果字）：左欄與手機〔選單〕面板共用。
// inMenu 為 true 時是選單面板裡那份：點一項打開的清單標題前面多一段「選單」，不標選中。
export function sideEntries(view, { inMenu = false } = {}) {
  const s = view.snapshot;
  const fresh = placesWithNew(s);
  const res = h('p', { class: 'res', 'aria-live': 'polite' });

  const entry = (e) => {
    const inMode = e.mode && s.mode === e.mode;
    if (e.code) return weekEntry(view, e, inMode, res, dot);
    const lk = e.place ?? e.key;
    const isNewHere = e.place ? fresh.has(e.place) : e.list ? freshIn(s, e.list, e.at) : listDot(s, lk);
    const c = countOf(s, lk);
    const n = c === null ? '' : String(c);
    return h('button', {
      class: 'ent', type: 'button', title: e.name,
      'data-entry': lk, 'data-place': e.place ?? null, 'data-list': e.list ?? null, 'data-new': isNewHere ? 'yes' : null,
      'aria-current': !inMenu && openListKey() === lk ? 'true' : null,
      on: { click: () => (c === null ? fill(res, `${e.name}：${NOT_YET}`) : openList(lk, { fresh: true, fromMenu: inMenu })) },
    },
    icon(e.ic),
    short(e.short),
    h('span', { class: 'nm' }, e.name),
    h('span', { class: 'n' }, n),
    isNewHere ? dot() : h('span'));
  };
  return [goalSection(s, inMenu), SECTIONS.map(([title, items]) => h('div', { class: 'sec' }, h('span', { class: 'n' }, title), items.map(entry))), quotaSection(s, view.now), res];
}

// 左欄任何一項有黃點：寬 640 以下〔選單〕上加黃點。
export function sideHasNew(s) {
  return [...placesWithNew(s)].some((p) => p !== 'this_week') || freshIn(s, 'notes', 'at') || freshIn(s, 'checks', 'since')
    || ['reports', 'digest', 'quiz'].some((k) => listDot(s, k)) || ['plan', 'review'].includes(s.week?.nudge);
}

export function renderSide(view, timeZone = zone) {
  zone = timeZone;
  fill($('side'), sideEntries(view));
  // 寬 640 以下左欄收起：〔選單〕上的黃點表示左欄有新的。
  const menu = $('menu');
  menu.querySelector('.dot')?.remove();
  if (sideHasNew(view.snapshot)) menu.append(dot('左欄有新的'));
}

// 手機〔選單〕：右側面板（寬 640 以下佔滿全寬）打開整個左欄；點一項換成那類清單，標題「選單 › 以後」，點「選單」回來。
export function openMenu(view) {
  const spec = () => (view.snapshot ? { crumbs: ['選單'], tabs: null, body: () => h('div', { class: 'mside', 'data-menu': 'yes' }, sideEntries(view, { inMenu: true })), foot: () => null } : null);
  if (!spec()) return;
  openPanel({ ...spec(), key: 'menu', tab: null, back: null, refresh: spec });
}

// 額度：每個帳號一塊——名字與停到幾點、每段用了幾成（條＋百分比）與幾點重算、多久前讀到。整包沒有帳號就不畫。
// 停著的那幾個字與用滿的條是黃的（跟〔等額度〕同色），其他照平常的藍。左欄收成窄條時整塊藏起來。
function quotaSection(s, now) {
  const accounts = list(s, 'accounts').filter((a) => typeof a.account === 'string');
  if (!accounts.length) return null;
  return h('div', { class: 'sec quota', 'data-sec': 'quota' }, h('span', { class: 'n' }, '額度'), accounts.map((a) => account(a, now)));
}

// 「13:00 重算」「12/12（六）重算」：時刻後面空一格，全形括號後面不空。
function resetText(at, now) {
  const t = resetLabel(at, now, zone);
  return `${t}${/\d$/.test(t) ? ' ' : ''}重算`;
}

function account(a, now) {
  const st = a.stopped && typeof a.stopped === 'object' ? a.stopped : null;
  const state = !st ? null : Number.isFinite(st.until) ? `停到 ${whenLabel(st.until, now, zone)}` : '停著，等你看';
  const spans = Array.isArray(a.usage) ? a.usage.filter((u) => u && Number.isFinite(u.used)) : [];
  return h('div', { class: 'acct', 'data-account': a.account },
    h('div', { class: 'ah' }, h('b', {}, a.account), state ? h('span', { class: 'hold-tx' }, state) : null),
    spans.map((u) => {
      const name = spanLabel(u.span);
      const fill = h('i', {});
      // 寬度用 CSSOM 設（網頁的安全設定不准寫在 style 屬性裡）；超過 100% 的照 100% 畫、字照實寫。
      fill.style.width = `${Math.min(Math.max(u.used, 0), 100)}%`;
      return h('div', { class: 'qr' },
        h('span', { class: 'qk' }, name),
        h('span', { class: `bar${u.used >= 100 ? ' full' : ''}`, role: 'img', 'aria-label': `${name}用了 ${u.used}%` }, fill),
        h('span', { class: 'qv' }, `${u.used}%`),
        h('span', { class: 'qt' }, Number.isFinite(u.resets_at) ? resetText(u.resets_at, now) : '重算時間沒給'));
    }),
    Number.isFinite(a.read_at) ? h('div', { class: 'qt' }, `${ago(a.read_at, now)}讀到`) : null);
}

// 本週目標：每個一行，名稱、下一行「做完 x／共 y」；左欄收成窄條時只剩兩個字（目標字的前兩個字）與「x／y」。
// 點一個目標：總表只看掛在它底下的工作，那格框起來；再點一次回到全部。手機〔選單〕裡點，先收起選單才看得到總表。
function goalSection(s, inMenu) {
  const goals = list(s.week ?? {}, 'goals').filter((g) => Number.isFinite(g.id));
  if (!goals.length) return null;
  const counts = goalCounts(s);
  const shorts = goalShorts(goals);
  const only = goalFilter.current();
  return h('div', { class: 'sec', 'data-sec': 'goals' }, h('span', { class: 'n' }, '本週目標'),
    goals.map((g) => {
      const c = counts.get(g.id);
      const on = only?.kind === 'goal' && only.id === g.id;
      // 點了整欄重畫：焦點還給新畫的同一格（鍵盤使用者不掉到頁首）；手機選單裡點的，選單已經收起，焦點留給總表。
      const click = () => {
        if (inMenu) closePanel();
        goalFilter.toggle?.(g.id);
        if (!inMenu) document.querySelector(`#side [data-goal="${g.id}"]`)?.focus();
      };
      return h('button', { class: 'ent goal', type: 'button', title: g.text ?? '', 'data-goal': g.id, 'aria-pressed': String(on), on: { click } },
        icon('goal'),
        short(shorts.get(g.id)),
        h('span', { class: 'nm' }, g.text ?? ''),
        h('span', { class: 'n' }, h('span', { class: 'lg' }, goalDone(c)), h('span', { class: 'st' }, `${c?.done ?? 0}／${c?.total ?? 0}`)));
    }));
}

// 〔週規劃〕〔週回顧〕：整包列了這顆就照能不能按畫；在那個模式裡時框起來、寫模式名、按了不送；
// 兩樣都不是（例如規劃中的〔週回顧〕）畫成停用的入口。入口一律畫。
function weekEntry(view, e, inMode, res, dot) {
  const s = view.snapshot;
  const b = s.buttons && Object.hasOwn(s.buttons, e.code) ? s.buttons[e.code] : undefined;
  const state = pressable({ up: view.transport === 'up', snapshot: s, button: b });
  const lit = s.week?.nudge === e.nudge;
  const disabled = !inMode && !(state?.can);
  const click = () => {
    if (inMode) {
      if (e.mode === 'planning' && onPlanEntry) onPlanEntry();
      return;
    }
    // 先收起面板：面板打開時左欄收成窄條、結果字藏起來；進規劃、回顧整頁會換，面板開著也沒意義。
    closePanel();
    press({ code: e.code, action: e.action, job: null, check: b?.check ?? null, input: null, scope: e.code });
  };
  // 按過的結果字（處理中、完成、沒成功）寫在左欄最下面那行。
  const r = resultFor(e.code);
  if (r) fill(res, `${e.name}：${r.text}`);
  return h('button', {
    class: `ent${inMode ? ' cur' : ''}`, type: 'button', title: state && !state.can ? `${e.name}（${whyText(state.why)}）` : e.name,
    'data-entry': e.key, 'data-button': inMode ? null : e.code, 'data-mode': inMode ? e.mode : null, 'data-new': lit ? 'yes' : null,
    disabled, on: { click },
  },
  icon(e.ic),
  short(e.short),
  h('span', { class: 'nm' }, e.name),
  h('span', { class: 'n' }, inMode ? e.modeText : ''),
  lit ? dot('今天該做') : h('span'));
}
