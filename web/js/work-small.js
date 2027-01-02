// 新面板右下角的〔小事清單〕：AI 做完工作時順便發現、收進清單還沒做掉的小事。只給看，沒有會改東西的按鈕。
// 資料是整包的 `chores`（格式說明「一包首頁資料」）；在等什麼那句後端寫好整句，這裡只分段。
import { fill, h } from './dom.js';
import { jobCode } from './work-data.js';

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);

// 整包 → 一段一段 [{project, job, waits, items}]：專案、在哪一件裡做、在等什麼三樣都一樣的合成一段，那句才不會每件重複。
// 後端沒給這一欄（還是舊版）回 null。
export function smallOf(snapshot) {
  if (!Array.isArray(snapshot?.chores)) return null;
  const parts = new Map();
  for (const c of objects(snapshot.chores)) {
    const key = JSON.stringify([c.project, c.job?.id ?? null, c.waits]);
    if (!parts.has(key)) parts.set(key, { project: c.project, job: c.job ?? null, waits: c.waits, items: [] });
    parts.get(key).items.push({ id: c.id, what: c.what, from: objects(c.from) });
  }
  return [...parts.values()];
}

const EMPTY = '目前沒有小事。AI 完成工作時發現的小事會先記錄於此，同一專案累積三件或放置滿三天時，會建立一件工作一併處理。';

export function renderSmall(snapshot, env) {
  const box = document.getElementById('small');
  const opener = document.getElementById('small-btn');
  const parts = smallOf(snapshot);
  const open = env.small && parts !== null;
  const top = box.scrollTop;
  opener.hidden = parts === null;
  opener.setAttribute('aria-expanded', String(open));
  box.hidden = !open;
  if (!open) return fill(box);
  const has = new Set(objects(snapshot.jobs).map((j) => j.id));
  // 同一件工作會出現好幾次，data-k 要帶是哪一格的，重畫後焦點才回得到同一顆。整包裡沒有那件就只寫字。
  const link = (at, job) => (has.has(job.id)
    ? h('button', { class: 'lk', type: 'button', title: job.title, 'data-k': `small:${at}:${job.id}`, on: { click: () => env.on.open(job.id) } }, jobCode(job)) : jobCode(job));
  const item = (c) => h('li', {}, h('b', {}, c.what), c.from.map((job, i) => [i ? '、' : null, link(c.id, job)]), c.from.length ? ' 發現' : null);
  fill(box, h('header', {}, h('b', {}, '小事清單')), parts.length ? parts.map((p) => h('section', {}, h('h3', {}, p.project),
    h('p', { class: 'way' }, p.job ? ['於 ', link(`in-${p.items[0].id}`, p.job), ' 一併處理'] : p.waits), h('ul', {}, p.items.map(item)))) : h('p', { class: 'em' }, EMPTY));
  box.scrollTop = top;
}
