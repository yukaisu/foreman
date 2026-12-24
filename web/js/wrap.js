// 首頁最上面兩區：「收尾」（合併後要你決定或動手的剩事，照塊）與「剛做完」（最近三天）。欄位見格式說明「收尾」。
// 哪件要你、哪件不用你在 wrapOf（純函式，不碰畫面）；按鈕跟總表共用 rows.js 的 button()，不另寫送出。
import { h } from './dom.js';
import { onBoard, slotOf } from './board.js';
import { button, OPEN_LABEL, rowState, whyLine } from './rows.js';
import { headline, REVIEW_PICK, snoozeText, waitsText } from './text.js';

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
const str = (v) => (typeof v === 'string' ? v.trim() : '');
// 剛做完超過幾件就收起來。
const DONE_SHOWN = 5;

// 這件剩事現在要不要你：後端說要你，而且沒變成工作、變成的那件放棄了、或那件正落在等你組。
// 跟總表用同一個 slotOf：按過晚點提醒、移到暫停的，兩邊同時換位置，不會各留一份。
function needsYou(item, job) {
  if (item.you !== true) return false;
  if (!item.job) return true;
  return !!job && (job.place === 'dropped' || (onBoard(job) && slotOf(job) === 'you'));
}

// 回 null（後端沒給這欄），或：
//   blocks  有要你的塊 [{id, name, why, count, items: [{item, job, same}]}]，只帶要你的；same 是排在前面、指到同一件工作的那件剩事
//   idle    現在不用你的 [{item, job}]；dropped 最近劃掉的
//   done    剛做完的 [{id, title, delivered, left, where, yours}]，yours 是剩下的裡面要你的幾件，where 是它們在上面哪幾塊
//   count   要你的件數（同一件工作只算一次）；jobs 那幾件的工作編號，總表的等你組不再列
export function wrapOf(snapshot) {
  const w = snapshot?.wrap_up;
  if (!w || typeof w !== 'object') return null;
  const jobs = new Map(objects(snapshot.jobs).map((j) => [j.id, j]));
  const first = new Map();
  const out = { blocks: [], idle: [], dropped: objects(w.dropped), done: [], count: 0, jobs: new Set() };
  for (const b of objects(w.blocks)) {
    const items = [];
    for (const item of objects(b.items)) {
      const job = jobs.get(item.job?.id) ?? null;
      if (!needsYou(item, job)) {
        if (item.live === true) out.idle.push({ item, job });
        continue;
      }
      // 放棄了的各自要登記，不算同一件。
      const live = job && job.place !== 'dropped' ? job.id : null;
      const same = first.get(live) ?? null;
      if (live !== null && !same) {
        first.set(live, item);
        out.jobs.add(live);
      }
      if (!same) out.count++;
      items.push({ item, job, same });
    }
    if (!items.length) continue;
    const seen = new Set(items.map((x) => (x.job && x.job.place !== 'dropped' ? `job:${x.job.id}` : `item:${x.item.id}`)));
    out.blocks.push({ id: b.id, name: str(b.name), why: str(b.why), count: seen.size, items });
  }
  out.done = objects(w.done).filter((d) => d.job).map((d) => {
    const from = (b) => b.items.filter((x) => x.item.from?.id === d.job.id).length;
    const where = out.blocks.filter(from);
    return {
      id: d.job.id, title: str(d.job.title), delivered: str(jobs.get(d.job.id)?.delivered), left: d.left,
      where: where.map((b) => b.name), yours: where.reduce((n, b) => n + from(b), 0),
    };
  });
  return out;
}

// 要你的一件第二行。
export function youLine({ item, job, same }) {
  if (same) return `跟「${str(same.what)}」一起修`;
  if (!item.job) return [str(item.advice), str(item.note)].filter(Boolean).join('。');
  if (job.place === 'dropped') return `你放棄了：${str(job.dropped_reason) || '沒寫原因'}。要不用做，還是換個做法`;
  if (job.you.kind === 'confirm_start') return 'AI 寫好要改什麼了';
  if (job.you.kind !== 'merge') return headline(job);
  const others = objects(job.pr?.others).length;
  return `修好了，等你合併${others ? `；有 ${others} 個提交沒審過` : ''}`;
}

const PLACE_SAY = { ...REVIEW_PICK, undecided: '還沒決定' };
// 不用你的一件接在後面的那句。
export function idleLine({ item, job }, tz) {
  if (!item.job) return str(item.note) || 'AI 會自己開始';
  if (job && !onBoard(job) && Object.hasOwn(PLACE_SAY, job.place)) return `你移到「${PLACE_SAY[job.place]}」了，要接著做就拉回本週`;
  const slot = job ? slotOf(job) : 'working';
  const say = slot === 'snoozed' ? snoozeText(job.snooze, tz) : slot === 'waiting' ? waitsText(job.waits_for, tz) : 'AI 在做';
  return say.replace(/。$/, '');
}

export function doneLine(d) {
  const left = !(d.left > 0) ? '' : d.where.length ? `剩 ${d.left} 件，${d.yours < d.left ? '要你的' : ''}在上面${d.where.map((n) => `「${n}」`).join('')}` : `剩 ${d.left} 件現在不用你`;
  return [d.delivered.replace(/。$/, ''), left].filter(Boolean).join('。');
}

// 一件的按鈕：沒變成工作的、放棄了的用談的，沒有按鈕。合併只有沒夾帶沒審過的提交時直接給，不然要先打開看。
function itemButtons({ item, job, same }, cx, rs) {
  if (same || !item.job || job.place === 'dropped') return [];
  const kind = job.you.kind;
  const look = (label, cls = 'ghost') => button(cx, rs, job, 'B10', label, { cls, onClick: () => cx.openJob(job) });
  if (kind === 'confirm_start') return [look(OPEN_LABEL.confirm_start, '')];
  if (kind !== 'merge') return [look('看摘要')];
  if (!job.buttons?.B24 || objects(job.pr?.others).length) return [look(OPEN_LABEL.merge, '')];
  return [look('看摘要'), button(cx, rs, job, 'B24', '合併', { cls: '' })];
}

function itemRow(x, cx) {
  const { item, job, same } = x;
  const mine = job && !same && job.place !== 'dropped' ? job.id : null;
  const rs = rowState(mine);
  const acts = itemButtons(x, cx, rs).filter(Boolean);
  return h('li', { class: mine !== null && cx.sel === `job:${mine}` ? 'on' : null, 'data-item': item.id, 'data-job': mine },
    h('div', { class: 'wt' }, h('b', {}, str(item.what)), h('span', {}, youLine(x))),
    acts.length ? h('div', { class: 'acts' }, whyLine(rs), rs.res, acts) : null);
}

function idleRow(x, cx) {
  const what = str(x.item.what);
  const open = x.job?.buttons?.B10 ? h('button', { class: 'crumb', type: 'button', on: { click: () => cx.openJob(x.job) } }, what) : what;
  return h('li', { 'data-item': x.item.id }, open, ` —— ${idleLine(x, cx.tz)}`);
}

// 收成一行的那段。攤不攤開記在總表（cx.keep），重畫照舊；自己開關時不重畫，鍵盤焦點才留在原處。
function fold(key, label, cx, ...body) {
  const el = h('details', { class: 'auto', 'data-fold': key }, h('summary', {}, label), body);
  el.open = cx.isOpen(key);
  el.addEventListener('toggle', () => cx.keep(key, el.open));
  return el;
}

function blockRow(b, cx) {
  return h('div', { class: 'wb', 'data-block': b.id },
    h('div', { class: 'wh' }, h('h4', {}, b.name), h('span', { class: 'n' }, `${b.count} 件`)),
    b.why ? h('p', { class: 'why' }, b.why) : null,
    h('ul', { class: 'it' }, b.items.map((x) => itemRow(x, cx))));
}

function doneRow(d) {
  const line = doneLine(d);
  return h('div', { class: 'wb dn', 'data-done': d.id }, h('div', { class: 'wt' }, h('b', {}, d.title), line ? h('p', { class: 'why' }, line) : null));
}

// 兩區的畫面；都沒東西時是空的。
export function wrapRows(w, cx) {
  if (!w) return [];
  const { blocks, idle, dropped, done } = w;
  const head = (title, n) => h('div', { class: 'gh' }, h('h3', {}, title), h('span', { class: 'n' }, n));
  const out = [];
  if (blocks.length || idle.length || dropped.length) {
    const gone = dropped.length ? [h('p', { class: 'gone' }, '最近劃掉的'), h('ul', {}, dropped.map((x) => h('li', { 'data-item': x.id }, `${str(x.what)} —— ${str(x.how) || '沒寫原因'}`)))] : null;
    const label = idle.length ? `現在不用你的 ${idle.length} 件` : `最近劃掉的 ${dropped.length} 件`;
    out.push(h('section', { class: `grp${blocks.length ? ' you' : ''}`, 'aria-label': '收尾', 'data-wrap': 'blocks' },
      head('收尾', blocks.length ? `${blocks.length} 塊，共 ${w.count} 件要你` : '沒有要你的'),
      blocks.map((b) => blockRow(b, cx)),
      idle.length || gone ? fold('wrap-idle', label, cx, idle.length ? h('ul', {}, idle.map((x) => idleRow(x, cx))) : null, gone) : null));
  }
  if (done.length) {
    const more = done.slice(DONE_SHOWN);
    out.push(h('section', { class: 'grp', 'aria-label': '剛做完', 'data-wrap': 'done' },
      head('剛做完', `${done.length} 件`),
      done.slice(0, DONE_SHOWN).map((d) => doneRow(d)),
      more.length ? fold('wrap-done', `還有 ${more.length} 件`, cx, more.map((d) => doneRow(d))) : null));
  }
  return out;
}
