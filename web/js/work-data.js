// 新面板（work.html）的資料：整包首頁資料進、要畫的結構出。純函式，不碰畫面、不讀真的時鐘；時間與時區由呼叫端給。
// 每件多一包 `card`（類型、在哪一欄、說明各列）時用它；沒有時只寫現有欄位說得出來的，說不出來的不給、畫面就不畫。
import { isOpenNotice } from './board.js';
import { blockedLabel, headline, HELD_BY, KIND_LABEL, monthDay, sysLines, throughSince, TRACKS, waited, waitsText, waitText } from './text.js';

const own = (table, key) => (typeof key === 'string' && Object.hasOwn(table, key) ? table[key] : undefined);
const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
const str = (v) => (typeof v === 'string' && v.trim() ? v.trim() : null);
const DAY = 86_400_000;

export const COLUMNS = ['goal', 'answer', 'make', 'result'];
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
  notice: (w) => ['bell', '等你通知', str(w.what)],
  date: (w, tz) => ['cal', '等到某日', Number.isFinite(w.until) ? monthDay(w.until, tz) : null],
  job: (w) => ['link', '等另一件', w.job ? jobCode(w.job) : null],
};
const HELD_SAY = { pace: '等每天額度', pace_turn: '排隊中', pace_unknown: '讀不到用量', switch: '等你按開始' };

// 這件現在算什麼、卡上寫什麼、要使用者做什麼。由上往下第一個符合的。
//   kind：need 需要你處理、run 執行中那區、wait 等待中、paused 暫停、done 已結束
//   left 這件剩下的事裡要使用者決定的（leftOf 給的那一筆），算在這張卡上的件數也叫 left
//   say 主要的字、val 接在後面的；todo 說明裡「你要做的」；spin 有沒有轉圈；icon 等待那種的圖示
export function statusOf(job, { tz, stalled = false, left = null } = {}) {
  const you = typeof job.you?.kind === 'string' ? job.you.kind : null;
  const need = (say) => ({ kind: 'need', say: '需要你處理', val: say, todo: headline(job) });
  const wait = (icon, say, val, todo = NONE) => ({ kind: 'wait', icon, say, val, todo });
  if (job.state === 'failed' && you === 'unreadable') return need(KIND_LABEL.unreadable);
  if (['done', 'dropped'].includes(job.place) || job.state === 'finished') return { kind: 'done', say: '已結束', val: null, todo: NONE };
  // 使用者設的等待：設了的那件去處存成 paused，所以要先看它，不然會寫成暫停。
  const w = job.card?.wait;
  if (w && typeof w === 'object') {
    if (own(HELD_BY, w.held_by)) return wait('clock', '條件到了', HELD_SAY[w.held_by], w.held_by === 'switch' ? '想現在開始就按〔不再等待〕' : NONE);
    const [icon, say, val] = own(WAIT_SAY, w.kind)?.(w, tz) ?? ['bell', '等待中', null];
    return wait(icon, say, val, w.kind === 'outside' || w.kind === 'notice' ? '等到了就按〔不再等待〕' : NONE);
  }
  if (job.place === 'paused') return { kind: 'paused', icon: 'pause', say: '暫停', val: null, todo: '想繼續就按〔繼續〕' };
  if (job.place === 'undecided') return wait('bell', '等你通知', '還沒決定要不要做', '決定要不要做');
  if (job.place === 'later') return wait('bell', '等你通知', '以後再做', '想做的時候移回本週');
  // 停在任何一種關卡（按開始、合併都算）等使用者的，一律算需要你處理。
  if (['needs_you', 'failed'].includes(job.state) && you) return need(own(KIND_LABEL, you) ?? KIND_LABEL.other);
  if (job.state === 'not_started') {
    const press = job.approved_waiting_start === true ? '按開始寫程式' : '按開始';
    return wait('bell', '等你通知', press, `${press}，AI 才會動手`);
  }
  if (job.state === 'snoozed') {
    const until = job.snooze?.until;
    return Number.isFinite(until) ? wait('cal', '等到某日', monthDay(until, tz), headline(job)) : wait('bell', '等你通知', '有新動靜', headline(job));
  }
  if (job.state === 'waiting') {
    const w = job.waits_for;
    const jobs = objects(w?.jobs);
    if (jobs.length) return wait('link', '等另一件', jobs.length > 1 ? `${jobCode(jobs[0])} 等 ${jobs.length} 件` : jobCode(jobs[0]));
    if (Number.isFinite(w?.until)) return wait('cal', '等到某日', monthDay(w.until, tz));
    if (w?.leftovers > 0 && left) {
      return { kind: 'need', say: '需要你處理', val: `剩 ${left.n} 件事要你決定`, todo: left.n === 1 ? `決定：${left.what}` : `決定剩下的 ${left.n} 件事`, left: left.n };
    }
    if (w?.leftovers > 0) return wait('bell', '等你通知', `剩 ${w.leftovers} 件事沒處理`, `處理剩下的 ${w.leftovers} 件事`);
    if (w?.leftovers === -1) return wait('bell', '等你通知', '看過剩下的事', '看過剩下的事再核准');
    return { kind: 'run', say: '馬上接著走', val: null, todo: NONE };
  }
  if (job.state === 'ai_gone') return { kind: 'run', off: true, say: 'AI 沒在跑', val: null, todo: stalled ? '等控制程式恢復' : '按重新開始' };
  if (job.ai?.blocked) {
    const why = job.ai.blocked.why;
    const say = blockedLabel(why);
    const todo = FIX_BLOCKED.includes(why) ? `要你處理：${say}` : SELF_BLOCKED.includes(why) ? NONE : '看下面的原因';
    return { kind: 'run', off: true, say, val: str(job.ai.blocked.raw), todo };
  }
  return { kind: 'run', spin: true, say: 'AI 執行中', val: null, todo: NONE };
}

// 剩下的事裡要使用者決定的，各是哪件工作剩的：wrapOf 的結果 → Map(那件的編號 → {n, what})，what 是第一件的內容。
// 已經變成工作、還在走的不算：那件工作自己有一張卡。
export function leftOf(wrap) {
  const out = new Map();
  for (const { item, job, same } of (wrap?.blocks ?? []).flatMap((b) => b.items)) {
    if (same || (job && job.place !== 'dropped')) continue;
    const id = item.from?.id;
    out.set(id, { n: (out.get(id)?.n ?? 0) + 1, what: out.get(id)?.what ?? str(item.what) ?? '剩下的事' });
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

// 等你多久：「已等 3 天」，level 2 是三天以上、3 是七天以上（顏色一級比一級重）。
function ageOf(since, now) {
  const text = waited(since, now)?.replace('等了', '已等');
  if (!text) return null;
  const days = Math.floor((now - since) / DAY);
  return { text, level: days >= 7 ? 3 : days >= 3 ? 2 : 1 };
}

const order = (a, b) => (a.kind === 'need' ? 0 : 1) - (b.kind === 'need' ? 0 : 1) || (a.kind === 'need' ? (a.since ?? Infinity) - (b.since ?? Infinity) || a.id - b.id : a.id - b.id);

// 統籌工作現在不用出卡：AI 照常在走，或在等底下的工作（後端都給 `working`）。其他都要出卡，不然沒地方按。
function quietLead(job, st) {
  return job.kind === 'umbrella' && st.kind === 'run' && st.todo === NONE;
}

// 整包 → {cards, lanes, projects, need, open, ended}。
//   cards：每件沒結束的一張；統籌工作平常執行中（含等底下的做完）只當子專案的名字，其他時候照樣出卡（見 quietLead）
//   lanes：[{id, name, project, stream, done}]，id 是統籌工作的編號，stream 是它掛的主線
export function modelOf(snapshot, { now, tz, left = new Map() }) {
  const stalled = Number.isFinite(snapshot?.stalled_since);
  const all = objects(snapshot?.jobs).filter((j) => Number.isFinite(j.id)).map((job) => ({ job, st: statusOf(job, { tz, stalled, left: left.get(job.id) }) }));
  const lanes = new Map(all.filter(({ job, st }) => job.kind === 'umbrella' && st.kind !== 'done')
    .map(({ job }) => [job.id, { id: job.id, name: nameOf(job), project: str(job.project) ?? '沒寫專案', stream: str(job.stream) ?? null, done: 0 }]));
  const laneOf = (job) => (lanes.has(job.id) ? job.id : lanes.has(job.parent?.id) ? job.parent.id : null);
  const cards = [];
  const ended = [];
  for (const { job, st } of all) {
    const lane = laneOf(job);
    if (st.kind === 'done') {
      if (lane !== null && job.place !== 'dropped') lanes.get(lane).done++;
      ended.push(endedOf(job, tz));
      continue;
    }
    if (quietLead(job, st)) continue;
    const since = st.kind === 'need' && Number.isFinite(job.you?.since) ? job.you.since : null;
    const track = trackOf(job);
    cards.push({
      id: job.id, code: jobCode(job), kind: st.kind, say: st.say, val: st.val, spin: st.spin === true, off: st.off === true, icon: st.icon ?? null, left: st.left ?? 0, since, age: since === null ? null : ageOf(since, now),
      name: nameOf(job), type: str(job.card?.type), step: track ? track.names[track.at] : null, through: throughOf(job, tz), column: columnOf(job),
      lane, laneName: lane === null ? null : lanes.get(lane).name, project: str(job.project) ?? '沒寫專案', title: str(job.title) ?? '',
    });
  }
  cards.sort(order);
  ended.sort((a, b) => (b.at ?? -Infinity) - (a.at ?? -Infinity) || b.id - a.id);
  const count = new Map();
  for (const l of lanes.values()) count.set(l.project, 0);
  for (const c of cards) count.set(c.project, (count.get(c.project) ?? 0) + 1);
  const projects = [...count].map(([name, n]) => ({ name, n })).sort((a, b) => b.n - a.n || (a.name < b.name ? -1 : 1));
  return { cards, lanes: [...lanes.values()].sort((a, b) => a.id - b.id), projects, need: cards.filter((c) => c.kind === 'need').length, open: cards.length, ended };
}

// 已結束的一列。本週剛做完的，`place_since` 是放進本週的時間，所以看 `changed_at`。
function endedOf(job, tz) {
  const at = job.place === 'this_week' ? job.changed_at : job.place_since;
  const into = job.merged_into && typeof job.merged_into === 'object' ? `併進「${str(job.merged_into.title) ?? jobCode(job.merged_into)}」` : null;
  const why = str(job.dropped_reason);
  return { id: job.id, code: jobCode(job), name: nameOf(job), at: Number.isFinite(at) ? at : null, day: Number.isFinite(at) ? monthDay(at, tz) : '', out: str(job.delivered) ?? into ?? (why ? `放棄：${why}` : '沒有寫結論') };
}

// 現在要畫哪幾張。pick：{project: 名字或 null（全部）, lanes: Set, need: 只看需要你處理}；layout '2' 本來就照子專案分，不套子專案的選擇。
export function visible(cards, pick, layout = '1') {
  if (pick.need) return cards.filter((c) => c.kind === 'need');
  return cards.filter((c) => (pick.project === null || c.project === pick.project) && (layout === '2' || !pick.lanes.size || pick.lanes.has(c.lane)));
}

// 選著的專案底下有哪些子專案，各剩幾件；沒歸屬的那個 id 是 null、排最後、不寫已完成。
export function lanesOf(model, project) {
  const mine = visible(model.cards, { project, lanes: new Set(), need: false });
  const open = (id) => mine.filter((c) => c.lane === id).length;
  const out = model.lanes.filter((l) => project === null || l.project === project || open(l.id)).map((l) => ({ id: l.id, name: l.name, open: open(l.id), done: l.done }));
  return open(null) ? [...out, { id: null, name: '未歸屬子專案', open: open(null), done: null }] : out;
}

// 搜尋：編號（C1004，大小寫都行；內部數字也行，帶不帶 # 都行）、標題、名稱、子專案名。
export function hits(card, query) {
  const q = query.trim().toLowerCase();
  return !!q && [card.code, `#${card.id}`, card.title, card.name, card.laneName ?? ''].some((s) => s.toLowerCase().includes(q));
}

// 右側說明。rows：[{key, label, text}]，沒有字的列不給。
export function detailOf(job, { now, tz, stalled = false, left = null }) {
  const st = statusOf(job, { tz, stalled, left });
  const c = job.card && typeof job.card === 'object' ? job.card : {};
  const ended = st.kind === 'done';
  const reason = [st.say, st.val].filter(Boolean).join('・');
  const stuck = () => {
    if (st.kind === 'need' || ended) return null;
    if (st.kind === 'run') return st.off ? reason : '無';
    if (job.card?.wait) return waitText(job.card.wait, tz);
    return st.kind === 'wait' && job.waits_for ? waitsText(job.waits_for, tz) : reason;
  };
  const rows = ended ? [
    ['origin', '起因', str(c.origin)], ['out', '結論', endedOf(job, tz).out],
  ] : [
    ['origin', '起因', str(c.origin)],
    ['progress', '目前進度', str(c.progress) ?? str(job.ai?.doing)],
    ['stuck', '卡在哪裡', str(c.stuck) ?? stuck()],
    ['todo', '你要做的', (st.kind === 'need' ? str(c.todo) : null) ?? st.todo],
    ['after', st.kind === 'need' ? '完成之後' : '接下來', str(c.after)],
  ];
  return {
    id: job.id, code: jobCode(job), name: nameOf(job), change: str(c.change) ?? str(job.intended), project: str(job.project), type: str(c.type), column: columnOf(job), track: trackOf(job),
    status: st, left: st.left ?? 0, age: st.kind === 'need' && Number.isFinite(job.you?.since) ? ageOf(job.you.since, now) : null, incomplete: c.incomplete === true,
    rows: rows.filter((r) => r[2]).map(([key, label, text]) => ({ key, label, text })), note: str(c.note),
    from: Number.isFinite(c.came_from?.id) ? { id: c.came_from.id, code: jobCode(c.came_from), title: str(c.came_from.title) } : null,
  };
}

// 頁尾：另有幾件不是工作的要處理（改版報告、系統通知、收尾剩下的事），與系統狀況的第一則。
// wrapLeft 是收尾那區「要你、但不是工作」的件數，已經算在卡片上的（leftOf）扣掉，由呼叫端算好給。
export const SYS_MAX = 40;
const PREVENT = 'prevent.html';
export function footOf(view, wrapLeft = 0, tz = undefined) {
  const s = view.snapshot;
  const other = objects(s?.revisions).length + objects(s?.reports).filter(isOpenNotice).length + wrapLeft;
  // 換新版那則獨立一段，不排進來。
  // 避免再犯放太久的那則也獨立一段：它要連到那一頁，排在別則後面就看不到了。
  const lines = sysLines(view, tz).filter((l) => l.kind !== 'web_version' && !l.link);
  const late = objects(s?.health).find((x) => x.link === PREVENT && str(x.raw));
  const [first] = lines;
  const chars = Array.from(first?.text ?? '');
  const why = first && ['health', 'upgrade'].includes(first.kind) ? `${chars.slice(0, SYS_MAX).join('')}${chars.length > SYS_MAX ? '…' : ''}` : '';
  return { other, sys: first ? { bold: first.bold, text: why, more: lines.length > 1 ? `等 ${lines.length} 則` : '' } : null, late: late ? late.raw : null, fresh: view.versionChanged === true };
}
