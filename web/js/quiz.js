// 考題的答法：用自己的話答＋〔送出〕〔不會，看答案〕〔先不考〕。左欄「考題」清單（lists.js）、總表看回報那列與
// 它的面板裡的〔附 1 題〕（rows.js、views.js）共用這一份，不各寫一套。
// 畫按鈕的 button、寫停用原因的 whyLine 由呼叫端傳進來（都在 rows.js）：這支不 import rows.js、lists.js，三支不會互相 import。
import { h, fill, icon } from './dom.js';
import { draft, setDraft } from './act.js';
import { quizStateText, tryText } from './text.js';

const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);

// 一題的答案框與三顆按鈕。rs 是那題自己的結果字格（scope quiz:<編號>）；onDone(where) 是看答案、先不考成功後再做的事。
// 回 {box, acts}：那題已經答過（按鈕收掉）時 box 是 null、acts 裡是 null。
export function quizActs({ button, ctx, q, job, rs, onDone = () => {} }) {
  const scope = `quiz:${q.id}`;
  const list = q.buttons ?? {};
  const dk = `quiz:${q.id}`;
  const b = (label, action, extra = {}) => button(ctx, rs, job, 'B28', label, { list, scope, action, key: action, attrs: { 'data-item': `${q.id}-${action}` }, ...extra });
  const send = b('送出', 'quiz_answer', {
    cls: '', draftKeys: [dk],
    input: () => {
      const answer = draft(dk).trim();
      if (!answer) fill(rs.res, '先寫一句再送');
      return answer ? { answer } : null;
    },
  });
  const reveal = b('不會，看答案', 'quiz_reveal', { onOk: () => onDone('移到答完的，答案在那頁') });
  const skip = b('先不考', 'quiz_skip', { cls: 'line', onOk: () => onDone('移到答完的') });
  const box = send ? h('textarea', {
    class: 'fld qa', rows: 2, 'aria-label': '你的答案', placeholder: '用自己的話答', 'data-draft': dk, disabled: send.disabled,
    on: { input: (e) => setDraft(dk, e.target.value) },
  }, draft(dk)) : null;
  return { box, acts: [send, reveal, skip] };
}

// 那件工作的〔附 1 題〕指到哪一題：照 B28 的 check.quiz 到整包的 quizzes 找；找不到回 null。
export function quizOf(snapshot, job) {
  const id = job?.buttons?.B28?.check?.quiz;
  return objects(snapshot?.quizzes).find((q) => q.id === id) ?? null;
}

// 〔附 1 題〕打開時在列下（或面板裡）展開的那塊：題目、答過的、答案框與三顆按鈕、那題的結果字。
export function quizArea({ button, whyLine, ctx, job, rs }) {
  const q = quizOf(ctx.snapshot, job);
  if (!q) return h('div', { class: 'exp quizx', 'data-quiz': 'missing' }, h('span', { class: 'res bad' }, '找不到這題'));
  const { box, acts } = quizActs({ button, ctx, q, job, rs });
  const shown = acts.filter(Boolean);
  return h('div', { class: 'exp quizx', 'data-quiz': q.id },
    h('div', { class: 'xi' }, icon('quiz', 'q'), h('div', {},
      h('div', { class: 'tx' }, h('b', {}, q.question ?? `考題 ${q.id}`)),
      objects(q.tries).map((t) => h('div', { class: 'tx' }, tryText(t))),
      shown.length ? null : h('div', { class: 'tx' }, quizStateText(q.state)),
      box,
      h('div', { class: 'acts' }, shown, whyLine(rs), rs.res, shown.length ? h('span', { class: 'n' }, '不答也能直接按〔看完了〕') : null))));
}
