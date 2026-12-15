// 考題的答法：用自己的話答＋〔送出〕〔不會，看答案〕〔跳過這題〕。左欄「考題」清單（lists.js）、總表看回報那列與
// 它的面板裡的〔附 1 題〕（rows.js、views.js）共用這一份，不各寫一套。
// 畫按鈕的 button、寫停用原因的 whyLine 由呼叫端傳進來（都在 rows.js）：這支不 import rows.js、lists.js，三支不會互相 import。
// 〔不會，看答案〕成功後，答案在那題下面原地展開，附〔知道了〕：按了（或關掉面板、重新從左欄打開考題）那題才搬去「答完的」。
// 後端在看答案那刻就算答完了，所以「還留在原地」只記在這個分頁（revealed、revealedOf）。
import { h, fill, icon } from './dom.js';
import { draft, setDraft } from './act.js';
import { quizStateText, tryText } from './text.js';

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);

// 看了答案、還沒按〔知道了〕的題號；revealedOf 是從看回報那列〔附 1 題〕看的：工作編號 → 題號
// （看完答案後那件的 B28 會被拿掉，照 B28 找不到題目，靠這裡找回那題）。
const revealed = new Set();
const revealedOf = new Map();
export const isRevealed = (id) => revealed.has(id);
// 左欄清單裡看了答案的那幾題搬去「答完的」（關掉面板、從左欄重新打開考題時）。看回報那列的照舊留著，按〔知道了〕或收起題目才走。
export function forgetRevealed() {
  revealed.clear();
}

// 一題的答案框與三顆按鈕。rs 是那題自己的結果字格（scope quiz:<編號>）；onDone(where) 是跳過、按〔知道了〕之後再做的事；
// redraw() 是按〔知道了〕之後重畫（只在畫面上動，不送）。row 為 true 是看回報那列〔附 1 題〕那塊。
// 回 {box, acts}：那題已經答過（按鈕收掉）時 box 是 null、acts 裡是 null；看了答案還沒按〔知道了〕時 box 是答案框、acts 是〔知道了〕。
export function quizActs({ button, ctx, q, job, rs, onDone = () => {}, redraw = null, row = false }) {
  const scope = `quiz:${q.id}`;
  const list = q.buttons ?? {};
  const dk = `quiz:${q.id}`;
  const shown = row ? revealedOf.get(job?.id) === q.id : revealed.has(q.id);
  if (shown) {
    const ack = h('button', {
      class: 'btn sm', type: 'button', 'data-item': `${q.id}-ack`,
      on: { click: () => {
        revealed.delete(q.id);
        if (job) revealedOf.delete(job.id);
        onDone('移到答完的');
        redraw?.();
      } },
    }, '知道了');
    return { box: h('div', { class: 'ans', 'data-answer': q.id }, h('b', {}, '參考答案：'), typeof q.answer === 'string' && q.answer ? q.answer : '後端沒給答案'), acts: [ack] };
  }
  const b = (label, action, extra = {}) => button(ctx, rs, job, 'B28', label, { list, scope, action, key: action, attrs: { 'data-item': `${q.id}-${action}` }, ...extra });
  const send = b('送出', 'quiz_answer', {
    cls: '', draftKeys: [dk],
    input: () => {
      const answer = draft(dk).trim();
      if (!answer) fill(rs.res, '先寫一句再送');
      return answer ? { answer } : null;
    },
  });
  const reveal = b('不會，看答案', 'quiz_reveal', {
    okText: () => '答案在下面',
    onOk: () => {
      revealed.add(q.id);
      if (row && job) revealedOf.set(job.id, q.id);
    },
  });
  const skip = b('跳過這題', 'quiz_skip', { cls: 'line', onOk: () => onDone('移到答完的') });
  const box = send ? h('textarea', {
    class: 'fld qa', rows: 2, 'aria-label': '你的答案', placeholder: '用自己的話答', 'data-draft': dk, disabled: send.disabled,
    on: { input: (e) => setDraft(dk, e.target.value) },
  }, draft(dk)) : null;
  return { box, acts: [send, reveal, skip] };
}

// 那件工作的〔附 1 題〕指到哪一題：照 B28 的 check.quiz 到整包的 quizzes 找；那件剛看完答案（B28 拿掉了）照 revealedOf 找。找不到回 null。
export function quizOf(snapshot, job) {
  const id = job?.buttons?.B28?.check?.quiz ?? revealedOf.get(job?.id);
  return objects(snapshot?.quizzes).find((q) => q.id === id) ?? null;
}

// 〔附 1 題〕打開時在列下（或面板裡）展開的那塊：題目、答過的、答案框與三顆按鈕、那題的結果字。
// close() 是按〔知道了〕之後收起這塊（呼叫端給：列上與面板各自的攤開狀態）。
export function quizArea({ button, whyLine, ctx, job, rs, close = null }) {
  const q = quizOf(ctx.snapshot, job);
  if (!q) return h('div', { class: 'exp quizx', 'data-quiz': 'missing' }, h('span', { class: 'res bad' }, '找不到這題'));
  const { box, acts } = quizActs({ button, ctx, q, job, rs, row: true, onDone: () => close?.() });
  const shown = acts.filter(Boolean);
  const answering = shown.some((b) => b.dataset.button === 'B28');
  return h('div', { class: 'exp quizx', 'data-quiz': q.id },
    h('div', { class: 'xi' }, icon('quiz', 'q'), h('div', {},
      h('div', { class: 'tx' }, h('b', {}, q.question ?? `考題 ${q.id}`)),
      objects(q.tries).map((t) => h('div', { class: 'tx' }, tryText(t))),
      shown.length ? null : h('div', { class: 'tx' }, quizStateText(q.state)),
      box,
      h('div', { class: 'acts' }, shown, whyLine(rs), rs.res, answering ? h('span', { class: 'n' }, '不答也能直接按〔看完了〕') : null))));
}
