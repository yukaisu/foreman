// 每週功能的數字怎麼算（純函式，不碰畫面、不讀真的時鐘；現在的時間由呼叫端給）。
// 輸入一包首頁資料（格式說明「每週功能」那節與工作的 goal、review_pick 兩欄）；句子怎麼組在 text.js。
import { slotOf } from './board.js';
import { STANDUP_PART } from './text.js';

const DAY = 86_400_000;
// 「以後裡放超過四週」的四週。
const STALE_DAYS = 28;

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
const jobsOf = (s) => objects(s?.jobs).filter((j) => Number.isFinite(j.id));
const inWeek = (j) => j.place === 'this_week';

// 這件有沒有去處鈕（B44）：有的才算「要選去處」，跟畫出來的鈕同一個範圍。
export function canPick(job) {
  return Boolean(job?.buttons && typeof job.buttons === 'object' && Object.hasOwn(job.buttons, 'B44'));
}

// 有去處鈕、還沒選的。
export function unpicked(job) {
  return canPick(job) && (job.review_pick === null || job.review_pick === undefined);
}

// 本週目標每個做完幾件、共幾件：Map(目標編號 → {done, total})，照 week.goals 的順序。
export function goalCounts(snapshot) {
  const out = new Map(objects(snapshot?.week?.goals).filter((g) => Number.isFinite(g.id)).map((g) => [g.id, { done: 0, total: 0 }]));
  for (const j of jobsOf(snapshot)) {
    const c = inWeek(j) ? out.get(j.goal) : undefined;
    if (!c) continue;
    c.total++;
    if (j.state === 'finished') c.done++;
  }
  return out;
}

// 左欄收成窄條時每個目標寫的兩個字：Map(目標編號 → 短名)。取目標字的前兩個字（照 Unicode 字元切，不切壞字），
// 去掉頭尾空白；兩個以上目標取到同樣的字，照 week.goals 的順序在後面加 1、2…。沒寫字的目標寫「目標」。
export function goalShorts(goals) {
  const list = objects(goals).filter((g) => Number.isFinite(g.id));
  const base = list.map((g) => firstTwo(typeof g.text === 'string' ? g.text.trim() : '') || '目標');
  const total = new Map();
  for (const b of base) total.set(b, (total.get(b) ?? 0) + 1);
  // 加了號碼還撞到別的目標本來的短名（例：A、A、A1）就再往後數，每個目標的短名都不一樣。
  const used = new Set(base.filter((b) => total.get(b) === 1));
  const next = new Map();
  return new Map(list.map((g, i) => {
    const b = base[i];
    if (total.get(b) === 1) return [g.id, b];
    let n = next.get(b) ?? 1;
    while (used.has(`${b}${n}`)) n++;
    next.set(b, n + 1);
    used.add(`${b}${n}`);
    return [g.id, `${b}${n}`];
  }));
}

// 前兩個字：照使用者看到的一個個字切（表情符號、組合字不切壞），沒有 Intl.Segmenter 時照 Unicode 字元切。
function firstTwo(text) {
  if (typeof Intl?.Segmenter === 'function') return [...new Intl.Segmenter('zh-Hant', { granularity: 'grapheme' }).segment(text)].slice(0, 2).map((x) => x.segment).join('');
  return [...text].slice(0, 2).join('');
}

// 本週沒掛目標（goal 是 null，或掛到不在 week.goals 的編號）的做完幾件、共幾件：{done, total}。做完組「不掛目標」那段用。
export function ungoaled(snapshot) {
  const known = new Set(objects(snapshot?.week?.goals).filter((g) => Number.isFinite(g.id)).map((g) => g.id));
  const out = { done: 0, total: 0 };
  for (const j of jobsOf(snapshot)) {
    if (!inWeek(j) || known.has(j.goal)) continue;
    out.total++;
    if (j.state === 'finished') out.done++;
  }
  return out;
}

// 規劃中那句的數字：{start, end, planned, avg, diff, unpicked, unpickedYou}。
//   planned 本週件數；avg 過去幾週做完件數的平均（四捨五入，沒有資料是 null）；diff = planned - avg；
//   unpicked 本週裡有去處鈕、還沒選的件數；unpickedYou 其中停在等你組（含晚點提醒）的件數。
export function planLine(snapshot) {
  const w = snapshot?.week;
  if (!w || typeof w !== 'object') return null;
  const week = jobsOf(snapshot).filter(inWeek);
  const before = (Array.isArray(w.done_before) ? w.done_before : []).filter(Number.isFinite);
  const avg = before.length ? Math.round(before.reduce((a, b) => a + b, 0) / before.length) : null;
  const left = week.filter(unpicked);
  return {
    start: w.start, end: w.end, weeks: before.length,
    planned: week.length, avg, diff: avg === null ? null : week.length - avg,
    unpicked: left.length,
    unpickedYou: left.filter((j) => ['you', 'snoozed'].includes(slotOf(j))).length,
  };
}

// 回顧中那句的數字：{start, end, done, notDone, unpicked}。
export function reviewLine(snapshot) {
  const w = snapshot?.week;
  if (!w || typeof w !== 'object') return null;
  const week = jobsOf(snapshot).filter(inWeek);
  const done = week.filter((j) => j.state === 'finished').length;
  return { start: w.start, end: w.end, done, notDone: week.length - done, unpicked: week.filter(unpicked).length };
}

// 這件在以後裡放超過四週了嗎（剛好四週不算）。以後清單每列的「超過四週」也用這個。
export function isStaleLater(job, now) {
  return Number.isFinite(now) && job?.place === 'later' && Number.isFinite(job.place_since) && job.place_since < now - STALE_DAYS * DAY;
}

// 以後裡放超過四週的件數。
export function staleLater(snapshot, now) {
  return jobsOf(snapshot).filter((j) => isStaleLater(j, now)).length;
}

// 早會稿沒拿掉的句子。
export function shownLines(standup) {
  return objects(standup?.lines).filter((l) => l.dropped !== true);
}

const PART_ORDER = Object.keys(STANDUP_PART);

// 早會稿攤開的結構：[{stream, parts: [{part, lines}]}]。依 stream 分段（照第一次出現的順序），
// 段內照 done、doing、you 排，拿掉的句子不算；整段都拿掉了那段就不出現。不認得的 part 放最後。
export function standupParts(standup) {
  const streams = new Map();
  for (const l of shownLines(standup)) {
    const name = typeof l.stream === 'string' && l.stream.trim() ? l.stream : '沒寫主線';
    if (!streams.has(name)) streams.set(name, new Map());
    const parts = streams.get(name);
    const key = PART_ORDER.includes(l.part) ? l.part : 'other';
    if (!parts.has(key)) parts.set(key, []);
    parts.get(key).push(l);
  }
  const rank = (p) => (PART_ORDER.includes(p) ? PART_ORDER.indexOf(p) : PART_ORDER.length);
  return [...streams].map(([stream, parts]) => ({
    stream,
    parts: [...parts].sort(([a], [b]) => rank(a) - rank(b)).map(([part, lines]) => ({ part, lines })),
  }));
}

// 〔複製〕出來的純文字：每段主線名一行、小段標一行、每句「・」開頭；段與段之間空一行。
export function standupText(standup) {
  return standupParts(standup)
    .map((s) => [s.stream, ...s.parts.flatMap((p) => [STANDUP_PART[p.part] ?? '其他', ...p.lines.map((l) => `・${l.text ?? ''}`)])].join('\n'))
    .join('\n\n');
}
