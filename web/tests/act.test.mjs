// 按鈕送出那支（act.js）：兩次確認、原因框、處理中不重送、六種回應的字、成功換掉那件、頁面層重抓、打到一半的字。
// 假的部分：送出函式（記下每次送了什麼、回手寫的回應）、時鐘（手動往前撥）、setTimeout（node 的 mock.timers）、資料只有幾欄。
// 守不到：真的按鈕畫出來長怎樣（web-check 在真瀏覽器按）、真的後端怎麼回（web-dev.test.mjs 守假後端）。
import { test, beforeEach, mock } from 'node:test';
import assert from 'node:assert/strict';
import { ACTIONS, ARM_MS, CHANGED_TEXT, CONFIRM_GAP_MS, draft, dropFilled, dropStale, fillDraft, foldArmed, hint, hintFor, isArmed, isPending, LOWER_MS, markDigestSeen, markSeen, NEXT_QUESTION_MS, press, reasonKey, resetAct, resultFor, setDraft, setupAct } from '../js/act.js';
import { isEnter } from '../js/rows.js';
import { okLink, okSrc } from '../js/dom.js';

let sent;
let reply;
let clock;
let view;
let redraws;
let reloads;

const J412 = () => ({ id: 412, version: 7, title: '搜尋結果加上庫存', buttons: {} });

beforeEach(() => {
  resetAct();
  mock.timers.reset();
  mock.timers.enable({ apis: ['setTimeout'] });
  sent = [];
  reply = { format: 4, ok: true, job: { id: 412, version: 8, title: '搜尋結果加上庫存（新）' } };
  clock = 1000;
  redraws = 0;
  reloads = 0;
  view = { snapshot: { paired: true, jobs: [J412(), { id: 421, version: 2 }] } };
  setupAct({
    send: async (body) => {
      sent.push(body);
      if (reply instanceof Error) throw reply;
      return typeof reply === 'function' ? reply(body) : reply;
    },
    redraw: () => redraws++,
    reload: async () => reloads++,
    now: () => clock,
    getView: () => view,
  });
});

const approve = (extra = {}) => ({ code: 'B14', job: view.snapshot.jobs[0], check: { plan: 'p', review: 'r' }, ...extra });

test('要按兩下的：第一下不送、變成等第二下；3 秒內再按送出恰好一次，內容照格式', async () => {
  assert.equal(await press(approve()), 'armed');
  assert.equal(sent.length, 0);
  assert.equal(isArmed(approve()), true);
  clock += ARM_MS - 1;
  assert.equal(await press(approve()), 'ok');
  assert.equal(sent.length, 1);
  assert.deepEqual(sent[0], { format: 4, button: 'B14', action: 'plan_approve', job: 412, version: 7, check: { plan: 'p', review: 'r' }, input: null });
  assert.equal(isArmed(approve()), false, '送出後不再等第二下');
  assert.equal(await press(approve()), 'armed', '再按又要兩下');
});

test('要按兩下的：離上一次按不到 0.6 秒不算第二下，也不會讓 3 秒重算；隔滿了才送一次', async () => {
  assert.equal(await press(approve()), 'armed');
  clock += CONFIRM_GAP_MS - 1;
  assert.equal(await press(approve()), 'armed');
  assert.equal(sent.length, 0);
  assert.equal(isArmed(approve()), true, '太快的那下不算，紅色那顆還在');
  clock += CONFIRM_GAP_MS - 1;
  assert.equal(await press(approve()), 'armed', '從上一次按算起，不是從第一下');
  clock += CONFIRM_GAP_MS;
  assert.equal(await press(approve()), 'ok');
  assert.equal(sent.length, 1);
  assert.equal(await press(approve()), 'armed');
  clock += CONFIRM_GAP_MS - 1;
  assert.equal(await press(approve()), 'armed', '太快的那下');
  clock += ARM_MS - CONFIRM_GAP_MS;
  assert.equal(isArmed(approve()), true);
  clock += 1;
  assert.equal(isArmed(approve()), false);
});

test('要按兩下的：每 30 毫秒按一次、連按 5 秒，一次都不送', async () => {
  for (let t = 0; t < 5000; t += 30) {
    assert.equal(await press(approve()), 'armed');
    clock += 30;
  }
  assert.equal(sent.length, 0);
});

test('B25 勾上要按兩下，取消勾一下就送', async () => {
  const box = (variant, on) => ({ code: 'B25', variant, job: view.snapshot.jobs[0], input: { on } });
  assert.equal(await press(box('啟用', true)), 'armed');
  assert.equal(sent.length, 0);
  clock += CONFIRM_GAP_MS;
  assert.equal(await press(box('啟用', true)), 'ok');
  assert.equal(await press(box('取消勾', false)), 'ok');
  assert.deepEqual(sent.map((b) => b.input), [{ on: true }, { on: false }]);
});

const risk = (variant, on) => ({ code: 'B76', variant, job: view.snapshot.jobs[0], check: { risk: on ? 'low' : 'high' }, input: { on } });

for (const word of ['降為低風險', '移除標記']) test(`B76 ${word}要按兩下、等 30 秒；勾上一下就送`, async () => {
  const low = risk(word, false);
  assert.equal(await press(low), 'armed');
  assert.equal(sent.length, 0);
  clock += ARM_MS + 1;
  mock.timers.tick(ARM_MS + 1);
  assert.equal(isArmed(low), true, '過 3 秒還在等：理由還沒看完');
  assert.equal(await press(low), 'ok');
  assert.equal(await press(risk(undefined, true)), 'ok');
  assert.deepEqual(sent.map((b) => [b.action, b.input]), [['risk_raise', { on: false }], ['risk_raise', { on: true }]]);

  const again = risk(word, false);
  assert.equal(await press(again), 'armed');
  const before = redraws;
  clock += LOWER_MS;
  mock.timers.tick(LOWER_MS);
  assert.equal(isArmed(again), false, '過 30 秒收掉');
  assert.equal(redraws, before + 1);
  assert.equal(sent.length, 2);
});

test('B76 降為低風險等第二下時再點勾選框是收起，不送；連點兩下的第二下不收', async () => {
  const low = risk('降為低風險', false);
  assert.equal(await press(low), 'armed');
  clock += CONFIRM_GAP_MS - 1;
  foldArmed(low);
  assert.equal(isArmed(low), true, '連點兩下：框還在');
  clock += 1;
  foldArmed(low);
  assert.equal(isArmed(low), false);
  assert.equal(await press(low), 'armed', '收起後再按是第一下');
  assert.equal(sent.length, 0);
});

test('B83〔做到好〕要按兩下，〔停止〕一下就送', async () => {
  const key = (variant, on) => ({ code: 'B83', variant, job: view.snapshot.jobs[0], input: { on } });
  assert.equal(await press(key('做到好', true)), 'armed');
  clock += CONFIRM_GAP_MS;
  assert.equal(await press(key('做到好', true)), 'ok');
  assert.equal(await press(key('停', false)), 'ok');
  assert.deepEqual(sent.map((b) => [b.action, b.input]), [['job_through', { on: true }], ['job_through', { on: false }]]);
});

test('要按兩下的：過了 3 秒變回原字（重畫一次），再按又是第一下', async () => {
  await press(approve());
  const before = redraws;
  clock += ARM_MS;
  mock.timers.tick(ARM_MS);
  assert.equal(isArmed(approve()), false);
  assert.equal(redraws, before + 1);
  assert.equal(await press(approve()), 'armed');
  assert.equal(sent.length, 0);
});

test('要寫原因的：第一下出原因框不送；沒寫字第二下也不送；寫了字才送，原因併進 input', async () => {
  const drop = { code: 'B23', job: view.snapshot.jobs[0], reason: true };
  assert.equal(await press(drop), 'armed');
  clock += 60000; // 寫原因不倒數
  assert.equal(isArmed(drop), true);
  assert.equal(await press(drop), 'need_reason');
  setDraft(reasonKey(drop), '  不做了  ');
  assert.equal(reasonKey(drop), 'reason:B23:412');
  assert.equal(await press(drop), 'ok');
  assert.equal(sent.length, 1);
  assert.deepEqual(sent[0].input, { reason: '不做了' });
  assert.equal(draft(reasonKey(drop)), '', '送成功後原因框的字清掉');
});

test('B44 只有放棄那列要按兩下，其他選擇按一下就送', async () => {
  const pick = (variant, reason) => ({ code: 'B44', variant, job: view.snapshot.jobs[0], reason, input: () => ({ to: 'later' }) });
  assert.equal(await press(pick('延後', false)), 'ok');
  assert.equal(sent.length, 1);
  const drop = pick('放棄', true);
  assert.equal(await press(drop), 'armed');
  setDraft(reasonKey(drop), '不要了');
  clock += CONFIRM_GAP_MS;
  assert.equal(await press(drop), 'ok');
  assert.equal(sent.length, 2);
  assert.deepEqual(sent[1].input, { to: 'later', reason: '不要了' });
});

test('B31 放棄要原因但不算兩次確認：原因框出來後第二下送', async () => {
  const drop = { code: 'B31', action: 'place_drop', variant: '放棄', job: view.snapshot.jobs[0], reason: true, input: () => ({ know: 'full', depth: 'gist' }) };
  await press(drop);
  setDraft(reasonKey(drop), '先不做');
  assert.equal(await press(drop), 'ok');
  assert.deepEqual(sent[0].input, { know: 'full', depth: 'gist', reason: '先不做' });
});

test('input 回 null 不送；按下到回應前同一顆再按不送', async () => {
  assert.equal(await press({ code: 'B37', job: view.snapshot.jobs[0], input: () => null }), 'no_input');
  assert.equal(sent.length, 0);
  let release;
  reply = () => new Promise((ok) => (release = ok));
  const me = { code: 'B33', job: view.snapshot.jobs[1] };
  const first = press(me);
  await Promise.resolve();
  assert.equal(isPending(me), true);
  assert.equal(resultFor(421).text, '處理中…');
  assert.equal(await press(me), 'busy');
  release({ format: 4, ok: true, job: { id: 421, version: 3 } });
  assert.equal(await first, 'ok');
  assert.equal(sent.length, 1);
  assert.equal(isPending(me), false);
});

test('六種回應各自的字；失敗字留到同一顆重按成功', async () => {
  const cases = [
    [{ format: 4, ok: true, job: null }, 'ok', '完成'],
    [{ format: 4, ok: false, error: 'stale', current_version: 9 }, 'bad', '操作失敗：畫面已過期，請重新整理後再試'],
    [{ format: 4, ok: false, error: 'refused', reason: 'not_now', raw: 'x' }, 'bad', '操作失敗：此工作目前無法執行這項操作'],
    [{ format: 4, ok: false, error: 'refused', reason: 'failed', raw: '選項 c 不在' }, 'bad', '操作失敗：依步驟表無法執行：選項 c 不在'],
    [{ format: 4, ok: false, error: 'server', raw: 'database is locked' }, 'bad', '操作失敗：後端錯誤：database is locked'],
    ['<html>', 'bad', '操作失敗：後端錯誤：回應格式不符'],
    [{ format: 4 }, 'bad', '操作失敗：後端錯誤：回應格式不符'],
    [new Error('down'), 'bad', '操作失敗：連線中斷，可能未送出'],
  ];
  for (const [r, phase, text] of cases) {
    reply = r;
    await press({ code: 'B33', job: view.snapshot.jobs[1] });
    assert.deepEqual({ phase: resultFor(421).phase, text: resultFor(421).text }, { phase, text }, JSON.stringify(r));
  }
});

test('成功：回來的那件換掉整包裡同編號那件；按的那顆不見了結果字照樣在', async () => {
  const me = approve();
  await press(me);
  const before = redraws;
  clock += CONFIRM_GAP_MS;
  await press(me);
  assert.ok(redraws >= before + 2, '處理中與成功後各重畫一次');
  assert.equal(view.snapshot.jobs[0].version, 8);
  assert.equal(view.snapshot.jobs[0].title, '搜尋結果加上庫存（新）');
  assert.deepEqual(resultFor(412), { code: 'B14', phase: 'ok', text: '完成' });
  assert.equal(reloads, 0);
});

test('規劃中、回顧中：單件成功後重抓整包，頁面層按鈕與它的 check 才跟著新', async () => {
  for (const mode of ['planning', 'review']) {
    view.snapshot.mode = mode;
    const before = reloads;
    reply = { format: 4, ok: true, job: { ...view.snapshot.jobs[1], version: view.snapshot.jobs[1].version + 1 } };
    const want = reply.job.version;
    let seen = null;
    setupAct({ reload: async () => { seen = view.snapshot.jobs[1].version; reloads++; } });
    await press({ code: 'B44', job: view.snapshot.jobs[1], input: { to: 'later' } });
    assert.equal(reloads, before + 1, mode);
    assert.equal(seen, want, `${mode}：重抓之前回來的那件已換進去（重抓失敗時至少那件是新的）`);
  }
  view.snapshot.mode = 'normal';
  const before = reloads;
  await press({ code: 'B33', job: view.snapshot.jobs[1] });
  assert.equal(reloads, before, '平常模式只換那一件');
});

test('回來的那件不在手上那包：加進去', async () => {
  reply = { format: 4, ok: true, job: { id: 999, version: 1 } };
  await press({ code: 'B33', job: view.snapshot.jobs[1] });
  assert.equal(view.snapshot.jobs.at(-1).id, 999);
});

test('重抓整包出錯也重畫，按鈕不停在處理中', async () => {
  reply = { format: 4, ok: true, job: null };
  setupAct({ reload: async () => { throw new Error('抓不到'); } });
  const before = redraws;
  await assert.rejects(() => press({ code: 'B08', job: null, scope: 'B08' }));
  assert.ok(redraws > before + 1);
  assert.equal(isPending({ code: 'B08', job: null, scope: 'B08' }), false);
});

test('要原因的沒成功：原因框照樣開著、字還在', async () => {
  reply = { format: 4, ok: false, error: 'refused', reason: 'not_now', raw: 'x' };
  const drop = { code: 'B23', job: view.snapshot.jobs[0], reason: true };
  await press(drop);
  setDraft(reasonKey(drop), '不做了');
  clock += CONFIRM_GAP_MS;
  assert.equal(await press(drop), 'bad');
  assert.equal(isArmed(drop), true);
  assert.equal(draft(reasonKey(drop)), '不做了');
});

test('頁面層：job 是 null、結果字照 scope 存；成功後重抓整包', async () => {
  reply = { format: 4, ok: true, job: null };
  let ok = 0;
  await press({ code: 'B08', job: null, scope: 'B08', onOk: () => ok++ });
  assert.deepEqual(sent[0], { format: 4, button: 'B08', action: 'seen_all', job: null, version: null, check: null, input: null });
  assert.equal(reloads, 1);
  assert.equal(ok, 1);
  assert.equal(resultFor('B08').text, '完成');
  assert.equal(resultFor('page'), null, '不同 scope 各寫各的');
});

test('沒配對：先重抓整包；還是沒配對就寫配對失效、整包 paired 改 false、叫頁頂打開配對列', async () => {
  let opened = 0;
  setupAct({ openPair: () => opened++, reload: async () => { reloads++; view.snapshot.paired = false; } });
  reply = { format: 4, ok: false, error: 'not_paired' };
  assert.equal(await press({ code: 'B33', job: view.snapshot.jobs[1] }), 'unpaired');
  assert.equal(reloads, 1);
  assert.equal(view.snapshot.paired, false);
  assert.deepEqual(resultFor(421), { code: 'B33', phase: 'bad', text: '操作失敗：此瀏覽器的配對已失效，請於頁面上方輸入配對碼後重試' });
  assert.equal(opened, 1);
  setupAct({ openPair: () => {}, reload: async () => reloads++ });
});

test('沒配對但重抓後已配對（別的分頁剛配好）：不開配對列、不改 paired，只說這次沒送出', async () => {
  let opened = 0;
  setupAct({ openPair: () => opened++ });
  reply = { format: 4, ok: false, error: 'not_paired' };
  assert.equal(await press({ code: 'B33', job: view.snapshot.jobs[1] }), 'unpaired');
  assert.equal(reloads, 1);
  assert.equal(view.snapshot.paired, true);
  assert.equal(opened, 0);
  assert.deepEqual(resultFor(421), { code: 'B33', phase: 'bad', text: '操作失敗：配對已更新，此次未送出，請再按一次' });
  setupAct({ openPair: () => {} });
});

test('動作不是那顆的、或那顆有好幾個動作卻沒說是哪個：丟例外（寫錯的呼叫開發時就爆）', async () => {
  await assert.rejects(() => press({ code: 'B31', job: view.snapshot.jobs[1] }), /好幾個動作/);
  await assert.rejects(() => press({ code: 'B33', action: 'plan_approve', job: view.snapshot.jobs[1] }), /沒有 plan_approve/);
  await assert.rejects(() => press({ code: 'B10', job: view.snapshot.jobs[1] }), /不是會送出的按鈕/);
  assert.equal(sent.length, 0);
});

test('打到一半的字：存的字跨重畫還在，只有送成功才清；失敗不清', async () => {
  setDraft('chat:412', '作者連結加底線');
  reply = { format: 4, ok: false, error: 'server', raw: 'x' };
  await press({ code: 'B37', job: view.snapshot.jobs[0], input: () => ({ text: draft('chat:412') }), draftKeys: ['chat:412'] });
  assert.equal(draft('chat:412'), '作者連結加底線');
  reply = { format: 4, ok: true, job: J412() };
  await press({ code: 'B37', job: view.snapshot.jobs[0], input: () => ({ text: draft('chat:412') }), draftKeys: ['chat:412'] });
  assert.equal(draft('chat:412'), '');
  assert.equal(sent[1].input.text, '作者連結加底線');
});

test('沒成功：onBad 在重畫前做；處理中別顆開了原因框，這顆失敗不搶', async () => {
  reply = { format: 4, ok: false, error: 'refused', reason: 'not_now', raw: 'x' };
  const a = { code: 'B23', job: view.snapshot.jobs[0], reason: true };
  const b = { code: 'B23', job: view.snapshot.jobs[1], reason: true };
  await press(a);
  setDraft(reasonKey(a), '不做了');
  clock += CONFIRM_GAP_MS;
  let release;
  const order = [];
  reply = () => new Promise((ok) => (release = ok));
  setupAct({ redraw: () => order.push('redraw') });
  const pa = press({ ...a, onBad: () => order.push('bad') });
  await press(b); // 處理中開了 b 的原因框
  release({ format: 4, ok: false, error: 'refused', reason: 'not_now', raw: 'x' });
  assert.equal(await pa, 'bad');
  assert.equal(isArmed(b), true);
  assert.equal(isArmed(a), false);
  assert.deepEqual(order.slice(-2), ['bad', 'redraw']);
});

test('Enter 才算送出；輸入法還在選字的不算', () => {
  assert.equal(isEnter({ key: 'Enter', isComposing: false, keyCode: 13 }), true);
  assert.equal(isEnter({ key: 'Enter', isComposing: true, keyCode: 13 }), false);
  assert.equal(isEnter({ key: 'Enter', isComposing: false, keyCode: 229 }), false);
  assert.equal(isEnter({ key: 'a', isComposing: false, keyCode: 65 }), false);
});

test('圖的網址只收 api/、fixtures/ 開頭、不帶 ..', () => {
  for (const ok of ['api/file?job=1&name=a.png&raw=1', 'fixtures/panels/img/a.svg']) assert.equal(okSrc(ok), true, ok);
  for (const bad of ['/api/x', 'https://x/a.png', 'javascript:alert(1)', 'api/../x', 'fixtures\\x', 'img/a.png', null, 3]) assert.equal(okSrc(bad), false, String(bad));
});

test('每顆按鈕的動作至少一個', () => {
  for (const [code, list] of Object.entries(ACTIONS)) assert.ok(list.length > 0, code);
});

test('同一件工作、不同 scope（清單裡同一件的兩題考題）：結果字與處理中各自分開，沒給 scope 照舊記在那件', async () => {
  const quiz = (id) => ({ code: 'B28', action: 'quiz_skip', job: view.snapshot.jobs[0], check: { quiz: id }, scope: `quiz:${id}` });
  let release;
  reply = () => new Promise((ok) => { release = () => ok({ format: 4, ok: true, job: { id: 412, version: 8 } }); });
  const first = press(quiz(31));
  assert.equal(isPending(quiz(31)), true);
  assert.equal(isPending(quiz(30)), false, '另一題不算處理中');
  assert.equal(resultFor('quiz:31').phase, 'pending');
  assert.equal(resultFor('quiz:30'), null);
  assert.equal(resultFor(412), null, '結果字不記在那件工作身上');
  release();
  await first;
  assert.equal(resultFor('quiz:31').phase, 'ok');
  reply = { format: 4, ok: true, job: { id: 412, version: 9 } };
  await press({ code: 'B21', job: view.snapshot.jobs[0] });
  assert.equal(resultFor(412).phase, 'ok', '沒給 scope 的照舊記在 job:412');
  assert.notEqual(reasonKey(quiz(31)), reasonKey(quiz(30)), '原因框的字也照 scope 分開');
});

test('看完回報、答考題：回來的那件換進去之後還重抓整包（回報、考題記在整包外層）；一般單件動作不重抓', async () => {
  await press({ code: 'B27', action: 'report_seen', job: view.snapshot.jobs[0], check: { report: 31 }, scope: 'report:31' });
  assert.equal(reloads, 1);
  assert.equal(view.snapshot.jobs[0].version, 8, '那件照樣先換進去');
  for (const action of ['quiz_answer', 'quiz_reveal', 'quiz_skip']) await press({ code: 'B28', action, job: view.snapshot.jobs[0], check: { quiz: 31 }, scope: `quiz:31:${action}`, input: action === 'quiz_answer' ? { answer: 'a' } : null });
  assert.equal(reloads, 4);
  await press({ code: 'B21', job: view.snapshot.jobs[0] });
  assert.equal(reloads, 4, '重新開始這類單件動作不重抓');
});

test('只留最近按的那顆的「完成」：按下一顆時別顆成功的字清掉，沒成功的留著', async () => {
  await press({ code: 'B33', job: view.snapshot.jobs[1] });
  assert.equal(resultFor(421)?.phase, 'ok');
  reply = { format: 4, ok: false, error: 'stale' };
  await press({ code: 'B08', job: null, scope: 'B08' });
  assert.equal(resultFor('B08')?.phase, 'bad');
  assert.equal(resultFor(421), null, '別顆的「完成」清掉了');
  reply = { format: 4, ok: true, job: { id: 412, version: 8 } };
  await press({ code: 'B33', job: J412() });
  assert.equal(resultFor('B08')?.phase, 'bad', '「沒成功」留著');
  assert.equal(resultFor(412)?.phase, 'ok');
});

test('okText：成功時把話說完，取代「完成」；沒成功照舊', async () => {
  await press({ code: 'B11', action: 'snooze_set', job: J412(), input: { until: 1 }, okText: (r, input) => `完成：已放到 ${input.until}` });
  assert.equal(resultFor(412).text, '完成：已放到 1');
  reply = { format: 4, ok: false, error: 'stale' };
  await press({ code: 'B11', action: 'snooze_set', job: J412(), input: { until: 2 }, okText: () => '不該出現' });
  assert.equal(resultFor(412).text, '操作失敗：畫面已過期，請重新整理後再試');
});

test('畫面過期：重抓一次整包，看得到換成什麼；別種沒成功不重抓', async () => {
  const before = reloads;
  reply = { format: 4, ok: false, error: 'stale' };
  await press({ code: 'B33', job: J412() });
  assert.equal(reloads, before + 1);
  reply = { format: 4, ok: false, error: 'refused', reason: 'not_now' };
  await press({ code: 'B33', job: J412() });
  assert.equal(reloads, before + 1);
});

test('程式先填好的字：不需要了收得掉；他改過、或自己打一模一樣的不收', () => {
  fillDraft('reason:B26:1', '照我說的改');
  dropFilled('reason:B26:1');
  assert.equal(draft('reason:B26:1'), '');
  fillDraft('reason:B26:1', '照我說的改');
  setDraft('reason:B26:1', '照我說的改，還有欄位');
  dropFilled('reason:B26:1');
  assert.equal(draft('reason:B26:1'), '照我說的改，還有欄位');
  setDraft('reason:B26:2', '照我說的改');
  dropFilled('reason:B26:2');
  assert.equal(draft('reason:B26:2'), '照我說的改');
});

test('選完一題馬上再按：同一件的下一題先不收，過了 0.6 秒才收；別件不受影響', async () => {
  const pick = (question, id = 412) => ({ code: 'B12', key: 'a', job: { id, version: 7 }, check: { question }, input: { key: 'a' } });
  assert.equal(await press(pick(88)), 'ok');
  clock += NEXT_QUESTION_MS - 1;
  assert.equal(await press(pick(89)), 'busy');
  assert.equal(await press(pick(90, 421)), 'ok');
  assert.deepEqual(sent.map((b) => b.check.question), [88, 90]);
  resetAct();
  assert.equal(await press(pick(88)), 'ok');
  clock += NEXT_QUESTION_MS;
  assert.equal(await press(pick(89)), 'ok');
});

test('連結只收 GitHub 的 https 網址', () => {
  assert.equal(okLink('https://github.com/a/b/pull/1'), true);
  for (const bad of ['http://github.com/a', 'https://github.com.evil.example/a', 'https://evil.example/https://github.com/', 'javascript:alert(1)', ' https://github.com/a', null, 3]) assert.equal(okLink(bad), false, String(bad));
});

// ---- 〔看過這件〕B78：打開面板自動送 ----

test('看過這件：連得上、配對過、按鈕開著才送；同一件同一版只送一次；不寫結果字', async () => {
  reply = { format: 4, ok: true, job: { ...J412(), seen_at: 5 } };
  const cases = [
    [{ transport: 'down', snapshot: { paired: true, buttons_open: true, jobs: [J412()] } }, false],
    [{ transport: 'up', snapshot: { paired: false, buttons_open: true, jobs: [J412()] } }, false],
    [{ transport: 'up', snapshot: { paired: true, buttons_open: false, jobs: [J412()] } }, false],
    [{ transport: 'up', snapshot: { paired: true, buttons_open: true, jobs: [J412()] } }, true],
  ];
  for (const [v, want] of cases) {
    view = v;
    assert.equal(await markSeen(J412()), want, JSON.stringify(v));
  }
  assert.equal(sent.length, 1);
  assert.deepEqual(sent[0], { format: 4, button: 'B78', action: 'job_seen', job: 412, version: 7, check: null, input: null });
  assert.equal(view.snapshot.jobs[0].seen_at, 5, '回來的那件換進去');
  assert.equal(resultFor(412), null, '不寫結果字');
  assert.equal(await markSeen(J412()), false, '同一版不再送');
  assert.equal(await markSeen({ ...J412(), version: 8 }), true, '換了一版再送');
});

test('看過這件：等回應時手上那件已經換成較新的一版，不拿讀回的舊版蓋掉；送不出去下次再送', async () => {
  view = { transport: 'up', snapshot: { paired: true, buttons_open: true, jobs: [J412()] } };
  reply = () => {
    view.snapshot.jobs[0] = { ...J412(), version: 9 };
    return { format: 4, ok: true, job: { ...J412(), seen_at: 5 } };
  };
  await markSeen(J412());
  assert.equal(view.snapshot.jobs[0].version, 9);
  reply = new Error('連不上');
  assert.equal(await markSeen({ ...J412(), version: 10 }), false);
  reply = { format: 4, ok: true, job: J412() };
  assert.equal(await markSeen({ ...J412(), version: 10 }), true, '上次沒送到，這次照送');
});

test('每日整理看過：條件同上；送成功一次就不再送，黃點還亮著才重抓；沒成功下次再送、當下不重抓不重畫', async () => {
  let redraws = 0;
  setupAct({ redraw: () => redraws++, reload: async () => { reloads++; view.snapshot.digest = { date: '2026-12-09', seen: true }; } });
  const on = { paired: true, buttons_open: true, digest: { date: '2026-12-09', seen: false } };
  for (const v of [{ transport: 'down', snapshot: on }, { transport: 'up', snapshot: { ...on, paired: false } }, { transport: 'up', snapshot: { ...on, buttons_open: false } }]) {
    view = v;
    assert.equal(await markDigestSeen('2026-12-09'), false);
  }
  assert.equal(sent.length, 0);
  view = { transport: 'up', snapshot: { ...on } };
  for (const bad of [new Error('連不上'), { format: 4, ok: false, error: 'server', raw: 'x' }]) {
    reply = bad;
    assert.equal(await markDigestSeen('2026-12-09'), false);
  }
  assert.deepEqual([reloads, redraws], [0, 0], '重畫會再送一次，停不下來');
  reply = { format: 4, ok: true, job: null };
  assert.equal(await markDigestSeen('2026-12-09'), true, '上次沒成功，這次照送');
  assert.deepEqual(sent.at(-1), { format: 4, button: 'B49', action: 'digest_seen', job: null, version: null, check: null, input: { date: '2026-12-09' } });
  assert.deepEqual([reloads, view.snapshot.digest.seen], [1, true]);
  assert.equal(await markDigestSeen('2026-12-09'), false, '同一天不再送');
  assert.equal(await markDigestSeen('2026-12-08'), true, '切到別天那頁，記的是那天');
  assert.equal(sent.at(-1).input.date, '2026-12-08');
  assert.equal(reloads, 1, '不是最新那天，左欄不會變');
});

// 選題目、復原都不加版本號：兩筆在路上重疊時，晚到的回應可能是舊樣子，版本號無法判定。
const later = () => {
  let go;
  const p = new Promise((ok) => (go = ok));
  return { p, go };
};
const HELD = [{ id: 2, action: 'question_answer', question: 1 }];

test('復原還沒回、又選了一次：復原的回應晚到，不拿它的舊樣子蓋掉剛選的，改重抓整包', async () => {
  const undo = later();
  const choose = later();
  reply = (body) => (body.button === 'B74' ? undo.p : choose.p);
  const job = view.snapshot.jobs[0];
  const a = press({ code: 'B74', job, input: { held: 1 } });
  const b = press({ code: 'B12', job, key: 'csv', input: { key: 'csv' } });
  setupAct({ reload: async () => { reloads++; view.snapshot.jobs[0] = { ...J412(), held: HELD }; } });
  choose.go({ format: 4, ok: true, job: { ...J412(), held: HELD } });
  assert.equal(await b, 'ok');
  undo.go({ format: 4, ok: true, job: { ...J412(), held: [] } });
  assert.equal(await a, 'ok');
  assert.deepEqual(view.snapshot.jobs[0].held, HELD);
  assert.ok(reloads >= 1);
});

test('打開面板送的「看過這件」晚回來：期間選了一題，不退回上一題', async () => {
  view = { transport: 'up', snapshot: { paired: true, buttons_open: true, jobs: [J412()] } };
  const seen = later();
  reply = (body) => (body.button === 'B78' ? seen.p : { format: 4, ok: true, job: { ...J412(), held: HELD } });
  setupAct({ reload: async () => { reloads++; view.snapshot.jobs[0] = { ...J412(), held: HELD }; } });
  const s = markSeen(J412());
  assert.equal(await press({ code: 'B12', job: J412(), key: 'csv', input: { key: 'csv' } }), 'ok');
  seen.go({ format: 4, ok: true, job: { ...J412(), held: [], seen_at: 5 } });
  assert.equal(await s, true);
  assert.deepEqual(view.snapshot.jobs[0].held, HELD);
});

test('別件的按鈕還沒回：這件照舊直接換成回來的樣子，不多抓一次', async () => {
  const slow = later();
  reply = (body) => (body.job === 421 ? slow.p : { format: 4, ok: true, job: { ...J412(), held: HELD } });
  const other = press({ code: 'B34', job: view.snapshot.jobs[1] });
  assert.equal(await press({ code: 'B12', job: view.snapshot.jobs[0], key: 'csv', input: { key: 'csv' } }), 'ok');
  assert.deepEqual(view.snapshot.jobs[0].held, HELD);
  assert.equal(reloads, 0);
  slow.go({ format: 4, ok: true, job: { id: 421, version: 2 } });
  await other;
});

test('選完要重抓才換題：0.6 秒從抓完起算，連按的第二下不會答到下一題', async () => {
  const undo = later();
  reply = (body) => (body.button === 'B74' ? undo.p : { format: 4, ok: true, job: { ...J412(), held: HELD } });
  setupAct({ reload: async () => { clock += NEXT_QUESTION_MS * 2; } });
  const job = view.snapshot.jobs[0];
  const pick = (key) => press({ code: 'B12', job, key, input: { key } });
  const a = press({ code: 'B74', job, input: { held: 1 } });
  assert.equal(await pick('csv'), 'ok');
  clock += 50;
  assert.equal(await pick('open'), 'busy', '剛換題，這一下是連按的第二下');
  clock += NEXT_QUESTION_MS;
  assert.equal(await pick('open'), 'ok');
  undo.go({ format: 4, ok: true, job: J412() });
  await a;
});

test('別件重抓得慢：這件剛選完的 0.6 秒還在，連按的第二下不送', async () => {
  const undo = later();
  const slow = later();
  reply = (body) => (body.button === 'B74' ? undo.p : { format: 4, ok: true, job: { ...view.snapshot.jobs.find((j) => j.id === body.job) } });
  setupAct({ reload: () => slow.p });
  const [one, two] = view.snapshot.jobs;
  const pick = (job, key) => press({ code: 'B12', job, key, input: { key } });
  const a = press({ code: 'B74', job: one, input: { held: 1 } });
  const first = pick(one, 'csv'); // 跟〔復原〕重疊，停在重抓
  await new Promise((ok) => setImmediate(ok));
  clock += 300;
  assert.equal(await pick(two, 'csv'), 'ok');
  clock += 100;
  slow.go();
  assert.equal(await first, 'ok');
  clock += 50;
  assert.equal(await pick(two, 'open'), 'busy');
  undo.go({ format: 4, ok: true, job: J412() });
  await a;
});

test('規劃中選題也是重抓完才換題：0.6 秒從抓完起算', async () => {
  view.snapshot.mode = 'planning';
  reply = { format: 4, ok: true, job: { ...J412(), held: HELD } };
  setupAct({ reload: async () => { clock += NEXT_QUESTION_MS * 2; } });
  const pick = (key) => press({ code: 'B12', job: view.snapshot.jobs[0], key, input: { key } });
  assert.equal(await pick('csv'), 'ok');
  clock += 50;
  assert.equal(await pick('open'), 'busy');
});

test('放棄、拿回剩事之後要重抓整包：「收尾」在整包外層，只換那件會停在舊的', async () => {
  const drop = { code: 'B23', job: view.snapshot.jobs[0], reason: true };
  await press(drop);
  setDraft(reasonKey(drop), '不做了');
  clock += CONFIRM_GAP_MS;
  assert.equal(await press(drop), 'ok');
  assert.equal(reloads, 1);
  const back = { code: 'B81', job: null, check: { leftover: 17 }, scope: 'back:17', okText: (r) => `回來了 ${r.job.id}` };
  assert.equal(await press(back), 'ok', '按一下就送，不用再確認');
  assert.equal(reloads, 2);
  assert.deepEqual(sent[1], { format: 4, button: 'B81', action: 'leftover_take_back', job: null, version: null, check: { leftover: 17 }, input: null });
  assert.equal(resultFor('back:17').text, '回來了 412');
});

// ---- 只同意看到的那一版 ----

// 手上那包裡 412 換成別版；畫面重畫前都會叫 dropStale，跟 main.js 的 redraw 一樣。
const turnTo = (version, id = 412) => {
  view.snapshot.jobs = view.snapshot.jobs.map((j) => (j.id === id ? { ...j, version } : j));
  dropStale();
};
const redrawing = () => setupAct({ redraw: () => dropStale() });
const said = () => resultFor(412)?.text;
const one = (code, extra = {}) => ({ code, job: view.snapshot.jobs[0], check: null, ...extra });
const NOT_YET = CONFIRM_GAP_MS - 1;

test('兩下之間換了一版：第一下當下作廢、寫一句，不用再按就看得到；再按也不會送', async () => {
  redrawing();
  dropStale();
  assert.equal(await press(approve()), 'armed');
  clock += 1000;
  turnTo(8);
  assert.equal(said(), CHANGED_TEXT);
  assert.equal(isArmed(approve()), false, '紅色那顆變回原字');
  assert.equal(await press(approve()), 'changed', '手已經要按第二下');
  assert.equal(sent.length, 0);
});

test('改成低等到第 10 秒才換版：一樣作廢、寫一句，不會無聲消失', async () => {
  redrawing();
  dropStale();
  const low = risk('降為低風險', false);
  assert.equal(await press(low), 'armed');
  clock += 10000;
  turnTo(8);
  assert.equal(said(), CHANGED_TEXT);
  assert.equal(isArmed(low), false);
  assert.equal(sent.length, 0);
});

test('〔移除標記〕等第二下時指揮線被勾上：版本號沒變、比對值變了，一樣作廢、寫一句', async () => {
  redrawing();
  const [job] = view.snapshot.jobs;
  const live = (off) => (view.snapshot.jobs = [{ ...job, buttons: { B76: { can: true, check: { risk: 'high', off } } } }]);
  live('stay');
  dropStale();
  const off = { ...risk('移除標記', false), job: view.snapshot.jobs[0], check: { risk: 'high', off: 'stay' } };
  assert.equal(await press(off), 'armed');
  clock += 1000;
  live('stay');
  dropStale();
  assert.equal(isArmed(off), true, '重抓、什麼都沒變的照等');
  live('go');
  dropStale();
  assert.equal(said(), CHANGED_TEXT);
  assert.equal(isArmed(off), false);
  assert.equal(sent.length, 0);
});

test('第一下早就過了 3 秒才換版：不寫沒送出', async () => {
  dropStale();
  await press(approve());
  clock += ARM_MS;
  turnTo(8);
  assert.equal(said(), undefined);
});

test('換版後看過再按兩下：送一次、帶新的版本號；按第一下時那句就收掉', async () => {
  redrawing();
  dropStale();
  await press(approve());
  clock += 1000;
  turnTo(8);
  clock += NOT_YET;
  assert.equal(await press(approve()), 'changed', '換上來 0.6 秒內不算第一下');
  clock += 1;
  assert.equal(await press(approve()), 'armed');
  assert.equal(said(), '', '不跟〔確定核准？〕並排');
  clock += CONFIRM_GAP_MS;
  assert.equal(await press(approve()), 'ok');
  assert.deepEqual(sent.map((b) => [b.action, b.version]), [['plan_approve', 8]]);
});

test('第一下之後只有 check 換了、版本號沒動：也不送', async () => {
  assert.equal(await press(approve()), 'armed');
  clock += 1000;
  const other = approve({ check: { plan: 'p2', review: 'r' } });
  assert.equal(isArmed(other), false);
  assert.equal(await press(other), 'changed');
  assert.equal(said(), CHANGED_TEXT);
  assert.equal(sent.length, 0);
});

test('按下時手上那包已經有更新的一版（按住時換的、還沒重畫）：第一下、第二下都不送', async () => {
  const old = approve();
  view.snapshot.jobs[0] = { ...J412(), version: 8 };
  assert.equal(await press(old), 'changed', '第一下');
  assert.equal(said(), CHANGED_TEXT);
  view.snapshot.jobs[0] = J412();
  assert.equal(await press(old), 'armed');
  clock += 1000;
  view.snapshot.jobs[0] = { ...J412(), version: 8 };
  assert.equal(await press(old), 'changed', '第二下');
  assert.equal(isArmed(old), false);
  assert.equal(sent.length, 0);
});

test('新的一版換上來 0.6 秒內按的不算，滿了才算：面板畫上來、整包裡換版都從那刻算', async () => {
  dropStale();
  clock += 5000;
  const cases = [['B57', 'ok'], ['B17', 'ok'], ['B85', 'ok'], ['B14', 'armed']];
  for (const [code, after] of cases) {
    const at = clock;
    clock = at + NOT_YET;
    assert.equal(await press(one(code, { swapped: at })), 'changed', `${code} 面板剛畫上來`);
    assert.equal(said(), CHANGED_TEXT, code);
    clock = at + CONFIRM_GAP_MS;
    assert.equal(await press(one(code, { swapped: at })), after, `${code} 滿 0.6 秒`);
    clock += 5000;
  }
  sent.length = 0;
  for (const [code, after] of cases) {
    turnTo(view.snapshot.jobs[0].version + 1);
    const at = clock;
    clock = at + NOT_YET;
    assert.equal(await press(one(code)), 'changed', `${code} 整包裡剛換版`);
    assert.equal(said(), CHANGED_TEXT, code);
    assert.equal(sent.length, cases.findIndex(([c]) => c === code), code);
    clock = at + CONFIRM_GAP_MS;
    assert.equal(await press(one(code)), after, `${code} 整包換版滿 0.6 秒`);
    dropStale();
    clock += 5000;
  }
});

test('頁面剛打開、第一次看到的那一版不算換：馬上按就收', async () => {
  dropStale();
  assert.equal(await press(one('B57')), 'ok');
  assert.equal(sent.length, 1);
});

test('別件換版不影響這件：剛換版的 0.6 秒、在等的第二下都照自己那件', async () => {
  redrawing();
  dropStale();
  assert.equal(await press(approve()), 'armed');
  turnTo(3, 421);
  assert.equal(said(), undefined);
  assert.equal(isArmed(approve()), true);
  clock += CONFIRM_GAP_MS;
  turnTo(4, 421);
  assert.equal(await press(approve()), 'ok');
  assert.equal(sent.length, 1);
});

test('手上那包裡找不到那件：照舊送，由後端判', async () => {
  const gone = one('B57');
  view.snapshot.jobs = [];
  dropStale();
  assert.equal(await press(gone), 'ok');
  assert.equal(sent[0].version, 7);
});

test('要寫原因的不是同意：寫到一半換了一版照樣送得出去，原因還在', async () => {
  redrawing();
  dropStale();
  for (const me of [() => one('B26', { reason: true }), () => one('B23', { reason: true })]) {
    sent.length = 0;
    assert.equal(await press(me()), 'armed');
    setDraft(reasonKey(me()), '標題不對');
    turnTo(view.snapshot.jobs[0].version + 1);
    assert.equal(isArmed(me()), true, '打字的框不收');
    clock += CONFIRM_GAP_MS;
    const now = view.snapshot.jobs[0].version;
    assert.equal(await press(me()), 'ok');
    assert.equal(sent[0].input.reason, '標題不對');
    assert.equal(sent[0].version, now, '帶的是按下那刻最新的一版');
  }
});

test('〔退回重寫〕的原因寫在另一格：兩下之間換了一版照樣送', async () => {
  redrawing();
  dropStale();
  const back = () => one('B70', { input: { reason: '太長' } });
  assert.equal(await press(back()), 'armed');
  clock += CONFIRM_GAP_MS;
  turnTo(8);
  assert.equal(said(), undefined);
  assert.equal(await press(back()), 'ok');
  assert.deepEqual(sent.map((b) => [b.action, b.version, b.input]), [['plan_return', 8, { reason: '太長' }]]);
});

test('〔核准〕按了第一下、改按同一件的別顆：成功寫「完成」，不會寫成沒送出', async () => {
  redrawing();
  dropStale();
  assert.equal(await press(approve()), 'armed');
  clock += 1000;
  assert.equal(await press(one('B15', { input: { on: true } })), 'ok');
  assert.equal(view.snapshot.jobs[0].version, 8);
  assert.equal(said(), '完成');
});

// ---- 按第一下時，旁邊上一次的字 ----

test('按第一下：同一件的「完成」看不見但位置留著，不用寫原因與要寫原因的都一樣；別件的不動', async () => {
  for (const me of [() => approve(), () => one('B23', { reason: true })]) {
    resetAct();
    assert.equal(await press(one('B15', { input: { on: true } })), 'ok');
    assert.equal(said(), '完成');
    clock += CONFIRM_GAP_MS;
    assert.equal(await press({ ...me(), job: { id: 421, version: 2 } }), 'armed');
    assert.equal(said(), '完成', '按的是別件的第一下');
    assert.equal(await press(me()), 'armed');
    assert.deepEqual(resultFor(412), { code: 'B15', phase: 'gone', text: '', was: '完成', look: 'ok' });
  }
});

test('按第一下：「沒成功」留著，那是還沒看過的壞消息', async () => {
  reply = { format: 4, ok: false, error: 'server', raw: '寫不進資料檔' };
  assert.equal(await press(one('B15', { input: { on: true } })), 'bad');
  const text = said();
  assert.match(text, /寫不進資料檔/);
  for (const me of [approve(), one('B23', { reason: true })]) {
    assert.equal(await press(me), 'armed');
    assert.equal(said(), text);
  }
});

test('提醒：存得住，按第一下時收掉、位置留著；取代同一件的「完成」，不蓋「沒成功」與「處理中」', async () => {
  reply = { format: 4, ok: true, job: J412() };
  await press(one('B15', { input: { on: true } }));
  hint(view.snapshot.jobs[0], '請輸入內容', 'back:412');
  assert.equal(resultFor(412), null, '「完成」');
  assert.deepEqual(hintFor(view.snapshot.jobs[0]), { phase: 'hint', text: '請輸入內容', box: 'back:412', had: '', version: 7 });
  assert.equal(await press(approve()), 'armed');
  assert.deepEqual(hintFor(view.snapshot.jobs[0]), { phase: 'gone', text: '', box: 'back:412', had: '', version: 7, was: '請輸入內容', look: 'hint' });
  reply = new Error('斷線');
  const going = press(one('B15', { input: { on: true } }));
  hint(view.snapshot.jobs[0], '請輸入內容', 'back:412');
  assert.equal(resultFor(412).phase, 'pending');
  await going;
  hint(view.snapshot.jobs[0], '請輸入內容', 'back:412');
  assert.equal(resultFor(412).phase, 'bad');
});

test('原因框開著時空白按確定：只寫要寫原因那句，別顆留下的提醒收掉', async () => {
  const drop = () => one('B23', { reason: true });
  await press(drop());
  hint(view.snapshot.jobs[0], '請輸入內容', 'back:412');
  clock += CONFIRM_GAP_MS;
  assert.equal(await press(drop()), 'need_reason');
  assert.equal(said(), '請輸入原因');
  assert.equal(hintFor(view.snapshot.jobs[0]).phase, 'gone');
});

test('原因空白按過確定，再空白按別顆：只寫後面那句', async () => {
  const drop = () => one('B23', { reason: true });
  await press(drop());
  clock += CONFIRM_GAP_MS;
  assert.equal(await press(drop()), 'need_reason');
  hint(view.snapshot.jobs[0], '請輸入內容');
  assert.equal(resultFor(412), null);
});

test('提醒：要寫的那格有字就收掉、位置留著，寫別格不算；那件換了一版就整句不要', () => {
  const now = () => hintFor(view.snapshot.jobs[0]);
  hint(view.snapshot.jobs[0], '請輸入內容', 'back:412');
  setDraft('chat:412', '別格');
  setDraft('back:412', '  ');
  assert.equal(now().phase, 'hint');
  setDraft('back:412', '補');
  assert.equal(now().phase, 'gone');
  setDraft('back:412', '');
  assert.equal(now().phase, 'hint');
  setDraft('fact:412', 'abc');
  hint(view.snapshot.jobs[0], '請輸入整數，例如 3', 'fact:412');
  assert.equal(now().phase, 'hint', '填錯的還在');
  setDraft('fact:412', '3');
  assert.equal(now().phase, 'gone', '改過了');
  view.snapshot.jobs[0].version = 8;
  assert.equal(now(), null);
});

test('真的送出後：提醒與別件收掉後留的位置都清掉，別件的「沒成功」不清', async () => {
  const other = () => press({ code: 'B33', job: { id: 421, version: 2 } });
  hint(view.snapshot.jobs[0], '請輸入內容', 'back:412');
  await other();
  assert.equal(hintFor(view.snapshot.jobs[0]), null, '提醒');
  await press(one('B15', { input: { on: true } }));
  await press(approve());
  assert.equal(resultFor(412).phase, 'gone');
  await other();
  assert.equal(resultFor(412), null, '留的位置');
  reply = new Error('斷線');
  await press(one('B15', { input: { on: true } }));
  await other();
  assert.equal(resultFor(412)?.phase, 'bad', '沒成功');
});
