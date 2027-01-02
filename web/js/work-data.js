// 新面板（work.html）的資料：整包首頁資料進、要畫的結構出。純函式，不碰畫面、不讀真的時鐘；時間與時區由呼叫端給。
// 每件多一包 `card`（類型、在哪一欄、說明各列）時用它；沒有時只寫現有欄位說得出來的，說不出來的不給、畫面就不畫。
import { isOpenNotice } from './board.js';
import { ago, blockedLabel, CHECKING_SAY, checkingDue, dateLabel, headline, HELD_BY, idleFrom, KIND_LABEL, lasted, monthDay, partsIn, resetText, retryName, retrySentence, spanLabel, stepSay, sysLines, throughSince, TRACKS, waited, waitsText, waitText, whenLabel, withCodes } from './text.js';

const own = (table, key) => (typeof key === 'string' && Object.hasOwn(table, key) ? table[key] : undefined);
const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
const str = (v) => (typeof v === 'string' && v.trim() ? v.trim() : null);
const MIN = 60_000;
const HOUR = 3_600_000;
const DAY = 86_400_000;

export const COLUMNS = ['goal', 'answer', 'make', 'result'];
export const COLUMN_NAME = { goal: '需求定義', answer: '分析規劃', make: '開發執行', result: '驗收' };
// 工作的五格進度各在哪一欄。後端替舊工作估欄用同一張對照；這份只在那件還沒有 `card` 時用。
const BY_WORK = ['goal', 'answer', 'make', 'result', 'result'];
export function columnOf(job) {
  if (COLUMNS.includes(job.card?.column)) return job.card.column;
  const p = job.progress;
  if (p?.track === 'topic') return 'answer';
  if (p?.track === 'work' && BY_WORK[p.at]) return BY_WORK[p.at];
  return ['undecided', 'later'].includes(job.place) || job.state === 'not_started' ? 'goal' : 'make';
}

// 給人看的編號：後端編好的（C1004）；還沒編到的用內部數字（#27）。job 是一件工作，或它提到的別件 {id, code}。
export const jobCode = (job) => str(job?.code) ?? `#${job?.id}`;
const nameOf = (job) => str(job.card?.name) ?? str(job.title) ?? jobCode(job);
const NONE = '目前不需要處理';
// 這幾種沒叫 AI 的原因要人處理；SELF_BLOCKED 那幾種（額度、排隊、電腦忙、等這台的檢查）會自己恢復；
// 其他（等這台的檢查但握著的那條可能卡住）不一定，卡片寫看下面的原因。
const FIX_BLOCKED = ['no_age_gate', 'bad_guard', 'bad_handbook', 'bad_handbook_part', 'claude_unverified', 'editor_open'];
const SELF_BLOCKED = ['quota', 'quota_unknown', 'quota_near', 'busy', 'queued', 'local_checks'];

const WAIT_SAY = {
  outside: (w) => ['ext', '等待外部', str(w.what)],
  notice: (w) => ['bell', '等待通知', str(w.what)],
  date: (w, tz) => ['cal', '指定日期', Number.isFinite(w.until) ? monthDay(w.until, tz) : null],
  job: (w) => ['link', '前置工作', w.job ? jobCode(w.job) : null],
};
const HELD_SAY = { pace: '等待每日額度', pace_turn: '排隊中', pace_unknown: '無法讀取用量', switch: '等待手動開始' };

// 開好之後沒人動過：沒從舊看板搬來，去處也沒換過（會換去處的只有網頁、指令、等待條件到了，換了 place_since 就會晚於 created_at）。
// 三個欄位缺任一個就當動過，照舊收在等待中。
const untouched = (job) => job.moved_from === null && Number.isFinite(job.place_since) && Number.isFinite(job.created_at) && job.place_since <= job.created_at;

// 使用者還沒看過「從 since 起的這一輪」：那件在 fresh 裡（詳細面板開著時剛點開的，關掉前照舊算新的、位置不跳），
// 或這件的 seen_at 與整包的 last_seen_all_at（〔全部看過〕）較晚那個早於 since，或兩個都沒有。
export function unseen(job, since, { all = null, fresh = null } = {}) {
  if (fresh?.has(job.id)) return true;
  const marks = [job.seen_at, all].filter(Number.isFinite);
  if (!marks.length) return true;
  return Number.isFinite(since) && Math.max(...marks) < since;
}

// 需要你處理的分兩種：new 新的（還沒看過）、seen 看過還沒回；不是需要你處理的回 null。
export const turnOf = (job, st, since, opts) => (st.kind !== 'need' ? null : unseen(job, since, opts) ? 'new' : 'seen');

// 看過還沒回的卡片寫「按一下就好」的幾種（合併、按開始、全部結束要你收尾）；其他、不認得的都寫「要花時間想」。
export const QUICK = ['merge', 'confirm_start', 'all_done', 'start'];
export const effort = (ask) => (QUICK.includes(ask) ? '可快速處理' : '需花時間評估');

// AI 在跑的多久沒動靜：取 AI 最後輸出、這輪開始、工作狀態變的時間最晚那個。
//   不到 24 小時給 moved（「12 分鐘前還有動靜」），滿 24 小時給 halt（停了幾天）；沒給 now 或三個時間都沒有就都不給。
//   只給 AI 在做的（重試中、控制程式在做的步驟不經過這裡）。只放字與天數，不放毫秒：AI 每次輸出不會讓整頁重畫。
function pulse(job, now) {
  const times = [idleFrom(job.ai), job.changed_at].filter(Number.isFinite);
  if (!Number.isFinite(now) || !times.length) return {};
  const gap = Math.max(0, now - Math.max(...times));
  if (gap >= DAY) return { halt: Math.floor(gap / DAY) };
  if (gap < MIN) return { moved: '剛剛仍有活動' };
  return { moved: gap < HOUR ? `${Math.floor(gap / MIN)} 分鐘前仍有活動` : `${Math.floor(gap / HOUR)} 小時前仍有活動` };
}
// 停了幾天那句：沒在跑的（等額度、AI 沒在跑）原因照寫，後面接天數；其他整句換掉。
export const haltText = (st) => (st.off ? `已持續 ${st.halt} 天` : `已 ${st.halt} 天無進展`);

// 照理說馬上要往下走的（要等的都到了、交出去還沒起來、狀態不認得）停多久算無法判定等待原因。
// 控制程式每秒巡查一輪，機器忙時一輪最慢量過約一分鐘；整個控制程式停住 2 分鐘頁頂就會亮，所以單件停 10 分鐘已經不是正常的慢。
// 什麼時候改：正常的工作常被誤標（巡查一輪常超過幾分鐘）就調長；要更早發現漏接、而巡查最慢一輪量過遠低於一分鐘時才調短。
export const ODD_AFTER = 10 * MIN;
const ODD_TODO = '請按〔到編輯器處理〕，交由編輯器中的 AI 調查';
const isRetry = (job) => job.state === 'working' && Number.isFinite(job.ai?.retry?.attempt);
// 控制程式自己做的那一格正在做（不是排隊、不是重試）。
const isProgram = (job) => job.state === 'working' && job.ai?.step?.kind === 'program' && job.ai?.running === true;

// 認得的等法都對不上時：控制程式整個停住寫等它恢復；從這件最後有變化、或要等的剛到齊（`ai.step.since`）那刻起
// 不到 ODD_AFTER 寫即將繼續；滿了（或兩個時間都沒有）算無法判定等待原因，是新的事、算進需要你處理。沒給 now 時不判，照舊即將繼續。
function settle(job, { now, stalled }) {
  if (stalled) return { kind: 'run', off: true, say: '等待系統恢復', val: null, todo: NONE };
  const times = [job.changed_at, job.ai?.step?.since].filter(Number.isFinite);
  const from = times.length ? Math.max(...times) : null;
  if (!Number.isFinite(now) || (from !== null && now - from < ODD_AFTER)) return { kind: 'run', say: '即將繼續', val: null, todo: NONE };
  return { kind: 'need', odd: true, say: '需要處理', val: '無法判定等待原因', since: from, todo: ODD_TODO, ask: 'odd' };
}

// 這件現在算什麼、卡上寫什麼、要使用者做什麼。由上往下第一個符合的。
//   kind：need 需要你處理、run 執行中那區、wait 等待中、paused 暫停、done 已結束
//   left 這件剩下的事裡要使用者決定的（leftOf 給的那一筆），算在這張卡上的件數也叫 left
//   say 主要的字、val 接在後面的；todo 說明裡「待辦事項」；spin 有沒有轉圈；icon 等待那種的圖示
//   ask 需要你處理的是哪一種（you.kind，或 decide 要不要做、start 按開始、left 剩下的事、settled 定案事項還差交代或仍在討論）；moved、halt 見 pulse
//   all 是整包的 last_seen_all_at、fresh 是詳細面板開著時照舊算新的那幾件：開好沒人動過的，看過就回等待中
//   odd 是無法判定等待原因（settle），since 是它從什麼時候停住
//   認得的等法列在前面；都對不上的走 settle，之後多一種等法沒在這裡補，10 分鐘後會被標成無法判定等待原因。
export function statusOf(job, { tz, stalled = false, left = null, now = null, all = null, fresh = null } = {}) {
  const you = typeof job.you?.kind === 'string' ? job.you.kind : null;
  const need = (say) => ({ kind: 'need', say: '需要處理', val: say, todo: headline(job), ask: you });
  const asks = (ask, val, todo) => ({ kind: 'need', say: '需要處理', val, todo, ask });
  const fresh0 = () => untouched(job) && unseen(job, job.created_at, { all, fresh });
  const wait = (icon, say, val, todo = NONE) => ({ kind: 'wait', icon, say, val, todo });
  if (job.state === 'failed' && you === 'unreadable') return need(KIND_LABEL.unreadable);
  if (['done', 'dropped'].includes(job.place) || job.state === 'finished') return { kind: 'done', say: '已結束', val: null, todo: NONE };
  // 使用者設的等待：設了的那件去處存成 paused，所以要先看它，不然會寫成暫停。
  const w = job.card?.wait;
  if (w && typeof w === 'object') {
    if (own(HELD_BY, w.held_by)) return wait('clock', '條件已達成', HELD_SAY[w.held_by], w.held_by === 'switch' ? '按〔結束等待〕即可開始' : NONE);
    const [icon, say, val] = own(WAIT_SAY, w.kind)?.(w, tz) ?? ['bell', '等待中', null];
    return wait(icon, say, val, w.kind === 'outside' || w.kind === 'notice' ? '條件達成後按〔結束等待〕' : NONE);
  }
  if (job.place === 'paused') return { kind: 'paused', icon: 'pause', say: '暫停', val: null, todo: '按〔繼續〕即可繼續' };
  if (job.place === 'undecided') return fresh0() ? asks('decide', '是否執行', '決定是否執行') : wait('bell', '等待通知', '尚未決定是否執行', '決定是否執行');
  if (job.place === 'later') return wait('bell', '等待通知', '已延後', '移回本週即可執行');
  // 停下了、另一個 AI 還在查原因：查完要你決定，後端才改成 failed。放在執行中那區、會轉圈，不寫停了幾天。
  if (job.state === 'checking') return { kind: 'run', spin: true, say: CHECKING_SAY, val: checkingDue(job, now, tz), todo: NONE };
  // 停在任何一種關卡（按開始、合併都算）等使用者的，一律算需要你處理。
  if (['needs_you', 'failed'].includes(job.state) && you) return need(own(KIND_LABEL, you) ?? KIND_LABEL.other);
  if (job.state === 'not_started') {
    if (job.approved_waiting_start !== true && fresh0()) return asks('start', '待開始', '按〔開始〕後 AI 才會執行');
    const [val, press] = job.approved_waiting_start === true ? ['待開始實作', '開始實作'] : ['待開始', '開始'];
    return wait('bell', '等待通知', val, `按〔${press}〕後 AI 才會執行`);
  }
  if (job.state === 'snoozed') {
    const until = job.snooze?.until;
    return Number.isFinite(until) ? wait('cal', '指定日期', monthDay(until, tz), headline(job)) : wait('bell', '等待通知', '有新進展', headline(job));
  }
  if (job.state === 'waiting') {
    const w = job.waits_for;
    const jobs = objects(w?.jobs);
    if (jobs.length) return wait('link', '前置工作', jobs.length > 1 ? `${jobCode(jobs[0])} 等 ${jobs.length} 件` : jobCode(jobs[0]));
    if (Number.isFinite(w?.until)) return wait('cal', '指定日期', monthDay(w.until, tz));
    // 停在收尾、剩事都處理完、談定的事還差交代或還在談：交代在編輯器裡補；只剩還在談的，你本人也能在終端機硬下核准（網頁沒有這顆鍵）。
    if (w?.settled) {
      const name = str(job.code) ?? job.id;
      const hard = w.settled.left > 0 ? '' : `；若要強制結束，請在終端機執行 foreman job approve ${name} --seen ${job.version}`;
      return { kind: 'need', say: '需要處理', val: waitsText(w, tz).replace(/。$/, ''), todo: `請在編輯器貼上「接手 ${name}」${hard}`, ask: 'settled' };
    }
    if (w?.leftovers > 0 && left) {
      return { kind: 'need', say: '需要處理', val: `${left.n} 項遺留事項待決定`, todo: left.n === 1 ? `決定：${left.what}` : `決定 ${left.n} 項遺留事項`, left: left.n, ask: 'left' };
    }
    if (w?.leftovers > 0) return wait('bell', '等待通知', `${w.leftovers} 項遺留事項待處理`, `處理 ${w.leftovers} 項遺留事項`);
    if (w?.leftovers === -1) return wait('bell', '等待通知', '檢視遺留事項', '檢視遺留事項後核准');
    // 沒有 `settled` 時的退路：後端停在收尾、還差交代或還在談時一定給 `settled`（上面那支），照理走不到這裡。
    if (job.ai?.step?.kind === 'wrap_up') return wait('bell', '等待通知', '收尾尚有未定案事項', '請至〔收尾〕完成未定案事項');
    return settle(job, { now, stalled });
  }
  // 指揮線多半在等底下的做完，後端照樣給 working；AI 真的起來看的那幾分鐘才寫執行中。
  // 不知道 AI 在不在（null）的不算這種，往下照停在哪一步判：等底下做完時後端一定給 false（store/read.rs 的 ai_now）。
  if (job.kind === 'umbrella' && job.ai?.running === false && !job.ai?.blocked && job.state !== 'ai_gone') return { kind: 'run', say: '等待子工作完成', val: null, todo: NONE };
  // 等底下的工作做完的指揮線本來就會很久沒動靜，不寫多久沒動。
  const k = kidsOf(job);
  const beat = (st) => {
    if (job.kind === 'umbrella' && k.done + k.cancelled < k.total) return st;
    const p = pulse(job, now);
    if (Number.isFinite(p.halt)) return { ...st, spin: undefined, halt: p.halt };
    return p.moved && st.spin ? { ...st, moved: p.moved } : st;
  };
  if (job.state === 'ai_gone') return beat({ kind: 'run', off: true, say: 'AI 已停止', val: null, todo: stalled ? '等待系統恢復' : '按〔重新開始〕' });
  if (job.ai?.blocked) {
    const why = job.ai.blocked.why;
    const say = blockedLabel(why);
    const todo = FIX_BLOCKED.includes(why) ? `需要處理：${say}` : SELF_BLOCKED.includes(why) ? NONE : '請見下方原因';
    return beat({ kind: 'run', off: true, say, val: str(withCodes(job.ai.blocked.raw)), todo });
  }
  // 控制程式那一格一直回錯、正在重試：試到期限還不行會自己停下，卡片照停下的規則變成需要你處理。
  if (isRetry(job)) return { kind: 'run', off: true, say: `${retryName(job.ai.retry.action)}・持續發生錯誤`, val: null, todo: NONE };
  // 控制程式自己在做的步驟沒有 AI 輸出，不寫多久前還有動靜；開始多久寫在說明「卡在哪裡」。
  if (isProgram(job)) return { kind: 'run', spin: true, say: stepSay(job.ai.step.action), val: null, todo: NONE };
  const step = job.state === 'working' ? job.ai?.step : null;
  if (step?.kind === 'ai' && job.ai?.running === true) return beat({ kind: 'run', spin: true, say: 'AI 執行中', val: null, todo: NONE });
  if (step?.kind === 'children') return { kind: 'run', say: '等待子工作完成', val: null, todo: NONE };
  return settle(job, { now, stalled });
}

// 需要你處理的從什麼時候開始等你（只拿來判新舊）：無法判定等待原因的從停住那刻；有 you 的用 you.since；開好沒人動過的用開工作的時間；
// 剩下的事要決定的、讀不出來又沒時間的只能用 changed_at（改標題也會動，刻意接受）。
const sinceOf = (job, st) => (st.kind !== 'need' ? null : st.odd ? st.since : Number.isFinite(job.you?.since) ? job.you.since : ['decide', 'start'].includes(st.ask) ? job.created_at : Number.isFinite(job.changed_at) ? job.changed_at : null);
// 卡片上「已等多久」從什麼時候算：無法判定等待原因的、有 you 的與開好沒人動過的才寫。
const shownSince = (job, st) => (st.kind !== 'need' ? null : st.odd ? st.since : Number.isFinite(job.you?.since) ? job.you.since : ['decide', 'start'].includes(st.ask) && Number.isFinite(job.created_at) ? job.created_at : null);

// 這件算什麼、從什麼時候等你、新的還是看過：卡片、指揮線那排、右側說明、點開時的判斷都只走這裡，參數才不會各湊各的。
// ctx：{now, tz, stalled, left（那件自己的那筆）, all（last_seen_all_at）, fresh}
export function judge(job, { now = null, tz, stalled = false, left = null, all = null, fresh = null } = {}) {
  const st = statusOf(job, { now, tz, stalled, left, all, fresh });
  const since = sinceOf(job, st);
  return { st, since, turn: turnOf(job, st, since, { all, fresh }) };
}

// 這件要你的剩事自己沒有卡：沒變成工作、或變成的那件放棄了；跟前一件一起修的（same）不算。
// 卡片那側（leftOf）與〔收尾〕的數字（wrapCountOf）都照這一句，同一件不會兩邊各算一次。
export const noCard = ({ job, same }) => !same && (!job || job.place === 'dropped');

// 〔收尾〕的數字：做完的結果，加上要你、自己沒有卡、也沒算在來源那件卡上的剩事。
// onCards 是卡片與指揮線上已經算的（leftOnBoard）：來源還停在收尾時那張卡寫「剩 N 件事要你決定」。
export function wrapCountOf(w, onCards = 0) {
  if (!w) return 0;
  const loose = w.blocks.flatMap((b) => b.items).filter(noCard).length;
  return w.done.length + Math.max(0, loose - onCards);
}

// 剩下的事裡要使用者決定的，各是哪件工作剩的：wrapOf 的結果 → Map(那件的編號 → {n, what})，what 是第一件的內容。
// 已經變成工作、還在走的不算：那件工作自己有一張卡（判斷跟〔收尾〕的數字同一句 noCard）。
export function leftOf(wrap) {
  const out = new Map();
  for (const x of (wrap?.blocks ?? []).flatMap((b) => b.items)) {
    if (!noCard(x)) continue;
    const { item } = x;
    const id = item.from?.id;
    out.set(id, { n: (out.get(id)?.n ?? 0) + 1, what: out.get(id)?.what ?? str(item.what) ?? '遺留事項' });
  }
  return out;
}

// 停在哪一格（現在那格的顏色跟欄名同一欄）：{names, at}；沒有進度、格式外的回 null。
function trackOf(job) {
  const names = own(TRACKS, job.progress?.track);
  return names?.[job.progress.at] ? { names, at: job.progress.at, columns: names.map((_, i) => (i === job.progress.at ? columnOf(job) : job.progress.track === 'topic' ? 'answer' : BY_WORK[i])) } : null;
}

// 〔做到好〕：on 開著、stopped 按過但停下來等使用者、null 沒按過。有沒有開跟右側說明用同一個判斷（throughSince）。
const throughOf = (job, tz) => (throughSince(job, tz) ? (job.through.stopped ? 'stopped' : 'on') : null);

// 等待使用者多久：「已等待 3 天」，level 2 是三天以上、3 是七天以上（顏色一級比一級重）。
function ageOf(since, now) {
  const text = waited(since, now);
  if (!text) return null;
  const days = Math.floor((now - since) / DAY);
  return { text, level: days >= 7 ? 3 : days >= 3 ? 2 : 1 };
}

// 截止日那格。due 是台北日期「2027-01-08」；days 是今天（照 tz）到那天差幾天，過了是負的；剩 3 天以內、今天、過了 soon 是真。
// 格式不對、不存在的日期（2/30、13 月）回 null，畫面就不畫：超出的日或月 Date.UTC 會進位，進位後月份一定對不上。
export function dueOf(due, now, tz) {
  const m = typeof due === 'string' ? /^(\d{4})-(\d{2})-(\d{2})$/.exec(due) : null;
  if (!m || !Number.isFinite(now)) return null;
  const at = Date.UTC(+m[1], +m[2] - 1, +m[3]);
  if (new Date(at).getUTCMonth() !== +m[2] - 1) return null;
  const t = partsIn(now, tz);
  const days = Math.round((at - Date.UTC(t.y, t.m - 1, t.d)) / DAY);
  const on = dateLabel(due);
  return { days, soon: days <= 3, text: days > 0 ? `剩餘 ${days} 天（${on}）` : days === 0 ? `今日到期（${on}）` : `已逾期 ${-days} 天（${on}）` };
}
// 幾件工作依賴此工作：後端給的整數，不是正整數的當 0。
const behindOf = (card) => (Number.isInteger(card?.behind) && card.behind > 0 ? card.behind : 0);
// 說明「截止日」那列：兩樣都沒有回 null（不出這列）；只有人在等也寫，才知道它擋著別件。
const dueLine = (due, n) => (due || n ? `${due ? due.text : '未設定'}${n ? `・${n} 件工作依賴此工作` : ''}` : null);

// 同一欄：新的、看過還沒回、其他三組；組裡截止日近的在前，再來前兩組等最久的在前，都照編號小的在前。
const RANK = { new: 0, seen: 1 };
const rank = (c) => RANK[c.turn] ?? 2;
// 截止日近的在前（過了是負的，最前），沒寫的在後；都沒寫算平手（Infinity - Infinity 是 NaN，接 || 0）。
const byDue = (a, b) => (a.due?.days ?? Infinity) - (b.due?.days ?? Infinity) || 0;
const order = (a, b) => rank(a) - rank(b) || byDue(a, b) || (a.turn ? (a.since ?? Infinity) - (b.since ?? Infinity) : 0) || a.id - b.id;

// 指揮線（程式裡叫統籌工作）底下幾件：{total, done, cancelled}；後端沒給的當 0 件。
const kidsOf = (job) => {
  const k = job.children && typeof job.children === 'object' ? job.children : {};
  const n = (v) => (Number.isFinite(v) && v > 0 ? v : 0);
  return { total: n(k.total), done: n(k.done), cancelled: n(k.cancelled) };
};

// 整包 → {cards, leads, projects, need, open, ended}。
//   cards：每件沒結束、不是指揮線的一張
//   leads：每條沒結束的指揮線，不管在走、停下等你、暫停，都只在指揮線那排出現、不出卡；照編號排
//   stream 是指揮線掛的主線（〔新增工作〕選「不分專案」的指揮線時連主線一起帶）
//   need：卡片加指揮線裡新的（還沒看過的）需要你處理；seen：看過還沒回的；open 與各專案的件數只算卡片（只有指揮線的專案照樣列，件數 0）
//   fresh：詳細面板開著時照舊算新的那幾件（Set）
export function modelOf(snapshot, { now, tz, left = new Map(), fresh = null }) {
  const ctx = { now, tz, stalled: Number.isFinite(snapshot?.stalled_since), all: Number.isFinite(snapshot?.last_seen_all_at) ? snapshot.last_seen_all_at : null, fresh };
  const all = objects(snapshot?.jobs).filter((j) => Number.isFinite(j.id)).map((job) => ({ job, ...judge(job, { ...ctx, left: left.get(job.id) ?? null }) }));
  const leads = new Map(all.filter(({ job, st }) => job.kind === 'umbrella' && st.kind !== 'done').map(({ job, st, turn }) => {
    const since = shownSince(job, st);
    return [job.id, {
      id: job.id, code: jobCode(job), kind: st.kind, turn, ask: st.ask ?? null, name: nameOf(job), title: str(job.title) ?? '', project: str(job.project) ?? '未指定專案', stream: str(job.stream) ?? null, st,
      age: since === null ? null : ageOf(since, now), kids: kidsOf(job),
    }];
  }));
  // 往上找最近一條沒結束的指揮線：底下的工作再拆出來的孫工作，只看底下時也要在。繞成圈的資料走到看過的就停。
  const parentOf = new Map(all.map(({ job }) => [job.id, job.parent?.id]));
  const leadAbove = (job) => {
    const seen = new Set([job.id]);
    for (let id = job.parent?.id; Number.isFinite(id) && !seen.has(id); id = parentOf.get(id)) {
      if (leads.has(id)) return id;
      seen.add(id);
    }
    return null;
  };
  const cards = [];
  const ended = [];
  for (const { job, st, turn } of all) {
    if (st.kind === 'done') {
      // 上面那條指揮線的名字：指揮線也結束了拿不到，改用上一層的標題。
      const lead = leadAbove(job);
      ended.push(endedOf(job, tz, lead === null ? str(job.parent?.title) : leads.get(lead).name));
      continue;
    }
    if (job.kind === 'umbrella') continue;
    const lead = leadAbove(job);
    const since = shownSince(job, st);
    const track = trackOf(job);
    cards.push({
      id: job.id, code: jobCode(job), kind: st.kind, turn, ask: st.ask ?? null, say: st.say, val: st.val, spin: st.spin === true, off: st.off === true, icon: st.icon ?? null,
      moved: st.moved ?? null, halt: st.halt ?? null, left: st.left ?? 0, since, age: since === null ? null : ageOf(since, now),
      name: nameOf(job), type: str(job.card?.type), step: track ? track.names[track.at] : null, through: throughOf(job, tz), column: columnOf(job),
      lead, leadName: lead === null ? null : leads.get(lead).name, project: str(job.project) ?? '未指定專案', title: str(job.title) ?? '',
      priority: job.card?.priority === true, due: dueOf(job.card?.due, now, tz), behind: behindOf(job.card),
    });
  }
  cards.sort(order);
  ended.sort((a, b) => (b.at ?? -Infinity) - (a.at ?? -Infinity) || b.id - a.id);
  const count = new Map();
  for (const l of leads.values()) count.set(l.project, 0);
  for (const c of cards) count.set(c.project, (count.get(c.project) ?? 0) + 1);
  const projects = [...count].map(([name, n]) => ({ name, n })).sort((a, b) => b.n - a.n || (a.name < b.name ? -1 : 1));
  const lines = [...leads.values()].sort((a, b) => a.id - b.id);
  const both = [...cards, ...lines];
  return { cards, leads: lines, projects, need: both.filter((c) => c.turn === 'new').length, seen: both.filter((c) => c.turn === 'seen').length, open: cards.length, ended };
}

// 已結束的一列。本週剛做完的，`place_since` 是放進本週的時間，所以看 `changed_at`。
//   how：done 做完、dropped 放棄、merged 併進別件；say 是搜尋清單右邊那句（「12/30 做完」「併進「甲」」）。
function endedOf(job, tz, leadName = null) {
  const at = job.place === 'this_week' ? job.changed_at : job.place_since;
  const into = job.merged_into && typeof job.merged_into === 'object' ? `併入「${str(job.merged_into.title) ?? jobCode(job.merged_into)}」` : null;
  const why = str(job.dropped_reason);
  const how = into ? 'merged' : job.place === 'dropped' ? 'dropped' : 'done';
  const day = Number.isFinite(at) ? monthDay(at, tz) : '';
  return {
    id: job.id, code: jobCode(job), name: nameOf(job), title: str(job.title) ?? '', leadName, how, say: how === 'merged' ? into : `${day} ${how === 'dropped' ? '放棄' : '已完成'}`.trim(),
    at: Number.isFinite(at) ? at : null, day, out: str(job.delivered) ?? into ?? (why ? `放棄：${why}` : '未填寫結論'),
  };
}

// 現在要畫哪幾張。pick：{project: 名字或 null（全部）, turn: 只看新的（new）或看過還沒回的（seen）或 null, lead: 只看這條指揮線底下的（編號或 null）}。
// 只看新的、看過的優先；只看指揮線底下時不看專案：底下的工作可能在別的專案。
export function visible(cards, pick) {
  if (pick.turn) return cards.filter((c) => c.turn === pick.turn);
  if (pick.lead != null) return cards.filter((c) => c.lead === pick.lead);
  return cards.filter((c) => pick.project === null || c.project === pick.project);
}

// 已經算在卡片與指揮線上的「剩下要你決定的事」幾件：〔收尾〕的數字要扣掉，不然會重複算。
export const leftOnBoard = (model) => [...(model?.cards ?? []), ...(model?.leads ?? []).map((l) => l.st)].reduce((n, c) => n + (c.left ?? 0), 0);

// 指揮線那排現在出哪幾條：只看新的、看過還沒回時是那一種的；選了專案是那個專案的；〔全部〕是全部。
export function leadsShown(model, pick) {
  if (pick.turn) return model.leads.filter((l) => l.turn === pick.turn);
  return model.leads.filter((l) => pick.project === null || l.project === pick.project);
}

// 指揮線底下幾件那句：「底下 4 件，做完 1 件」，有放棄的再接「，放棄 1 件」；一件都沒有另外講。
export function kidsLine(kids) {
  if (!kids.total) return '尚無子工作';
  return `子工作 ${kids.total} 件，已完成 ${kids.done} 件${kids.cancelled ? `，已放棄 ${kids.cancelled} 件` : ''}`;
}

// 搜尋：編號（C1004，大小寫都行；內部數字也行，帶不帶 # 都行）、標題、名稱、上面那條指揮線的名字。卡片、指揮線、已結束那列都收。
export function hits(card, query) {
  const q = query.trim().toLowerCase();
  return !!q && [card.code, `#${card.id}`, card.title ?? '', card.name, card.leadName ?? ''].some((s) => s.toLowerCase().includes(q));
}

// 搜尋框下面那張清單。不看上面選了哪個專案、有沒有按只看需要你處理：一律搜全部，已結束的也搜。
//   沒字回 null；rows 最多 FIND_MAX 列，每列 {id, code, name, mark, status}；more 是沒列出來的件數。
//   mark 是名稱裡對到的那段 [起, 迄)（畫底色用），名稱沒對到（對到編號或標題）是 null。
//   順序：編號完全相同的第一；再來需要你處理與執行中，指揮線在前（它那排在看板上面），卡片照欄由左到右、同欄照看板上的順序；
//   再來等待中、暫停，一樣照這個順序；最後已結束的，新結束的在前。
export const FIND_MAX = 20;
const GROUP = { need: 1, run: 1, wait: 2, paused: 2 };
export function findOf(model, query) {
  const q = query.trim().toLowerCase();
  if (!q || !model) return null;
  // 轉小寫後長度變了的名稱（İ 這類字母會變兩個字）位置對不上原文，就不畫底色。
  const spot = (name) => {
    const low = name.toLowerCase();
    const at = low.length === name.length ? low.indexOf(q) : -1;
    return at < 0 ? null : [at, at + q.length];
  };
  const same = (c) => c.code.toLowerCase() === q || `#${c.id}` === q || String(c.id) === q.replace(/^#/, '');
  // 右邊那句：「・」前面是在面板哪裡，後面是狀態，跟卡片上寫的一樣：等待中的多接等什麼（「等到某日 1/4」），
  // 很久沒動靜的寫停了幾天（haltText；AI 沒在跑的前面接原因）。
  const live = (c, lead) => {
    const st = lead ? c.st : c;
    const halt = Number.isFinite(st.halt) ? (st.off ? `${st.say}，${haltText(st)}` : haltText(st)) : null;
    const say = c.kind === 'wait' ? [st.say, st.val].filter(Boolean).join(' ') : halt ?? st.say;
    const where = lead ? '指揮線' : c.kind === 'wait' ? '等待中' : COLUMN_NAME[c.column];
    return { c, group: GROUP[c.kind] ?? 2, slot: lead ? -1 : COLUMNS.indexOf(c.column), status: !lead && c.kind === 'paused' ? '暫停' : `${where}・${say}` };
  };
  const found = [
    ...model.leads.map((l) => live(l, true)),
    ...model.cards.map((c) => live(c, false)),
    ...model.ended.map((e) => ({ c: e, group: 3, slot: 0, status: `已結束・${e.say}` })),
  ].map((r, i) => ({ ...r, i })).filter((r) => hits(r.c, q));
  // 同組同欄照上面排好的順序（卡片是看板順序、已結束是新到舊），所以最後比 i。
  found.sort((a, b) => (same(b.c) - same(a.c)) || a.group - b.group || a.slot - b.slot || a.i - b.i);
  return {
    query: query.trim(), more: Math.max(0, found.length - FIND_MAX),
    rows: found.slice(0, FIND_MAX).map(({ c, status }) => ({ id: c.id, code: c.code, name: c.name, mark: spot(c.name), status })),
  };
}

// 右側說明。rows：[{key, label, text}]，沒有字的列不給。
export function detailOf(job, { now, tz, stalled = false, left = null, all = null, fresh = null }) {
  const { st, turn } = judge(job, { now, tz, stalled, left, all, fresh });
  const c = job.card && typeof job.card === 'object' ? job.card : {};
  const ended = st.kind === 'done';
  const reason = [st.say, st.val].filter(Boolean).join('・');
  // 控制程式知道的事（停住、重試、在做哪一步）比卡片上 AI 寫的「卡在哪裡」新，先寫它。
  const live = () => {
    if (st.odd) return `已${lasted(st.since, now) ? ` ${lasted(st.since, now)}` : '有一段時間'}未繼續執行。並非等待核准、額度、電腦、GitHub 或其他工作，應在數秒內繼續，可能是系統遺漏了此工作。`;
    if (isRetry(job)) return retrySentence(job.ai.retry, now, tz);
    if (isProgram(job)) {
      const at = job.ai.run_started_at;
      return Number.isFinite(at) ? `${st.say}，${whenLabel(at, now, tz)} 開始，已進行 ${lasted(at, now)}` : st.say;
    }
    return null;
  };
  const stuck = () => {
    if (st.kind === 'need' || ended) return null;
    if (st.kind === 'run') return Number.isFinite(st.halt) ? (st.off ? `${reason}，${haltText(st)}` : haltText(st)) : st.off ? reason : '無';
    if (job.card?.wait) return waitText(job.card.wait, tz);
    return st.kind === 'wait' && job.waits_for ? waitsText(job.waits_for, tz) : reason;
  };
  const rows = ended ? [
    ['origin', '起因', str(c.origin)], ['out', '結論', endedOf(job, tz).out],
  ] : [
    ['origin', '起因', str(c.origin)],
    ['progress', '目前進度', str(c.progress) ?? str(job.ai?.doing)],
    ['stuck', '阻礙', live() ?? str(c.stuck) ?? stuck()],
    ['due', '截止日', dueLine(dueOf(c.due, now, tz), behindOf(c))],
    ['todo', '待辦事項', (st.kind === 'need' && !st.odd ? str(c.todo) : null) ?? st.todo],
    ['after', st.kind === 'need' ? '完成後' : '後續步驟', str(c.after)],
  ];
  return {
    id: job.id, code: jobCode(job), name: nameOf(job), change: str(c.change) ?? str(job.intended), project: str(job.project), type: str(c.type), column: columnOf(job), track: trackOf(job),
    status: st, turn, left: st.left ?? 0, age: shownSince(job, st) === null ? null : ageOf(shownSince(job, st), now), incomplete: c.incomplete === true,
    rows: rows.filter((r) => r[2]).map(([key, label, text]) => ({ key, label, text })), note: str(c.note),
    from: Number.isFinite(c.came_from?.id) ? { id: c.came_from.id, code: jobCode(c.came_from), title: str(c.came_from.title) } : null,
    priority: c.priority === true && !ended,
  };
}

// 〔系統通知〕那顆的件數：步驟表換新版、還沒看的系統通知。剩下的事算在〔收尾〕與卡片上。
export const noticeCount = (s) => objects(s?.revisions).length + objects(s?.reports).filter(isOpenNotice).length;

// 面板最上面的提醒：系統橫條每一則，原文不截。換新版那則在頁尾（它是按了重新整理就好的事），
// 拿不到資料那則寫在看板的位置（renderNone），都不放這裡。
export const alertsOf = (view, tz) => sysLines(view, tz).filter((l) => l.kind !== 'web_version' && l.kind !== 'no_data');

// 頁尾的額度：每個帳號一筆 {name, spans: [{label, used, reset}], stop, stale}；帳號名是登入信箱。
//   用量照 5 小時、7 天的順序，其他種類照它給的名字放後面；reset 是用到 80% 以上才給的「15:00 重算」。
//   stop 是停用那句（停到幾點、停著等你看）；stale 是用量滿一小時沒更新時的「2 小時前讀到」。
export const QUOTA_WARN = 80;
const SPAN_ORDER = ['five_hour', 'seven_day'];
export function quotaOf(accounts, now, tz) {
  return objects(accounts).filter((a) => typeof a.account === 'string').map((a) => {
    const rank = (u) => (SPAN_ORDER.includes(u.span) ? SPAN_ORDER.indexOf(u.span) : SPAN_ORDER.length);
    const spans = objects(a.usage).filter((u) => Number.isFinite(u.used)).sort((x, y) => rank(x) - rank(y)).map((u) => ({
      label: spanLabel(u.span), used: u.used, reset: u.used >= QUOTA_WARN && Number.isFinite(u.resets_at) ? resetText(u.resets_at, now, tz) : null,
    }));
    const st = a.stopped && typeof a.stopped === 'object' ? a.stopped : null;
    const stop = !st ? null : Number.isFinite(st.until) ? `暫停至 ${whenLabel(st.until, now, tz)}` : '已暫停，待檢視';
    const stale = Number.isFinite(a.read_at) && Number.isFinite(now) && now - a.read_at >= HOUR ? `${ago(a.read_at, now)}更新` : null;
    return { name: a.account, spans, stop, stale };
  });
}

// 記住上次的樣子：排法與篩選（專案、只看新的或看過還沒回、只看哪條指揮線）。搜尋字、收合、開著哪件都不記。
// store 是 localStorage（或測試用的假的）；讀不到、讀不懂、瀏覽器不准存都當沒存，不合的那欄用預設。
export const VIEW_KEY = 'foreman.work.view.v1';
export const viewDefault = () => ({ layout: '1', pick: { project: null, turn: null, lead: null } });
export function savedView(store, key = VIEW_KEY) {
  const out = viewDefault();
  let got;
  try { got = JSON.parse(store?.getItem(key) ?? 'null'); } catch { return out; }
  if (!got || typeof got !== 'object') return out;
  if (['1', '2', '3'].includes(got.layout)) out.layout = got.layout;
  const p = got.pick && typeof got.pick === 'object' ? got.pick : {};
  if (typeof p.project === 'string') out.pick.project = p.project;
  if (['new', 'seen'].includes(p.turn)) out.pick.turn = p.turn;
  if (Number.isSafeInteger(p.lead)) out.pick.lead = p.lead;
  return out;
}
// 寫進去；跟上次寫的一樣就不寫。回這次寫的字（呼叫端留著下次比），寫不進去回 null（下次再試）。
export function keepView(store, value, last = null, key = VIEW_KEY) {
  const text = JSON.stringify({ layout: value.layout, pick: { project: value.pick.project, turn: value.pick.turn, lead: value.pick.lead } });
  if (text === last) return last;
  try { store.setItem(key, text); return text; } catch { return null; }
}
