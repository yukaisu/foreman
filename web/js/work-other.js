// 新面板：不是工作的那幾件（排法那排右邊的入口：〔收尾〕〔每日整理〕〔系統通知〕〔尚未建立工作的事項〕）在右側說明裡看完、按完。
// 一列一列怎麼寫、按鈕送什麼跟原本的首頁同一份（rows.js、wrap.js、views.js），這裡只管列在哪、開哪一份、外框。
import { fill, h, icon } from './dom.js';
import { isOpenNotice } from './board.js';
import { resultFor } from './act.js';
import { noticeRow, resultSpan, revisionRow } from './rows.js';
import { loadOther, noticeView, revisionView } from './views.js';
import { digestFresh, digestSheet, digestState, LISTS } from './lists.js';
import { clock, KIND_LABEL } from './text.js';
import { sheet } from './work-view.js';
import { isEntry } from './work-entry.js';
import { notesView } from './work-notes.js';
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

// 〔系統通知〕：還沒看（步驟表換新版、系統通知）與看過的（回報看過的，新的在前）兩頁。
function noticeView0(view, tz, env) {
  const s = view.snapshot;
  const cx = ctxOf(view, tz, env);
  const revs = objects(s.revisions);
  const notes = objects(s.reports).filter(isOpenNotice);
  const now = new Map([...revs.map((r) => [`rev:${r.id}`, `步驟表「${r.title || r.table}」更新`]), ...notes.map((n) => [`report:${n.id}`, n.title || `通知 ${n.id}`])]);
  for (const [k, name] of now) listed.set(k, name);
  const done = [...listed].filter(([k]) => !now.has(k) && resultFor(k)?.phase === 'ok');
  const part = (key, name, rows) => (rows.length ? h('section', { class: 'oth', 'data-part': key }, h('h4', {}, name), rows) : null);
  const seen = LISTS.reports.rows(s, 'seen');
  return {
    title: '系統通知', tabs: [{ key: 'sum', label: `未讀 ${now.size}` }, { key: 'seen', label: '已讀' }], foot: () => null,
    body: (tab) => (tab === 'seen' ? (seen.length ? h('section', { class: 'oth', 'data-part': 'seen' }, seen.map((r) => seenRow(r, cx, env))) : h('p', {}, '沒有已讀的通知。')) : [
      done.map(([k, name]) => h('p', { class: 'told', 'data-told': k }, `${name}：`, resultSpan(resultFor(k)))),
      part('rev', '步驟表更新', revs.map((r) => revisionRow(r, cx))), part('report', '系統通知', notes.map((n) => noticeRow(n, cx))),
      now.size ? null : h('p', {}, '目前沒有系統通知。'),
    ]),
  };
}
// 看過的那一列：跟還沒看的同一種樣子，只留〔看全文〕。
function seenRow(r, cx, env) {
  const full = h('button', { class: 'btn ghost sm', type: 'button', 'data-item': `${r.id}-full`, on: { click: () => env.on.other(`seen:${r.id}`) } }, '檢視全文');
  return h('div', { class: 'row', 'data-report': r.id, 'data-kind': 'seen' },
    icon('w-check', ''),
    h('div', {},
      h('div', { class: 'l1' }, h('span', { class: 'kind' }, KIND_LABEL.report), h('span', { class: 'hd' }, typeof r.title === 'string' && r.title ? r.title : `回報 ${r.id}`), h('span', { class: 'right' }, clock(r.at, cx.tz))),
      typeof r.gist === 'string' && r.gist ? h('div', { class: 'l2' }, h('span', { class: 'tx' }, r.gist)) : null,
      h('div', { class: 'acts' }, full)));
}

// 〔每日整理〕：分頁是有整理的日期，內容與按鈕跟原本首頁同一份（lists.js）。
function digestView(view) {
  const tabs = LISTS.digest.tabs(view.snapshot);
  return { title: '每日整理', tabs, foot: () => null, body: (tab) => digestSheet(view, tabs.some((t) => t.key === tab) ? tab : tabs[0]?.key, 'digest') };
}

// key 是入口（work-entry.js 的 ENTRIES）、rev:編號、report:編號、seen:編號（看過的那則）。那一份已經不在（按完了、別處處理掉了）回 null，由呼叫端退回〔系統通知〕。
const OWN = /^(rev|report|seen):/;
export function otherView(key, view, tz, env) {
  if (key === 'notice') return noticeView0(view, tz, env);
  if (key === 'digest') return digestView(view);
  if (key === 'notes') return notesView(view, tz, env);
  if (isEntry(key)) return wrapView(view, tz, env);
  const [kind, id] = key.split(':');
  return kind === 'rev' ? revisionView(Number(id)) : noticeView(Number(id), { seen: kind === 'seen' });
}
// 改版報告、通知要另外讀內容；每日整理打開時重抓最新那天。其他用手上那包。
export function openOther(key, view) {
  if (OWN.test(key)) loadOther(key);
  if (key === 'digest') digestFresh(view.snapshot?.digest?.date, 'digest');
}
// 打開時停在哪一頁：每日整理停在最新那天（停在上次看的那天的話，〔新〕因為打開而消失，看到的卻是舊的）。
export const firstTab = (key, view) => (key === 'digest' ? LISTS.digest.tabs(view.snapshot ?? {})[0]?.key ?? 'sum' : 'sum');
// 開著的那份裡會變的：新面板比「跟上次一樣就不重畫」用。記下的事在整包外層，沒列進去的話記了一句清單不動。
export function otherLooks(key, view) {
  if (key === 'digest') return digestState(view.snapshot?.digest?.date);
  if (key === 'notes') return [view.snapshot?.notes, view.snapshot?.notes_dropped, view.snapshot?.new_job];
  return null;
}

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
    h('div', { class: 'dbar' }, OWN.test(key) ? ib('prev', '返回清單', '', () => env.on.other('notice', key.startsWith('seen:') ? 'seen' : 'sum'), '返回清單') : null, ib('big', '展開', ' sp', env.on.wide, env.wide ? '還原' : '展開'), ib('close', '關閉', '', env.on.close)),
    h('div', { class: 'dh' }, h('h3', {}, it.title)),
    h('div', { class: 'cards' }, sheet(it, tab, env)),
    foot.length ? h('div', { class: 'dfoot' }, foot) : null));
  if (old === key) box.querySelector('.cards').scrollTop = top;
}
