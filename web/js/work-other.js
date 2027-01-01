// 新面板：不是工作的那幾件（步驟表換新版、系統通知；〔收尾〕那類入口）在右側說明裡看完、按完。
// 一列一列怎麼寫、按鈕送什麼跟原本的首頁同一份（rows.js、wrap.js、views.js），這裡只管列在哪、開哪一份、外框。
import { fill, h, icon } from './dom.js';
import { isOpenNotice } from './board.js';
import { resultFor } from './act.js';
import { noticeRow, resultSpan, revisionRow } from './rows.js';
import { loadOther, noticeView, revisionView } from './views.js';
import { sheet } from './work-view.js';
import { isEntry } from './work-entry.js';
import { wrapOf, wrapPanel } from './wrap.js';

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
// 原本首頁寫「在下面總表按」的地方，這裡的總表是四欄看板，點那句前面的名字就開。
const HERE = { pick: '開啟後選擇', at: '開啟後', why: '開啟後查看原因' };
const opened = new Set();
// 列過的那幾件：按完就從資料裡消失，靠它找回結果那句，不讓那一列默默不見。
const listed = new Map();

// 列與按鈕共用的那包（rows.js、wrap.js 讀的 cx）。closeable：只有新面板的〔收尾〕畫〔標示完成〕〔標示不處理〕、叫「最近關掉的」。
const ctxOf = (view, tz, env, extra = {}) => ({
  up: view.transport === 'up', snapshot: view.snapshot, now: view.now, tz, sel: null, here: HERE, isOpen: (k) => opened.has(k), keep: (k, on) => { on ? opened.add(k) : opened.delete(k); },
  openJob: (job) => env.on.open(job.id), openRev: (rev) => env.on.other(`rev:${rev.id}`), openReport: (id) => env.on.other(`report:${id}`), ...extra,
});

// 〔收尾〕：做完的結果與剩下的事照塊排（wrap.js 的 wrapPanel）。
function wrapView(view, tz, env) {
  const cx = ctxOf(view, tz, env, { closeable: true });
  return { title: '收尾', tabs: [{ key: 'sum' }], foot: () => null, body: () => wrapPanel(wrapOf(view.snapshot), cx) };
}

function listView(view, tz, env) {
  const s = view.snapshot;
  const cx = ctxOf(view, tz, env);
  const revs = objects(s.revisions);
  const notes = objects(s.reports).filter(isOpenNotice);
  const now = new Map([...revs.map((r) => [`rev:${r.id}`, `步驟表「${r.title || r.table}」更新`]), ...notes.map((n) => [`report:${n.id}`, n.title || `通知 ${n.id}`])]);
  for (const [k, name] of now) listed.set(k, name);
  const done = [...listed].filter(([k]) => !now.has(k) && resultFor(k)?.phase === 'ok');
  const part = (key, name, rows) => (rows.length ? h('section', { class: 'oth', 'data-part': key }, h('h4', {}, name), rows) : null);
  return {
    title: '其他待處理事項', tabs: [{ key: 'sum' }], foot: () => null,
    body: () => [
      done.map(([k, name]) => h('p', { class: 'told', 'data-told': k }, `${name}：`, resultSpan(resultFor(k)))),
      part('rev', '步驟表更新', revs.map((r) => revisionRow(r, cx))), part('report', '系統通知', notes.map((n) => noticeRow(n, cx))),
      now.size ? null : h('p', {}, '已全部處理完畢。'),
    ],
  };
}

// key 是 list、入口（work-entry.js 的 ENTRIES）、rev:編號、report:編號。那一份已經不在（按完了、別處處理掉了）回 null，由呼叫端退回清單。
const OWN = /^(rev|report):/;
export function otherView(key, view, tz, env) {
  if (key === 'list') return listView(view, tz, env);
  if (isEntry(key)) return wrapView(view, tz, env);
  const [kind, id] = key.split(':');
  return kind === 'rev' ? revisionView(Number(id)) : noticeView(Number(id));
}
// 只有改版報告、通知要另外讀內容；清單與入口用手上那包。
export const openOther = (key) => { if (OWN.test(key)) loadOther(key); };

// 外框：改版報告、通知左上是回清單，其他跟一件工作的說明一樣。入口那幾份（〔收尾〕）也用這個外框。
export function renderOther(it, key, tab, view, env, enter) {
  const box = document.getElementById('drawer');
  const top = box.querySelector('.cards')?.scrollTop ?? 0;
  const old = box.querySelector('.drawer')?.dataset.other;
  document.getElementById('scrim').hidden = false;
  const ib = (k, name, cls, fn, text = null) => h('button', { class: `ib${cls}`, type: 'button', 'aria-label': text ? null : name, 'data-k': `bar:${k}`, on: { click: fn } }, icon(`w-${k}`, ''), text);
  const foot = [it.foot() ?? []].flat().filter(Boolean);
  const unpaired = view.transport === 'up' && view.snapshot.paired !== true;
  if (unpaired) foot.push(h('div', { class: 'r' }, h('button', { class: 'btn sm line', type: 'button', 'data-k': 'to-pair', on: { click: env.on.pair } }, '輸入配對碼')));
  fill(box, h('aside', { class: `drawer other${env.wide ? ' wide' : ''}${enter ? ' enter' : ''}`, role: 'dialog', 'aria-label': it.title, 'data-other': key },
    h('div', { class: 'dbar' }, OWN.test(key) ? ib('prev', '返回清單', '', () => env.on.other('list'), '返回清單') : null, ib('big', '展開', ' sp', env.on.wide, env.wide ? '還原' : '展開'), ib('close', '關閉', '', env.on.close)),
    h('div', { class: 'dh' }, h('h3', {}, it.title)),
    h('div', { class: 'cards' }, sheet(it, tab, env)),
    foot.length ? h('div', { class: 'dfoot' }, foot) : null));
  if (old === key) box.querySelector('.cards').scrollTop = top;
}
