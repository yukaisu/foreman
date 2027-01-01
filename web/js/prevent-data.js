// 「避免再犯」那一頁的資料怎麼算（純函式，不碰畫面，node 測得起來）。欄位照格式說明「避免再犯」。
// 後端已經照次數排好；這裡再排一次，假資料與之後改排法時不會對不上。
import { monthDay as slash } from './text.js';

export const TABS = [['open', '等你決定'], ['decided', '已決定']];
export const MAKE = { check: '做成檢查', rule: '寫成規則' };
export const CROSS = '跨專案';
const DAY = 86_400_000;
// 這一頁的日期寫 12-28。
export const monthDay = (ms, tz) => slash(ms, tz).split('/').map((n) => n.padStart(2, '0')).join('-');

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
const str = (v) => (typeof v === 'string' && v.trim() ? v : null);
const isOpen = (i) => i.state === 'open';

// 在哪裡發生過：專案名，跨專案的排最後。
export const placesOf = (i) => [...(Array.isArray(i.projects) ? i.projects : []), ...(i.cross ? [CROSS] : [])];

// 次數多的在前，同次數的最近發生的在前。
export const sorted = (items) => [...items].sort((a, b) => b.times - a.times || b.last - a.last || b.id - a.id);

// 搜尋比的：標題、三段內容、專案、工作編號（含舊看板的）。不分大小寫。
export function hits(i, query) {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  const seen = objects(i.seen);
  const codes = [...seen.flatMap((s) => [s.job?.code, s.from]), i.decided?.job?.code];
  const all = [i.title, i.happened, i.again, i.proposal, ...seen.flatMap((s) => [s.title, s.happened]), ...placesOf(i), ...codes];
  return all.some((s) => typeof s === 'string' && s.toLowerCase().includes(q));
}

// 現在要畫什麼。pick：{tab, project: 名字或 null（全部）, query}。件數只看分頁，不跟著搜尋變。
export function pageOf(page, pick) {
  const items = sorted(objects(page?.items));
  const count = { open: items.filter(isOpen).length, decided: items.filter((i) => !isOpen(i)).length };
  const mine = items.filter((i) => isOpen(i) === (pick.tab === 'open'));
  const names = new Map();
  for (const i of mine) for (const p of placesOf(i)) names.set(p, (names.get(p) ?? 0) + 1);
  const order = (p) => (p === CROSS ? 1 : 0);
  const projects = [...names].map(([name, n]) => ({ name, n })).sort((a, b) => order(a.name) - order(b.name) || b.n - a.n || a.name.localeCompare(b.name));
  // 選著的專案在這個分頁沒有東西了：回到全部，不停在空的一頁。
  const project = names.has(pick.project) ? pick.project : null;
  const shown = mine.filter((i) => (project === null || placesOf(i).includes(project)) && hits(i, pick.query));
  return { count, all: mine.length, projects, project, items: shown, owed: objects(page?.owed) };
}

// 已決定的分三段，空的那段不畫。
export function groupsOf(items) {
  const kind = (i) => (i.state === 'no' ? 'no' : i.decided?.rule_at ? 'rule' : 'check');
  return [['check', '做成檢查'], ['rule', '寫成規則'], ['no', '不要']]
    .map(([key, name]) => ({ key, name, items: items.filter((i) => kind(i) === key) }))
    .filter((g) => g.items.length);
}

// 右邊那塊小牌子：[字, 樣子]。
export function badgeOf(i) {
  if (i.state === 'job') return ['還在做', 'run'];
  if (i.state === 'closed') return ['擋得住，已結案', 'ok'];
  if (i.state === 'rule') return ['寫好了', 'ok'];
  return ['不要', 'no'];
}

// 已決定那一列的一句：[前面, {工作}, 後面]，工作沒有就是 null。
export function decidedOf(i, tz) {
  const d = i.decided ?? {};
  const text = str(d.text) ?? '';
  const job = d.job ?? null;
  if (i.state === 'job' && d.rule_at) return [`要寫進 ${d.project} 專案的規則：「${text}」。開成工作 `, job, '，合進去之後 AI 才讀得到。'];
  if (i.state === 'job') return ['開成工作 ', job, '。做完、並證明擋得住才算結案。'];
  if (i.state === 'closed') return ['工作 ', job, ` 做完了。證明：${str(d.proof) ?? '沒寫'}`];
  if (i.state === 'rule') return [d.rule_at === 'all' ? `寫進每次派 AI 都附上的那份：「${text}」` : `寫進 ${d.project} 專案的規則：「${text}」`, null, ''];
  return [`你的理由：${text}${/[。！？.!?]$/.test(text) ? '' : '。'}${Number.isFinite(d.at) ? monthDay(d.at, tz) : ''}`, null, ''];
}

// 放了幾天；不到一天寫「今天來的」。
export function waitedDays(since, now) {
  if (!Number.isFinite(since)) return null;
  const n = Math.floor((now - since) / DAY);
  return n < 1 ? '今天來的' : `放了 ${n} 天`;
}

// 清單上的日期：發生過好幾次的寫「最近」。
export const lastOf = (i, tz) => `${i.times > 1 ? '最近 ' : ''}${monthDay(i.last, tz)}`;

// 不是剛好只在一個專案發生過的，要選做在哪個專案。
export const needsProject = (i) => (i.projects ?? []).length !== 1 || i.cross === true;

// 規則那一句哪裡不對，對的回 null。字跟後端 store/prevent_rows.rs 的 rule_line 一樣（prevent.test.mjs 比）；
// 那格是可以按 Enter 的多行框，所以邊打邊查，不等按下去。
export function ruleTrouble(text, max = 200) {
  const t = text.replace(/^[ \t\n\v\f\r\u3000]+|[ \t\n\v\f\r\u3000]+$/g, '');
  const n = [...t].length;
  if (!n) return '規則是空的，要寫一句';
  if (/[\n\r\v\f\u0085\u2028\u2029]/.test(t)) return '規則有換行，只收一行';
  if (n > max) return `規則有 ${n} 個字，最多 ${max} 字`;
  return null;
}

// 沒補答到的那一件寫什麼：[前半（粗體的標題）, 後半]。
export function owedOf(o) {
  const why = str(o.why) ?? '';
  const how = why.startsWith('請 AI 補過一次') ? 'AI 補答了兩次都不合格。' : `沒有補答到：${why}${/[。！？]$/.test(why) ? '' : '。'}`;
  return [o.title, `（${o.job?.code}，${o.project}）${o.dropped ? '你放棄之後，' : '結束之後，'}${how}`];
}

const quote = (v) => `'${v.replaceAll("'", "'\\''")}'`;
// 〔帶我討論這幾筆〕複製的那句。at 是整包的 discuss（{exe, db}），沒給就用 foreman 這個名字。
export function sentence(n, at) {
  const db = str(at?.db) ? ` --db ${quote(at.db)}` : '';
  return `跑 ${str(at?.exe) ? quote(at.exe) : 'foreman'} prevent discuss${db}，照它印的帶我把「避免再犯」這 ${n} 筆一次審完`;
}
