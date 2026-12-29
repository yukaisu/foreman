// 暫停的工作：做到一半的程式在哪、怎麼抓回你的 repo、複製給編輯器 AI 的那段。資料是面板的 `paused_work`（格式說明「面板的欄位」）。
// 只組字，不碰畫面：列與〔複製給編輯器的 AI〕由 views.js 畫。
import { PR_STATES, stoppedText } from './text.js';

const str = (v) => (typeof v === 'string' && v.trim() ? v : null);
const strs = (v) => (Array.isArray(v) ? v.filter((x) => str(x)) : []);

// 拉回本週之後、新的內容還沒抓回來時，手上那份是舊的：不在「暫停」一律當沒有。
const pausedWork = (job, data) => (job?.place === 'paused' && data?.paused_work && typeof data.paused_work === 'object' ? data.paused_work : null);
export const pausedReady = (job, data) => pausedWork(job, data)?.state === 'ready';

// 有沒有還沒推上 GitHub 的；專案沒有 GitHub 是 null。
function unpushedText(p) {
  if (p.on_github !== true) return null;
  const n = p.unpushed;
  if (!Number.isFinite(n)) return `有沒有全推上 GitHub 看不出來${p.unsaved ? '，最後一個提交是暫停時 AI 改到一半的' : ''}`;
  if (n === 0) return '都在 GitHub 上了';
  const last = n === 1 ? '就是暫停時 AI 改到一半的' : '最後一個是暫停時 AI 改到一半的';
  return `${n} 個提交還沒推上 GitHub${p.unsaved ? `，${last}` : ''}`;
}

// 少了什麼、還有什麼沒做完：卡上與複製的那段用同一份。
const gaps = (p) => [
  ['衝突', strs(p.unsolved).length ? `跟主分支的衝突還沒解完：${strs(p.unsolved).join('、')}` : null],
  ['沒帶到', strs(p.left_out).length ? strs(p.left_out).join('、') : null],
  ['沒收進來', str(p.not_in) ? `AI 那份還有改動沒收進來，在 ${p.not_in}` : null],
].filter(([, v]) => v);

// 卡上的列：[小標, 字, 照貼的指令]。沒開過分支的是空的。reloads：那一頁停好後會自己重抓（新面板的 watchSettle）。
export function pausedRows(job, data, reloads = false) {
  const p = pausedWork(job, data);
  if (!p) return [];
  const rows = [['做到哪', stoppedText(job)]];
  if (p.state === 'stopping') rows.push(['改到一半的', reloads ? 'AI 正在停下，約半分鐘，停好後這裡會自己換成怎麼把程式抓回你的電腦' : 'AI 正在停下，約半分鐘後重開這張卡']);
  else if (p.state === 'ready') {
    rows.push(
      ['程式在哪', `分支 ${p.branch}，在 ${p.at}`],
      ['抓回來', '在你的 repo 裡跑這行，就有這條分支：', p.fetch],
      ['沒推的', unpushedText(p)],
      ...gaps(p),
    );
  } else rows.push(['改到一半的', `看不出來怎麼抓回來：${str(p.why) ?? '後端沒說原因'}。${str(p.at) ? `程式在 ${p.at}` : ''}`]);
  return rows.filter(([, v]) => v);
}

const OPEN = ['checking', 'mergeable', 'draft'];
function prLine(pr, branch) {
  if (!pr || !Number.isFinite(pr.number)) return null;
  const known = Object.hasOwn(PR_STATES, pr.state) ? PR_STATES[pr.state].text : '狀態不明';
  return `PR：#${pr.number}${str(pr.url) ? ` ${pr.url}` : ''}，${OPEN.includes(pr.state) ? `還開著，推到 ${branch} 就會更新它` : known}`;
}

// 複製給編輯器 AI 的那段；抓不回去的是 null。
export function pausedText(job, data) {
  if (!pausedReady(job, data)) return null;
  const p = pausedWork(job, data);
  const step = stoppedText(job);
  const pushed = unpushedText(p);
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
    ...gaps(p).map(([k, v]) => `${k}：${v}`),
    prLine(job.pr, p.branch),
    '在這裡接手之後，不要再到 foreman 按〔回本週〕：foreman 會從暫停時的樣子接著做',
  ];
  return [
    head.filter(Boolean).join('\n'),
    rewriting ? '計畫退回重寫中：完成條件是上次核准的那版，計畫可能是還沒核准的新版，兩邊對不上時先問我' : null,
    criteria.length ? `怎樣算做完：\n${criteria.map((c, i) => `${i + 1}. ${c}`).join('\n')}` : null,
    plan ? `計畫全文：\n${plan}` : null,
    !plan && direction ? `方向全文：\n${direction}` : null,
  ].filter(Boolean).join('\n\n');
}
