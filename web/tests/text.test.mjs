// 畫面句子怎麼組：日期、幾分鐘前、停用原因、系統橫條，與總表用的句子（等了多久、時間、在等什麼、第一行粗字、PR 號…）。
// 假的部分：snap() 手寫一包只有頁頂用到的欄位；「---- 總表用的句子 ----」之前那個測試另讀 web/fixtures/ 四份真的假資料；總表句子全用手寫的最小物件。
// 守不到：句子放上畫面的樣子（web-check 守）、讀資料與網頁版本碼怎麼比（source.test.mjs 守）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import {
  pairText,
  ago, askedQuestion, chatHint, conclusionNotes, takeWords, unreadText, childLine, clock, dayLabel, goalDone, headline, idle, idleFrom, judgedWhen, kidsText, leftoverCounts, monthDay, pickResult, planSentence, prText, resultText, REVIEW_PICK,
  reviewSentence, snoozeChoices, snoozeText, standupHead, connText, sysLines, unpickedNote, waited, waitsText, weekRange, whyText, quizDoneText,
  blockedLabel, resetLabel, spanLabel, whenLabel, testsNote, testsVerdict, onlyHere, ONLY_HERE, NOT_TESTED, onlyHereText, LEFT_LINE, testLines, reviewedLine, returnedText, allMet,
  heldText, mergeHeld, nextDue, stoppedBecause, NO_ASKS, GATE_SAY,
  answerHeld, answerLeft, answerLine, hasHeld, shownQuestion,
  criteriaChanges, criteriaHead, decided, howRow, howTop, planHalves, returnAsk, criteriaStale, criteriaVerdict, unreviewedText, seenText, othersOf, unseenOf,
  deniedAct, deniedWho,
  CHECKUP_STATE, CHECKUP_VERDICT, checkupText, STALL_LOOK, STALL_STATE, stallText,
  THROUGH_STOP, agreedLine, settleLabel, talkingLine, wordsHead, throughLine, throughStopText, throughSure, lookLine, lookOff, planTip,
  setCodes, withCodes, withCodesFirstLine,
} from '../js/text.js';

const TZ = 'Asia/Taipei';
const MIN = 60000;
const NOW = 1796781600000; // 假資料的「現在」：2026-12-09（三）台北時間

function snap(over = {}) {
  return {
    at: NOW,
    paired: true,
    buttons_open: true,
    buttons_off_raw: null,
    buttons: { B01: { can: true } },
    web_version: 'w1',
    upgrade_raw: null,
    health: [],
    ...over,
  };
}
const view = (over = {}) => ({ transport: 'up', now: NOW, snapshot: snap(), error: null, versionChanged: false, ...over });
const kinds = (v) => sysLines(v).map((l) => l.kind);

test('日期照台北時間寫成 12/9（三），不跟機器的時區跑', () => {
  assert.equal(dayLabel(NOW, TZ), '12/9（三）');
  // 台北 12/10 00:30 ＝ UTC 12/9 16:30：用 UTC 算會寫成 12/9
  assert.equal(dayLabel(Date.UTC(2026, 11, 9, 16, 30), TZ), '12/10（四）');
  assert.equal(dayLabel(Date.UTC(2026, 11, 13, 4), TZ), '12/13（日）');
});

test('幾分鐘前：分鐘、小時、天，晚於現在的給 0 分鐘', () => {
  assert.equal(ago(NOW - 3 * MIN, NOW), '3 分鐘前');
  assert.equal(ago(NOW - 59 * MIN - 59000, NOW), '59 分鐘前');
  assert.equal(ago(NOW - 60 * MIN, NOW), '1 小時前');
  assert.equal(ago(NOW - 49 * 60 * MIN, NOW), '2 天前');
  assert.equal(ago(NOW + 5 * MIN, NOW), '0 分鐘前');
});

test('停用原因：格式裡的、畫面自己判的、不認得的', () => {
  assert.equal(whyText('needs_pick'), '還有沒選去處的');
  assert.equal(whyText('unpaired'), '還沒配對，先不能按');
  assert.equal(whyText('brand_new_code'), '現在不能按（brand_new_code）');
});

test('平常沒有系統橫條', () => {
  assert.deepEqual(sysLines(view()), []);
});

test('系統橫條五種條件各自出得來', () => {
  const stale = sysLines(view({ transport: 'down', snapshot: snap({ at: NOW - 3 * MIN }) }));
  assert.deepEqual(stale.map((l) => [l.kind, l.bold, l.refresh]), [['stale', '連不上，資料停在 12/9 09:57（3 分鐘前）。', true]]);
  assert.deepEqual(kinds(view({ snapshot: snap({ buttons_open: false, buttons_off_raw: '還沒在終端機打開，或已經用指令關掉' }) })), ['buttons_off']);
  assert.deepEqual(kinds(view({ snapshot: snap({ upgrade_raw: '試跑沒過' }) })), ['upgrade']);
  const health = sysLines(view({ snapshot: snap({ health: [{ raw: '磁碟只剩 4%', since: NOW - 30 * MIN }] }) }));
  assert.equal(health[0].text, '磁碟只剩 4%（30 分鐘前開始）');
  assert.deepEqual(kinds(view({ versionChanged: true })), ['web_version']);
});

test('全出時照連線、按鈕、換版、提醒、網頁版本的順序，提醒一筆一行', () => {
  const v = view({
    transport: 'down',
    versionChanged: true,
    snapshot: snap({ buttons_open: false, upgrade_raw: 'x', health: [{ raw: 'a', since: NOW }, { raw: 'b', since: NOW }] }),
  });
  assert.deepEqual(kinds(v), ['stale', 'buttons_off', 'upgrade', 'health', 'health', 'web_version']);
});

test('控制程式卡住：寫從幾點起沒動與先不要按〔重新開始〕、沒有〔收起〕；連不上時只寫連不上', () => {
  const snapshot = snap({ stalled_since: NOW - 12 * MIN });
  const [line, ...rest] = sysLines(view({ snapshot }));
  assert.deepEqual(rest, []);
  // 沒有 key 就沒有〔收起〕。
  assert.deepEqual(line, {
    kind: 'stalled',
    bold: '控制程式卡住了。',
    text: '從 12/9 09:48 起沒動（12 分鐘前開始），工作都停在原地。你按的會先存好，等它恢復才往下做。這時畫面上的「AI 沒在跑」不準，先不要按〔重新開始〕。一直沒恢復，請編輯器裡的 AI 看一下。',
    refresh: false,
  });
  assert.deepEqual(kinds(view({ transport: 'down', snapshot })), ['stale']);
  assert.deepEqual([connText(true), connText(true, true), connText(false, true)], ['連線正常', '控制程式卡住了', '連不上']);
});

test('按鈕沒開但沒給原因：只寫粗體那句', () => {
  const [line] = sysLines(view({ snapshot: snap({ buttons_open: false, buttons_off_raw: null }) }));
  assert.equal(line.text, '');
});

test('後端的時間比現在晚：寫 0 分鐘，不寫負數', () => {
  const [line] = sysLines(view({ transport: 'down', snapshot: snap({ at: NOW + 2 * MIN }) }));
  assert.equal(line.bold, '連不上，資料停在 12/9 10:02（0 分鐘前）。');
});

test('一份資料都沒拿到：只出一行並寫原因', () => {
  const missing = sysLines({ transport: 'down', now: NOW, snapshot: null, error: { kind: 'missing', name: 'nope' } });
  assert.deepEqual(missing.map((l) => [l.kind, l.text, l.refresh]), [['no_data', '找不到「nope」這份資料。', true]]);
  const down = sysLines({ transport: 'down', now: NOW, snapshot: null, error: { kind: 'unreachable', name: 'normal' } });
  assert.equal(down[0].text, '連不上。');
});

test('控制程式還開著、讀不到資料檔：寫先不要關與原因，不寫可能停了；有舊資料與沒有都一樣。連不進去照舊', () => {
  const error = { kind: 'unreadable', name: 'normal', raw: '資料檔不在：/x' };
  for (const snapshot of [snap(), null]) {
    const [line] = sysLines(view({ transport: 'down', snapshot, error }));
    assert.match(line.text, /控制程式還開著，但讀不到資料檔：先不要關控制程式、也不要換新版.*（原因：資料檔不在：\/x）$/);
    assert.ok(!line.text.includes('可能停了'), line.text);
  }
  const [off] = sysLines(view({ transport: 'down', error: { kind: 'unreachable', name: 'normal' } }));
  assert.ok(off.text.includes('控制程式可能停了') && !off.text.includes('先不要關'), off.text);
});

test('格式外的值不讓頁面當掉：提醒那筆不是物件就略過、時間不是數字就寫不知道多久前', () => {
  const lines = sysLines(view({ snapshot: snap({ health: [null, 'x', { raw: '磁碟只剩 4%', since: NOW }] }) }));
  assert.deepEqual(lines.map((l) => l.text), ['磁碟只剩 4%（0 分鐘前開始）']);
  const [stale] = sysLines(view({ transport: 'down', snapshot: snap({ at: '2026-12-09T07:00:00Z' }) }));
  assert.equal(stale.bold, '連不上，不知道資料停在幾點。');
});

test('每份假資料都畫得出系統橫條，trouble 有換版與提醒共三行、offline 寫 3 分鐘前', async () => {
  for (const name of ['normal', 'trouble', 'offline', 'unpaired', 'stalled']) {
    const fx = JSON.parse(await readFile(new URL(`../fixtures/${name}.json`, import.meta.url), 'utf8'));
    const lines = sysLines({ transport: fx.transport, now: fx.now, snapshot: fx.snapshot, error: null, versionChanged: false });
    const want = { normal: [], unpaired: [], trouble: ['upgrade', 'health', 'health'], offline: ['stale'], stalled: ['stalled'] }[name];
    assert.deepEqual(lines.map((l) => l.kind), want, name);
    if (name === 'offline') assert.match(lines[0].bold, /^連不上，資料停在 \d+\/\d+ \d\d:\d\d（3 分鐘前）。$/);
  }
});

// ---- 總表用的句子 ----

test('等了多久、多久沒動：分鐘、小時、天；比現在晚的當 0；不是數字不畫', () => {
  assert.equal(waited(NOW - 50 * MIN, NOW), '等了 50 分鐘');
  assert.equal(waited(NOW - 3 * 60 * MIN, NOW), '等了 3 小時');
  assert.equal(waited(NOW - 2 * 24 * 60 * MIN, NOW), '等了 2 天');
  assert.equal(idle(NOW - 3 * MIN, NOW), '3 分鐘沒動');
  assert.equal(idle(NOW + 5 * MIN, NOW), '0 分鐘沒動');
  assert.equal(waited(null, NOW), null);
  assert.equal(idle(undefined, NOW), null);
});

test('時間照台北時間寫，24 小時制', () => {
  assert.equal(clock(NOW, TZ), '12/9 10:00');
  assert.equal(clock(NOW + 11 * 60 * MIN, TZ), '12/9 21:00');
  assert.equal(clock(NOW + 15 * 60 * MIN, TZ), '12/10 01:00');
  assert.equal(clock(null, TZ), '時間不明');
});

test('在等什麼：等工作、等時間、兩樣都有、都沒有', () => {
  assert.equal(waitsText({ jobs: [{ id: 1, title: 'A' }], until: null }, TZ), '等「A」做完。');
  assert.equal(waitsText({ jobs: [], until: NOW }, TZ), '等到 12/9 10:00。');
  assert.equal(waitsText({ jobs: [{ id: 1, title: 'A' }, { id: 2, title: 'B' }], until: NOW }, TZ), '等「A」、「B」做完，等到 12/9 10:00。');
  assert.equal(waitsText(null, TZ), '馬上接著走。');
  assert.equal(waitsText({ jobs: [], until: null, leftovers: 2 }, TZ), '還有 2 件剩下的事沒處理。');
  assert.equal(waitsText({ jobs: [], until: null, leftovers: 5 }, TZ, null, 2), '還有 5 件剩下的事沒處理，其中 2 件要你決定。');
  assert.equal(waitsText({ jobs: [], until: null, leftovers: 2 }, TZ, null, 2), '還有 2 件剩下的事沒處理。', '全部都是就不重複寫');
  assert.equal(waitsText({ jobs: [], until: null, leftovers: -1 }, TZ), '沒有交過剩下的事清單，要你看過再核准。');
  const settled = (o) => ({ jobs: [], until: null, leftovers: null, settled: { left: 0, talking: 0, first: '庫存只顯示有或沒有', ...o } });
  assert.equal(waitsText(settled({ left: 1 }), TZ), '1 件談定的事還沒交代（庫存只顯示有或沒有）。');
  assert.equal(waitsText(settled({ left: 3 }), TZ), '3 件談定的事還沒交代（庫存只顯示有或沒有…）。');
  assert.equal(waitsText(settled({ talking: 1 }), TZ), '還有 1 件還在談（庫存只顯示有或沒有）。');
  assert.equal(waitsText(settled({ talking: 2 }), TZ), '還有 2 件還在談（庫存只顯示有或沒有…）。');
  assert.equal(waitsText(settled({ left: 1, talking: 2 }), TZ), '1 件談定的事還沒交代（庫存只顯示有或沒有）。', '兩種都有寫沒交代那句');
  assert.equal(waitsText({ jobs: [{ id: 1, title: 'A' }], until: null, leftovers: null }, TZ), '等「A」做完。');
});

test('第一行粗字：各類的例外', () => {
  const j = (kind, more = {}) => ({ id: 1, title: '標題', state: 'needs_you', you: { kind, asks: null, other: null, detail: null, ...more } });
  assert.equal(headline({ id: 1, title: '標題', state: 'working', you: null }), '標題');
  assert.equal(headline(j('approve_plan', { asks: '計畫寫好了' })), '計畫寫好了');
  // 七種關卡 AI 沒寫那句：寫那關的固定句（流程本來就停在那等你，不是出事）；AI 寫了照用 AI 的。
  assert.equal(headline(j('approve_plan')), '計畫寫好了，等你核准');
  assert.equal(headline(j('confirm_direction')), '方向寫好了，等你確認');
  assert.equal(headline(j('confirm_start')), '要改什麼寫好了，等你按開始');
  assert.equal(headline(j('scope')), '超出小修範圍，先停下了');
  assert.equal(headline(j('mockup')), '示意圖畫好了，等你看');
  assert.equal(headline(j('first_take')), 'AI 寫好了，等你看');
  assert.equal(headline(j('merge')), '做完了，等你決定要不要合併');
  assert.equal(headline(j('merge', { asks: '可以合了嗎？' })), '可以合了嗎？');
  // 七種以外照舊寫沒寫原因；原型鍊上的名字不當成關卡。
  assert.equal(headline(j('report')), NO_ASKS);
  assert.equal(headline(j('revision')), NO_ASKS);
  assert.equal(Object.hasOwn(GATE_SAY, 'toString'), false);
  assert.equal(headline(j('missing_fact', { detail: { fact: 'ui' } })), '要你補一項：ui');
  assert.equal(headline(j('missing_fact', { asks: '要改畫面嗎？', detail: { fact: 'ui' } })), '要你補一項：要改畫面嗎？');
  assert.equal(headline(j('child_cancelled', { detail: { count: 2 } })), '2 件子工作被取消了，剩下的要照樣做完嗎？');
  assert.equal(headline({ ...j('all_done'), title: '門市庫存上線', children: { done: 3, cancelled: 1, total: 4 } }), '底下 4 件都結束了，要結束「門市庫存上線」嗎？');
  assert.equal(headline({ ...j('all_done'), title: '門市庫存上線', state: 'snoozed', children: null }), '底下的工作都結束了，要結束「門市庫存上線」嗎？');
  assert.equal(headline({ ...j('unreadable'), state: 'failed' }), '這條讀不出來');
  assert.equal(headline(j('by_hand', { detail: { items: [], local_update: { repo: 'findmybook', raw: 'x' } } })), '合併好了，但你電腦上的 findmybook repo 沒跟著更新');
  assert.equal(headline(j('other', { other: 'gate_unknown' })), 'AI 停在一個要你點頭的地方，但沒說是什麼事');
  assert.equal(headline(j('other', { other: 'after_cancelled' })), '這件原本要等的那件被取消了，還要做嗎？');
  assert.equal(headline(j('other', { other: 'brand_new' })), '等你處理（brand_new）');
  assert.equal(headline(j('brand_new_kind', { asks: '問句' })), '等你處理（brand_new_kind）');
});

test('統籌工作底下的件數：還有沒結束的寫幾件結束，全部結束分做完與放棄，是 0 的不寫，一件都沒有不寫', () => {
  const said = (done, cancelled, total) => kidsText({ done, cancelled, total });
  assert.equal(said(2, 0, 5), '2／5 件結束');
  assert.equal(said(1, 1, 5), '2／5 件結束');
  assert.equal(said(0, 0, 2), '0／2 件結束');
  assert.equal(said(3, 1, 4), '做完 3・放棄 1');
  assert.equal(said(4, 0, 4), '做完 4');
  assert.equal(said(0, 2, 2), '放棄 2');
  assert.equal(said(0, 0, 0), null);
  assert.equal(kidsText(null), null);
});

test('AI 的判斷下面那行：看的時間；排的時間還沒到、在本週才寫；全部結束而它還沒看到最後一件才註明', () => {
  const at = Date.UTC(2026, 11, 9, 1, 24);
  const next = Date.UTC(2026, 11, 10, 1, 0);
  const said = (judged, job = {}, now = at + 60000) => judgedWhen({ place: 'this_week', you: null, ...job }, { at, next_at: null, stale: false, ...judged }, now, 'Asia/Taipei');
  const done = { you: { kind: 'all_done' } };
  assert.equal(said({}), '12/9 09:24 看的');
  assert.equal(said({ next_at: next }), '12/9 09:24 看的，12/10 09:00 再看一次');
  assert.equal(said({ next_at: next }, {}, next), '12/9 09:24 看的');
  assert.equal(said({ next_at: next }, { place: 'later' }), '12/9 09:24 看的');
  assert.equal(said({ next_at: next }, { state: 'not_started' }), '12/9 09:24 看的');
  assert.equal(said({ stale: true }, done), '12/9 09:24 看的（最後一件結束前看的）');
  assert.equal(said({ stale: true }), '12/9 09:24 看的');
  assert.equal(said({}, done), '12/9 09:24 看的');
});

test('子線件數、PR 號、晚點提醒', () => {
  assert.equal(childLine({ done: 1, cancelled: 0, total: 3 }), '子線做完 1／共 3');
  assert.equal(childLine(null), null);
  assert.deepEqual(prText({ number: 90, state: 'draft' }), { text: '#90 草稿', cls: 'x', title: 'PR #90：草稿' });
  assert.deepEqual(prText({ number: 412, state: 'mergeable' }), { text: '#412', cls: 'g', title: 'PR #412：可以合' });
  assert.equal(prText({ number: 1, state: 'checking' }).cls, 'y');
  assert.equal(prText({ number: 1, state: 'merged' }).cls, 'm');
  assert.equal(prText({ number: 1, state: 'closed' }).text, '#1 已關');
  assert.equal(prText({ number: 1, state: 'odd' }).text, '#1 odd');
  assert.equal(prText(null), null);
  assert.equal(snoozeText({ until: NOW, on_news: false }, TZ), '已放到 12/9 10:00');
  assert.equal(snoozeText({ until: null, on_news: true }, TZ), '有新動靜再說');
});

test('時間的邊界：剛好 24 小時、午夜寫 00 不寫 24、壞時間與不認得的時區寫「時間不明」', () => {
  assert.equal(waited(NOW - 24 * 60 * MIN, NOW), '等了 1 天');
  assert.equal(waited(NOW - (24 * 60 - 1) * MIN, NOW), '等了 23 小時');
  assert.equal(clock(NOW + 14 * 60 * MIN, TZ), '12/10 00:00');
  assert.equal(clock(1e20, TZ), '時間不明');
  assert.equal(clock(NOW, 'Mars/Base'), '時間不明');
  assert.equal(waited(-1e300, NOW), null);
});

test('格式外的值：原型上的名字當不認得、等的工作缺標題寫編號、取消件數不明', () => {
  const j = (kind, more = {}) => ({ id: 1, title: '標題', state: 'needs_you', you: { kind, asks: 'q', other: null, detail: null, ...more } });
  assert.equal(headline(j('toString')), '等你處理（toString）');
  assert.equal(headline(j('other', { other: 'constructor' })), '等你處理（constructor）');
  assert.equal(headline(j('other', { other: { x: 1 } })), '等你處理（沒寫種類）');
  assert.equal(headline(j('child_cancelled', { detail: null })), '有子工作被取消了，剩下的要照樣做完嗎？');
  assert.equal(headline({ id: 7, title: null, state: 'working', you: null }), '#7');
  assert.equal(prText({ number: 1, state: 'constructor' }).text, '#1 constructor');
  assert.equal(whyText('constructor'), '現在不能按（constructor）');
  assert.equal(waitsText({ jobs: [null, { id: 3 }], until: null }, TZ), '等「#3」做完。');
});

// ---- 每週功能用的句子 ----

const WEEK_START = 1796572800000; // 12/7（一）00:00 台北
const WEEK_END = WEEK_START + 4 * 86_400_000;
const pl = (over) => ({ start: WEEK_START, end: WEEK_END, planned: 6, avg: 5, diff: 1, weeks: 3, unpicked: 0, unpickedYou: 0, ...over });

test('規劃中那句：多了、還排得下、剛好、沒有過去的資料、沒有這週', () => {
  assert.deepEqual(planSentence(pl(), TZ), { lead: '12/7～12/11 這週排了 6 件；過去三週平均做完 5 件，', strong: '多了 1 件', tail: '。' });
  assert.equal(planSentence(pl({ diff: -2 }), TZ).strong, '還排得下 2 件');
  assert.equal(planSentence(pl({ diff: 0 }), TZ).strong, '剛好');
  assert.equal(planSentence(pl({ weeks: 1 }), TZ).lead, '12/7～12/11 這週排了 6 件；過去一週平均做完 5 件，');
  assert.deepEqual(planSentence(pl({ avg: null, diff: null, weeks: 0 }), TZ), { lead: '12/7～12/11 這週排了 6 件。', strong: null, tail: '' });
  assert.equal(planSentence(null, TZ).strong, null);
});

test('規劃中沒選完的黃字：都選了沒有、有幾件在等你組另寫', () => {
  assert.equal(unpickedNote(pl()), null);
  assert.equal(unpickedNote(pl({ unpicked: 1 })), '「上週沒選去處」還有 1 件沒選，選完才能全部開始。');
  assert.equal(unpickedNote(pl({ unpicked: 3, unpickedYou: 1 })), '「上週沒選去處」還有 3 件沒選，選完才能全部開始。（其中 1 件在等你組）');
});

test('回顧中那句：還有沒選的、都選了', () => {
  const rl = { start: WEEK_START, end: WEEK_END, done: 2, notDone: 5, unpicked: 3 };
  assert.deepEqual(reviewSentence(rl, TZ), { lead: '12/7～12/11 這週做完 2 件、沒做完 5 件。', strong: '還有 3 件沒選去處', tail: '，選完才能收工。' });
  assert.deepEqual(reviewSentence({ ...rl, unpicked: 0 }, TZ), { lead: '12/7～12/11 這週做完 2 件、沒做完 5 件。都選了去處，可以收工。', strong: null, tail: '' });
});

test('去處的結果字：四種、還沒選、不認得', () => {
  assert.deepEqual(['keep', 'later', 'paused', 'dropped'].map(pickResult), ['留在本週', '移到「以後」', '移到「暫停」', '放棄']);
  assert.equal(pickResult(null), '還沒選去處');
  assert.equal(pickResult(undefined), '還沒選去處');
  assert.equal(pickResult('constructor'), '選了 constructor');
  assert.deepEqual(Object.keys(REVIEW_PICK), ['keep', 'later', 'paused', 'dropped']);
});

test('早會稿那行：句數不算拿掉的、時間照台北；還沒寫好', () => {
  const at = WEEK_START + 2 * 86_400_000 + 8 * 3_600_000; // 12/9 08:00
  const lines = [{ dropped: false }, { dropped: true }, { dropped: false }];
  assert.equal(standupHead({ at, lines }, TZ), '2 句，08:00 自動寫好');
  assert.equal(standupHead(null, TZ), '今天的還沒寫好');
  assert.equal(standupHead({ at: null, lines: [] }, TZ), '0 句，時間不明 自動寫好');
});

test('週的範圍、目標件數、上週沒選去處組名、試行記錄到哪天', () => {
  assert.equal(weekRange(WEEK_START, WEEK_END, TZ), '12/7～12/11');
  assert.equal(goalDone({ done: 1, total: 2 }), '做完 1／共 2');
  assert.equal(goalDone(undefined), '做完 0／共 0');
  assert.equal(leftoverCounts(1, 1), '（1 件已選、1 件還沒選）');
  assert.equal(leftoverCounts(0, 2), '（2 件都還沒選）');
  assert.equal(leftoverCounts(2, 0), '（都選了）');
  assert.equal(monthDay(WEEK_END + 86_400_000, TZ), '12/12');
});

// ---- 晚點提醒的選項、結果字 ----
const TPE = 'Asia/Taipei';
const at = (y, mo, d, h, mi = 0) => Date.UTC(y, mo - 1, d, h - 8, mi); // 台北時間

test('晚點提醒：週三下午四點，四個選項照順序、時間換算對', () => {
  const now = at(2026, 12, 9, 16, 0);
  const c = snoozeChoices(now, TPE);
  assert.deepEqual(c.map((x) => x.until), [now + 3600000, at(2026, 12, 9, 18), at(2026, 12, 10, 9), at(2026, 12, 14, 9)]);
  assert.deepEqual(c.map((x) => x.label), ['1 小時後（12/9 17:00）', '今天 18:00（12/9 18:00）', '明天 09:00（12/10 09:00）', '下週一 09:00（12/14 09:00）']);
  assert.ok(c.every((x) => x.on_news === false));
});

test('晚點提醒：過了 18:00 不列今天；跨年照進位；週日的下週一是隔天；週一的下週一是七天後', () => {
  const late = snoozeChoices(at(2026, 12, 31, 20, 0), TPE);
  assert.equal(late.length, 3);
  assert.equal(late[1].until, at(2027, 1, 1, 9));
  assert.equal(snoozeChoices(at(2026, 12, 13, 10), TPE).at(-1).until, at(2026, 12, 14, 9));
  assert.equal(snoozeChoices(at(2026, 12, 14, 10), TPE).at(-1).until, at(2026, 12, 21, 9));
  // 台北凌晨（UTC 還是前一天）也照台北的日子算。
  assert.equal(snoozeChoices(at(2026, 12, 10, 2), TPE)[2].until, at(2026, 12, 11, 9));
});

test('晚點提醒：看回報、要你親手做多一個「有新動靜再說」', () => {
  const c = snoozeChoices(at(2026, 12, 9, 10), TPE, true);
  assert.deepEqual(c.at(-1), { label: '有新動靜再說', until: null, on_news: true });
});

test('工作編號：後端寫的內部數字換成編號，數東西的、查不到的、接件號的指令不換', () => {
  setCodes([{ id: 82, code: 'C1038' }, { id: 3, code: 'T419' }, { id: 9 }, null, 'x']);
  try {
    assert.equal(withCodes('沒有照做：工作 82 現在是第 7 版…先 foreman job show 82'), '沒有照做：工作 C1038 現在是第 7 版…先 foreman job show C1038');
    assert.equal(withCodes('工作 3 件沒結束、工作 3件、等 3 分'), '工作 3 件沒結束、工作 3件、等 3 分');
    assert.equal(withCodes('工作 9 與工作 820、工作 3。'), '工作 9 與工作 820、工作 T419。');
    assert.equal(withCodes('foreman job settle 82、foreman job switch-back 82 --seen 3'), 'foreman job settle 82、foreman job switch-back C1038 --seen 3');
    // 按鈕被拒、停下的原因都走這支。
    assert.deepEqual(resultText({ ok: false, error: 'refused', reason: 'weird', raw: '工作 82 底下還有 1 件沒結束' }), { phase: 'bad', text: '沒成功：做不了（weird）：工作 C1038 底下還有 1 件沒結束' });
    assert.equal(stoppedBecause({ you: { kind: 'failed', detail: { raw: '等工作 3 做完等太久' } } }), '停下了：等工作 T419 做完等太久');
    // 多位數不會只比中前幾位：820 查不到就整個照留，不會變成 C10380。
    assert.equal(withCodes('工作 820 件、工作 820'), '工作 820 件、工作 820');
    // 別人寫的字不換：told 的原文夾著使用者原話；停下原文第二行起是 AI 寫的。
    assert.deepEqual(resultText({ ok: false, error: 'refused', reason: 'told', raw: '還有 1 件沒談定：（「工作 82 做完再合」）' }), { phase: 'bad', text: '沒成功：還有 1 件沒談定：（「工作 82 做完再合」）' });
    assert.equal(withCodesFirstLine('等工作 82 做完\nAI 說：工作 82 要先看'), '等工作 C1038 做完\nAI 說：工作 82 要先看');
    assert.equal(throughStopText({ why: 'look_first', raw: '工作 82 要先給你看' }), `${THROUGH_STOP.look_first[1]}工作 82 要先給你看`);
  } finally {
    setCodes([]);
  }
  assert.equal(withCodes('工作 82'), '工作 82');
});

test('結果字：不認得的拒絕原因寫代號與原文，不認得的錯誤寫代號', () => {
  assert.deepEqual(resultText({ ok: false, error: 'refused', reason: 'weird', raw: '原文' }), { phase: 'bad', text: '沒成功：做不了（weird）：原文' });
  assert.deepEqual(resultText({ ok: false, error: 'teapot', raw: '' }), { phase: 'bad', text: '沒成功：後端出錯：看不懂的回應（teapot）' });
  assert.deepEqual(resultText({ ok: false, error: 'not_paired' }), { phase: 'unpaired', text: '沒成功：這個瀏覽器的配對失效了，在頁頂輸入配對碼後再按' });
  assert.deepEqual(resultText(null), { phase: 'bad', text: '沒成功：後端出錯：回應看不懂' });
  assert.deepEqual(resultText({ ok: false, error: 'refused' }), { phase: 'bad', text: '沒成功：做不了' });
  assert.deepEqual(resultText({ ok: false, error: 'refused', reason: 'failed', raw: '' }), { phase: 'bad', text: '沒成功：照步驟表算出來做不了' });
  assert.deepEqual(resultText({ ok: false, error: 'server' }), { phase: 'bad', text: '沒成功：後端出錯' });
});

test('配對結果字：成功空字串、三種失敗照表、沒給鑰匙與格式外的當後端出錯', () => {
  assert.deepEqual(pairText({ ok: true, key: 'k', boot: 'b' }), { ok: true, text: '' });
  assert.deepEqual(pairText({ ok: true }), { ok: false, text: '沒成功：後端出錯：沒給鑰匙' });
  assert.deepEqual(pairText({ ok: false, error: 'bad_code' }), { ok: false, text: '沒成功：配對碼不對，看你剛才在終端機取的那 8 位數' });
  assert.deepEqual(pairText({ ok: false, error: 'code_used' }), { ok: false, text: '沒成功：這組配對碼已經配過別的瀏覽器，要再配就在終端機再取一次碼' });
  assert.deepEqual(pairText({ ok: false, error: 'locked' }), { ok: false, text: '沒成功：配對碼猜錯太多次，先不收新的配對；在終端機再取一次碼' });
  assert.deepEqual(pairText({ ok: false, error: 'toString' }), { ok: false, text: '沒成功：後端出錯：看不懂的回應（toString）' });
  assert.deepEqual(pairText(undefined), { ok: false, text: '沒成功：後端出錯：回應看不懂' });
});

test('沒動從哪算：最後一次輸出與這一輪開始取比較晚的；剛開始寫 0 分鐘；兩個都沒有不寫', () => {
  const now = 1796781600000;
  const H8 = 8 * 3600 * 1000;
  assert.equal(idle(idleFrom({ last_output_at: now - H8, run_started_at: now }), now), '0 分鐘沒動');
  assert.equal(idle(idleFrom({ last_output_at: now - H8, run_started_at: null }), now), '8 小時沒動');
  assert.equal(idle(idleFrom({ last_output_at: now - 60000, run_started_at: now - H8 }), now), '1 分鐘沒動');
  assert.equal(idle(idleFrom({ last_output_at: null, run_started_at: now - 40 * 60000 }), now), '40 分鐘沒動');
  assert.equal(idle(idleFrom({ last_output_at: null, run_started_at: null }), now), null);
  assert.equal(idle(idleFrom(null), now), null);
});

test('答完的那頁：沒答過也沒有答案的是跳過，寫「跳過，沒答」；看了答案、答過的照狀態寫', () => {
  assert.equal(quizDoneText({ state: 'done', tries: [], answer: null }), '跳過，沒答');
  assert.equal(quizDoneText({ state: 'done', tries: [], answer: '答案' }), '答完了');
  assert.equal(quizDoneText({ state: 'done', tries: [{ answer: 'x' }], answer: null }), '答完了');
  assert.equal(quizDoneText({ state: 'retry', tries: [], answer: null }), '沒全對，再答一次');
});

test('右上小燈跟頁頂那條用同一個詞說連不上', () => {
  assert.equal(connText(true), '連線正常');
  for (const at of [NOW - 5 * MIN, null]) {
    const [line] = sysLines(view({ transport: 'down', snapshot: snap({ at }) }));
    assert.ok(line.bold.startsWith(`${connText(false)}，`), line.bold);
  }
});

test('連不上時頁頂那條補一句：會改東西的按鈕先不能按；提醒兩種帶 key 才收得起', () => {
  const lines = sysLines(view({ transport: 'down', snapshot: snap({ upgrade_raw: '換不過去', health: [{ raw: '磁碟快滿', since: NOW }] }) }));
  assert.ok(lines.find((l) => l.kind === 'stale').text.includes('會改東西的按鈕先不能按，看東西照常。'));
  assert.deepEqual(lines.filter((l) => l.key).map((l) => l.key), ['upgrade:換不過去', 'health:磁碟快滿']);
});

test('現在能選哪一題：第一題在等 10 秒就輪到下一題，標題與對話提示跟著換；全部在等就沒有', () => {
  const q = (id, text) => ({ id, text, options: [] });
  const job = (held, questions = [q(88, '第一題'), q(89, '第二題')]) => ({
    id: 1, title: '工作', state: 'needs_you', you: { kind: 'choose', asks: 'AI 另外寫的一句', detail: { questions } },
    held: held.map((question, i) => ({ id: i + 1, button: 'B12', action: 'question_answer', question, input: { key: 'a' }, until: NOW + (i + 1) * 1000 })),
  });
  assert.equal(askedQuestion(job([])).id, 88);
  assert.equal(headline(job([])), '第一題');
  assert.equal(askedQuestion(job([88])).id, 89);
  assert.equal(headline(job([88])), '第二題');
  assert.equal(askedQuestion(job([89])).id, 88);
  // 第一題已經答掉、asks 還沒換：標題要跟選項同一題。
  assert.equal(headline(job([], [q(89, '第二題')])), '第二題');
  assert.equal(askedQuestion(job([88, 89])), null);
  // 題目字是空的：退回 AI 寫的那句，標題不留白。
  assert.equal(headline(job([], [q(88, '  ')])), 'AI 另外寫的一句');
  // 全部都在等：寫最後選的那題（送出時間最晚那筆），不退回 AI 那句、也不寫沒寫原因。
  assert.equal(headline(job([88, 89])), '第二題');
  assert.equal(headline(job([89, 88])), '第一題');
  assert.equal(shownQuestion(job([88, 89])).id, 89);
  assert.equal(shownQuestion(job([88])).id, 89, '有能選的題就是那題');
  assert.equal(shownQuestion({ you: { kind: 'choose', detail: { questions: [] } }, held: [] }), null);
  assert.equal(headline({ ...job([88, 89], []), you: { kind: 'choose', asks: null, detail: { questions: [] } } }), NO_ASKS, '沒有題目才退回沒寫原因');
  assert.equal(askedQuestion({ you: { detail: null }, held: 'x' }), null);
  assert.match(chatHint(job([88])), /還沒選/);
  assert.match(chatHint(job([88, 89])), /送出後一起帶給它/);
  // 全選了在等 10 秒時後端給的 chat_mode 還是 asked：照題目寫，不叫你去選已經選了的題。
  assert.match(chatHint({ ...job([88, 89]), ai: { chat_mode: 'asked' } }), /送出後一起帶給它/);
  assert.match(chatHint({ ...job([88]), ai: { chat_mode: 'asked' } }), /還沒選/);
  assert.match(chatHint({ you: null, ai: { chat_mode: 'asked' } }), /還沒選/);
  // 沒有 chat_mode（舊資料）：不承諾會重新開始。
  assert.doesNotMatch(chatHint({ you: null }), /重新開始/);
  assert.match(chatHint({ you: null }), /先存著/);
});

// 〔對話〕提示字與你那句下面那行：照後端算好的 `ai.chat_mode`；只有 AI 那一格失敗停下會帶著那句重做。
test('chat hint and unread line follow ai.chat_mode', () => {
  const j = (mode, extra = {}) => ({ place: 'this_week', you: null, ai: { chat_mode: mode, blocked: null }, ...extra });
  assert.equal(chatHint(j('live')), '打字給這件的 AI；它在做，做完手上這步會讀到');
  assert.equal(chatHint(j('retry')), '打字給這件的 AI；送出後會重做，帶著這句');
  // 審查與拍圖的 AI 不改檔、不收：不能寫「它會讀到」；它問的題還沒答時也一樣。
  const reviewing = '打字給這件的 AI；現在這一步的 AI 不改檔。先存著，之後交給會改的 AI；到合併還沒人照做，會停下給你看';
  assert.equal(chatHint(j('reviewing')), reviewing);
  assert.equal(chatHint(j('reviewing', { you: { kind: 'choose', detail: { questions: [{ id: 1, chosen: null }] } } })), reviewing);
  assert.equal(chatHint(j('retry_review')), '打字給這件的 AI；送出後會重做這一步；它不改檔，這句先存著，之後交給會改的 AI');
  assert.match(chatHint(j('asked')), /有題目還沒選/);
  assert.equal(chatHint(j('later')), '打字給這件的 AI；先存著，之後叫 AI 時帶給它，審查與拍圖的 AI 除外；這件之後不一定會再叫 AI');
  // 統籌工作：說了話就會叫一次 AI 起來看；不會叫的（舊的步驟表）後端給 later。
  assert.equal(chatHint(j('wake')), '打字給這件的 AI；先存著，AI 下次起來看這件時會讀到');
  assert.equal(unreadText(j('wake')), '還沒送到：AI 下次起來看這件時會讀到');
  // 停在合併與停在核准計畫，後端給的都是 later：只有合併卡有〔退回去修〕。
  const gate = (kind) => j('later', { you: { kind } });
  assert.equal(chatHint(gate('merge')), '打字給這件的 AI；先存著。要它照著改，按〔退回去修〕，會一起帶給寫程式的 AI');
  assert.equal(chatHint(gate('approve_plan')), chatHint(j('later')));
  assert.match(chatHint(j('program')), /這一格沒有 AI/);
  assert.doesNotMatch(chatHint(j('program')), /送回去修/);
  assert.match(chatHint(j('program', { you: { detail: { send_back_to: '第 9 格 wait-ci' } } })), /按〔送回去修〕並寫一句/);
  // 停在合併那格：〔送回去修〕只會先回去重看檢查，要先送出這句才會交給寫程式的 AI；PR 已經合掉的不會再交給 AI。
  const merging = { you: { detail: { send_back_to: '第 9 格 wait-ci', at_merge: true } } };
  assert.match(chatHint(j('program', merging)), /要它照著改，先送出這句，再按〔送回去修〕，會直接交給寫程式的 AI$/);
  assert.doesNotMatch(chatHint(j('program', { ...merging, pr: { state: 'merged' } })), /送回去修/);
  assert.doesNotMatch(chatHint(j('program', { you: { detail: { send_back_to: null, at_merge: true } } })), /送回去修/);
  const held = j('live');
  held.ai.blocked = { why: 'editor_open', until: null, raw: '你在編輯器開著這段對話' };
  assert.match(chatHint(held), /先存著，它起來時帶給它/);
  assert.equal(unreadText(j('live')), '已送到，它做完手上這步會看到');
  assert.equal(unreadText(held), '先存著，它起來時帶給它');
  assert.equal(unreadText(j('retry')), '已送到，重做時會帶給它');
  assert.equal(unreadText(j('asked')), '還沒送到：選了之後才會帶給它');
  assert.equal(unreadText(j('later')), '還沒送到：之後叫 AI 時帶給它，審查與拍圖的 AI 除外');
  for (const mode of ['reviewing', 'retry_review']) assert.equal(unreadText(j(mode)), '還沒送到：這一步的 AI 不收，之後交給會改的 AI');
  assert.equal(unreadText(gate('merge')), '還沒有 AI 照做：要改就按〔退回去修〕，會一起帶給寫程式的 AI');
  assert.equal(unreadText(gate('approve_plan')), unreadText(j('later')));
  // 停在合併那格、有話還沒人照做：那張卡上是〔送回去修〕，不是〔退回去修〕。
  const step = { you: { kind: 'failed', detail: { send_back_to: '第 5 格 code' } }, words: [{ at: 1, text: '先別合' }] };
  assert.equal(unreadText(j('program', step)), '還沒有 AI 照做：要改就按〔送回去修〕，會一起帶給寫程式的 AI');
  assert.equal(unreadText(j('program', { ...step, words: [] })), '還沒送到：之後叫 AI 時帶給它，審查與拍圖的 AI 除外');
  assert.equal(unreadText(j(null, { place: 'done' })), '沒送到：這件已經結束');
  assert.equal(unreadText(j(null, { place: 'this_week' })), null);
});

// 看 AI 回覆那張卡：討論與量測、寫文件是同一張，字照進度條分；〔對話〕提示與沒送到那行寫的按鈕名要跟卡上的一樣。
test('看 AI 的回覆：討論跟量測、寫文件的字不同，對話提示寫的是卡上那兩顆', () => {
  const j = (progress) => ({ place: 'this_week', progress, you: { kind: 'first_take' }, ai: { chat_mode: 'reply', blocked: null } });
  const topic = j({ track: 'topic', at: 1 });
  assert.deepEqual([takeWords(topic).ok, takeWords(topic).back], ['談完了', '回一句']);
  assert.equal(chatHint(topic), '打字給這件的 AI；送出後它接著回你，跟按〔回一句〕一樣');
  assert.equal(unreadText(topic), '還沒送到：按〔回一句〕或〔談完了〕時一起帶給它');
  for (const report of [j(null), j({ track: 'work', at: 1 })]) {
    assert.deepEqual([takeWords(report).ok, takeWords(report).back], ['可以', '退回重做']);
    assert.equal(chatHint(report), '打字給這件的 AI；送出後它照著重做，跟按〔退回重做〕一樣');
    assert.equal(unreadText(report), '還沒送到：按〔退回重做〕或〔可以〕時一起帶給它');
  }
});

// 後面有看結論那一關的才寫「再停下」：照舊流程走的寫了卻不會停，等於騙人。
test('看 AI 的回覆：後面還要不要看結論，按鈕旁邊那句寫的不一樣', () => {
  const j = (track, shows) => ({ progress: { track, at: 1 }, you: { kind: 'first_take', detail: { shows_conclusion: shows } } });
  assert.equal(takeWords(j('topic', false)).note, '〔談完了〕按兩下才送出；AI 會寫下結論就收掉，要接著談得另開一件。');
  assert.equal(takeWords(j('topic', true)).note, '〔談完了〕按兩下才送出；AI 會寫下結論，再停下等你看過才收掉。');
  assert.match(takeWords(j('work', true)).note, /^〔可以〕.*再停下等你看過才收掉。$/);
});

test('看結論：沒看過寫怎麼看，看過了寫 AI 記下的那句；你說了、AI 沒讀到的話要提醒', () => {
  const job = (seen) => ({ id: 1024, code: 'C1024', you: { kind: 'conclusion', detail: { n: 2, seen } }, ai: { chat_mode: 'reply' }, buttons: seen ? { B95: { can: true } } : {} });
  const seen = { at: Date.parse('2026-12-29T14:40:00Z'), said: '可以' };
  assert.equal(takeWords(job(null)).says, '結論（第 2 版）');
  assert.match(chatHint(job(null)), /整份重寫、變下一版；要收掉請按〔收掉〕/);
  const tz = 'Asia/Taipei';
  assert.deepEqual(conclusionNotes(job(null), [], tz), ['還不能收掉：在編輯器的對話貼「接手 C1024」，AI 會把這份結論給你看；你說可以之後，這裡才有〔收掉〕。']);
  assert.match(conclusionNotes({ ...job(null), code: null }, [], tz)[0], /「接手 1024」/);
  assert.deepEqual(conclusionNotes(job(seen), null, tz), ['這一版在編輯器裡給你看過（12/29 22:40，AI 記下你說：「可以」）。〔收掉〕按兩下才送出，要接著談得另開一件。']);
  const late = '還沒送到：按〔退回重寫〕時一起帶給它；直接按〔收掉〕就不會有 AI 讀到';
  assert.equal(unreadText(job(seen)), late);
  const said = (over) => conclusionNotes(job(seen), [{ who: 'you', read: false, settled: false, ...over }], tz).includes(late);
  assert.deepEqual([said({}), said({ read: true }), said({ settled: true }), said({ who: 'ai' })], [true, false, false, false]);
});

// 額度那塊與被擋那列的字：同一天只寫時刻、別天加日期；沒見過的原因代號照「沒起 AI」寫，段名不認得照原值。
test('額度：幾點重算、停到幾點、標籤字', () => {
  const tz = 'Asia/Taipei';
  const now = Date.UTC(2026, 11, 9, 3, 0); // 12/9（三）11:00 台北
  assert.equal(whenLabel(Date.UTC(2026, 11, 9, 5, 0), now, tz), '13:00');
  assert.equal(whenLabel(Date.UTC(2026, 11, 12, 5, 0), now, tz), '12/12（六）13:00');
  assert.equal(whenLabel('x', now, tz), '時間不明');
  assert.equal(resetLabel(Date.UTC(2026, 11, 9, 5, 0), now, tz), '13:00');
  assert.equal(resetLabel(Date.UTC(2026, 11, 12, 5, 0), now, tz), '12/12（六）');
  assert.equal(blockedLabel('quota'), '等額度');
  assert.equal(blockedLabel('quota_unknown'), '等額度');
  assert.equal(blockedLabel('quota_near'), '等額度');
  assert.equal(blockedLabel('busy'), '等電腦');
  assert.equal(blockedLabel('queued'), '等前一件');
  assert.equal(blockedLabel('no_age_gate'), '沒起 AI');
  assert.equal(blockedLabel('bad_guard'), '沒起 AI');
  assert.equal(blockedLabel('bad_handbook'), '沒起 AI');
  assert.equal(blockedLabel('bad_handbook_part'), '沒起 AI');
  assert.equal(blockedLabel('constructor'), '沒起 AI');
  assert.equal(spanLabel('five_hour'), '5 小時');
  assert.equal(spanLabel('seven_day'), '7 天');
  assert.equal(spanLabel('seven_day_opus'), 'seven_day_opus');
});

// 被額度或叫 AI 前的檢查擋住：在做那組第二行寫後端給的原因原文；沒被擋照舊寫 AI 在做什麼。拿掉 rows.js 那一句這支會紅。
test('被擋住的在做那件，第二行寫擋住的原因', async () => {
  const { sentence } = await import('../js/rows.js');
  const raw = '帳號 a@x.com 的 5 小時額度用完，13:00 重算後自己接著跑';
  const blocked = { id: 1, title: '工作', ai: { doing: '在改檔', blocked: { why: 'quota', until: null, raw } } };
  assert.equal(sentence(blocked, 'working', { tz: TZ }), raw);
  const free = { id: 2, title: '工作', ai: { doing: '在改檔', blocked: null } };
  assert.equal(sentence(free, 'working', { tz: TZ }), '在改檔');
  // 原因裡寫的內部數字換成編號。
  setCodes([{ id: 82, code: 'C1038' }]);
  try {
    assert.equal(sentence({ ...blocked, ai: { ...blocked.ai, blocked: { ...blocked.ai.blocked, raw: '等工作 82 做完' } } }, 'working', { tz: TZ }), '等工作 C1038 做完');
  } finally {
    setCodes([]);
  }
  // 只管在做那組：在等的照舊寫在等什麼。
  assert.notEqual(sentence(blocked, 'waiting', { tz: TZ }), raw);
});

test('連不上那行寫停在幾點（照給的時區）、幾分鐘前，與去哪看原因（控制程式停了或連線斷了兩種都寫）', () => {
  const [line] = sysLines(view({ transport: 'down', snapshot: snap({ at: NOW - 5 * MIN }) }));
  assert.equal(line.bold, '連不上，資料停在 12/9 09:55（5 分鐘前）。');
  assert.equal(line.text, '剛才那段時間按的鈕可能沒送到。會改東西的按鈕先不能按，看東西照常。控制程式可能停了，看原因：在終端機下 systemctl --user status foreman；你從別台連進來的話，也可能是那條連線斷了。');
  const [utc] = sysLines(view({ transport: 'down', snapshot: snap({ at: NOW - 5 * MIN }) }), 'UTC');
  assert.equal(utc.bold, '連不上，資料停在 12/9 01:55（5 分鐘前）。');
});

// ---- 檢查結果的結論與摘要黃字 ----
test('檢查結論：有紅寫沒過、零個與全部跳過黃字、停下時沒有紅的也不亮綠', () => {
  const t = (o) => ({ total: 214, red: [], skipped: [], flaky: [], skipped_before: 0, outcome: 'passed', ...o });
  assert.deepEqual(testsVerdict(t({ red: ['a', 'b'], outcome: 'failed' })), ['有 2 個沒過', 'bad']);
  assert.deepEqual(testsVerdict(t({ total: 0, outcome: 'stopped' })), ['一個測試都沒跑到', 'warn']);
  assert.deepEqual(testsVerdict(t({ total: 2, skipped: ['a', 'b'], outcome: 'stopped' })), ['2 個全部跳過', 'warn']);
  assert.deepEqual(testsVerdict(t({ skipped: ['a'] })), ['沒有紅的', 'ok']);
  assert.deepEqual(testsVerdict(t({ flaky: ['a'], outcome: 'stopped' })), ['沒有紅的', 'warn']);
});

test('摘要黃字：跳過比上一次全套多、有不穩、有沒過才寫；第一次跑不算跳過變多', () => {
  const t = (o) => ({ total: 214, red: [], skipped: [], flaky: [], skipped_before: 0, ...o });
  assert.equal(testsNote(t({ skipped: ['a'], flaky: ['b'] })), '跳過比上次多 1 個、有 1 個不穩：細節在「檢查結果」分頁');
  assert.equal(testsNote(t({ red: ['a', 'b'] })), '有 2 個沒過：細節在「檢查結果」分頁');
  assert.equal(testsNote(t({ skipped: ['a'], skipped_before: null })), null);
  assert.equal(testsNote(t({ skipped: ['a'], skipped_before: 1 })), null);
  assert.equal(testsNote(null), null);
});

test('按得到〔合併〕、檢查又是靠這台電腦判過的才寫明', () => {
  const B24 = { can: true };
  const card = (local_only, buttons = { B24 }) => ({ buttons, pr: { number: 58, others: [], local_only } });
  assert.match(ONLY_HERE, /GitHub 上沒有這一版完整的檢查結果.*那台電腦.*沒有紅的.*PR 的留言/);
  assert.equal(onlyHere(card(true)), true);
  assert.equal(onlyHere(card(true, { B24: { can: false, why: 'checks_running' } })), true);
  assert.equal(onlyHere(card(true, {})), false);
  assert.equal(onlyHere(card(false)), false);
  assert.equal(onlyHere({ buttons: { B24 }, pr: null }), false);
});

test('這台只查過排版和語法、GitHub 又沒跑：合併卡改說按下去才跑測試；其他情況原句不變', () => {
  assert.match(NOT_TESTED, /GitHub 沒有跑這一版的測試.*只查過排版和語法.*按〔合併〕後會先在這台跑完測試.*沒過會退回去修/);
  assert.equal(onlyHereText({ total: 0, left: ['test', 'rust (1)'] }), NOT_TESTED);
  assert.equal(onlyHereText({ total: 312, left: [] }), ONLY_HERE);
  assert.equal(onlyHereText({ total: 312 }), ONLY_HERE);
  assert.equal(onlyHereText(null), ONLY_HERE);
});

test('合併前「測試」那列：平常一行，有紅的、跳過變多、不穩才多黃字；一個都沒跑到不寫「沒有紅的」', () => {
  const t = (o) => ({ total: 35, red: [], skipped: [], flaky: [], skipped_before: 0, ...o });
  assert.deepEqual(testLines(t()), [['35 個，沒有紅的，沒有跳過', false]]);
  assert.deepEqual(testLines(t({ skipped: ['a'] })), [['35 個，沒有紅的', false], ['跳過 1 個（比上次多 1 個）：a', true]]);
  assert.deepEqual(testLines(t({ skipped: ['a'], skipped_before: 1 })), [['35 個，沒有紅的', false], ['跳過 1 個：a', false]]);
  assert.deepEqual(testLines(t({ red: ['a', 'b', 'c', 'd', 'e'] })), [['35 個，有 5 個沒過，沒有跳過', true], ['沒過：a、b、c；另外 2 個在「檢查結果」分頁', true]]);
  assert.deepEqual(testLines(t({ flaky: ['b'] }))[1], ['1 個不穩（第一次沒過，重跑才過）：b', true]);
  assert.deepEqual(testLines(t({ total: 0 })), [['一個測試都沒跑到', true]]);
  assert.deepEqual(testLines(t({ total: 2, skipped: ['a', 'b'] })), [['2 個全部跳過，等於沒檢查到', true]]);
  assert.deepEqual(testLines(null), []);
});

test('合併前「測試」那列：只查排版和語法的那次寫測試在 GitHub 跑，不說一個都沒跑到', () => {
  const t = (o) => ({ total: 0, red: [], skipped: [], flaky: [], skipped_before: 0, left: ['test'], ...o });
  assert.match(LEFT_LINE, /這台只查排版和語法；測試在 GitHub 跑/);
  assert.deepEqual(testLines(t()), [[LEFT_LINE, false]]);
  assert.deepEqual(testLines(t({ total: 3 })), [['3 個，沒有紅的，沒有跳過', false], [LEFT_LINE, false]]);
  assert.deepEqual(testLines(t({ left: [] })), [['一個測試都沒跑到', true]]);
  // 只查語法那次也有紅的（clippy 這類）或不穩的：照列黃字，不被那句蓋掉。
  assert.deepEqual(testLines(t({ red: ['clippy'] })), [['沒過：clippy', true], [LEFT_LINE, false]]);
  assert.deepEqual(testLines(t({ flaky: ['排版'] })), [['1 個不穩（第一次沒過，重跑才過）：排版', true], [LEFT_LINE, false]]);
});

test('合併前「審程式」那列：沒審過、改完沒再審、最後沒過、有別人推的都是黃字；不知道有沒有再改就不寫「沒有再改」', () => {
  const card = (o) => ({ you: { kind: 'merge' }, pr: { others: [] }, ...o });
  const r = (o) => ({ times: 2, last: 'passed', stale: false, latest: true, ...o });
  assert.deepEqual(reviewedLine(card(), r()), ['審過 2 次，最後一次過；之後 AI 沒有再改', false]);
  assert.deepEqual(reviewedLine(card(), r({ times: 0, last: null })), ['這次沒有另一個 AI 審過程式', true]);
  assert.deepEqual(reviewedLine(card(), r({ stale: true })), ['最後一次改完之後，還沒有另一個 AI 審過', true]);
  assert.deepEqual(reviewedLine(card(), r({ last: 'failed' })), ['審過 2 次，最後一次沒過', true]);
  assert.deepEqual(reviewedLine(card({ pr: { others: [{ sha: 'a' }] } }), r()), ['審過 2 次，最後一次過；沒看過上面「沒審過」的那個提交', true]);
  assert.deepEqual(reviewedLine(card({ pr: { others: [{ sha: 'a' }, { sha: 'b' }] } }), r()), ['審過 2 次，最後一次過；沒看過上面「沒審過」的那 2 個提交', true]);
  // 收進來審過的跟這件自己的改動一樣：不提醒、不算進「那幾個」。
  assert.deepEqual(reviewedLine(card({ pr: { others: [{ sha: 'a', seen: true }, { sha: 'b', seen: true }] } }), r()), ['審過 2 次，最後一次過；之後 AI 沒有再改', false]);
  assert.deepEqual(reviewedLine(card({ pr: { others: [{ sha: 'a', seen: true }, { sha: 'b', seen: false }] } }), r()), ['審過 2 次，最後一次過；沒看過上面「沒審過」的那個提交', true]);
  for (const latest of [false, undefined]) assert.deepEqual(reviewedLine(card(), r({ latest })), ['審過 2 次，最後一次過；沒確認 PR 上的就是審過的那一版', true]);
  // 停在合併那格的失敗卡跟合併卡一樣；還在做的可能正在改，不寫「沒有再改」，還沒走到審程式就不寫這列。
  assert.match(reviewedLine({ you: { kind: 'failed', detail: { at_merge: true } } }, r())[0], /之後 AI 沒有再改$/);
  assert.deepEqual(reviewedLine({ you: null }, r()), ['審過 2 次，最後一次過', false]);
  assert.equal(reviewedLine({ you: null }, r({ times: 0, last: null })), null);
  assert.equal(reviewedLine(card(), null), null);
});

test('合併前「退回重做」那列：誰退的各幾次，分得出你退回與你叫它重做', () => {
  assert.equal(returnedText([]), '沒有');
  assert.equal(returnedText([{ by: '跑檢查', n: 1 }, { by: 'you', n: 2 }, { by: 'retry', n: 1 }]), '4 次：跑檢查退回 1 次、你退回 2 次、你叫它重做 1 次');
  assert.equal(returnedText([{ by: '開 PR', n: 2 }]), '2 次：開 PR 退回 2 次', '英文後面空一格');
  assert.equal(returnedText([{ by: 'program', n: 1 }, { by: 'you', n: 1 }]), '2 次：程式自己退回 1 次、你退回 1 次', '程式自己退回的不寫成你退回');
});

test('完成條件只有全達到、條件沒改過、判完程式沒再改才收成一行', () => {
  const c = (verdicts, o) => ({ version: 1, judged_version: 1, items: verdicts.map((verdict) => ({ text: 'a', verdict })), ...o });
  assert.equal(allMet(c(['met', 'met']), false), true);
  assert.equal(allMet(c(['met', 'met']), true), false);
  assert.equal(allMet(c(['met', 'met'], { version: 2 }), false), false);
  for (const v of ['not_met', 'cant_tell', null]) assert.equal(allMet(c(['met', v]), false), false, String(v));
  assert.equal(allMet(c([]), false), false);
});


// ---- 控制程式自己停下、〔併進〕等 10 秒、到時補抓 ----

const failed = (raw, asks = null) => ({ id: 1, title: 'T', state: 'failed', you: { kind: 'failed', asks, detail: { how: 'not_finished', raw, pr_draft: null, send_back_to: null } } });

test('失敗了、AI 沒寫 asks、原文有字：列上寫「停下了：」接原文第一個不空的行', () => {
  assert.equal(headline(failed('\n  第 2 格 checks：去背 時好時壞\n第二次跑過了')), '停下了：第 2 格 checks：去背 時好時壞');
  assert.equal(headline(failed('原文', 'AI 寫的問句')), 'AI 寫的問句', 'AI 寫了就用它寫的');
  assert.equal(headline(failed('   ')), NO_ASKS, '原文空白照舊寫沒寫原因');
  assert.equal(stoppedBecause({ you: { kind: 'merge', detail: { raw: 'x' } } }), null, '只管失敗了那類');
});

test('停下原因超過 60 字切掉加…，照一個個字切、表情符號不切壞', () => {
  const long = '一'.repeat(61);
  assert.equal(stoppedBecause(failed(long)), `停下了：${'一'.repeat(60)}…`);
  assert.equal(stoppedBecause(failed('一'.repeat(60))), `停下了：${'一'.repeat(60)}`);
  const emoji = stoppedBecause(failed(`x${'😀'.repeat(70)}`));
  assert.equal(Array.from(emoji).length, '停下了：'.length + 60 + 1);
  assert.doesNotMatch(emoji, /[\uD800-\uDBFF](?![\uDC00-\uDFFF])/, '沒有落單的半個字');
});

test('mergeHeld：只認〔併進〕那種、要有時間；B12 選項那種不算', () => {
  const m = { id: 3, button: 'B31', action: 'job_merge_into', question: null, input: { into: 9 }, until: NOW + 5000 };
  assert.equal(mergeHeld({ held: [{ id: 1, button: 'B12', action: 'question_answer', question: 5, until: NOW }, m] }), m);
  assert.equal(mergeHeld({ held: [{ ...m, until: 'soon' }] }), null);
  assert.equal(mergeHeld({ held: null }), null);
  assert.equal(mergeHeld(null), null);
});

test('answerHeld：只取選了題目那種、要有時間，照送出時間排；〔併進〕那筆不算', () => {
  const a = (id, until, question = 5) => ({ id, button: 'B12', action: 'question_answer', question, input: { key: 'x' }, until });
  const m = { id: 3, button: 'B31', action: 'job_merge_into', question: null, input: { into: 9 }, until: NOW + 1000 };
  assert.deepEqual(answerHeld({ held: [a(2, NOW + 9000), m, a(1, NOW + 4000), a(4, 'soon')] }).map((x) => x.id), [1, 2]);
  assert.deepEqual(answerHeld({ held: null }), []);
  assert.deepEqual(answerHeld(null), []);
});

test('answerLine：寫選項與題目的字；題目或選項對不上時寫退路字，不寫代號', () => {
  const job = { you: { detail: { questions: [{ id: 88, text: '要含運費嗎？', options: [{ key: 'a', text: '含運費' }] }] } } };
  assert.deepEqual(answerLine(job, { question: 88, input: { key: 'a' } }), { pick: '含運費', question: '要含運費嗎？' });
  assert.deepEqual(answerLine(job, { question: 88, input: { key: 'zz' } }), { pick: '你選的那個', question: '要含運費嗎？' });
  assert.deepEqual(answerLine(job, { question: 99, input: { key: 'a' } }), { pick: '你選的那個', question: '你選的那題' });
  assert.deepEqual(answerLine({ you: null }, null), { pick: '你選的那個', question: '你選的那題' });
});

test('answerLeft：剩幾秒無條件進位；到了還沒送出寫正在送出', () => {
  assert.equal(answerLeft(NOW + 10000, NOW), '10 秒後送出');
  assert.equal(answerLeft(NOW + 8001, NOW), '9 秒後送出');
  assert.equal(answerLeft(NOW, NOW), '正在送出');
  assert.equal(answerLeft(NOW - 3000, NOW), '正在送出');
});

test('hasHeld：題目或〔併進〕任一筆有時間就要跑倒數', () => {
  assert.equal(hasHeld({ held: [{ action: 'question_answer', until: NOW }] }), true);
  assert.equal(hasHeld({ held: [{ action: 'job_merge_into', until: NOW }] }), true);
  assert.equal(hasHeld({ held: [{ action: 'question_answer', until: null }] }), false);
  assert.equal(hasHeld({ held: [] }), false);
  assert.equal(hasHeld(null), false);
});

test('heldText：剩幾秒無條件進位；到了還沒送出寫正在併進', () => {
  assert.equal(heldText(NOW + 10000, NOW, '門市頁'), '10 秒後併進「門市頁」');
  assert.equal(heldText(NOW + 8001, NOW, '門市頁'), '9 秒後併進「門市頁」');
  assert.equal(heldText(NOW, NOW, '門市頁'), '正在併進「門市頁」');
  assert.equal(heldText(NOW - 3000, NOW, '門市頁'), '正在併進「門市頁」');
});

test('nextDue：最早那個還沒到的併進或晚點提醒時間；過去的、格式外的不算；都沒有是 null', () => {
  const jobs = [
    { held: [{ until: NOW + 9000 }], snooze: null },
    { held: [], snooze: { until: NOW + 3000, on_news: false } },
    { held: [{ until: NOW - 1 }], snooze: { until: null, on_news: true } },
    { held: 'x', snooze: { until: 'later' } },
    null,
  ];
  assert.equal(nextDue({ jobs }, NOW), NOW + 3000);
  assert.equal(nextDue({ jobs: jobs.slice(2) }, NOW), null);
  assert.equal(nextDue(null, NOW), null);
});

// 另一個 AI 查停下原因的最晚時間到了還沒結果，後端就改成 failed 列給你；畫面要照那刻自己重拿。
test('nextDue：另一個 AI 在查停下原因的，最晚幾點算進去；已經是 failed 的不算', () => {
  const at = (state, due_at) => ({ state, held: [], snooze: null, you: { kind: 'failed', detail: { checkup: { state: 'checking', due_at } } } });
  assert.equal(nextDue({ jobs: [at('checking', NOW + 5000), { held: [{ until: NOW + 9000 }] }] }, NOW), NOW + 5000);
  assert.equal(nextDue({ jobs: [at('failed', NOW + 5000)] }, NOW), null);
  assert.equal(nextDue({ jobs: [at('checking', NOW - 1), at('checking', null)] }, NOW), null);
});

test('完成條件：狀態字、版號那句、逐條結果照舊版時那一句', () => {
  assert.deepEqual(['met', 'not_met', 'cant_tell', null, 'odd'].map(criteriaVerdict), ['達到', '沒達到', '看不出來', '還沒判', '還沒判']);
  assert.equal(criteriaHead({ version: 0 }), 'AI 寫在計畫裡的草稿；按〔核准〕時鎖成第 1 版。');
  assert.equal(criteriaHead({ version: 1 }), '第 1 版，你點頭時鎖住；AI 寫完程式後逐條判。');
  // 小修沒有計畫，草稿寫在〔開始〕那張卡上。
  assert.equal(criteriaHead({ version: 0 }, 'confirm_start'), 'AI 寫的草稿；按〔開始〕時鎖成第 1 版，之後 AI 改不了。');
  assert.equal(criteriaHead({ version: 2 }), '第 2 版，現在照這版算；AI 寫完程式後逐條判。');
  // 沒判過、判的就是現在這版：不說。
  assert.equal(criteriaStale({ version: 2, judged_version: null }, true), null);
  assert.equal(criteriaStale({ version: 2, judged_version: 2 }, true), null);
  assert.equal(criteriaStale({ version: 2, judged_version: 1 }, true), '上次逐條判是照第 1 版；要照新條件重判，按〔退回去修〕。');
  assert.equal(criteriaStale({ version: 2, judged_version: 1 }, false), '上次逐條判是照第 1 版。');
});

test('核准過、條件又變了：那句寫會換掉第幾版，每條標新的、沒變、拿掉', () => {
  const c = { version: 0, items: [{ text: '甲' }, { text: '乙' }], judged_version: null, replaces: { version: 3, added: [0], gone: ['丙'] } };
  assert.equal(criteriaHead(c, 'approve_plan'), '計畫重寫後完成條件變了；按〔核准〕會換掉原本的第 3 版。');
  assert.equal(criteriaHead(c, 'confirm_start'), '完成條件變了；按〔開始〕會換掉原本的第 3 版。');
  assert.deepEqual(criteriaChanges(c).map((x) => [x.mark, x.text]), [['新的', '甲'], ['沒變', '乙'], ['拿掉', '丙']]);
  assert.equal(criteriaChanges({ ...c, replaces: null }), null);
});

test('計畫照「# 實作細節」那行切兩半；沒有那行、那行在程式碼區塊裡都不切', () => {
  assert.deepEqual(planHalves('# 甲\n看到\n# 實作細節  \n改檔\n# 實作細節\n尾'), { what: '# 甲\n看到', how: '改檔\n# 實作細節\n尾' });
  assert.equal(planHalves('# 甲\n## 實作細節\n改檔'), null);
  assert.equal(planHalves('```\n# 實作細節\n```\n字'), null);
  assert.equal(planHalves(undefined), null);
  // 區塊收尾之後的那行才算；沒有收尾的、整段寫在同一行的 ``` 都當一般的字。
  assert.deepEqual(planHalves('```\n# 實作細節\n```\n# 實作細節\n改'), { what: '```\n# 實作細節\n```', how: '改' });
  assert.deepEqual(planHalves('```\n字\n# 實作細節\n改'), { what: '```\n字', how: '改' });
  assert.deepEqual(planHalves('```x```\n# 實作細節\n```\n改\n```'), { what: '```x```', how: '```\n改\n```' });
});

test('怎麼做分成替你決定的與做法；沒有審查全文時不說審過、不說你不用看', () => {
  assert.deepEqual(decided(['替你決定的：存七天', '加一格']), { mine: ['存七天'], rest: ['加一格'] });
  assert.deepEqual(decided(['**替你決定的**：乙', '- 替你決定的：丙', ' **替你決定的：** 丁', '替你決定的：', '**替你決定的：**']), { mine: ['乙', '丙', '丁'], rest: null });
  // 標準寫法：只拿掉開頭那幾個字，內容一個字不動。
  for (const [say, want] of [
    ['1. 替你決定的：甲', '甲'], ['• 替你決定的：甲', '甲'], ['2、替你決定的:甲', '甲'], ['* 替你決定的：檔名寫 a*', '檔名寫 a*'], ['__替你決定的__：乙', '乙'],
    ['替你決定的：**存七天**', '**存七天**'], ['替你決定的：*.log 不留', '*.log 不留'], ['**替你決定的**：**/tmp 不掃', '**/tmp 不掃'], ['**替你決定的：** _id 不動', '_id 不動'],
  ]) assert.deepEqual(decided([say]), { mine: [want], rest: null }, say);
  // 別種寫法整句照原文：漏認的那條會從核准卡上不見，猜錯收尾會改到內容。
  for (const say of [
    '**替你決定的：__ 甲',
    '**替你決定的：甲**', '**替你決定的__：甲', '**替你決定的：存七天**，因為省空間', '*替你決定的*：甲', '*替你決定的：每列 2*3 格*', '**替你決定的：**/node_modules 不掃**',
    '**1.** 替你決定的：**甲**，因為乙', '一、替你決定的：甲', 'AI 替你決定的：甲', '「替你決定的」：甲', '【替你決定的】甲', '替你決定的 16：9 縮圖',
  ]) assert.deepEqual(decided([say]), { mine: [say], rest: null }, say);
  assert.deepEqual(decided(null), { mine: null, rest: null });
  for (const say of [howRow, howTop]) {
    assert.match(say(true), /另一個 AI 審過，你不用看/);
    assert.doesNotMatch(say(false), /審過|不用看/);
  }
});

test('退回重寫那句：會自動放行的不說「會再停」，條件核准過的說變了才停', () => {
  const says = (job, data) => returnAsk(job, data).split('重寫，')[1];
  const STOP = '寫好會再停在這裡給你看';
  const CHANGED = '寫好後完成條件跟核准過的不同才會再停下，一樣就直接往下做';
  const GO = '審過就直接往下做，不會再停下給你看';
  const changed = { criteria: { version: 0, replaces: { version: 1 } } };
  const same = { criteria: { version: 1, replaces: null } };
  const draft = { criteria: { version: 0, replaces: null } };
  const low = { risk: { value: 'low' } };
  const plan = { grants: { plan: true } };
  const rows = [
    [{}, changed, STOP], [{}, draft, STOP], [{}, null, STOP],
    [{}, { ...changed, ...low }, CHANGED], [{}, { ...same, ...low }, CHANGED], [plan, changed, CHANGED], [{ through: { since: 1 } }, changed, CHANGED],
    [plan, draft, GO], [{ lead_plan: true }, draft, GO], [{ lead_plan: true }, changed, CHANGED],
    // 標了要你本人看：風險低、條件核准過、哪種放行都一定再停。
    [{ ...plan, look: { off: 'go' } }, { ...changed, ...low }, STOP], [{ through: { since: 1 }, look: { off: 'go' } }, draft, STOP],
  ];
  for (const [job, data, want] of rows) assert.equal(says(job, data), want, JSON.stringify([job, data]));
});

// 控制程式自己那格一直回錯、正在重試：第二行寫卡在哪；你按過〔合併〕／勾過〔檢查過了就自己合〕的照實寫是你按的，
// 自己一路走的寫「…時一直回錯」；不認得的動作照原代號、不認得的 after_you 當成沒按。拿掉 rows.js 那一句這支會紅。
test('重試中的在做那件，第二行寫做哪件事卡住、試了幾次、下次幾點', async () => {
  const { sentence } = await import('../js/rows.js');
  const { retryLast } = await import('../js/text.js');
  const at = (hh, mm) => Date.UTC(2026, 11, 18, hh - 8, mm);
  const now = at(10, 0);
  const ctx = { tz: TZ, now };
  const r = (action, after_you) => ({ id: 1, title: '工作', ai: { doing: null, blocked: null, retry: { action, after_you, attempt: 8, since: at(9, 54), next_at: at(10, 1), give_up_at: at(10, 39), raw: 'gh: HTTP 502' } } });
  assert.equal(sentence(r('merge', 'pr_merge'), 'working', ctx), '你按過〔合併〕，還沒合成：已經試了 8 次，10:01 再試一次。');
  assert.equal(sentence(r('merge', 'pr_merge_agree'), 'working', ctx), '你勾過〔檢查過了就自己合〕，還沒合成：已經試了 8 次，10:01 再試一次。');
  assert.equal(sentence(r('push_branch', null), 'working', ctx), '推分支到 GitHub 時一直回錯：已經試了 8 次，10:01 再試一次。');
  assert.equal(sentence(r('wait_ci', null), 'working', ctx), '等自動檢查時一直回錯：已經試了 8 次，10:01 再試一次。');
  assert.equal(sentence(r('rebase', 'tired'), 'working', ctx), 'rebase 時一直回錯：已經試了 8 次，10:01 再試一次。');
  assert.equal(retryLast(r('merge').ai.retry, now, TZ), '10:39 還不行就停下，移到「等你」。');
  // 形狀不對（沒有第幾次）照平常寫。
  const odd = { id: 2, title: '工作', ai: { doing: '在改檔', blocked: null, retry: { action: 'merge' } } };
  assert.equal(sentence(odd, 'working', ctx), '在改檔');
});

test('被擋下的動作：想做什麼、誰擋的，跟終端機照同一張對照表', async () => {
  const shared = JSON.parse(await readFile(new URL('../../crates/foreman/tests/fixtures/denied-said.json', import.meta.url), 'utf8'));
  assert.ok(shared.length >= 9, `對照表只有 ${shared.length} 列`);
  for (const row of shared) assert.deepEqual([deniedAct(row), deniedWho(row)], [row.act, row.who], JSON.stringify(row));
});

test('別人推的提交分審過沒：只有寫明真的才算審過，沒寫、寫壞的都當沒審過', () => {
  const job = { pr: { others: [{ sha: 'a', seen: true }, { sha: 'b', seen: false }, { sha: 'c' }, { sha: 'd', seen: 'true' }, { sha: 'e', seen: 1 }, null] } };
  assert.deepEqual(othersOf(job, true).map((c) => c.sha), ['a']);
  assert.deepEqual(unseenOf(job).map((c) => c.sha), ['b', 'c', 'd', 'e']);
  for (const none of [null, {}, { pr: null }, { pr: {} }]) assert.deepEqual([othersOf(none, true), unseenOf(none)], [[], []]);
  assert.equal(seenText(2), 'PR 裡有 2 個提交不是控制程式推的，已經收進來、跟這件一起審過');
});

test('沒審過那格：幾個、審查寫在哪、按合併還是先勾，各寫對的那句', () => {
  assert.deepEqual(unreviewedText(2, 'card'), [
    'PR 裡有 2 個提交不是控制程式推的，沒審過',
    '下面寫的審查沒看過這 2 個，要不要合請先點開看。按〔合併〕後會先查裡面有沒有金鑰，再看一次 GitHub 的自動檢查；有一樣沒過，或這 2 個還要收進來重審，就不會直接合，會寫是為什麼。',
  ]);
  assert.match(unreviewedText(1, 'card')[1], /有一樣沒過，或這個還要收進來重審，就不會直接合，會寫是為什麼。$/);
  assert.match(unreviewedText(1, 'press')[1], /^程式審查沒看過這個，.*按〔合併〕後會先查/);
  assert.match(unreviewedText(1, 'ahead')[1], /勾了〔檢查過了就自己合〕，合之前會先查/);
});

// ---- 〔做到好〕----

const press83 = (ahead, over = {}) => ({ state: 'working', waits_for: null, you: null, buttons: { B83: { can: true, ahead } }, ...over });
const LAST = '檢查過、另一個 AI 審過就合進去。出錯或要先給你看的會停下來找你。';

test('throughSure：做到好的確認句只寫這件後面還有的關卡', () => {
  const look = { who: 'review', late: false, off: 'stay' };
  const HELD = '計畫標了要你本人看，還是會停下等你按〔核准〕。之後';
  const rows = [
    ['還沒開始、改畫面', press83(['confirm_direction', 'mockup', 'approve_plan'], { state: 'not_started' }), `會馬上開始。方向還是會問你一次。之後示意圖不再給你看，計畫審過就往下做；${LAST}`],
    ['還沒開始、還在等', press83(['confirm_direction', 'approve_plan'], { state: 'not_started', waits_for: { until: NOW + 1 } }), `等到了就開始。方向還是會問你一次。之後計畫審過就往下做；${LAST}`],
    ['停在示意圖', press83(['mockup', 'approve_plan'], { state: 'needs_you', you: { kind: 'mockup' } }), `示意圖不再給你看，計畫審過就往下做；${LAST}`],
    ['過了方向、不改畫面', press83(['approve_plan']), `計畫審過就往下做；${LAST}`],
    ['停在核准計畫', press83(['approve_plan'], { state: 'needs_you', you: { kind: 'approve_plan' } }), `這份計畫就算你核准了；${LAST}`],
    ['過了方向、風險低（計畫不停）', press83([]), LAST],
    ['小修停在〔開始〕', press83(['confirm_start'], { state: 'needs_you', you: { kind: 'confirm_start' } }), `AI 寫好要改什麼，照舊等你看過按〔開始〕。之後${LAST}`],
    ['核准過、又在重寫計畫', press83(['approve_plan_changed']), `計畫審過、完成條件也沒變就往下做，變了會先停下給你看；${LAST}`],
    ['停在核准計畫、完成條件變了', press83(['approve_plan_changed'], { state: 'needs_you', you: { kind: 'approve_plan' } }), `完成條件變了，這份計畫還是要你看過按〔核准〕。之後${LAST}`],
    // 標了要你本人看：哪種放行都還是會停，那幾句「不停」都不寫；不看 ahead（條件會跳過核准計畫的表也照停）。
    ['標了、還沒開始、改畫面', press83(['confirm_direction', 'mockup', 'approve_plan'], { state: 'not_started', look }), `會馬上開始。方向還是會問你一次。之後示意圖不再給你看。${HELD}${LAST}`],
    ['標了、停在示意圖', press83(['mockup', 'approve_plan'], { you: { kind: 'mockup' }, look }), `示意圖不再給你看。${HELD}${LAST}`],
    ['標了、步驟表的條件會跳過核准計畫', press83([], { look }), `${HELD}${LAST}`],
    ['標了、停在核准計畫、條件變了', press83(['approve_plan_changed'], { state: 'needs_you', you: { kind: 'approve_plan' }, look }), `${HELD}${LAST}`],
    ['標了、核准過、又在重寫計畫', press83(['approve_plan_changed'], { look }), `${HELD}${LAST}`],
    ['計畫過了才標', press83([], { look: { ...look, late: true } }), LAST],
    ['後端沒給 ahead', { state: 'working', buttons: { B83: { can: true } } }, LAST],
  ];
  for (const [name, job, want] of rows) assert.equal(throughSure(job), want, name);
});

test('「要你本人看」那列：誰標的、為什麼、審計畫的 AI 也說的、過了才標的', () => {
  const look = (more) => lookLine({ who: 'you', why: null, review_why: null, late: false, off: 'low', ...more });
  assert.equal(lookLine(null), null);
  assert.deepEqual(look(), ['你標的', '。', []]);
  assert.deepEqual(look({ who: 'review', why: '會刪資料。' }), ['審計畫的 AI 標的', '：會刪資料。', []]);
  assert.deepEqual(look({ who: 'editor', why: '會用到正式帳號', review_why: '會刪資料', late: true }), [
    '編輯器裡的 AI 標的', '：會用到正式帳號。', ['審計畫的 AI 也標了：會刪資料。', '這份計畫已經過了，退回重寫時才會停下給你看。'],
  ]);
  assert.equal(look({ who: 'toString' })[0], '有人標的');
});

test('拿掉標記之前寫的：照後端算的 off，每種一句；不認得的只說拿掉標記', () => {
  const said = (off, more = {}, but, by = null) => lookOff({ look: { off, by }, buttons: { B76: { check: { risk: 'high' } } }, ...more }, but);
  const start = '拿掉之後，計畫審過就直接開始做，除非審計畫的 AI 說要先給你看。';
  const plan = { grants: { plan: true } };
  const through = { through: { at: 1 } };
  assert.equal(said('grant', plan, '', 'plan'), `你勾了〔計畫審過就直接做〕：${start}`);
  assert.equal(said('grant', { ...plan, ...through }, '有變會停。', 'through'), `開著〔做到好〕：${start}有變會停。`);
  assert.equal(said('high'), '只拿掉標記，風險還是高：計畫寫好照舊停下等你核准。');
  assert.equal(said('high', { buttons: { B76: { check: { risk: null } } } }), '只拿掉標記：計畫寫好照舊停下等你核准。');
  assert.equal(said('once', plan, '有變會停。'), '只拿掉標記：眼前這份計畫審過照舊停下等你核准；退回重寫的那份審過就直接開始做，除非審計畫的 AI 說要先給你看。有變會停。');
  assert.match(said('rule'), /可能不會停下給你看/);
  // 誰放行的照後端算的 `by`，不照勾了哪幾個猜：自己的勾按晚了、由指揮線（統籌工作）放行的，寫指揮線。沒標題的不寫空的「」。
  const lead = { lead_plan: true, parent: { id: 20, title: '門市庫存上線' } };
  const by = '「門市庫存上線」勾了〔子線計畫審過就直接做〕：';
  const go = '拿掉之後，這份計畫就算你核准了，會直接開始做。';
  for (const more of [lead, { ...lead, ...plan }]) {
    assert.equal(said('grant', more, '', 'children_plan'), `${by}${start}`);
    assert.equal(said('go', more, '', 'children_plan'), `${by}${go}`);
    assert.equal(said('go', more, '', 'plan'), `你勾了〔計畫審過就直接做〕：${go}`);
  }
  assert.equal(said('go', through, '', 'through'), `開著〔做到好〕：${go}`);
  assert.equal(said('grant', { lead_plan: true }, '', 'children_plan'), `上面的指揮線勾了〔子線計畫審過就直接做〕：${start}`);
  for (const by of [undefined, null, '新的一種', 'constructor']) assert.equal(said('go', plan, '', by), `先前放行過：${go}`);
  assert.match(said('stay'), /照舊停著等你核准/);
  assert.match(said('later'), /正在做的不受影響/);
  for (const off of ['新的一種', undefined, 'constructor']) assert.equal(said(off), '只拿掉標記。');
});

test('「已放行」標籤：寫出勾的時候已經交出來的那份照舊停', () => {
  assert.match(planTip({}), /勾的時候已經交出來的那份照舊停下等你核准，退回重寫的那份才會自己過/);
});

test('「已放行」標籤：標了、計畫還沒過的多說還是會停', () => {
  const more = '這件標了要你本人看，還是會停';
  assert.ok(!planTip({}).includes(more));
  assert.ok(planTip({ look: { late: false } }).endsWith(more));
  assert.ok(!planTip({ look: { late: true } }).includes(more));
});

test('throughStopText：停在合併的原因每種一句，有原話的接在後面，不認得的寫停在合併', () => {
  const say = (why, raw = null) => throughStopText({ why, raw });
  assert.match(say('not_latest'), /會合進這個舊版.*〔退回去修〕.*做到好會跟著停.*主分支動過.*〔送回去修〕/);
  assert.equal(say('not_reviewed'), '最後一次改完之後，還沒有另一個 AI 審過');
  assert.equal(say('criteria_changed'), '審過之後你改了完成條件');
  assert.equal(say('old_table'), '這件是照舊的步驟表做的，判斷不了該不該先給你看');
  assert.equal(say('guarded', '.github/workflows/ci.yml'), '改到自動檢查的設定或檢查腳本：.github/workflows/ci.yml');
  assert.equal(say('guarded'), '改到自動檢查的設定或檢查腳本');
  assert.equal(say('look_first', '改到登入檢查'), '審的人說要先給你看——改到登入檢查');
  assert.equal(say('look_first'), '審的 AI 沒說要不要先給你看');
  assert.equal(say('ui_not_seen'), '改到畫面，開工前說不用畫示意圖：先看「改完的畫面」再決定');
  assert.equal(say('others'), 'PR 裡有別人推的提交，沒有審過');
  assert.equal(say('only_you'), '改到你指定要自己按合併的檔');
  assert.equal(say('words_waiting'), '你在〔對話〕說的話還沒有 AI 照做，看過再決定要不要合');
  // 本來會自己退回、卻停下的：原因後面多一句；不認得的不寫。
  const blocked = (why, b) => throughStopText({ why, raw: null, blocked: b });
  assert.equal(blocked('not_reviewed', 'same_round'), '最後一次改完之後，還沒有另一個 AI 審過。同一版已經自動退回過一次，這次停下等你');
  assert.equal(blocked('criteria_changed', 'too_many'), '審過之後你改了完成條件。已經自動退回 3 次，這次停下等你');
  assert.equal(blocked('criteria_changed', 'constructor'), '審過之後你改了完成條件');
  assert.equal(blocked('not_reviewed', null), say('not_reviewed'));
  for (const why of ['other', '以後多的', 'constructor', undefined]) assert.equal(say(why), '停在合併，等你按', String(why));
  // 每種各寫各的，不會兩種原因同一句。
  assert.equal(new Set(Object.keys(THROUGH_STOP).map((k) => say(k))).size, Object.keys(THROUGH_STOP).length);
});

test('throughLine：摘要那行寫開著、停下的原因、移出本週要怎麼停；沒開不寫', () => {
  const job = (through, place = 'this_week') => ({ place, through });
  assert.equal(throughLine(job(null), TZ), null);
  assert.equal(throughLine(job({ at: NOW, stopped: null }), TZ), `開著（${clock(NOW, TZ)} 起）`);
  assert.equal(throughLine(job({ at: NOW, stopped: { why: 'criteria_changed', raw: null } }), TZ), '停下來了：審過之後你改了完成條件');
  assert.equal(throughLine(job({ at: NOW, stopped: null }, 'paused'), TZ), '開著，按〔繼續〕再按〔開始〕才接著做；要停先按〔繼續〕。');
  assert.equal(throughLine(job({ at: NOW, stopped: null }, 'later'), TZ), '開著，移回本週才接著做；要停先移回本週。');
  // 有話還沒人照做：那幾句就列在上面，這格不再講一次；為了別的停下照寫原因。
  const words = [{ at: NOW, text: '先別合' }];
  const held = (why, kind) => ({ ...job({ at: NOW, stopped: { why, raw: null } }), you: { kind }, words });
  assert.equal(throughLine(held('words_waiting', 'merge'), TZ), '停下來了：上面那幾句還沒有 AI 照做');
  const again = { ...held('words_waiting', 'merge'), through: { at: NOW, stopped: { why: 'words_waiting', raw: null, blocked: 'same_round' } } };
  assert.equal(throughLine(again, TZ), '停下來了：上面那幾句還沒有 AI 照做。同一版已經自動退回過一次，這次停下等你');
  assert.equal(throughLine(held('criteria_changed', 'merge'), TZ), '停下來了：審過之後你改了完成條件');
  // 引用的按鈕名要跟卡上的一樣。
  assert.equal(throughLine(held('not_latest', 'merge'), TZ), '停下來了：PR 上的不是最新那一版，按〔這幾句不用了，合併〕會合進這個舊版。要最新的就按〔退回去修〕，做到好會跟著停');
  assert.match(throughLine(held('not_latest', 'failed'), TZ), /要最新的就按〔送回去修〕，做到好會跟著停$/);
});

test('還有沒談定的：合併卡寫是哪幾件、怎麼解；〔做到好〕〔檢查過了就自己合〕寫停下的原因', () => {
  const talking = [{ n: 2, gist: '沒貨的排哪', quote: '我再想想', at: NOW }, { n: 3, gist: '字多大', quote: '字先不要決定', at: NOW }];
  assert.equal(talkingLine({ id: 7, talking: [] }, NOW, TZ), null);
  const when = whenLabel(NOW, NOW, TZ);
  assert.equal(talkingLine({ id: 7, code: 'C1024', talking }, NOW, TZ), `還有 2 件沒談定，先不合：沒貨的排哪（${when}「我再想想」）；字多大（${when}「字先不要決定」）。在編輯器打「接手 C1024」談定它，再回來按。`);
  // 不開編輯器的走法：引用的按鈕要是這張卡上有的那顆。
  const at = (more) => talkingLine({ id: 7, code: 'C1024', talking, ...more }, NOW, TZ);
  assert.match(at({ you: { kind: 'merge' } }), /。在〔對話〕說你的決定、再按〔退回去修〕；或在編輯器打「接手 C1024」談定，再回來按。$/);
  assert.match(at({ you: { kind: 'failed' }, buttons: { B77: { can: true } } }), /再按〔送回去修〕；或在編輯器打/);
  const job = (why, raw, more = {}) => ({ place: 'this_week', you: { kind: 'merge' }, through: { at: NOW, stopped: { why, raw } }, ...more });
  // 還有話沒照做時，先講沒談定的。
  const words = [{ at: NOW, text: '先別合' }];
  assert.equal(throughLine(job('still_talking', '沒貨的排哪\n字多大', { words, talking }), TZ), '停下來了：還有 2 件沒談定：沒貨的排哪；字多大');
  assert.equal(throughLine(job('just_settled', '沒貨的排後面'), TZ), '停下來了：剛談定 1 件，程式可能還沒照著改：沒貨的排後面');
  const ticked = { you: { kind: 'merge' }, grants: { merge: true }, through: null, words, talking };
  assert.equal(agreedLine(ticked), '停下來了：還有 2 件沒談定：沒貨的排哪；字多大');
});

test('AI 讀過、沒有人分過的話：標題、按鈕與停下的原因換字；兩種都有時每句註明，按鈕照舊', () => {
  const [unread, read] = [{ at: NOW, text: '先別合', read: false }, { at: NOW, text: '我再想想', read: true }];
  const job = (...words) => ({ place: 'this_week', you: { kind: 'merge' }, grants: { merge: true }, through: null, words });
  const shown = (j) => { const [title, note] = wordsHead(j); return [title, ...j.words.map(note), settleLabel(j, '合併'), agreedLine(j)]; };
  assert.deepEqual(shown(job(unread)), ['你說過、還沒有 AI 照做的（1 句）', null, '這幾句不用了，合併', '停下來了：上面那幾句還沒有 AI 照做']);
  assert.deepEqual(shown(job(read)), ['你說過、沒有人看過談定了沒的（1 句）', null, '這幾句看過了，合併', '停下來了：上面那幾句沒有人看過談定了沒']);
  assert.deepEqual(shown(job(unread, read)), ['你說過、還沒處理好的（2 句）', null, '（AI 讀過，沒有人看過談定了沒）', '這幾句不用了，合併', '停下來了：上面那幾句還沒有 AI 照做']);
  assert.equal(settleLabel(job(), '合併'), '合併');
  const through = { at: NOW, stopped: { why: 'unsorted', raw: null } };
  assert.equal(throughLine({ ...job(read), through }, TZ), '停下來了：上面那幾句沒有人看過談定了沒');
});

test('agreedLine：只勾〔檢查過了就自己合〕、停在合併、有話沒照做或改到指定的檔才寫為什麼停', () => {
  const words = [{ at: NOW, text: '先別合' }];
  const job = (more = {}) => ({ you: { kind: 'merge' }, grants: { merge: true }, through: null, words, ...more });
  assert.equal(agreedLine(job()), '停下來了：上面那幾句還沒有 AI 照做');
  const none = [
    ['沒有還沒照做的話', job({ words: [] })],
    ['沒勾', job({ grants: { merge: false } })],
    ['開著做到好（那格自己寫）', job({ through: { at: NOW, stopped: null } })],
    ['停在別的卡', job({ you: { kind: 'approve_plan' } })],
    ['還在做', job({ you: null })],
  ];
  for (const [name, j] of none) assert.equal(agreedLine(j), null, name);
  const yours = { only_you: { listed: true, files: ['hooks/a.py'], total: 1 } };
  assert.equal(agreedLine(job({ words: [] }), yours), '停下來了：改到你指定要自己按合併的檔');
  assert.equal(agreedLine(job(), yours), '停下來了：上面那幾句還沒有 AI 照做', '先講說過的話');
  assert.equal(agreedLine(job({ words: [] }), { only_you: { listed: true, files: [], total: 0 } }), null, '沒改到');
  assert.equal(agreedLine(job({ words: [] }), { only_you: { ...yours.only_you, pressed: true } }), null, '你按過、還算數');
  for (const [name, j] of none.slice(1)) assert.equal(agreedLine(j, yours), null, name);
});

test('失敗卡「另一個 AI」那列：五種狀態、三種判斷、過了預計時間、認不得的不畫', () => {
  const say = (c, now = NOW) => checkupText(c, now, TZ);
  const due = NOW + 49 * MIN; // 12/9 10:49
  assert.equal(say({ state: 'waiting', due_at: due }), '等著查原因，最晚 12/9 10:49 會有結果。');
  // 等著再派時帶著上一次暫時失敗的原因：不印。
  assert.equal(say({ state: 'waiting', why: '連不上 AI 伺服器（連線斷了）', due_at: due }), '等著查原因，最晚 12/9 10:49 會有結果。');
  assert.equal(say({ state: 'queued', due_at: due }), '排隊等著查原因（同時查的已經滿了），最晚 12/9 10:49 會有結果。');
  assert.equal(say({ state: 'checking', due_at: due }), '正在查原因，最晚 12/9 10:49 會有結果。');
  // 過了最晚時間（控制程式沒在跑才會）、時間讀不懂：不寫幾點。
  assert.equal(say({ state: 'checking', due_at: due }, due), '正在查原因，已經過了預計時間，還沒有結果。');
  assert.equal(say({ state: 'waiting', due_at: null }), '等著查原因，已經過了預計時間，還沒有結果。');
  // 查完三行：判斷、查到、建議；查的 AI 寫的換行照留（畫面照原樣換行）。
  const found = { state: 'found', found: '紅的是凍住的工人\n同一支這週也紅過', advice: '按〔重試〕', due_at: null };
  const pairs = [['again', '再跑一次多半會過'], ['fixable', '做事的 AI 改得了'], ['you', '要你決定'], [null, '（判斷讀不出來）'], ['later', '（判斷讀不出來）']];
  assert.equal(pairs.length - 2, Object.keys(CHECKUP_VERDICT).length, '三種判斷要各有一個樣本');
  for (const [verdict, said] of pairs) {
    assert.equal(say({ ...found, verdict }), `它的看法：${said}（原本的原因照舊在上下兩列）\n查到：紅的是凍住的工人\n同一支這週也紅過\n建議：按〔重試〕`, String(verdict));
  }
  assert.equal(say({ state: 'found', verdict: 'you', found: null, advice: ' ' }), '它的看法：要你決定（原本的原因照舊在上下兩列）');
  // 程式判成等你時最後接為什麼沒自己動手；沒有（動了手、還沒判）或空白不畫那行。
  const held = '這一格已經自動處理過一次，你之後還沒處理過';
  assert.equal(say({ state: 'found', verdict: 'again', found: null, advice: null, held }), `它的看法：再跑一次多半會過（原本的原因照舊在上下兩列）\n程式沒自己動手：${held}`);
  assert.equal(say({ state: 'found', verdict: 'again', found: null, advice: null, held: ' ' }), '它的看法：再跑一次多半會過（原本的原因照舊在上下兩列）');
  // 沒查出來：原因照存的寫，查到一半寫下的接下一行。
  assert.equal(say({ state: 'not_found', why: '查超過 20 分鐘', found: null }), '沒查出來：查超過 20 分鐘。');
  assert.equal(say({ state: 'not_found', why: '查超過 20 分鐘。', found: '看了測試紀錄' }), '沒查出來：查超過 20 分鐘。\n查到一半寫下的：看了測試紀錄');
  assert.equal(say({ state: 'not_found', why: null }), '沒查出來：（沒寫原因）。');
  assert.equal(say({ state: 'not_found', why: '查超過 20 分鐘。\n ' }), '沒查出來：查超過 20 分鐘。');
  // 沒有那一筆、認不得的狀態：不畫那列。
  for (const c of [null, undefined, 'found', {}, { state: 'skipped' }, { state: 'toString' }]) assert.equal(say(c), null, JSON.stringify(c));
  assert.equal(Object.keys(CHECKUP_STATE).length, 5);
});

test('摘要「另一個 AI」看卡住：五種狀態的句子、最晚幾點、滿 3 次換掉最後一行、空的欄位不印、認不得的狀態不畫', () => {
  const say = (s, now = NOW) => stallText(s, now, TZ);
  // 09:20 起沒動作、09:35 派它去看（假資料的現在是 12/9 10:00）。
  const base = { ring: 'quiet', mark: NOW - 40 * MIN, at: NOW - 25 * MIN, look: null, found: null, advice: null, why: null, detail: null, ended_at: null, due_at: null, looked: 0, capped: false };
  assert.equal(say({ ...base, state: 'waiting', due_at: NOW + 25 * MIN }), '09:20 之後沒有新動作，09:35 決定派它去看有沒有卡住，還沒派出去，最晚 10:25 會有結果。');
  assert.equal(say({ ...base, state: 'looking', due_at: NOW + 15 * MIN }), '09:20 之後沒有新動作，09:35 派它去看有沒有卡住，正在看，最晚 10:15 會有結果。');
  // 過了最晚時間（控制程式沒在跑才會）、時間讀不懂：不寫幾點。
  assert.equal(say({ ...base, state: 'looking', due_at: NOW }), '09:20 之後沒有新動作，09:35 派它去看有沒有卡住，正在看，已經過了預計時間，還沒有結果。');
  assert.equal(say({ ...base, state: 'waiting', due_at: null }), '09:20 之後沒有新動作，09:35 決定派它去看有沒有卡住，還沒派出去，已經過了預計時間，還沒有結果。');
  // 看完：三種判斷各一，查到、建議照原樣換行，最後寫這次執行看完幾次。
  const seen = { ...base, state: 'seen', ended_at: NOW - 23 * MIN, found: '最後是 flock\n之後沒輸出', advice: '停掉重做', looked: 1 };
  const pairs = [['stuck', '卡住了'], ['fine', '沒卡住'], ['unsure', '看不出來'], [null, '（判斷讀不出來）'], ['later', '（判斷讀不出來）']];
  assert.equal(pairs.length - 2, Object.keys(STALL_LOOK).length, '三種判斷要各有一個樣本');
  for (const [look, word] of pairs) {
    assert.equal(say({ ...seen, look }), `09:20 之後沒有新動作，09:35 派它去看有沒有卡住，09:37 看完：${word}。這是它的看法。\n查到：最後是 flock\n之後沒輸出\n建議：停掉重做\n這次執行已經看過 1 次。`, String(look));
  }
  // 空的欄位那行不印；看完 0 次（照理不會）不寫次數。
  assert.equal(say({ ...seen, look: 'fine', found: ' ', advice: null, looked: 0 }), '09:20 之後沒有新動作，09:35 派它去看有沒有卡住，09:37 看完：沒卡住。這是它的看法。');
  // 沒看成也接之前看過幾次（沒看成的不算進去）。
  const gave = { ...base, state: 'not_seen', ended_at: NOW - 5 * MIN, why: '看超過 20 分鐘。', looked: 2 };
  assert.equal(say(gave), '09:20 之後沒有新動作，09:35 派它去看有沒有卡住，沒看成：看超過 20 分鐘。\n這次執行已經看過 2 次。');
  assert.equal(say({ ...gave, why: null, found: '它在等鎖', looked: 0 }), '09:20 之後沒有新動作，09:35 派它去看有沒有卡住，沒看成：（沒寫原因）。\n看到一半寫下的：它在等鎖');
  // 滿 3 次：最近一次照印，最後一行換成不再派；只有滿 3 次那列時只寫那一行。
  assert.equal(say({ ...seen, look: 'stuck', found: null, advice: null, looked: 3, capped: true }), '09:20 之後沒有新動作，09:35 派它去看有沒有卡住，09:37 看完：卡住了。這是它的看法。\n這次執行已經看過 3 次，又安靜下來也不再派它去看。');
  assert.equal(say({ ...base, state: 'capped', ring: null, mark: null, at: null, looked: 3, capped: true }), '這次執行已經看過 3 次，又安靜下來也不再派它去看。');
  // 另外兩種原因不寫幾點。
  assert.equal(say({ ...base, state: 'waiting', ring: 'repeat', due_at: NOW + MIN }).split('，')[0], '一直做同一個動作、得到同樣結果');
  // 重複那種帶了細節就用細節（接成一行、句尾的句號拿掉）；只有空白、或不是重複那種的細節不用。
  const detail = '同一個動作、同樣的結果出現了 6 次，最近一次在 09:34:05。\n動作：Bash make。';
  assert.equal(say({ ...base, state: 'waiting', ring: 'repeat', detail, due_at: NOW + MIN }), '同一個動作、同樣的結果出現了 6 次，最近一次在 09:34:05。 動作：Bash make，09:35 決定派它去看有沒有卡住，還沒派出去，最晚 10:01 會有結果。');
  for (const blank of [' \n ', '。', '。。', '。\n。']) assert.equal(say({ ...base, state: 'waiting', ring: 'repeat', detail: blank, due_at: NOW + MIN }).split('，')[0], '一直做同一個動作、得到同樣結果', JSON.stringify(blank));
  assert.equal(say({ ...base, state: 'waiting', detail, due_at: NOW + MIN }).split('，')[0], '09:20 之後沒有新動作');
  assert.equal(say({ ...base, state: 'waiting', ring: 'repeat', detail: '動作：x。\n。', due_at: NOW + MIN }).split('，')[0], '動作：x');
  // 沒有那一筆、認不得的狀態：不畫那列。
  assert.equal(say(null), null);
  assert.equal(say({ ...base, state: 'skipped' }), null);
  assert.equal(Object.keys(STALL_STATE).length, 5);
});
