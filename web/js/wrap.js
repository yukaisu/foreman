// 首頁最上面兩區：「收尾」（合併後要你決定或動手的剩事，照塊）與「最近完成」（交接完、還沒在新面板按〔標示已讀〕的）。欄位見格式說明「收尾」。
// 新面板的〔收尾〕（wrapPanel）用同一份資料與同一套列，結果照塊併進去；〔標示完成〕〔標示不處理〕只在新面板畫（cx.closeable）。
// 哪件要你、哪件不用你在 wrapOf（純函式，不碰畫面）；按鈕跟總表共用 rows.js 的 button()，不另寫送出。
// 〔引導討論〕〔討論結果〕複製一句，貼到新對話就有 AI 照 `foreman job discuss` 印的帶使用者談。不做成一按就開新對話：VSCode 內建瀏覽器會擋掉那種連結、什麼都不說。
import { fill, h } from './dom.js';
import { onBoard, slotOf } from './board.js';
import { resultFor } from './act.js';
import { button, OPEN_LABEL, resultSpan, rowState, whyLine } from './rows.js';
import { blockedLabel, headline, monthDay, onlyHere, REVIEW_PICK, snoozeText, unseenOf, waitingWords, waitsText } from './text.js';

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
const str = (v) => (typeof v === 'string' ? v.trim() : '');
// 一句拿掉結尾的句號；後面還要接字時用 stop，剛好留一個句號，問號、驚嘆號結尾的不再加。
const open = (v) => str(v).replace(/。+$/, '');
const stop = (v) => open(v).replace(/([^！？!?])$/u, '$1。');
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
//   idle    現在不用你的 [{item, job}]；dropped 最近移除
//   done    剛做完的 [{id, code, title, project, at, merged, delivered, left, blocks, where, yours, buttons, touched}]，yours 是剩下的裡面要你的幾件，where 是它們在上面哪幾塊（塊名），
//           touched 是合進去時動到的把關檔 {files, total, said}（沒有是 null），
//           blocks 是後端給的塊號，merged 是 you（你按的合併）、auto（自己合的）或 null，buttons 放〔標示已讀〕（B100）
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
    const job = jobs.get(d.job.id);
    return {
      id: d.job.id, code: str(job?.code) || `#${d.job.id}`, title: str(d.job.title), project: str(d.project), at: d.at, delivered: str(job?.delivered), left: d.left,
      blocks: Array.isArray(d.blocks) ? d.blocks : [], where: where.map((b) => b.name), yours: where.reduce((n, b) => n + from(b), 0),
      merged: ['you', 'auto'].includes(d.merged) ? d.merged : null, buttons: d.buttons && typeof d.buttons === 'object' ? d.buttons : null,
      touched: touchedOf(d.touched),
    };
  });
  return out;
}

// 新面板〔收尾〕怎麼分組：有要你的剩事的塊各一組，做完的結果掛在它剩事所在、又有要你的第一塊；
// 掛不上的照專案各一組「<專案>　剛做完」。順序：塊照編號，再來剛做完那幾組（照第一件出現的先後）。
export function wrapGroupsOf(w) {
  if (!w) return [];
  const groups = w.blocks.map((b) => ({ key: `block:${b.id}`, name: b.name, block: b, results: [], items: b.items }));
  const byBlock = new Map(groups.map((g) => [g.block.id, g]));
  const byProject = new Map();
  for (const d of w.done) {
    const home = d.blocks.map((id) => byBlock.get(id)).find(Boolean);
    if (home) { home.results.push(d); continue; }
    const name = d.project || '未指定專案';
    if (!byProject.has(name)) byProject.set(name, { key: `done:${name}`, name: `${name}　最近完成`, block: null, results: [], items: [] });
    byProject.get(name).results.push(d);
  }
  return [...groups, ...byProject.values()];
}

// 要你的一件第二行。
export function youLine({ item, job, same }) {
  if (same) return `與「${str(same.what)}」一併修正`;
  if (!item.job) return str(item.note) ? stop(item.advice) + open(item.note) : open(item.advice);
  if (job.place === 'dropped' && job.merged_into) return `已併入「${str(job.merged_into.title)}」。請決定納入該工作，或調整做法`;
  if (job.place === 'dropped') return `已放棄：${stop(job.dropped_reason) || '未說明原因。'}請決定不處理，或調整做法`;
  if (job.you.kind === 'confirm_start') return 'AI 已擬定修改內容';
  if (job.you.kind !== 'merge') return headline(job);
  const others = unseenOf(job).length;
  return `已修正，等待合併${others ? `；有 ${others} 個提交未審查` : ''}`;
}

// 不用你的一件接在後面的那句。here 是「到哪裡按」的三種寫法：預設是原本首頁的總表，新面板交自己的。
const BELOW = { pick: '請在總表「新工作」選擇', at: '請在下方總表', why: '原因請見下方總表' };
export function idleLine({ item, job }, tz, here = BELOW) {
  if (!item.job) return str(item.note) || 'AI 會自動開始';
  if (job && !onBoard(job) && job.place === 'undecided') return `尚未決定執行週次，${here.pick}`;
  if (job && !onBoard(job) && Object.hasOwn(REVIEW_PICK, job.place)) return `已移至「${REVIEW_PICK[job.place]}」，如需繼續，請${job.place === 'paused' ? '按〔繼續〕' : '移回本週'}並按〔開始〕`;
  if (job?.you?.kind === 'unreadable') return `無法讀取此工作，${here.at}處理`;
  const slot = job ? slotOf(job) : 'working';
  if (slot === 'not_started') return job.approved_waiting_start === true ? `等待按〔開始實作〕，${here.at}操作` : `尚未按〔開始〕，${here.at}操作`;
  if (job?.state === 'ai_gone') return `AI 已停止，${here.at}按〔重新開始〕`;
  if (slot === 'working' && job?.ai?.blocked) return `${blockedLabel(job.ai.blocked.why)}，${here.why}`;
  const say = slot === 'snoozed' ? snoozeText(job.snooze, tz) : slot === 'waiting' ? waitsText(job.waits_for, tz, job.card?.wait) : 'AI 執行中';
  return say.replace(/。$/, '');
}

// 後端給的 touched 只留認得的欄位；檔名與那句都沒有就當沒給。
function touchedOf(t) {
  if (!t || typeof t !== 'object') return null;
  const files = Array.isArray(t.files) ? t.files.filter((f) => typeof f === 'string' && f) : [];
  const said = str(t.said);
  if (!files.length && !said) return null;
  return { files, total: Number.isInteger(t.total) ? t.total : files.length, said };
}

// 合進去時審程式的 AI 說動到什麼、程式比對出來動到哪些把關檔；都沒有是空字串。漏判「放鬆」時靠這句發現。
export function touchedLine(d) {
  const t = d.touched;
  if (!t) return '';
  const files = t.files.length ? `變更的受保護檔案：${t.files.join('、')}${t.total > t.files.length ? ` 等 ${t.total} 個` : ''}` : '';
  const said = t.said ? open(`審查 AI 表示${t.said}`) : '';
  return [said, files].filter(Boolean).join('。');
}

export function doneLine(d) {
  const left = !(d.left > 0) ? '' : d.where.length ? `尚餘 ${d.left} 件，${d.yours < d.left ? '需要處理的' : ''}在上方${d.where.map((n) => `「${n}」`).join('')}` : `尚餘 ${d.left} 件，目前無需處理`;
  const rest = [left, touchedLine(d)].filter(Boolean).join('。');
  return rest ? stop(d.delivered) + rest : open(d.delivered);
}

// 一件該畫哪幾顆 [編號, 字, 樣式]：沒變成工作的、放棄了的用談的，沒有按鈕。
// 〔合併〕只有 PR 裡沒有別人推的提交（審過的也算：先看過有哪些再合）、不是靠這台電腦檢查過的、你說過的話也都有 AI 照做、沒有還沒談定的才直接給，不然要先打開看：後端照樣收，擋的只有這裡。
export function buttonsOf({ item, job, same }) {
  if (same || !item.job || job.place === 'dropped') return [];
  const kind = job.you.kind;
  if (kind === 'confirm_start') return [['B10', OPEN_LABEL.confirm_start, '']];
  if (kind !== 'merge') return [['B10', '檢視摘要', 'ghost']];
  if (!job.buttons?.B24 || objects(job.pr?.others).length || onlyHere(job) || waitingWords(job).length || objects(job.talking).length) return [['B10', OPEN_LABEL.merge, '']];
  return [['B10', '檢視摘要', 'ghost'], ['B24', '合併', '']];
}

// 最後一個有結果的〔取回〕〔標示完成〕〔標示不處理〕〔標示已讀〕的 scope：成功之後那件就從清單不見了，那句結果改寫在標題下面。
let lastTold = null;

const ended = (job) => !!job && (['done', 'dropped'].includes(job.place) || job.state === 'finished');

// 〔標示完成〕〔標示不處理〕之後寫的那句；job 是回來的那件（剩下它的）。按之前還沒結束、按完結束了，才是最後一件也關掉了；
// wasOver 是按之前那件就已經結束（做失敗、放棄了，剩事才算進〔收尾〕那種），那時不寫走完了。
export function closedText(item, done, job, wasOver = false) {
  const end = !wasOver && ended(job) ? `，工作 ${str(job.code) || `#${job.id}`} 已無遺留事項，流程已完成` : '';
  return `完成：「${shortName(item.what)}」已標記為${done ? '已完成' : '不處理'}${end}`;
}

// 〔標示完成〕〔標示不處理〕：只在新面板（cx.closeable），後端給了這兩顆（還收得了）才畫。rs 是那一列的，scope 照件號分開。
function settleButtons(item, cx, rs) {
  if (!cx.closeable || !item.buttons?.B98) return [];
  const scope = `left:${item.id}`;
  const wasOver = ended(objects(cx.snapshot?.jobs).find((j) => j.id === item.from?.id));
  const one = (code, label, done) => button(cx, rs, null, code, label, {
    cls: 'line', list: item.buttons, scope, attrs: { 'data-item': String(item.id) }, okText: (reply) => closedText(item, done, reply.job, wasOver), onOk: () => { lastTold = scope; },
  });
  return [one('B98', '標示完成', true), one('B99', '標示不處理', false)].filter(Boolean);
}

// 按鈕上的 data-item：清單裡好幾件都有同一顆，重畫後焦點才找得回同一件的，不會跳到第一件。
function itemRow(x, cx) {
  const { item, job, same } = x;
  const mine = job && !same && job.place !== 'dropped' ? job.id : null;
  const rs = rowState(mine ?? (cx.closeable && item.buttons?.B98 ? `left:${item.id}` : null));
  const acts = [...buttonsOf(x).map(([code, label, cls]) => button(cx, rs, job, code, label, { cls, attrs: { 'data-item': String(item.id) }, ...(code === 'B10' ? { onClick: () => cx.openJob(job) } : {}) })), ...settleButtons(item, cx, rs)].filter(Boolean);
  return h('li', { class: mine !== null && cx.sel === `job:${mine}` ? 'on' : null, 'data-item': item.id, 'data-job': mine },
    h('div', { class: 'wt' }, h('b', {}, str(item.what)), h('span', {}, youLine(x))),
    acts.length ? h('div', { class: 'acts' }, whyLine(rs), rs.res, acts) : null);
}

function idleRow(x, cx) {
  const what = str(x.item.what);
  const open = x.job?.buttons?.B10 ? h('button', { class: 'crumb', type: 'button', on: { click: () => cx.openJob(x.job) } }, what) : what;
  const rs = rowState(`left:${x.item.id}`);
  const acts = settleButtons(x.item, cx, rs);
  if (!acts.length) return h('li', { 'data-item': x.item.id }, open, ` —— ${idleLine(x, cx.tz, cx.here)}`);
  return h('li', { 'data-item': x.item.id }, h('div', { class: 'gl' }, h('span', { class: 'tx' }, open, ` —— ${idleLine(x, cx.tz, cx.here)}`), h('div', { class: 'acts' }, whyLine(rs), rs.res, acts)));
}

// 〔取回〕之後寫的那句：放回清單的回原本那件工作，另開的回新的那件，讀不回來是 null。
export function backText(from, job) {
  if (!job) return '完成：已取回，請見上方「收尾」';
  return job.id === from?.id ? '完成：已移回「收尾」' : `完成：已建立新工作「${str(job.title)}」，擬定修改內容後會等待處理`;
}

// 最近移除的一件：右邊〔取回〕，處理中、沒成功的原因寫在同一件裡。
function goneRow(x, cx) {
  const rs = rowState(`back:${x.id}`);
  const back = button(cx, rs, null, 'B81', '取回', {
    list: x.buttons ?? {}, scope: `back:${x.id}`, attrs: { 'data-item': String(x.id) }, okText: (reply) => backText(x.from, reply.job), onOk: () => { lastTold = `back:${x.id}`; },
  });
  return h('li', { 'data-item': x.id }, h('div', { class: 'gl' },
    h('span', { class: 'tx' }, `${str(x.what)} —— ${str(x.how) || '未說明原因'}`),
    h('div', { class: 'acts' }, whyLine(rs), rs.res, back)));
}

// 收成一行的那段。攤不攤開記在總表（cx.keep），重畫照舊；自己開關時不重畫，鍵盤焦點才留在原處。
function fold(key, label, cx, ...body) {
  const el = h('details', { class: 'auto', 'data-fold': key }, h('summary', { on: { click: () => cx.keep(key, !el.open) } }, label), body);
  el.open = cx.isOpen(key);
  // 不是點標題打開的（例：瀏覽器頁內搜尋）靠這個記。
  el.addEventListener('toggle', () => cx.keep(key, el.open));
  return el;
}

// 一格指令的字：單引號包起來，路徑有空白也跑得動。
export const quote = (v) => `'${v.replaceAll("'", "'\\''")}'`;
// 塊名、標題是 AI 寫的字：換行、看不見的字拿掉（接表情用的那個留著），最多 40 字，「」換掉才不會提早收尾。
const NAME_MAX = 40;
function shortName(v) {
  const s = [...str(v).replace(/(?:(?!(?<=[\p{Extended_Pictographic}\p{EMod}\ufe0f])\u200d(?=\p{Extended_Pictographic}))[\s\p{C}])+/gu, ' ').replaceAll('「', '『').replaceAll('」', '』').trim()];
  return s.length > NAME_MAX ? `${s.slice(0, NAME_MAX).join('')}…` : s.join('');
}

// 複製的那句，只在這裡組。what 是 {block, name} 或 {job, name}；at 是整包的 discuss（{exe, db}），沒給就用 foreman 這個名字。
export function sentence(what, at) {
  const job = 'job' in what;
  const db = str(at?.db) ? ` --db ${quote(at.db)}` : '';
  const run = `跑 ${str(at?.exe) ? quote(at.exe) : 'foreman'} job discuss ${job ? `--job ${what.job}` : what.block}${db}`;
  return job ? `${run}，照它印的跟我談「${shortName(what.name)}」做得怎麼樣` : `${run}，照它印的帶我把「${shortName(what.name)}」談完`;
}

// 放進剪貼簿：先用現在的寫法，被拒（分頁在別的框裡、沒給權限）改用暫時的文字格。都不行回 false。
export async function toClipboard(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const back = document.activeElement;
    const box = h('textarea', { class: 'copybox', 'aria-hidden': 'true', tabindex: '-1' });
    box.value = text;
    document.body.append(box);
    box.select();
    let ok = false;
    try {
      ok = document.execCommand('copy');
    } catch { /* 這個瀏覽器沒有這種寫法：照沒複製到走 */ }
    box.remove();
    back?.focus?.({ preventScroll: true });
    return ok;
  }
}

// 最後一次複製的：{key, text, ok}。剪貼簿只放得下一句，所以只有最後按的那顆寫「已複製」。
let copied = null;

// 照 copied 填結果字與那句原文。原地換字、不重畫，剛按的那顆才留著鍵盤焦點；重畫時（wrapRows）再填一次。
function showCopied(root) {
  for (const el of root.querySelectorAll('[data-copied]')) {
    const mine = copied?.key === el.dataset.copied ? copied : null;
    if (el.classList.contains('raw')) {
      el.hidden = !mine || mine.ok;
      fill(el, el.hidden ? null : mine.text);
    } else {
      el.className = `res${mine ? (mine.ok ? ' ok' : ' bad') : ''}`;
      fill(el, mine ? (mine.ok ? '已複製，請貼至新對話' : '瀏覽器拒絕複製，請手動選取') : null);
    }
  }
}

// 別處的〔帶我討論〕（記下的事每一組）也走這裡：剪貼簿只放得下一句，整頁只有最後按的那顆寫「已複製」。
// key 要跟收尾的 job:、block: 分得開。回複製成功沒。
export async function copyAndShow(key, text) {
  copied = { key, text, ok: await toClipboard(text) };
  showCopied(document);
  return copied.ok;
}
export { showCopied };

// 一顆複製的按鈕：acts 放標題右邊，raw 是複製不了時才出現的那句原文。
function talk(cx, code, label, what, cls) {
  const key = 'job' in what ? `job:${what.job}` : `block:${what.block}`;
  const onClick = async () => {
    await copyAndShow(key, sentence(what, cx.snapshot.discuss));
  };
  return {
    acts: h('div', { class: 'talk' }, h('span', { 'aria-live': 'polite', 'data-copied': key }), button(cx, null, null, code, label, { cls, always: true, attrs: { 'data-item': key }, onClick })),
    raw: h('code', { class: 'raw', 'data-copied': key }),
  };
}

function blockRow(b, cx, i) {
  const t = talk(cx, 'B79', '引導討論', { block: b.id, name: b.name }, i ? 'ghost' : '');
  return h('div', { class: 'wb', 'data-block': b.id },
    h('div', { class: 'wh' }, h('h4', {}, b.name), h('span', { class: 'n' }, `${b.count} 件`), t.acts),
    t.raw,
    b.why ? h('p', { class: 'why' }, b.why) : null,
    h('ul', { class: 'it' }, b.items.map((x) => itemRow(x, cx))));
}

function doneRow(d, cx) {
  const line = doneLine(d);
  const t = talk(cx, 'B80', '討論結果', { job: d.id, name: d.title }, 'ghost');
  return h('div', { class: 'wb', 'data-done': d.id },
    h('div', { class: 'dn' }, h('div', { class: 'wt' }, h('b', {}, d.title), line ? h('p', { class: 'why' }, line) : null), t.acts),
    t.raw);
}

// 剛按完〔取回〕〔標示完成〕〔標示不處理〕〔標示已讀〕的那句結果。
function toldLine() {
  const told = lastTold === null ? null : resultFor(lastTold);
  return told?.phase === 'ok' ? h('p', { class: 'took' }, resultSpan(told)) : null;
}

// 收起來的「現在不用你的」，裡面接最近關閉（新面板傳 closeable）或最近移除（原本首頁）。
function idleFold(w, cx) {
  const { idle, dropped } = w;
  const goneName = cx.closeable ? '最近關閉' : '最近移除';
  const gone = dropped.length ? [h('p', { class: 'gone' }, goneName), h('ul', {}, dropped.map((x) => goneRow(x, cx)))] : null;
  const label = idle.length ? `無需處理 ${idle.length} 件` : `${goneName} ${dropped.length} 件`;
  return idle.length || gone ? fold('wrap-idle', label, cx, idle.length ? h('ul', {}, idle.map((x) => idleRow(x, cx))) : null, gone) : null;
}

// 做完那件的時間：你按〔合併〕的寫「你 12/30 合併的」，照勾的或〔做到好〕自己合的寫「12/30 自動合併的」，沒有合併那步寫「12/30 做完」。
export function resultWhen(d, tz) {
  if (!Number.isFinite(d.at)) return '已完成。';
  const day = monthDay(d.at, tz);
  return d.merged === 'you' ? `${day} 由你合併。` : d.merged === 'auto' ? `${day} 自動合併。` : `${day} 完成。`;
}

// 新面板〔收尾〕裡做完的一件：標題、改完有什麼不一樣接「C709，你 12/30 合併的。」，右邊〔標示已讀〕；
// 自己一組（剛做完那種）的另有〔討論結果〕，掛在塊裡的用整塊的〔引導討論〕談。
function resultRow(d, cx, alone) {
  const t = alone ? talk(cx, 'B80', '討論結果', { job: d.id, name: d.title }, 'line') : null;
  const scope = `seen:${d.id}`;
  const rs = rowState(scope);
  const seen = d.buttons?.B100 ? button(cx, rs, null, 'B100', '標示已讀', {
    cls: 'line', list: d.buttons, scope, attrs: { 'data-item': scope }, okText: () => `完成：「${shortName(d.title)}」已標示為已讀`, onOk: () => { lastTold = scope; },
  }) : null;
  const left = alone && d.left > 0 ? `尚餘 ${d.left} 件，目前無需處理。` : '';
  const touched = touchedLine(d) ? stop(touchedLine(d)) : '';
  const acts = t || seen ? h('div', { class: 'acts' }, whyLine(rs), rs.res, t?.acts, seen) : null;
  return h('li', { 'data-done': d.id }, h('div', { class: 'wt' }, h('b', {}, d.title), h('span', {}, `${stop(d.delivered)}${d.code}，${resultWhen(d, cx.tz)}${left}${touched}`)), acts, t?.raw);
}

function groupBox(g, cx) {
  const t = g.block ? talk(cx, 'B79', '引導討論', { block: g.block.id, name: g.name }, 'line') : null;
  const n = [g.results.length ? `${g.results.length} 件結果` : '', g.items.length ? `${g.items.length} 項遺留事項` : ''].filter(Boolean).join('、');
  const part = (name, rows) => (rows.length ? [h('h5', {}, name), h('ul', { class: 'it' }, rows)] : null);
  return h('section', { class: 'wb wg', 'data-group': g.key, 'data-block': g.block?.id ?? null },
    h('div', { class: 'wh' }, h('h4', {}, g.name), h('span', { class: 'n' }, n), t?.acts),
    t?.raw,
    g.block?.why ? h('p', { class: 'why' }, g.block.why) : null,
    part('完成結果', g.results.map((d) => resultRow(d, cx, !g.block))),
    part('遺留事項', g.items.map((x) => itemRow(x, cx))));
}

// 新面板〔收尾〕整塊：剛按完的結果、照 wrapGroupsOf 一組一框、最後收起來的「現在不用你的」。都沒有寫一句。
export function wrapPanel(w, cx) {
  if (!w) return [h('p', {}, '收尾資料尚未載入。')];
  const groups = wrapGroupsOf(w);
  const out = [toldLine(), groups.map((g) => groupBox(g, cx)), idleFold(w, cx)];
  if (!groups.length && !w.idle.length && !w.dropped.length) out.push(h('p', {}, '已全部處理完畢。'));
  out.flat().filter(Boolean).forEach(showCopied);
  return out;
}

// 兩區的畫面；都沒東西時是空的。
export function wrapRows(w, cx) {
  if (!w) return [];
  const { blocks, idle, dropped, done } = w;
  const head = (title, n) => h('div', { class: 'gh' }, h('h3', {}, title), h('span', { class: 'n' }, n));
  const out = [];
  if (blocks.length || idle.length || dropped.length) {
    out.push(h('section', { class: `grp${blocks.length ? ' you' : ''}`, 'aria-label': '收尾', 'data-wrap': 'blocks' },
      head('收尾', blocks.length ? `${blocks.length} 組，共 ${w.count} 件需要處理` : '目前沒有需要處理的事項'),
      toldLine(),
      blocks.map((b, i) => blockRow(b, cx, i)),
      idleFold(w, cx)));
  }
  if (done.length) {
    const more = done.slice(DONE_SHOWN);
    out.push(h('section', { class: 'grp', 'aria-label': '最近完成', 'data-wrap': 'done' },
      head('最近完成', `${done.length} 件`),
      done.slice(0, DONE_SHOWN).map((d) => doneRow(d, cx)),
      more.length ? fold('wrap-done', `另有 ${more.length} 件`, cx, more.map((d) => doneRow(d, cx))) : null));
  }
  out.forEach(showCopied);
  return out;
}
