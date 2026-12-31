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
  // 指揮線多半在等底下的做完，後端照樣給 working；AI 真的起來看的那幾分鐘才寫執行中。
  // 不知道 AI 在不在（null）的照舊寫執行中：等底下做完時後端一定給 false（store/read.rs 的 ai_now）。
  if (job.kind === 'umbrella' && job.ai?.running === false) return { kind: 'run', say: '等底下的工作做完', val: null, todo: NONE };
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
//   need：卡片加指揮線裡要你處理的；open 與各專案的件數只算卡片（只有指揮線的專案照樣列，件數 0）
export function modelOf(snapshot, { now, tz, left = new Map() }) {
  const stalled = Number.isFinite(snapshot?.stalled_since);
  const all = objects(snapshot?.jobs).filter((j) => Number.isFinite(j.id)).map((job) => ({ job, st: statusOf(job, { tz, stalled, left: left.get(job.id) }) }));
  const leads = new Map(all.filter(({ job, st }) => job.kind === 'umbrella' && st.kind !== 'done').map(({ job, st }) => [job.id, {
    id: job.id, code: jobCode(job), kind: st.kind, name: nameOf(job), title: str(job.title) ?? '', project: str(job.project) ?? '沒寫專案', stream: str(job.stream) ?? null, st,
    age: st.kind === 'need' && Number.isFinite(job.you?.since) ? ageOf(job.you.since, now) : null, kids: kidsOf(job),
  }]));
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
  for (const { job, st } of all) {
    if (st.kind === 'done') {
      ended.push(endedOf(job, tz));
      continue;
    }
    if (job.kind === 'umbrella') continue;
    const lead = leadAbove(job);
    const since = st.kind === 'need' && Number.isFinite(job.you?.since) ? job.you.since : null;
    const track = trackOf(job);
    cards.push({
      id: job.id, code: jobCode(job), kind: st.kind, say: st.say, val: st.val, spin: st.spin === true, off: st.off === true, icon: st.icon ?? null, left: st.left ?? 0, since, age: since === null ? null : ageOf(since, now),
      name: nameOf(job), type: str(job.card?.type), step: track ? track.names[track.at] : null, through: throughOf(job, tz), column: columnOf(job),
      lead, leadName: lead === null ? null : leads.get(lead).name, project: str(job.project) ?? '沒寫專案', title: str(job.title) ?? '',
    });
  }
  cards.sort(order);
  ended.sort((a, b) => (b.at ?? -Infinity) - (a.at ?? -Infinity) || b.id - a.id);
  const count = new Map();
  for (const l of leads.values()) count.set(l.project, 0);
  for (const c of cards) count.set(c.project, (count.get(c.project) ?? 0) + 1);
  const projects = [...count].map(([name, n]) => ({ name, n })).sort((a, b) => b.n - a.n || (a.name < b.name ? -1 : 1));
  const lines = [...leads.values()].sort((a, b) => a.id - b.id);
  const need = [...cards, ...lines].filter((c) => c.kind === 'need').length;
  return { cards, leads: lines, projects, need, open: cards.length, ended };
}

// 已結束的一列。本週剛做完的，`place_since` 是放進本週的時間，所以看 `changed_at`。
function endedOf(job, tz) {
  const at = job.place === 'this_week' ? job.changed_at : job.place_since;
  const into = job.merged_into && typeof job.merged_into === 'object' ? `併進「${str(job.merged_into.title) ?? jobCode(job.merged_into)}」` : null;
  const why = str(job.dropped_reason);
  return { id: job.id, code: jobCode(job), name: nameOf(job), at: Number.isFinite(at) ? at : null, day: Number.isFinite(at) ? monthDay(at, tz) : '', out: str(job.delivered) ?? into ?? (why ? `放棄：${why}` : '沒有寫結論') };
}

// 現在要畫哪幾張。pick：{project: 名字或 null（全部）, need: 只看需要你處理, lead: 只看這條指揮線底下的（編號或 null）}。
// 只看需要你處理優先；只看指揮線底下時不看專案：底下的工作可能在別的專案。
export function visible(cards, pick) {
  if (pick.need) return cards.filter((c) => c.kind === 'need');
  if (pick.lead != null) return cards.filter((c) => c.lead === pick.lead);
  return cards.filter((c) => pick.project === null || c.project === pick.project);
}

// 已經算在卡片與指揮線上的「剩下要你決定的事」幾件：頁尾「另有 N 件要處理」要扣掉，不然會重複算。
export const leftOnBoard = (model) => [...(model?.cards ?? []), ...(model?.leads ?? []).map((l) => l.st)].reduce((n, c) => n + (c.left ?? 0), 0);

// 指揮線那排現在出哪幾條：只看需要你處理時是停下等你的；選了專案是那個專案的；〔全部〕是全部。
export function leadsShown(model, pick) {
  if (pick.need) return model.leads.filter((l) => l.kind === 'need');
  return model.leads.filter((l) => pick.project === null || l.project === pick.project);
}

// 指揮線底下幾件那句：「底下 4 件，做完 1 件」，有放棄的再接「，放棄 1 件」；一件都沒有另外講。
export function kidsLine(kids) {
  if (!kids.total) return '底下還沒有工作';
  return `底下 ${kids.total} 件，做完 ${kids.done} 件${kids.cancelled ? `，放棄 ${kids.cancelled} 件` : ''}`;
}

// 搜尋：編號（C1004，大小寫都行；內部數字也行，帶不帶 # 都行）、標題、名稱、上面那條指揮線的名字。
export function hits(card, query) {
  const q = query.trim().toLowerCase();
  return !!q && [card.code, `#${card.id}`, card.title, card.name, card.leadName ?? ''].some((s) => s.toLowerCase().includes(q));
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
