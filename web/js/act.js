// 最小外框，之後由面板與送出那次改動換成完整版（真的送出、處理中、按兩下確認、原因框、畫面過期）。
// 這一版按了只記下「還沒接上」，畫面照 resultFor 把它寫在那顆按鈕旁。
// 結果字以那件工作為鍵；頁面層按鈕用 scope（沒給是 page）。
import { NOT_YET } from './topbar.js';

const results = new Map();

const keyOf = (jobOrScope) => (jobOrScope && typeof jobOrScope === 'object' ? `job:${jobOrScope.id}` : String(jobOrScope ?? 'page'));

// opts：{code, action, variant, job, check, input, reason, label, scope, onOk}。input 是函式時回 null 就不送。
export function press(opts) {
  const input = typeof opts.input === 'function' ? opts.input() : opts.input ?? null;
  if (typeof opts.input === 'function' && input === null) return;
  results.set(keyOf(opts.job ?? opts.scope), NOT_YET);
}

export function resultFor(jobOrScope) {
  return results.get(keyOf(jobOrScope)) ?? '';
}
