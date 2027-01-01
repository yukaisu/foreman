// 本週總表怎麼分組、怎麼排（純函式，不碰畫面、不讀真的時鐘）。
// 輸入一包首頁資料（格式說明「一包首頁資料」），輸出總表要畫的結構；畫成什麼樣子在 table.js、rows.js。
// 同組怎麼排、依主線怎麼分，格式說明寫明是畫面的事；這裡的排法是計畫定的預設。

import { askedQuestion } from './text.js';
import { canPick } from './week.js';

// 等你組由上到下的類別順序。格式說明 `you.kind` 表的第二份（format-sync 測試逐項比順序）。
// `revision` 不是工作的類別，只用來排改版報告的位置。
export const KIND_ORDER = [
  'choose', 'confirm_direction', 'confirm_start', 'approve_plan', 'missing_fact', 'mockup', 'first_take', 'conclusion', 'scope', 'ci_files', 'child_cancelled', 'all_done',
  'failed', 'unreadable', 'revision', 'merge', 'report', 'by_hand', 'other',
];

// `state` 九種各落在哪一組（格式說明 `state` 表的第二份）。`you` 是等你組，`snoozed` 是等你組最下面那行。
// `checking` 是停下後另一個 AI 還在查原因：先放在做組，查完要你決定後端才改成 `failed`。
export const STATE_GROUP = {
  not_started: 'not_started',
  working: 'working',
  waiting: 'waiting',
  needs_you: 'you',
  snoozed: 'snoozed',
  failed: 'you',
  finished: 'finished',
  ai_gone: 'working',
  checking: 'working',
};

// 等你組以外的組，依狀態分組時由上到下。
export const GROUP_ORDER = ['working', 'waiting', 'not_started', 'finished'];

// 六個去處（格式說明「`place` 去處」那行的第二份）。
export const PLACES = ['undecided', 'later', 'this_week', 'paused', 'done', 'dropped'];

// 查表一律只認自己的鍵：後端給了 `constructor`、`toString` 這類名字時，不會查到物件原型上的函式。
const own = (table, key) => (typeof key === 'string' && Object.hasOwn(table, key) ? table[key] : undefined);

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);

// 這件工作是不是從剩事變來的。還沒有結果的剩事，它那一塊一定還在 blocks，所以還在走的工作查得到。
export function fromLeftover(snapshot, job) {
  return objects(snapshot?.wrap_up?.blocks).some((b) => objects(b.items).some((x) => x.job?.id === job.id));
}

const isUnreadable = (j) => j?.state === 'failed' && j?.you?.kind === 'unreadable';

// 這件該不該畫在總表（等你組最下面那行的新工作另算）：本週的，加上不管去處都算的讀不出來。
export function onBoard(j) {
  return j?.place === 'this_week' || isUnreadable(j);
}

// 去處還沒決定、等你決定去留的新工作（讀不出來的已經進等你組，不重複）。
export function isNewJob(j) {
  return j?.place === 'undecided' && !isUnreadable(j);
}

// 這件落在哪一組。`you` 是 null 卻在等你的（格式外）照「不認得的狀態」放在做組。
export function slotOf(j) {
  if (isUnreadable(j)) return 'you';
  const g = own(STATE_GROUP, j?.state);
  if (g === 'you' && !(j.you && typeof j.you.kind === 'string')) return 'working';
  return g ?? 'working';
}

// 點開時照等你的畫（失敗卡、〔重試〕這些按鈕）：在等你組、晚點提醒，或另一個 AI 還在查停下的原因。
// 最後那種分組照舊放在做組，只有點開的畫面跟等你組一樣。
export function asYou(j) {
  const slot = slotOf(j);
  return slot === 'you' || slot === 'snoozed' || j?.state === 'checking';
}

// 等你組裡的類別：不認得的照 `other` 的位置。
export function kindOf(j) {
  const k = j?.you?.kind;
  return KIND_ORDER.includes(k) && k !== 'revision' ? k : 'other';
}

const kindRank = (k) => KIND_ORDER.indexOf(k);
// 早的在上；null 放最後；再同就照編號。
function bySince(a, b) {
  const sa = Number.isFinite(a.since) ? a.since : Infinity;
  const sb = Number.isFinite(b.since) ? b.since : Infinity;
  if (sa !== sb) return sa - sb;
  return a.id - b.id;
}

// 等你組的一項：工作或改版報告。
function waitingItem(job) {
  return { type: 'job', job, kind: kindOf(job), since: job.you?.since ?? null, id: job.id };
}
function revisionItem(rev) {
  return { type: 'rev', rev, kind: 'revision', since: rev.since ?? null, id: rev.id };
}
// 沒有所屬工作、還沒看的系統通知：跟工作寫的回報同一類（看回報），照寫的時間排。
function noticeItem(note) {
  return { type: 'note', note, kind: 'report', since: note.at ?? null, id: note.id };
}
export const isOpenNotice = (r) => !!r && r.job === null && r.seen === false && Number.isFinite(r.id);
export function sortWaiting(items) {
  return [...items].sort((a, b) => kindRank(a.kind) - kindRank(b.kind) || bySince(a, b));
}

const byId = (a, b) => a.id - b.id;
const text = (v) => (typeof v === 'string' ? v : '');

// 搜尋：標題、問句、主線、專案、#編號、從哪搬來的舊編號，不分大小寫；空字串＝全部。
// 改版報告不是工作，比它的摘要與步驟表名（revMatches）；沒有符合的就不出現。
export function matches(job, query) {
  const q = text(query).trim().toLowerCase();
  if (!q) return true;
  const hay = [job.title, job.you?.asks, askedQuestion(job)?.text, job.stream, job.project, `#${job.id}`, job.moved_from].map(text);
  return hay.some((s) => s.toLowerCase().includes(q));
}
function revMatches(rev, query) {
  const q = text(query).trim().toLowerCase();
  if (!q) return true;
  return [rev.summary, rev.title, rev.table].map(text).some((s) => s.toLowerCase().includes(q));
}
function noticeMatches(note, query) {
  const q = text(query).trim().toLowerCase();
  if (!q) return true;
  return [note.title, note.gist].map(text).some((s) => s.toLowerCase().includes(q));
}

// 往上找最上層、而且在總表上的那件（孫工作只縮一層，放最上層指揮線的攤開處）。
// 指到自己或繞成一圈（格式外）時當沒有上一層，照自己的狀態放。
function rootOf(job, board) {
  let top = null;
  const seen = new Set([job.id]);
  for (let p = job.parent; p && board.has(p.id); p = board.get(p.id).parent) {
    if (seen.has(p.id)) return null;
    seen.add(p.id);
    top = board.get(p.id);
  }
  return top;
}

// 把一包首頁資料分成總表要畫的結構。
//   query：搜尋字；有字時只留符合的，子工作攤平成一般列。
//   flat：子工作不收進指揮線攤開處（依主線時用）。
// 回 {waiting, groups, newJobs, snoozed, children, above, count, flat}：
//   waiting  等你組由上到下的項目 [{type:'job'|'rev', job|rev, kind, since, id}]
//   groups   {working, waiting, not_started, finished}：每組工作陣列，照編號
//   newJobs  去處還沒決定的工作；snoozed 晚點提醒的工作
//   children 指揮線編號 → 它攤開處要畫的子工作；above 指揮線編號 → {you, snoozed} 有幾件子工作在上面等你／在晚點提醒
//   count    總表件數（畫在各組、攤開處與晚點提醒那行的工作；不含新工作、改版報告）
//   streams  project → 它底下不是 null 的主線（依主線的組名用；照沒有搜尋字的全部算，組名不跟著搜尋變）
//   leftover 規劃中「上週沒選去處」那組（`week.leftover` 裡、原本落在在做／在等／還沒開始／做完的）；
//            只在規劃中、依狀態分組而且沒在搜尋時有，其他時候是空陣列、那幾件照留在原本的組
//   only：只看某幾件（函式，收一件工作回真假；例：只看掛在某個目標底下的）。給了就跟搜尋一樣攤平子工作，
//         新工作與改版報告不列（它們不掛目標、也沒有去處鈕）；跟搜尋字疊在一起時兩個都要符合。
//   hide：上面「收尾」已經列的工作編號（Set）：不在等你組再列一次，件數照算。搜尋、只看時照列，回顧中還要在這裡選去處的也照列。
//         沒列的那件底下有子工作時，子工作照自己的狀態放：它那一列不在，沒有地方攤開它們。
export function classify(snapshot, { query = '', flat = false, only = null, hide = null } = {}) {
  const jobs = Array.isArray(snapshot?.jobs) ? snapshot.jobs.filter((j) => j && Number.isFinite(j.id)) : [];
  const board = new Map(jobs.filter(onBoard).map((j) => [j.id, j]));
  const searching = text(query).trim() !== '';
  const keep = typeof only === 'function' ? only : null;
  const nest = !flat && !searching && !keep;
  const hidden = (j) => !searching && !keep && !!hide?.has(j.id) && slotOf(j) === 'you' && !canPick(j);
  const leftover = new Set(nest && snapshot?.mode === 'planning' && Array.isArray(snapshot?.week?.leftover) ? snapshot.week.leftover : []);
  const out = {
    waiting: [],
    leftover: [],
    groups: Object.fromEntries(GROUP_ORDER.map((g) => [g, []])),
    newJobs: keep ? [] : jobs.filter((j) => isNewJob(j) && matches(j, query)).sort(byId),
    snoozed: [],
    children: {},
    above: {},
    count: 0,
    flat: !nest,
    streams: new Map(),
  };
  for (const j of board.values()) {
    if (j.stream === null || j.stream === undefined) continue;
    if (!out.streams.has(j.project)) out.streams.set(j.project, new Set());
    out.streams.get(j.project).add(j.stream);
  }
  for (const j of board.values()) {
    if (!matches(j, query) || (keep && !keep(j))) continue;
    out.count++;
    const slot = slotOf(j);
    const top = nest ? rootOf(j, board) : null;
    const root = top && hidden(top) ? null : top;
    if (slot === 'you') {
      if (!hidden(j)) out.waiting.push(waitingItem(j));
    } else if (slot === 'snoozed') out.snoozed.push(j);
    else if (leftover.has(j.id)) out.leftover.push(j);
    else if (root) (out.children[root.id] ??= []).push(j);
    else out.groups[slot].push(j);
    if (root && (slot === 'you' || slot === 'snoozed')) {
      const a = (out.above[root.id] ??= { you: 0, snoozed: 0 });
      a[slot]++;
    }
  }
  const revs = Array.isArray(snapshot?.revisions) ? snapshot.revisions : [];
  if (!keep) for (const r of revs) if (r && revMatches(r, query)) out.waiting.push(revisionItem(r));
  const notes = Array.isArray(snapshot?.reports) ? snapshot.reports.filter(isOpenNotice) : [];
  if (!keep) for (const r of notes) if (noticeMatches(r, query)) out.waiting.push(noticeItem(r));
  out.waiting = sortWaiting(out.waiting);
  for (const g of GROUP_ORDER) out.groups[g].sort(byId);
  out.leftover.sort(byId);
  out.snoozed.sort((a, b) => bySince({ id: a.id, since: a.you?.since }, { id: b.id, since: b.you?.since }));
  for (const k of Object.keys(out.children)) out.children[k].sort((a, b) => GROUP_ORDER.indexOf(slotOf(a)) - GROUP_ORDER.indexOf(slotOf(b)) || a.id - b.id);
  return out;
}

// 點早會稿一句要找到那件：它被收在哪幾處，要先攤開哪幾處（攤開的鍵跟 table.js 的 isOpen 同一套）。
// 傳進來的要是沒有搜尋字、依狀態分組的那份。回 null＝這件不在總表上（不在本週）。
//   做完組 finished、晚點提醒 snoozed、新工作 new；在指揮線攤開處的再加 kids:<指揮線編號>，
//   並接著找指揮線自己收在哪（例：指揮線也做完了，就連 finished 一起）。
export function revealKeys(classified, id) {
  const keys = [];
  const seen = new Set();
  let cur = id;
  for (;;) {
    if (seen.has(cur)) return keys;
    seen.add(cur);
    const is = (list) => list.some((j) => j.id === cur);
    if (is(classified.newJobs)) return [...keys, 'new'];
    if (is(classified.snoozed)) return [...keys, 'snoozed'];
    if (is(classified.groups.finished)) return [...keys, 'finished'];
    if (classified.waiting.some((w) => w.type === 'job' && w.job.id === cur)) return keys;
    if (is(classified.leftover ?? []) || GROUP_ORDER.some((g) => g !== 'finished' && is(classified.groups[g]))) return keys;
    const root = Object.keys(classified.children).find((k) => classified.children[k].some((j) => j.id === cur));
    if (root === undefined) return keys.length ? keys : null;
    keys.push(`kids:${root}`);
    cur = Number(root);
  }
}

// 分頁標題的「N 件等你」：等你組的項目數（不含最下面兩行），加上收尾那區要你、等你組沒有的件數。搜尋時呼叫端拿沒有搜尋字的那份算。
export function tabCount(classified, wrapYou = 0) {
  return classified.waiting.length + wrapYou;
}

// 依主線重分：組的鍵是 `stream ?? project`，組名就寫鍵；同一個 project 底下有兩條以上不是 null 的主線、
// 而且那組全部來自那個 project 時，組名寫「project・stream」。改版報告自成第一組。
// 組的順序照左欄本週目標（goals 是 week.goals）：每組看它的工作掛到的目標裡，在 goals 排最前面那個的位置；
// 都沒掛目標的排在後面，照組名。目標本身沒記是哪條主線，所以從工作掛的目標反推。
// 組內照依狀態的組序（等你、在做、在等、還沒開始、做完），同組照依狀態的排法。晚點提醒、新工作不在這裡（照樣放在最後那兩行）。
// 傳進來的要是 flat 的分法（子工作不收進攤開處）。
export function byStream(classified, goals = []) {
  const order = ['you', ...GROUP_ORDER];
  const items = [
    ...classified.waiting.filter((w) => w.type === 'job').map((w) => ({ job: w.job, slot: 'you', w })),
    ...GROUP_ORDER.flatMap((g) => classified.groups[g].map((job) => ({ job, slot: g }))),
    ...Object.values(classified.children).flat().map((job) => ({ job, slot: slotOf(job) })),
  ];
  const streamsOf = classified.streams ?? new Map();
  const groups = new Map();
  for (const it of items) {
    const key = String(it.job.stream ?? it.job.project ?? '');
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(it);
  }
  const out = [];
  const revs = classified.waiting.filter((w) => w.type === 'rev');
  if (revs.length) out.push({ key: 'revisions', label: '步驟表改版', items: revs.map((w) => ({ rev: w.rev, slot: 'you', w })) });
  const notes = classified.waiting.filter((w) => w.type === 'note');
  if (notes.length) out.push({ key: 'notices', label: '系統通知', items: notes.map((w) => ({ note: w.note, slot: 'you', w })) });
  const goalAt = new Map((Array.isArray(goals) ? goals : []).filter((g) => g && Number.isFinite(g.id)).map((g, i) => [g.id, i]));
  const rank = (list) => Math.min(Infinity, ...list.map((it) => goalAt.get(it.job.goal) ?? Infinity));
  const sorted = [...groups.entries()].map(([k, list]) => [k, list, rank(list)])
    .sort(([a, , ra], [b, , rb]) => (ra === rb ? a.localeCompare(b, 'zh-Hant') : ra - rb));
  for (const [key, list] of sorted) {
    const projects = new Set(list.map((it) => it.job.project));
    const only = projects.size === 1 ? [...projects][0] : null;
    const sameRepo = only !== null && list.every((it) => it.job.stream === key) && (streamsOf.get(only)?.size ?? 0) >= 2;
    const label = sameRepo ? `${only}・${key}` : key;
    list.sort((a, b) => {
      const d = order.indexOf(a.slot) - order.indexOf(b.slot);
      if (d) return d;
      if (a.slot === 'you') return kindRank(a.w.kind) - kindRank(b.w.kind) || bySince(a.w, b.w);
      return a.job.id - b.job.id;
    });
    out.push({ key, label, items: list });
  }
  return out;
}

// 左欄每個去處的件數（照 `place` 算全部工作）。
export function placeCounts(jobs) {
  const counts = Object.fromEntries(PLACES.map((p) => [p, 0]));
  for (const j of Array.isArray(jobs) ? jobs : []) if (j && typeof j.place === 'string' && Object.hasOwn(counts, j.place)) counts[j.place]++;
  return counts;
}
