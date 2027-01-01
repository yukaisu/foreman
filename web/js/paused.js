// 暫停的工作：做到一半的程式在哪、怎麼抓回你的 repo、複製給編輯器 AI 的那段。資料是面板的 `paused_work`（格式說明「面板的欄位」）。
// 只組字，不碰畫面：列與〔複製給編輯器的 AI〕由 views.js 畫。
import { stoppedText } from './text.js';

const str = (v) => (typeof v === 'string' && v.trim() ? v : null);
const strs = (v) => (Array.isArray(v) ? v.filter((x) => str(x)) : []);

// 拉回本週之後、新的內容還沒抓回來時，手上那份是舊的：不在「暫停」一律當沒有。
const pausedWork = (job, data) => (job?.place === 'paused' && data?.paused_work && typeof data.paused_work === 'object' ? data.paused_work : null);
export const pausedReady = (job, data) => pausedWork(job, data)?.state === 'ready';

// 同一件事有兩套字：SHOWN 是面板上的（跟介面用字一致），PASTED 是複製給編輯器 AI 的那段。那段是給 AI 看的，介面改字時不跟著改。
const SHOWN = {
  unknown: '無法確認是否已全部推送至 GitHub', all: '已全部推送至 GitHub', unpushed: (n) => `${n} 個提交尚未推送至 GitHub`,
  lastCommit: '，最後一個提交為暫停時 AI 未完成的修改', only: '，為暫停時 AI 未完成的修改', last: '，最後一個為暫停時 AI 未完成的修改',
  conflict: '衝突', unsolved: '與主分支的衝突尚未解決：', leftOut: '未帶入', notIn: '未納入', other: (at) => `AI 工作資料夾中尚有未納入的變更，位於 ${at}`,
};
const PASTED = {
  unknown: '有沒有全推上 GitHub 看不出來', all: '都在 GitHub 上了', unpushed: (n) => `${n} 個提交還沒推上 GitHub`,
  lastCommit: '，最後一個提交是暫停時 AI 改到一半的', only: '，就是暫停時 AI 改到一半的', last: '，最後一個是暫停時 AI 改到一半的',
  conflict: '衝突', unsolved: '跟主分支的衝突還沒解完：', leftOut: '沒帶到', notIn: '沒收進來', other: (at) => `AI 那份還有改動沒收進來，在 ${at}`,
};

// 有沒有還沒推上 GitHub 的；專案沒有 GitHub 是 null。w 是用哪套字。
function unpushedText(p, w) {
  if (p.on_github !== true) return null;
  const n = p.unpushed;
  if (!Number.isFinite(n)) return `${w.unknown}${p.unsaved ? w.lastCommit : ''}`;
  if (n === 0) return w.all;
  return `${w.unpushed(n)}${p.unsaved ? (n === 1 ? w.only : w.last) : ''}`;
}

// 少了什麼、還有什麼沒做完。w 是用哪套字。
const gaps = (p, w) => [
  [w.conflict, strs(p.unsolved).length ? `${w.unsolved}${strs(p.unsolved).join('、')}` : null],
  [w.leftOut, strs(p.left_out).length ? strs(p.left_out).join('、') : null],
  [w.notIn, str(p.not_in) ? w.other(p.not_in) : null],
].filter(([, v]) => v);

// 卡上的列：[小標, 字, 照貼的指令]。沒開過分支的是空的。reloads：那一頁停好後會自己重抓（新面板的 watchSettle）。
export function pausedRows(job, data, reloads = false) {
  const p = pausedWork(job, data);
  if (!p) return [];
  const rows = [['目前進度', stoppedText(job)]];
  if (p.state === 'stopping') rows.push(['未完成的修改', reloads ? 'AI 正在停止，約需半分鐘；停止後此處會自動顯示取回程式的方式' : 'AI 正在停止，請於約半分鐘後重新開啟此工作']);
  else if (p.state === 'ready') {
    rows.push(
      ['程式位置', `分支 ${p.branch}，位於 ${p.at}`],
      ['取回指令', '在本機 repo 執行以下指令，即可取得此分支：', p.fetch],
      ['未推送', unpushedText(p, SHOWN)],
      ...gaps(p, SHOWN),
    );
  } else rows.push(['未完成的修改', `無法取得取回方式：${str(p.why) ?? '後端未說明原因'}。${str(p.at) ? `程式位於 ${p.at}` : ''}`]);
  return rows.filter(([, v]) => v);
}

const OPEN = ['checking', 'mergeable', 'draft'];
// 複製的那段用的 PR 狀態字：跟面板的 PR_STATES（text.js）分開，理由同 PASTED。
const PR_PASTED = { checking: '等檢查', mergeable: '可以合', merged: '已合併', draft: '草稿', closed: '已關' };
function prLine(pr, branch) {
  if (!pr || !Number.isFinite(pr.number)) return null;
  const known = Object.hasOwn(PR_PASTED, pr.state) ? PR_PASTED[pr.state] : '狀態不明';
  return `PR：#${pr.number}${str(pr.url) ? ` ${pr.url}` : ''}，${OPEN.includes(pr.state) ? `還開著，推到 ${branch} 就會更新它` : known}`;
}

// 複製給編輯器 AI 的那段；抓不回去的是 null。
export function pausedText(job, data) {
  if (!pausedReady(job, data)) return null;
  const p = pausedWork(job, data);
  const step = stoppedText(job);
  const pushed = unpushedText(p, PASTED);
  const again = `${p.branch}-2`;
  const criteria = (Array.isArray(data.criteria?.items) ? data.criteria.items : []).map((c) => str(c?.text)).filter(Boolean);
  const plan = str(data.plan?.text);
  const direction = str(data.direction?.text);
  // 核准過一版、又退回規劃或審計畫：條件要等新計畫核准才換，計畫的檔在 AI 交回時就換了。
  const { track, at } = job.progress ?? {};
  const rewriting = track === 'work' && at < 2 && data.criteria?.version > 0;
  const head = [
    `接著做這件工作：「${(str(job.title) ?? `#${job.id}`).replace(/\s+/g, ' ').trim()}」（foreman 的工作 ${job.id}，暫停中）`,
    step ? `做到哪：${step}` : null,
    `程式在分支 ${p.branch}。先跑這行抓回來，再切到這條分支：`,
    p.fetch,
    `這行被拒，表示那條分支你抓過了：把最後的名字改成 ${again} 再跑`,
    p.on_github === true ? `改過名字的，推的時候用 git push origin ${again}:${p.branch}` : null,
    pushed ? `沒推的：${pushed}` : null,
    !pushed && p.unsaved ? '最後一個提交是暫停時 AI 改到一半的' : null,
    ...gaps(p, PASTED).map(([k, v]) => `${k}：${v}`),
    prLine(job.pr, p.branch),
    '在這裡接手之後，不要再到 foreman 按〔移回本週〕：foreman 會從暫停時的樣子接著做',
  ];
  return [
    head.filter(Boolean).join('\n'),
    rewriting ? '計畫退回重寫中：完成條件是上次核准的那版，計畫可能是還沒核准的新版，兩邊對不上時先問我' : null,
    criteria.length ? `怎樣算做完：\n${criteria.map((c, i) => `${i + 1}. ${c}`).join('\n')}` : null,
    plan ? `計畫全文：\n${plan}` : null,
    !plan && direction ? `方向全文：\n${direction}` : null,
  ].filter(Boolean).join('\n\n');
}
