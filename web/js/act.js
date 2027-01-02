// 會改東西的按鈕怎麼送出（不碰畫面，node 測得起來）：組送出內容、兩次確認、處理中停用、結果字、打到一半的字。
// 送出、重畫、重抓整包、時鐘都由 main.js 開頭呼叫 setupAct() 交進來；這支不 import main.js 與 source.js。
// 照格式說明「每顆按鈕的動作」與「送出與回應」：一顆按鈕按一下送一個動作，回應五種加斷線，各有自己的字。
import { DOWN_TEXT, resultText } from './text.js';

// 收到「沒配對」、重抓後卻是已配對（別的分頁剛配好，送出時帶的是舊鑰匙）：那顆旁邊寫這句。格式說明「沒配對」那列最後一個「」的第二份（format-sync 比）。
export const REPAIRED_TEXT = '沒成功：這次沒送出，配對剛換過，再按一次';

// 按鈕編號 → 它的動作名。格式說明「每顆按鈕的動作」表的第二份（format-sync 測試逐項比）。
export const ACTIONS = {
  B01: ['note_add'],
  B06: ['standup_edit', 'standup_drop_line'],
  B08: ['seen_all'],
  B11: ['snooze_set', 'snooze_clear'],
  B12: ['question_answer'],
  B13: ['question_rediscuss'],
  B14: ['plan_approve'],
  B15: ['plan_pass'],
  B16: ['children_plan_pass'],
  B17: ['mockup_accept'],
  B18: ['mockup_comment'],
  B19: ['take_accept'],
  B20: ['take_comment'],
  B21: ['job_retry'],
  B22: ['place_pause'],
  B23: ['place_drop'],
  B24: ['pr_merge'],
  B25: ['pr_merge_agree'],
  B26: ['pr_return'],
  B27: ['report_seen', 'suggestion_seen', 'notice_seen'],
  B28: ['quiz_answer', 'quiz_reveal', 'quiz_skip'],
  B29: ['by_hand_done'],
  B31: ['place_this_week', 'place_later', 'job_merge_into', 'place_drop'],
  B33: ['job_start'],
  B34: ['job_restart'],
  B35: ['goal_assign'],
  B37: ['chat_send'],
  B38: ['place_this_week'],
  B39: ['place_this_week'],
  B40: ['week_plan_save'],
  B41: ['week_start_all'],
  B42: ['week_plan_done'],
  B43: ['goal_add', 'goal_remove', 'goal_edit'],
  B44: ['review_pick'],
  B45: ['week_review_close'],
  B46: ['week_summary_edit'],
  B47: ['rule_enforce', 'rule_observe_more', 'rule_retire', 'rule_ack', 'rule_keep', 'rule_reenforce', 'rule_fix_line'],
  B48: ['note_to_job', 'note_merge_into', 'note_later', 'note_delete', 'note_restore'],
  B49: ['digest_react', 'digest_seen'],
  B51: ['main_merge_agree'],
  B52: ['auto_main_merge'],
  B53: ['said_confirm'],
  B54: ['suggestion_to_job', 'digest_to_job'],
  B55: ['children_merge_pass'],
  B56: ['model_set'],
  B57: ['direction_ok'],
  B58: ['direction_change'],
  B59: ['fact_give'],
  B60: ['children_go_on'],
  B61: ['upgrade_keep_old'],
  B62: ['upgrade_apply'],
  B63: ['job_start'],
  B66: ['job_merge_undo'],
  B67: ['upgrade_pick'],
  B68: ['week_plan_open'],
  B69: ['week_review_open'],
  B70: ['plan_return'],
  B71: ['criteria_edit'],
  B72: ['start_anyway'],
  B73: ['gate_pass', 'ci_pass'],
  B74: ['press_undo'],
  B76: ['risk_raise'],
  B77: ['job_send_back', 'ci_return'],
  B78: ['job_seen'],
  B81: ['leftover_take_back'],
  B82: ['skip_after_merge'],
  B83: ['job_through'],
  B85: ['lead_finish'],
  B87: ['wait_set'],
  B88: ['wait_clear'],
  B89: ['type_set'],
  B90: ['job_reopen'],
  B91: ['lane_wrap'],
  B92: ['job_new'],
  B93: ['start_when_met_set'],
  B94: ['pace_ignore_set'],
  B103: ['own_merge_set'],
  B95: ['conclusion_accept'],
  B96: ['conclusion_comment'],
  B97: ['priority_set'],
  B98: ['leftover_done'],
  B99: ['leftover_drop'],
  B100: ['result_seen'],
  B101: ['prevent_check', 'prevent_rule', 'prevent_no', 'prevent_back'],
  B102: ['prevent_again', 'prevent_waive'],
};

// 要按兩下的：表裡「兩次」是「是」的列。同一顆另有「否」的列時寫「編號 選項字」（B44 只有放棄那列、B25 只有勾上、B83 只有〔做到好〕、B76 只有取消勾要兩下：紅色那顆寫〔改成低〕或〔拿掉〕）。
export const TWICE = new Set(['B14', 'B19', 'B23', 'B24', 'B25 勾上', 'B26', 'B51', 'B70', 'B72', 'B73', 'B82', 'B44 放棄', 'B83 做到好', 'B76 改成低', 'B76 拿掉', 'B95']);
// 第一下之後等第二下多久；過了變回原字。照舊 now 看板。
export const ARM_MS = 3000;
// 取消勾〔計畫寫好先停下給我看〕等久一點：要看完會怎樣才決定，3 秒讀不完。
export const LOWER_MS = 30000;
const armMs = (me) => (me.code === 'B76' && me.variant ? LOWER_MS : ARM_MS);
// 離上一次按不到這麼久的不算第二下：手滑連點兩下，第二下不會剛好按到紅色那顆。
// 數字跟下面的 NEXT_QUESTION_MS 同一個由來；使用者反映常要按三次才送得出去時才改短。
export const CONFIRM_GAP_MS = 600;
// 選完一題，同一個位置馬上換成下一題的選項：成功之後這麼久內不收同一件的 B12，連按兩下的第二下才不會答到下一題。
// 數字的由來與什麼時候改，見格式說明「held」。
export const NEXT_QUESTION_MS = 600;
const answered = new Map(); // 工作編號 → 上一次選成功是什麼時候；一件一筆，別件重抓完不會蓋掉這件的

const isTwice = (code, variant) => TWICE.has(code) || (variant != null && TWICE.has(`${code} ${variant}`));

let deps = {
  send: async () => {
    throw new Error('還沒 setupAct');
  },
  redraw: () => {},
  reload: async () => {},
  now: () => 0,
  getView: () => null,
  // 打開頁頂的配對列（收到「沒配對」時）。
  openPair: () => {},
  later: (fn, ms) => setTimeout(fn, ms),
};

export function setupAct(d) {
  deps = { ...deps, ...d };
}

// 一顆按鈕的身分：同一件同一顆、不同選項（B12 的選項、B29 清單的一件）用 key 分開。
// 給了 scope 先用 scope：左欄清單裡同一件工作的兩題考題、兩則回報，結果字與處理中各自分開。
const scopeOf = (me) => me.scope ?? (me.job ? `job:${me.job.id}` : 'page');
export const idOf = (me) => [me.code, me.variant ?? '', scopeOf(me), me.key ?? ''].join('|');
// 原因框打的字存在哪：例 reason:B23:430、reason:B31:放棄:441。
export const reasonKey = (me) => `reason:${me.code}${me.variant ? `:${me.variant}` : ''}:${me.scope ?? (me.job ? me.job.id : 'page')}`;

// 成功後回來的那件換進去還不夠、要重抓整包的動作：看過的回報、答過的考題記在整包外層的 reports、quizzes，
// 只換那件工作的話左欄件數與清單停在舊的。放棄、拿回剩事、剩事按〔做好了〕〔不用做〕會動到 wrap_up，不重抓的話「收尾」會閃一下「你放棄了…」；跳過合併後的步驟、收掉結論，「收尾」與「剛做完」要多一件。重新開啟可能另開一件，也可能動到「收尾」。記下的事記一句、劃掉、拿回來動的是整包外層的 notes、notes_dropped。
const OUTER = new Set(['report_seen', 'notice_seen', 'quiz_answer', 'quiz_reveal', 'quiz_skip', 'place_drop', 'leftover_take_back', 'leftover_done', 'leftover_drop', 'result_seen', 'skip_after_merge', 'job_reopen', 'conclusion_accept', 'note_add', 'note_delete', 'note_restore']);

const pending = new Set();
// 同意的那幾顆：只能同意畫面上看到的那一版。要按兩下的，加上按一下就送的〔示意圖可以〕〔方向對〕〔結束這件〕。
// 要寫原因的不算（打字要一陣子，中間換一版就收掉會害人白打）；B70 的原因寫在另一格，不帶 reason，所以點名。
export const CHANGED_TEXT = '沒送出：內容剛更新，請再看一次';
const ONE_TAP = new Set(['B17', 'B57', 'B85']);
const agrees = (me) => ONE_TAP.has(me.code) || (isTwice(me.code, me.variant) && !me.reason && me.code !== 'B70');
const seenOf = (me) => (agrees(me) ? JSON.stringify([me.job?.version ?? null, me.check ?? null]) : null);
const liveJob = (id) => deps.getView()?.snapshot?.jobs?.find((j) => j?.id === id);
const liveVersion = (id) => liveJob(id)?.version;
// 這顆現在的比對值：指揮線一勾，底下那件的 B76 會變，版本號卻沒變。
const liveCheck = (id, code) => JSON.stringify(liveJob(id)?.buttons?.[code]?.check ?? null);
const turned = new Map(); // 工作編號 → {version, at}：手上那包裡這件什麼時候換成現在這版（第一次看到不算換）
// 按下的這顆是不是他看著的那一版：手上已經有更新的、第一下按的是別版，或新的一版換上來還不到 0.6 秒（手已經要按下去了，來不及看）。
function changed(me) {
  const now = me.job ? liveVersion(me.job.id) : undefined;
  if (now !== undefined && now !== me.job.version) return true;
  if (armed?.id === idOf(me) && armed.seen !== seenOf(me)) return true;
  const at = Math.max(turned.get(me.job?.id)?.at ?? -Infinity, me.swapped ?? -Infinity);
  return deps.now() - at < CONFIRM_GAP_MS;
}
// 重畫前叫一次（第一次畫之前也要，才認得出之後的換版）：記下哪幾件換了版；在等第二下、那件卻換了一版（或那顆的比對值變了），第一下作廢並寫一句，不讓按鈕自己默默變回原字。
export function dropStale() {
  for (const j of deps.getView()?.snapshot?.jobs ?? []) {
    const was = turned.get(j?.id);
    if (j && was?.version !== j.version) turned.set(j.id, { version: j.version, at: was ? deps.now() : -Infinity });
  }
  if (!armed?.seen || armed.job === null || (liveVersion(armed.job.id) === armed.job.version && liveCheck(armed.job.id, armed.code) === armed.live)) return;
  // 時間早就過了、只是還沒清掉的：不是在等第二下，不寫字。
  if (deps.now() - armed.at < armed.ms) results.set(armed.scope, { code: armed.code, phase: 'bad', text: CHANGED_TEXT });
  armed = null;
}
// 送出去還沒回的，照工作分。兩筆在路上重疊時，先讀好、後到的那份「這件的新樣子」可能是舊的，
// 版本號又一樣（選題目、復原都不加版本號）分不出來：重疊過的都不拿回來的換，改重抓整包。
const flights = new Map(); // 工作編號 → Set of {mixed}
function takeOff(id) {
  const mine = { mixed: false };
  if (id == null) return mine;
  if (!flights.has(id)) flights.set(id, new Set());
  const all = flights.get(id);
  all.add(mine);
  if (all.size > 1) for (const f of all) f.mixed = true;
  return mine;
}
function land(id, mine) {
  const all = flights.get(id);
  all?.delete(mine);
  if (all?.size === 0) flights.delete(id);
}
const results = new Map();
const drafts = new Map();
const filled = new Set(); // 哪幾格的字是程式先填的、他還沒改過
let armed = null; // {id, at, last, timed, ms, seen, code, scope, job, live}；at 是第一下（等多久 ms 從它算），last 是上一次按（隔多久從它算），seen 是同意類第一下看著的那一版，live 是那時這顆的比對值

export function isPending(me) {
  return pending.has(idOf(me));
}

// 第一下按過、在等第二下（要原因的一直等到送出或取消；不用原因的 3 秒內，改成低 30 秒內）。
export function isArmed(me) {
  if (!armed || armed.id !== idOf(me)) return false;
  return !armed.timed || (deps.now() - armed.at < armed.ms && armed.seen === seenOf(me));
}

// 第二下那顆的字：要按兩下的寫紅色〔確定…？〕，只要原因的照原字。
export function confirmLabel(me, label) {
  return isTwice(me.code, me.variant) && typeof label === 'string' ? `確定${label}？` : label;
}
export const needsConfirm = (me) => isTwice(me.code, me.variant);

// 收起原因框、取消等第二下。
export function disarm(me) {
  if (armed && (!me || armed.id === idOf(me))) {
    armed = null;
    forgetNeed();
    deps.redraw();
  }
}
// 「先寫一句原因再送」跟著原因框走：框收起來、或重新按第一下就忘掉。留著的話會改寫在按鈕下面，整排往上跳。
function forgetNeed() {
  for (const [key, r] of results) if (r?.text === NEED_REASON) {
    if (r.was) results.set(key, { ...r, phase: 'gone', text: '', look: 'bad' });
    else results.delete(key);
  }
}
// 跳出確認後再點一次同一個勾選框是收起；離第一下太近的不收：手滑連點兩下，框才不會開了又關、看起來像沒反應。
export function foldArmed(me) {
  if (deps.now() - (armed?.last ?? -Infinity) >= CONFIRM_GAP_MS) disarm(me);
}

// 那件工作（數字）或頁面層的 scope（字串）最後一次按的結果：{code, phase: 'pending'|'ok'|'bad', text} 或 null。
// 按第一下收掉的是 {phase: 'gone', text: '', was, look}：原本的字與樣子，給畫面留位置用。
export function resultFor(jobOrScope) {
  const key = typeof jobOrScope === 'number' ? `job:${jobOrScope}` : jobOrScope ?? 'page';
  return results.get(key) ?? null;
}

// 打到一半的字：鍵是那格的用途加工作編號（chat:418、reason:B23:430），畫格子時照鍵填回。
export const draft = (key) => drafts.get(key) ?? '';
export function setDraft(key, value) {
  filled.delete(key);
  if (value === '' || value === null || value === undefined) drafts.delete(key);
  else drafts.set(key, String(value));
}
// 程式先填好的字。不需要了就用 dropFilled 收掉；他改過或自己打的（就算一字不差）不收。
export function fillDraft(key, value) {
  setDraft(key, value);
  filled.add(key);
}
export function dropFilled(key) {
  if (filled.has(key)) setDraft(key, '');
}

// 沒送出、只提醒一句的字（「先寫一句再送」），只在面板底部看得到。跟結果分開記：旁邊還沒看過的「沒成功」、別顆的「處理中…」不能被它蓋掉。
// 記下來才寫：只寫在畫面上的話，一重畫整行不見，按鈕就往下掉。box 是在叫人寫哪一格（打字格的鍵）：那格的字改過了，下次重畫就看不見。
export const NEED_REASON = '先寫一句原因再送';
const hints = new Map();
export function hint(job, text, box = null) {
  const key = `job:${job.id}`;
  const r = results.get(key);
  if (['ok', 'gone'].includes(r?.phase) || r?.text === NEED_REASON) results.delete(key);
  hints.set(key, { phase: 'hint', text, box, had: box && draft(box).trim(), version: job.version });
  deps.redraw();
}
// 這件現在要寫的提醒；換了一版就不算，那張卡可能已經沒有那一格。
export function hintFor(job) {
  const r = hints.get(`job:${job.id}`);
  if (!r || r.version !== job.version) return null;
  return r.box && draft(r.box).trim() !== r.had ? vanish(r) : r;
}
// 重新打開那件的面板：上次的提醒不留。
export const dropHint = (job) => hints.delete(`job:${job.id}`);

// 只是看不見，位置留著（was）：整行拿掉的話按鈕會往下掉，原地再按一下就按到別顆。
const vanish = (r) => (r.phase === 'gone' ? r : { ...r, phase: 'gone', text: '', was: r.text, look: r.phase });
// 按第一下時收掉同一件上一次的「完成」「內容剛更新」與提醒：跟〔確定…？〕並排會以為這一顆已經送出。
function clearSaid(key) {
  forgetNeed();
  const r = results.get(key);
  if (r?.phase === 'ok' || r?.text === CHANGED_TEXT) results.set(key, vanish(r));
  if (hints.has(key)) hints.set(key, vanish(hints.get(key)));
}

function actionOf(code, action) {
  const list = ACTIONS[code];
  if (!list) throw new Error(`${code} 不是會送出的按鈕`);
  if (action === undefined || action === null) {
    if (list.length !== 1) throw new Error(`${code} 有好幾個動作，要指定是哪個`);
    return list[0];
  }
  if (!list.includes(action)) throw new Error(`${code} 沒有 ${action} 這個動作`);
  return action;
}

// 按下一顆會改東西的按鈕。me：{code, action, variant, key, job, check, input, reason, scope, draftKeys, onOk, onBad, okText}
//   job 是那件工作（頁面層是 null）；input 是函式或值，函式回 null＝不送；reason 為 true 先出原因框；
//   draftKeys 是送出成功後要清掉的打字格鍵；onOk(reply) 成功後再做的事；onBad() 沒成功時、重畫前再做的事；
//   okText(reply, input) 成功時取代「完成」那兩個字，把話說完（例：「完成：已放到 12/10 09:00」）。
// 畫面上一次只留最近按的那顆的「完成」：按下一顆時，別顆成功的字清掉（「沒成功」留著，免得漏看）。
// 回一個字說這次怎麼了：armed（第一下）、changed（同意類的，內容剛換過、沒送）、need_reason（原因空白）、busy（還在送）、no_input、ok、bad、unpaired。
export async function press(me) {
  const action = actionOf(me.code, me.action);
  const id = idOf(me);
  if (pending.has(id)) return 'busy';
  if (me.code === 'B12' && deps.now() - (answered.get(me.job?.id) ?? -Infinity) < NEXT_QUESTION_MS) return 'busy';
  const twice = isTwice(me.code, me.variant);
  if (agrees(me) && changed(me)) {
    if (armed?.id === id) armed = null;
    results.set(scopeOf(me), { code: me.code, phase: 'bad', text: CHANGED_TEXT });
    deps.redraw();
    return 'changed';
  }
  let reason = null;
  if (me.reason) {
    if (!isArmed(me)) {
      clearSaid(scopeOf(me));
      armed = { id, at: deps.now(), last: deps.now(), timed: false };
      deps.redraw();
      return 'armed';
    }
    reason = draft(reasonKey(me)).trim();
    if (!reason) {
      // 沒寫原因按確定：不送，寫一句說為什麼沒反應；原因框照樣開著。別顆的提醒先收掉，不然兩句並排不知道寫哪格。
      clearSaid(scopeOf(me));
      const old = results.get(scopeOf(me));
      const was = old?.text || old?.was;
      results.set(scopeOf(me), { code: me.code, phase: 'bad', text: NEED_REASON, ...(was ? { was } : {}) });
      deps.redraw();
      return 'need_reason';
    }
  } else if (twice && !isArmed(me)) {
    clearSaid(scopeOf(me));
    armed = { id, at: deps.now(), last: deps.now(), timed: true, ms: armMs(me), seen: seenOf(me), code: me.code, scope: scopeOf(me), job: me.job ?? null, live: me.job ? liveCheck(me.job.id, me.code) : null };
    deps.later(() => {
      if (armed?.id === id && deps.now() - armed.at >= armed.ms) {
        armed = null;
        deps.redraw();
      }
    }, armed.ms);
    deps.redraw();
    return 'armed';
  }
  if (twice) {
    const soon = deps.now() - armed.last < CONFIRM_GAP_MS;
    armed.last = deps.now();
    if (soon) return 'armed';
  }
  let input = typeof me.input === 'function' ? me.input() : me.input ?? null;
  if (typeof me.input === 'function' && input === null) return 'no_input';
  if (reason !== null) input = { ...(input ?? {}), reason };
  if (armed?.id === id) armed = null;

  const job = me.job ?? null;
  const body = { format: 4, button: me.code, action, job: job ? job.id : null, version: job ? job.version : null, check: me.check ?? null, input };
  const key = scopeOf(me);
  pending.add(id);
  for (const [k, r] of results) if (k !== key && ['ok', 'gone'].includes(r.phase)) results.delete(k);
  hints.clear();
  // 同一件改按了別顆：原本在等第二下的那顆就算了，不然這顆成功讓版本加一，會被當成換版、蓋掉「完成」。
  if (armed?.timed && armed.scope === key) armed = null;
  results.set(key, { code: me.code, phase: 'pending', text: '處理中…' });
  deps.redraw();
  let reply;
  let said;
  const flight = takeOff(job?.id);
  try {
    reply = await deps.send(body);
    said = resultText(reply);
  } catch {
    // 連不上或逾時：不自動重送（格式規定），寫「這次可能沒送到」。
    said = { phase: 'bad', text: DOWN_TEXT };
  }
  land(job?.id, flight);
  pending.delete(id);
  if (said.phase === 'unpaired') {
    // 沒配對：鑰匙由 source.js 的 act() 收到回應時清（只清送出去那把）。先重抓一次整包：
    // 存著的若是別的分頁剛配好的新鑰匙，重抓回來就是已配對，不叫使用者重配，只說這次沒送出、再按一次。
    // 真的沒配對了：那顆旁邊寫配對失效、頁頂配對列打開，會改東西的按鈕全停用。
    try {
      await deps.reload();
    } catch {}
    const v = deps.getView();
    if (v?.snapshot?.paired === true) {
      results.set(key, { code: me.code, phase: 'bad', text: REPAIRED_TEXT });
    } else {
      results.set(key, { code: me.code, phase: 'bad', text: said.text });
      if (v?.snapshot) v.snapshot.paired = false;
      deps.openPair();
    }
    deps.redraw();
    return 'unpaired';
  }
  let text = said.text;
  if (said.phase === 'ok' && typeof me.okText === 'function') {
    try {
      text = me.okText(reply, input) || text;
    } catch {}
  }
  results.set(key, { code: me.code, phase: said.phase, text });
  if (said.phase !== 'ok') {
    // 要原因的沒成功：原因框照樣開著（字也還在），改一改再按；處理中已經開了別顆的就不搶。
    if (me.reason && !armed) armed = { id, at: deps.now(), last: deps.now(), timed: false };
    me.onBad?.();
    // 畫面過期：重抓一次，看得到換成什麼（例：合併那一下你又說了一句）。平常後端會通知，那條線斷了也看得到。
    if (reply?.error === 'stale') {
      try {
        await deps.reload();
      } catch {}
    }
    deps.redraw();
    return 'bad';
  }
  if (me.code === 'B12') answered.set(me.job?.id, deps.now());
  drafts.delete(reasonKey(me));
  for (const k of me.draftKeys ?? []) drafts.delete(k);
  // 回來的那件先換進手上那包（重抓失敗時那件至少是新的；跟同一件別筆重疊過的例外，見 flights）。平常模式到此為止（回報、考題那幾個動作例外，見 OUTER）；規劃中、回顧中再重抓整包：
  // 頁面層的〔全部開始〕〔收工〕能不能按、它們 check 裡每件的版本號都跟著單件變（選完最後一件去處才按得動收工），
  // 只換一件會留著舊的。頁面層按鈕（job 是 null）沒有回來的那件，一律重抓。
  try {
    const v = deps.getView();
    const newJob = reply.job;
    const weekly = v?.snapshot?.mode === 'planning' || v?.snapshot?.mode === 'review';
    const swapped = !flight.mixed && newJob && typeof newJob === 'object' && Number.isFinite(newJob.id) && Array.isArray(v?.snapshot?.jobs);
    if (swapped) {
      const i = v.snapshot.jobs.findIndex((j) => j?.id === newJob.id);
      if (i >= 0) v.snapshot.jobs[i] = newJob;
      else v.snapshot.jobs.push(newJob);
    }
    if (weekly || !swapped || OUTER.has(action)) {
      await deps.reload();
      // 要重抓的抓完才換題：防連點從這時重新起算，不然抓得慢時連按的第二下會答到下一題。
      if (me.code === 'B12') answered.set(me.job?.id, deps.now());
    }
    me.onOk?.(reply);
  } finally {
    // 重抓或成功後的動作出錯也要重畫一次，不讓畫面停在「處理中…」。
    deps.redraw();
  }
  return 'ok';
}

// 〔看過這件〕（B78）：打開一件的面板時自動送，不是人按的，所以不寫結果字、不停用任何按鈕、送不出去也不說。
// 只在連得上、配對過、按鈕開著時送（AI 自己開網頁不算看過）；同一件同一版只送一次。
// 成功後回來的那件換進手上那包，列上「新的」亮底跟著消失。回 true＝有送出去。
const seenSent = new Set();
export async function markSeen(job) {
  const v = deps.getView();
  if (!job || !Number.isFinite(job.id) || v?.transport !== 'up' || v.snapshot?.paired !== true || v.snapshot?.buttons_open !== true) return false;
  const once = `${job.id}|${job.version}`;
  if (seenSent.has(once)) return false;
  seenSent.add(once);
  let reply;
  const flight = takeOff(job.id);
  try {
    reply = await deps.send({ format: 4, button: 'B78', action: 'job_seen', job: job.id, version: job.version ?? null, check: null, input: null });
  } catch {
    seenSent.delete(once);
    return false;
  } finally {
    land(job.id, flight);
  }
  if (flight.mixed && reply?.ok === true) {
    await deps.reload();
    deps.redraw();
    return true;
  }
  const back = reply?.ok === true ? reply.job : null;
  const jobs = deps.getView()?.snapshot?.jobs;
  if (back && Number.isFinite(back.id) && Array.isArray(jobs)) {
    const i = jobs.findIndex((j) => j?.id === back.id);
    // 等回應的這段時間整包重抓過、手上那件比較新，就不拿讀回的舊版蓋掉（不然之後按鈕會被說畫面過期）。
    if (i >= 0 && !(jobs[i]?.version > back.version)) {
      jobs[i] = back;
      deps.redraw();
    }
  }
  return true;
}

// 每日整理那天看過了（B49 `digest_seen`）：那天的內容畫出來時自動送，送的條件同 markSeen；同一天送成功一次就不再送。
// 沒成功不說、當下也不重抓重畫（畫一次就會再送一次，會停不下來），等下次重畫再送。最新那天的黃點還亮著才重抓整包。
const digestSent = new Set();
export async function markDigestSeen(date) {
  const v = deps.getView();
  if (v?.transport !== 'up' || v.snapshot?.paired !== true || v.snapshot?.buttons_open !== true || digestSent.has(date)) return false;
  digestSent.add(date);
  let reply = null;
  try {
    reply = await deps.send({ format: 4, button: 'B49', action: 'digest_seen', job: null, version: null, check: null, input: { date } });
  } catch {}
  if (reply?.ok !== true) {
    digestSent.delete(date);
    return false;
  }
  const latest = deps.getView()?.snapshot?.digest;
  if (latest?.date === date && latest.seen === false) {
    try {
      await deps.reload();
    } catch {}
    deps.redraw();
  }
  return true;
}

// 測試用：清掉所有狀態。
export function resetAct() {
  turned.clear();
  pending.clear();
  flights.clear();
  results.clear();
  hints.clear();
  drafts.clear();
  filled.clear();
  armed = null;
  answered.clear();
  seenSent.clear();
  digestSent.clear();
}
