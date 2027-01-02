// 討論停在「看 AI 的回覆」時，全文上面那一塊：一句結論、要你決定的題（最多 3 題）、〔送出選擇〕〔全部採用建議〕。
// 選項都不先點好：沒回不算同意。〔全部採用建議〕只替你點起來，按〔送出選擇〕才送；送出走〔回覆〕（B20），
// 選的答案組成一句話，〔回覆〕框裡打的字接在後面。資料是面板的 summary.opinion（格式說明「面板的摘要」）。
import { h } from './dom.js';
import { draft } from './act.js';
import { button, rowState } from './rows.js';

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);

// 「工作:這一版看法的指紋」→ {題號: 選項代號}。重抓面板不清掉；換了新一版看法（指紋不同）就是另一份。
const chosen = new Map();
const keyOf = (job) => `${job.id}:${job.buttons?.B20?.check ?? job.buttons?.B19?.check ?? ''}`;
const picksOf = (job) => chosen.get(keyOf(job)) ?? {};

// 送成功之後跟〔回覆〕一樣：對話最後接一則「你：…」、切到對話分頁，看得到自己回了什麼。
// 由 views.js 填（它 import 這支，這裡反過來 import 會繞一圈）；沒填時只清掉點選。
export const afterSend = { said: null };

// 這一版的題（形狀不對的題不列）。
export function opinionQuestions(opinion) {
  return objects(opinion?.questions).filter((q) => typeof q.text === 'string' && objects(q.options).length >= 2);
}

// 送出的那句：每題一行「題目 → 選的字」，沒選的寫沒回；框裡有打字接在最後。
export function opinionReply(questions, picks, typed = '') {
  const lines = questions.map((q, i) => {
    const o = objects(q.options).find((x) => x.key === picks[i]);
    // 頭尾的換行會把「一題一行」拆散（後端檢查只看去掉頭尾空白後的字）。
    return `${String(q.text).trim()} → ${o ? String(o.text).trim() : '沒回（不算同意）'}`;
  });
  const said = String(typed ?? '').trim();
  return ['回你問的題：', ...lines, ...(said ? ['', said] : [])].join('\n');
}

// 〔結束討論〕旁原本那句後面接的：這一版有題就接，點了沒送的也算沒送（〔結束討論〕不帶任何字）。
export function opinionNote(opinion) {
  const n = opinionQuestions(opinion).length;
  return n ? `此版本尚有 ${n} 題未送出：按〔結束討論〕不會送出已選的選項，結論只依已回覆的內容撰寫，未回覆的會列為待決定事項；如需採用，請先按〔送出選擇〕。` : '';
}

// wait：面板還在重抓時選項也按不動，點的答案才不會跟到還沒看過的新一版題目上。
function option(job, i, o, on, env, wait) {
  return h('button', {
    class: `op opn-o${on ? ' on' : ''}`, type: 'button', role: 'radio', 'aria-checked': String(on), 'data-k': `opn:${i}:${o.key}`, disabled: wait,
    on: { click: () => { chosen.set(keyOf(job), { ...picksOf(job), [i]: o.key }); env.on.redraw(); } },
  }, h('i', {}), h('b', {}, String(o.text ?? ''), o.recommended === true ? h('em', {}, '建議') : null), h('span', {}, String(o.outcome ?? '')));
}

// view 是 views.js 的 jobView（ctx、面板資料）。不是停在看 AI 的回覆、沒有這一塊的資料（量測、舊的討論）不畫。
export function opinionBlock(job, view, env) {
  const opinion = view?.data?.summary?.opinion;
  if (job?.you?.kind !== 'first_take' || !opinion || typeof opinion.conclusion !== 'string') return null;
  const list = opinionQuestions(opinion);
  const head = h('header', {}, h('h4', {}, opinion.conclusion),
    h('p', {}, list.length ? `有 ${list.length} 題待回覆。未回覆不視為同意，將持續等待。` : '此次沒有需要決定的事項。'));
  if (!list.length) return h('section', { class: 'opn', 'data-row': 'opinion' }, head);
  const picks = picksOf(job);
  const done = list.filter((_, i) => picks[i] !== undefined).length;
  const typed = () => draft(`take:${job.id}`);
  const wait = view.state !== 'ok';
  let sent = '';
  const send = button(view.ctx, { ...rowState(job.id), job }, job, 'B20', '送出選擇', {
    cls: done === list.length ? 'pri' : '',
    input: () => {
      sent = done || typed().trim() ? opinionReply(list, picksOf(job), typed()) : '';
      return sent ? { text: sent } : null;
    },
    draftKeys: [`take:${job.id}`],
    onOk: (reply) => {
      chosen.delete(keyOf(job));
      if (sent) afterSend.said?.(job, sent, reply);
    },
    attrs: { 'data-k': 'opn:send' },
  });
  if (send) {
    send.className = `go${done === list.length ? ' pri' : ''}`;
    if (!done && !typed().trim()) send.disabled = true;
    // 面板還在重抓（這件換了一版）時先按不動，跟〔回覆〕同一條規矩（views.js 的 NEEDS_PANEL）：
    // 畫的還是上一版的題，按下去會拿新一版全文的比對值送出舊題的答案。
    if (wait) send.disabled = true;
  }
  const all = h('button', {
    class: 'go', type: 'button', 'data-k': 'opn:all', disabled: wait,
    on: { click: () => { chosen.set(keyOf(job), Object.fromEntries(list.map((q, i) => [i, objects(q.options).find((o) => o.recommended === true)?.key]).filter(([, k]) => k !== undefined))); env.on.redraw(); } },
  }, '全部採用建議');
  return h('section', { class: 'opn', 'data-row': 'opinion' }, head,
    list.map((q, i) => h('div', { class: 'opn-q' }, h('h5', {}, q.text),
      h('div', { class: 'ops', role: 'radiogroup', 'aria-label': q.text }, objects(q.options).map((o) => option(job, i, o, picks[i] === o.key, env, wait))))),
    h('div', { class: 'opn-f' }, send, all, h('span', {}, `已選 ${done} 題，共 ${list.length} 題`)));
}
