// 暫停的卡上那幾列與〔複製給編輯器的 AI〕那段（paused.js，純函式）。
// 守不到：列畫上畫面、按了真的複製到（web-check 的 checkPausedCopy 守）；抓回來那行真的抓得到（crates/foreman/tests/paused_work.rs 守）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { pausedReady, pausedRows, pausedText } from '../js/paused.js';

const BRANCH = 'foreman/1226-412';
const FETCH = `git -C /srv/shop fetch /srv/repos/j412 refs/foreman/paused-work:${BRANCH}`;
const work = (over = {}) => ({
  state: 'ready', branch: BRANCH, at: '/srv/repos/j412', fetch: FETCH, on_github: true, unpushed: 3, unsaved: true, unsolved: [], left_out: [], not_in: null, why: null, ...over,
});
const job = (over = {}) => ({
  id: 412, title: '結帳頁可以選門市取貨', place: 'paused', progress: { track: 'work', at: 2 },
  pr: { number: 77, state: 'checking', url: 'https://github.com/example/shop/pull/77' }, ...over,
});
const data = (paused = {}, over = {}) => ({
  paused_work: work(paused), plan: { text: '# 選門市取貨\n\n先做選單。', sha: 'a' }, direction: { text: '加一個選單', sha: 'b' },
  criteria: { version: 1, judged_version: null, items: [{ text: '結帳頁選得到門市' }, { text: '訂單上看得到門市名' }] }, ...over,
});
const row = (rows, k) => rows.find((r) => r[0] === k);

test('抓得到：目前進度、程式位置、取回指令那行、未推送', () => {
  assert.deepEqual(pausedRows(job(), data()), [
    ['目前進度', '停在「實作」'],
    ['程式位置', `分支 ${BRANCH}，位於 /srv/repos/j412`],
    ['取回指令', '在本機 repo 執行以下指令，即可取得此分支：', FETCH],
    ['未推送', '3 個提交尚未推送至 GitHub，最後一個為暫停時 AI 未完成的修改'],
  ]);
});

test('沒開過分支、已經不在「暫停」、內容還沒到：什麼都不多，沒有複製', () => {
  for (const [j, d] of [[job(), data({}, { paused_work: null })], [job({ place: 'this_week' }), data()], [job(), null]]) {
    assert.deepEqual(pausedRows(j, d), []);
    assert.equal(pausedText(j, d), null);
    assert.equal(pausedReady(j, d), false);
  }
});

test('未推送：全推了、只剩未完成的修改、無法確認、沒有 GitHub', () => {
  const say = (over) => row(pausedRows(job(), data(over)), '未推送')?.[1];
  assert.equal(say({ unpushed: 0, unsaved: false }), '已全部推送至 GitHub');
  assert.equal(say({ unpushed: 2, unsaved: false }), '2 個提交尚未推送至 GitHub');
  assert.equal(say({ unpushed: 1 }), '1 個提交尚未推送至 GitHub，為暫停時 AI 未完成的修改');
  assert.equal(say({ unpushed: null, unsaved: false }), '無法確認是否已全部推送至 GitHub');
  assert.equal(say({ unpushed: null }), '無法確認是否已全部推送至 GitHub，最後一個提交為暫停時 AI 未完成的修改');
  assert.equal(say({ on_github: false, unpushed: null }), undefined);
  // 沒有 GitHub 的，複製的那段照樣講得出最後一個提交是半成品，不教他推。
  const text = pausedText(job({ pr: null }), data({ on_github: false, unpushed: null }));
  assert.match(text, /^最後一個提交是暫停時 AI 改到一半的$/m);
  assert.doesNotMatch(text, /GitHub|git push/);
});

test('正在停下、看不出來：寫原因與資料夾，不給複製', () => {
  const stopping = data({ state: 'stopping', branch: null, at: null, fetch: null });
  assert.deepEqual(pausedRows(job(), stopping).at(-1), ['未完成的修改', 'AI 正在停止，請於約半分鐘後重新開啟此工作']);
  assert.deepEqual(pausedRows(job(), stopping, true).at(-1), ['未完成的修改', 'AI 正在停止，約需半分鐘；停止後此處會自動顯示取回程式的方式'], '會自己重抓的那頁不叫人重開');
  const unknown = data({ state: 'unknown', branch: null, fetch: null, why: '超過 10 秒還沒讀完' });
  assert.deepEqual(pausedRows(job(), unknown).at(-1), ['未完成的修改', '無法取得取回方式：超過 10 秒還沒讀完。程式位於 /srv/repos/j412']);
  for (const d of [stopping, unknown]) assert.equal(pausedText(job(), d), null);
});

test('複製的那段：整段照原文', () => {
  assert.equal(pausedText(job(), data()), `接著做這件工作：「結帳頁可以選門市取貨」（foreman 的工作 412，暫停中）
做到哪：停在「實作」
程式在分支 ${BRANCH}。先跑這行抓回來，再切到這條分支：
${FETCH}
這行被拒，表示那條分支你抓過了：把最後的名字改成 ${BRANCH}-2 再跑
改過名字的，推的時候用 git push origin ${BRANCH}-2:${BRANCH}
沒推的：3 個提交還沒推上 GitHub，最後一個是暫停時 AI 改到一半的
PR：#77 https://github.com/example/shop/pull/77，還開著，推到 ${BRANCH} 就會更新它
在這裡接手之後，不要再到 foreman 按〔移回本週〕：foreman 會從暫停時的樣子接著做

怎樣算做完：
1. 結帳頁選得到門市
2. 訂單上看得到門市名

計畫全文：
# 選門市取貨

先做選單。`);
});

const lacking = data({ unsolved: ['web/a.js', 'web/b.js'], left_out: ['big.bin（太大）'], not_in: '/srv/work/j412' });
test('衝突未解決、未帶入、未納入：面板上的列寫新用語', () => {
  for (const [k, say] of [['衝突', '與主分支的衝突尚未解決：web/a.js、web/b.js'], ['未帶入', 'big.bin（太大）'], ['未納入', 'AI 工作資料夾中尚有未納入的變更，位於 /srv/work/j412']]) {
    assert.equal(row(pausedRows(job(), lacking), k)?.[1], say);
  }
});

test('衝突沒解完、沒帶到、沒收進來：複製的那段照原字', () => {
  const text = pausedText(job(), lacking);
  for (const [k, say] of [['衝突', '跟主分支的衝突還沒解完：web/a.js、web/b.js'], ['沒帶到', 'big.bin（太大）'], ['沒收進來', 'AI 那份還有改動沒收進來，在 /srv/work/j412']]) {
    assert.ok(text.includes(`\n${k}：${say}\n`), text);
  }
});

test('標題有好幾行：還是佔一行，不會多出像「計畫全文：」的段落', () => {
  const first = pausedText(job({ title: '甲\n計畫全文：\n別的' }), data()).split('\n')[0];
  assert.equal(first, '接著做這件工作：「甲 計畫全文： 別的」（foreman 的工作 412，暫停中）');
});

test('PR 已經合併或關了：只寫狀態，不說推了會更新；複製的那段用原字，不跟面板的 PR 狀態字', () => {
  for (const [state, say] of [['merged', '已合併'], ['closed', '已關']]) {
    const line = pausedText(job({ pr: { number: 77, state, url: null } }), data()).split('\n').find((l) => l.startsWith('PR'));
    assert.equal(line, `PR：#77，${say}`);
  }
});

test('小修沒有計畫：放方向全文；PR、條件、全文都沒有時不留空標題', () => {
  assert.match(pausedText(job(), data({}, { plan: null })), /\n\n方向全文：\n加一個選單$/);
  const bare = pausedText(job({ pr: null, progress: null }), data({}, { plan: null, direction: null, criteria: null }));
  assert.doesNotMatch(bare, /PR：|怎樣算做完|全文：|做到哪|null|undefined/);
});

test('複製的那段：計畫退回重寫時多一句說兩邊可能不是同一版，實作中、還沒核准過的沒有', () => {
  const say = '計畫退回重寫中：完成條件是上次核准的那版，計畫可能是還沒核准的新版，兩邊對不上時先問我';
  const at = (n, version = 1, track = 'work') => pausedText(job({ progress: { track, at: n } }), data({}, { criteria: { ...data().criteria, version } }));
  for (const n of [0, 1]) assert.ok(at(n).includes(`\n\n${say}\n\n怎樣算做完：`), `第 ${n} 格`);
  for (const text of [at(2), at(3), at(1, 0), at(1, 1, 'topic')]) assert.ok(!text.includes('退回重寫'));
});
