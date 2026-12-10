// 左欄：各去處幾件、有新的加黃點；每週那段在規劃中、回顧中時框起來。寬 640 以下左欄收起，〔選單〕上的黃點代替。
// 件數只有去處五項寫得出來；記下的事、回報這幾項格式還沒有資料，只畫名稱。點任一項都寫「還沒接上」（面板是之後的改動）。
import { h, fill, icon } from './dom.js';
import { placeCounts } from './board.js';
import { isNew } from './rules.js';
import { NOT_YET } from './topbar.js';

const $ = (id) => document.getElementById(id);

const SECTIONS = [
  ['去處', [
    { place: 'undecided', name: '還沒決定', ic: 'q' },
    { place: 'later', name: '以後', ic: 'later' },
    { place: 'paused', name: '暫停', ic: 'pause' },
    { place: 'done', name: '做完', ic: 'done' },
    { place: 'dropped', name: '放棄', ic: 'drop' },
    { key: 'notes', name: '記下的事', ic: 'note' },
  ]],
  ['看過的東西', [{ key: 'reports', name: '回報', ic: 'report' }, { key: 'digest', name: '每日整理', ic: 'digest' }]],
  ['學的', [{ key: 'quiz', name: '考題', ic: 'quiz' }, { key: 'course', name: '可以上的課', ic: 'course' }]],
  ['檢討與試行', [{ key: 'checks', name: '檢討與試行', ic: 'check' }]],
  ['每週', [{ key: 'plan', name: '週規劃', ic: 'plan', mode: 'planning', modeText: '規劃中' }, { key: 'review', name: '週回顧', ic: 'retro', mode: 'review', modeText: '回顧中' }]],
];

// 哪幾個去處有一件「新的」。
export function placesWithNew(snapshot) {
  const out = new Set();
  for (const j of snapshot?.jobs ?? []) if (j && isNew(j, snapshot)) out.add(j.place);
  return out;
}

export function renderSide(view) {
  const s = view.snapshot;
  const counts = placeCounts(s.jobs);
  const fresh = placesWithNew(s);
  const res = h('p', { class: 'res', 'aria-live': 'polite' });
  const entry = (e) => {
    const inMode = e.mode && s.mode === e.mode;
    const isNewHere = e.place && fresh.has(e.place);
    return h('button', {
      class: `ent${inMode ? ' cur' : ''}`, type: 'button', title: e.name,
      'data-place': e.place, 'data-mode': inMode ? e.mode : null, 'data-new': isNewHere ? 'yes' : null,
      on: { click: () => fill(res, `${e.name}：${NOT_YET}`) },
    },
    icon(e.ic),
    h('span', { class: 'nm' }, e.name),
    h('span', { class: 'n' }, inMode ? e.modeText : e.place ? String(counts[e.place]) : ''),
    isNewHere ? h('span', { class: 'dot', role: 'img', 'aria-label': '有新的' }) : h('span'));
  };
  fill($('side'), SECTIONS.map(([title, items]) => h('div', { class: 'sec' }, h('span', { class: 'n' }, title), items.map(entry))), res);

  // 寬 640 以下左欄收起：〔選單〕上的黃點表示左欄有新的。
  const menu = $('menu');
  menu.querySelector('.dot')?.remove();
  if (fresh.size && [...fresh].some((p) => p !== 'this_week')) menu.append(h('span', { class: 'dot', role: 'img', 'aria-label': '左欄有新的' }));
}
