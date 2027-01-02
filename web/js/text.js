// 畫面上的句子怎麼組（不碰畫面、不讀真的時鐘；時間與時區都由呼叫端給）。
// 除了工作編號的對照表（setCodes），都是純函式：同樣的輸入一定得到同樣的字。

// 查表只認自己的鍵：後端給了 `constructor` 這類名字時，不會查到物件原型上的函式。
const own = (table, key) => (typeof key === 'string' && Object.hasOwn(table, key) ? table[key] : undefined);
// 時間要是 Date 表示得出的毫秒數（正負 8.64e15 以內）才算，其他當不知道。
const isTime = (ms) => Number.isFinite(ms) && Math.abs(ms) <= 8.64e15;

// 工作的內部數字 → 給人看的編號（82 → C1038）。後端組的句子（按鈕被拒的原因、停下的原因）寫的是內部數字，
// 畫面照這份換（withCodes）。source.js 每次收到整包就換一份，用的地方不用自己傳清單；測試用 setCodes([]) 清空。
let codeOf = new Map();
export function setCodes(jobs) {
  const pairs = (Array.isArray(jobs) ? jobs : []).filter((j) => Number.isSafeInteger(j?.id) && typeof j.code === 'string' && j.code);
  codeOf = new Map(pairs.map((j) => [j.id, j.code]));
}

// 接工作內部數字的指令動詞，跟後端 `store/codes.rs` 的 JOB_VERBS 同一份；接件號、塊號的（settle、discuss 這類）不換。
const JOB_VERBS = ['show', 'start', 'approve', 'reject', 'retry', 'give', 'drop', 'switch-back', 'switch', 'criteria', 'said', 'attach', 'detach', 'wait', 'hold-plan', 'edit', 'takeover', 'conclusion-seen'];
// 「工作 82」「foreman job show 82」；數字後面接英數字、或（可隔空白）接「件個次分秒天」的是在數東西，不換。
const JOB_NUMBER = new RegExp(`(工作 |foreman job (?:${JOB_VERBS.join('|')}) )(\\d+)(?![\\dA-Za-z]| *[件個次分秒天])`, 'g');
// 後端組的句子裡寫內部數字的地方換成編號，查不到的照原樣。只給程式組的句子用：使用者與 AI 寫的內文不要拿來過。
export function withCodes(text) {
  if (typeof text !== 'string' || !codeOf.size) return text;
  return text.replace(JOB_NUMBER, (all, lead, n) => {
    const code = codeOf.get(Number(n));
    return code ? `${lead}${code}` : all;
  });
}

// 只換第一行：停下的原文多半是程式寫的原因，第二行起常接 AI 寫的細節（見格式說明 failed 的 raw），只換第一行少改到別人的字。
// 換不乾淨的：AI 那格判不過時整段都是 AI 交的理由，第一行寫了「工作 <數字>」也會被換；分得出是誰寫的要後端多送欄位，這次不做。
export function withCodesFirstLine(text) {
  if (typeof text !== 'string') return text;
  const at = text.indexOf('\n');
  return at < 0 ? withCodes(text) : `${withCodes(text.slice(0, at))}${text.slice(at)}`;
}

const WEEKDAY = { Sun: '日', Mon: '一', Tue: '二', Wed: '三', Thu: '四', Fri: '五', Sat: '六' };

// 12/9（三）
export function dayLabel(ms, timeZone) {
  const parts = new Intl.DateTimeFormat('en-US', { timeZone, month: 'numeric', day: 'numeric', weekday: 'short' }).formatToParts(new Date(ms));
  const get = (t) => parts.find((p) => p.type === t)?.value;
  return `${get('month')}/${get('day')}（${WEEKDAY[get('weekday')] ?? '?'}）`;
}

// 「3 分鐘前」「2 小時前」「4 天前」；from 比 now 晚時當 0 分鐘，不寫負數；不是數字就寫「不知道多久前」。
export function ago(from, now) {
  if (!Number.isFinite(from) || !Number.isFinite(now)) return '不知道多久前';
  const min = Math.max(0, Math.floor((now - from) / 60000));
  if (min < 60) return `${min} 分鐘前`;
  const hr = Math.floor(min / 60);
  if (hr < 24) return `${hr} 小時前`;
  return `${Math.floor(hr / 24)} 天前`;
}

// 停用原因。WHY 是格式說明「按鈕」那節 `why` 表的第二份（format-sync 測試逐項比）；
// GLOBAL_WHY 是畫面自己判的三種（連不上、沒配對、按鈕沒開），不在格式裡。
export const WHY = {
  not_now: '這件現在不收這個動作',
  finished: '這件已經做完或放棄',
  in_progress: '這件有別的動作還在做',
  needs_pick: '還有沒選去處的',
  checks_running: '檢查還沒跑完',
  not_wired: '還沒接上',
};
export const GLOBAL_WHY = {
  offline: '連不上，先不能按',
  unpaired: '還沒配對，先不能按',
  buttons_off: '網頁按鈕沒開，先不能按',
};

// 連不上、沒配對時頁頂那條補的一句：會改東西的按鈕全停用，只在這裡寫一次，各列不再寫。
export const LOCKED_TEXT = '會改東西的按鈕先不能按，看東西照常。';

// 連不上時頁頂那條的最後一句：網頁是控制程式自己送的，分不出「控制程式停了」還是「你這邊的連線斷了」，兩種都寫。
// 服務名字不是 foreman 時這句照樣寫 foreman（連不上時問不到服務叫什麼）。
export const DOWN_HINT = '控制程式可能停了，看原因：在終端機下 systemctl --user status foreman；你從別台連進來的話，也可能是那條連線斷了。';

// 控制程式有回、但讀不到資料檔：它手上可能還留著完整的內容，一關就沒了，所以不能寫「可能停了」。
// 原因要寫：資料檔不在、壞了、跟程式的版本對不上都走這裡。
export function unreadableHint(raw) {
  const why = typeof raw === 'string' && raw ? `（原因：${raw}）` : '';
  return `控制程式還開著，但讀不到資料檔：先不要關控制程式、也不要換新版，請編輯器裡的 AI 照 README〈備份與還原〉處理。${why}`;
}

// 新工作選好去處之後那句的後半（左欄清單最上面那行、總表那列的結果字都用）。
export const UNDECIDED_WHERE = { place_this_week: '移到本週', place_later: '移到以後', place_drop: '移到放棄', job_merge_into: '先等 10 秒，到時才併進' };

export function whyText(code) {
  return own(WHY, code) ?? own(GLOBAL_WHY, code) ?? `現在不能按（${code}）`;
}

// 右上小燈旁的字。連不上時頁頂那條（sysLines 的 stale）開頭用同一個詞，兩處不會各說各的。
export function connText(up, stalled = false) {
  if (!up) return '連不上';
  return stalled ? '控制程式卡住了' : '連線正常';
}

// 系統橫條（頁頂下面，一則一行，由上往下）。每行 {kind, bold, text, refresh}：
// refresh 是右邊要不要放〔重新整理〕。view 是 source.load() 回的東西加上 versionChanged。
// timeZone 是「資料停在幾點」用的時區（跟畫面其他時刻同一個）。
export function sysLines(view, timeZone = 'Asia/Taipei') {
  const { transport, now, snapshot: s, error, versionChanged } = view;
  const unreadable = error?.kind === 'unreadable';
  if (!s) {
    const why = error?.kind === 'missing' ? `找不到「${error.name}」這份資料。` : unreadable ? unreadableHint(error.raw) : '連不上。';
    return [{ kind: 'no_data', bold: '拿不到資料。', text: why, refresh: true }];
  }
  const lines = [];
  if (transport !== 'up') {
    const bold = isTime(s.at) ? `${connText(false)}，資料停在 ${clock(s.at, timeZone)}（${ago(s.at, now)}）。` : `${connText(false)}，不知道資料停在幾點。`;
    lines.push({ kind: 'stale', bold, text: `剛才那段時間按的鈕可能沒送到。${LOCKED_TEXT}${unreadable ? unreadableHint(error.raw) : DOWN_HINT}`, refresh: true });
  }
  // 連得上、但控制程式從那個時間起沒動。不給 key，所以沒有〔收起〕：還停著時一定看得到。
  if (transport === 'up' && isTime(s.stalled_since)) {
    lines.push({ kind: 'stalled', bold: `${connText(true, true)}。`, text: `從 ${clock(s.stalled_since, timeZone)} 起沒動（${ago(s.stalled_since, now).replace('前', '前開始')}），工作都停在原地。你按的會先存好，等它恢復才往下做。這時畫面上的「AI 沒在跑」不準，先不要按〔重新開始〕。一直沒恢復，請編輯器裡的 AI 看一下。`, refresh: false });
  }
  if (s.buttons_open !== true) {
    lines.push({ kind: 'buttons_off', bold: '網頁按鈕沒開。', text: s.buttons_off_raw ?? '', refresh: false });
  }
  // 換新版沒換成、系統提醒：這兩種可以〔收起〕，key 認得是哪一則（種類加原文），收起後新來的另一則照樣攤開。
  if (s.upgrade_raw !== null && s.upgrade_raw !== undefined) {
    lines.push({ kind: 'upgrade', bold: '換新版沒換成。', text: s.upgrade_raw, refresh: false, key: `upgrade:${s.upgrade_raw}` });
  }
  // 格式外的那筆（不是物件、沒有 raw 原文）略過，不讓整排橫條畫不出來。
  const health = (Array.isArray(s.health) ? s.health : []).filter((x) => typeof x?.raw === 'string');
  for (const item of health) {
    lines.push({ kind: 'health', bold: '系統提醒：', text: item.link ? item.raw : `${item.raw}（${ago(item.since, now).replace('前', '前開始')}）`, refresh: false, key: `health:${item.raw}`, ...(item.link ? { link: item.link } : {}) });
  }
  if (versionChanged) {
    lines.push({ kind: 'web_version', bold: '網頁換新版了。', text: '重新整理才會用新的。', refresh: true });
  }
  return lines;
}

// ---- 總表用的句子 ----

// 幾分鐘、幾小時、幾天；from 比 now 晚時當 0。不是數字回 null（呼叫端不畫那一格）。
function span(from, now) {
  if (!isTime(from) || !isTime(now)) return null;
  const min = Math.max(0, Math.floor((now - from) / 60000));
  if (min < 60) return `${min} 分鐘`;
  const hr = Math.floor(min / 60);
  if (hr < 24) return `${hr} 小時`;
  return `${Math.floor(hr / 24)} 天`;
}

// 「3 小時」：從 from 到 now 過了多久；不是數字回 null。
export const lasted = (from, now) => span(from, now);

// 「等了 3 小時」
export function waited(since, now) {
  const s = span(since, now);
  return s === null ? null : `等了 ${s}`;
}

// 「3 分鐘沒動」
export function idle(at, now) {
  const s = span(at, now);
  return s === null ? null : `${s}沒動`;
}

// 為什麼現在沒去叫 AI（`ai.blocked.why`）→ 列上的標籤字。格式說明「### `ai`」那段 `why` 的第二份（format-sync 測試比代號）。
// 額度擋住的會自己接著做，寫〔等額度〕；電腦忙、或前一件剛起，也會自己接著做，寫〔等電腦〕〔等前一件〕；這台有別的本機檢查在跑，跑完就換這件，寫〔等這台的檢查〕（握著的那條可能卡住時也是這個標籤，卡片另寫看原因）；你在編輯器開著那段對話，關掉就接著做，寫〔等你關對話〕；其他是少了東西、要人補，寫〔沒起 AI〕。
export const BLOCKED_LABEL = {
  quota: '等額度',
  quota_unknown: '等額度',
  quota_near: '等額度',
  busy: '等電腦',
  queued: '等前一件',
  local_checks: '等這台的檢查',
  local_checks_stuck: '等這台的檢查',
  no_age_gate: '沒起 AI',
  claude_unverified: '沒起 AI',
  editor_open: '等你關對話',
  bad_guard: '沒起 AI',
  bad_handbook: '沒起 AI',
  bad_handbook_part: '沒起 AI',
};
export const blockedLabel = (why) => own(BLOCKED_LABEL, why) ?? '沒起 AI';

// 額度用量那段的名字：five_hour「5 小時」、seven_day「7 天」，其他照原值。
export const SPAN_LABEL = { five_hour: '5 小時', seven_day: '7 天' };
export const spanLabel = (span) => own(SPAN_LABEL, span) ?? String(span ?? '');

// 幾點重算、停到幾點：跟 now 同一天寫「13:00」，其他天寫「12/12（六）13:00」。
export function whenLabel(ms, now, timeZone) {
  if (!isTime(ms)) return '時間不明';
  const t = hourMin(ms, timeZone);
  if (t === '時間不明') return t;
  return isTime(now) && dayLabel(ms, timeZone) === dayLabel(now, timeZone) ? t : `${dayLabel(ms, timeZone)}${t}`;
}

// 左欄額度幾點重算：同一天寫「13:00」，別天只寫「12/12（六）」（左欄窄，7 天那段幾點重算差幾小時不影響判斷）。
export function resetLabel(ms, now, timeZone) {
  if (!isTime(ms)) return '時間不明';
  return isTime(now) && dayLabel(ms, timeZone) === dayLabel(now, timeZone) ? hourMin(ms, timeZone) : dayLabel(ms, timeZone);
}

// 「13:00 重算」「12/12（六）重算」：時刻後面空一格，全形括號後面不空。原本首頁左欄與新面板頁尾共用。
export function resetText(at, now, timeZone) {
  const t = resetLabel(at, now, timeZone);
  return `${t}${/\d$/.test(t) ? ' ' : ''}重算`;
}

// 畫面上跟著時間走的字（元素帶 data-ago 與 data-ago-kind）→ 組句子的函式。main.js 每 30 秒照這張表只換這些字。
export const AGO = { waited, idle };

// 「沒動」從哪個時間算：最後一次有輸出、這一輪開始，取比較晚的那個。重新開始後新一輪還沒輸出時，
// last_output_at 還是上一輪的，只看它會把剛開始的寫成「8 小時沒動」（格式說明「### `ai`」）。
export function idleFrom(ai) {
  const times = [ai?.last_output_at, ai?.run_started_at].filter(isTime);
  return times.length ? Math.max(...times) : null;
}

// 「12/11 09:00」（24 小時制，照給的時區）
export function clock(ms, timeZone) {
  if (!isTime(ms)) return '時間不明';
  let parts;
  try {
    parts = new Intl.DateTimeFormat('en-US', { timeZone, month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).formatToParts(new Date(ms));
  } catch {
    return '時間不明'; // 不認得的時區
  }
  const get = (t) => parts.find((p) => p.type === t)?.value;
  return `${get('month')}/${get('day')} ${get('hour')}:${get('minute')}`;
}

// 等你的十七類加 other 的字。格式說明 `you.kind` 表的第二份（format-sync 測試比代號）。
export const KIND_LABEL = {
  choose: '選一個',
  confirm_direction: '方向確認',
  confirm_start: '等你開始',
  approve_plan: '核准計畫',
  missing_fact: '補資料',
  mockup: '看示意圖',
  first_take: '看 AI 的回覆',
  conclusion: '看結論',
  scope: '超出小修範圍',
  ci_files: '推上去前看一眼',
  child_cancelled: '子工作被取消',
  all_done: '全部結束',
  failed: '失敗了',
  unreadable: '讀不出來',
  revision: '改版報告',
  merge: '合併',
  report: '看回報',
  by_hand: '要你親手做',
  other: '等你處理',
};

// `you.other` 認得的兩種，直接寫白話句；不認得的寫「等你處理（代號）」。格式說明 `you.other` 那段的第二份（format-sync 測試比）。
export const OTHER_LABEL = {
  gate_unknown: 'AI 停在一個要你點頭的地方，但沒說是什麼事',
  after_cancelled: '這件原本要等的那件被取消了，還要做嗎？',
};
// 停著等你看 AI 回覆（first_take）那張卡的字：討論（進度條是討論那種）與量測、寫文件用同一張卡、同兩顆按鈕，只有字不同。
// `noteSeen`：步驟表後面還有看結論那一關（後端標 `detail.shows_conclusion`）時的說明。看結論（conclusion）也用這張卡，字另一組。
const TAKE_TOPIC = { says: 'AI 的看法', ok: '談完了', back: '回一句', box: '回 AI 一句', hint: '想問什麼、哪裡不同意？寫了按〔回一句〕', note: '〔談完了〕按兩下才送出；AI 會寫下結論就收掉，要接著談得另開一件。', noteSeen: '〔談完了〕按兩下才送出；AI 會寫下結論，再停下等你看過才收掉。', send: '送出後它接著回你，跟按〔回一句〕一樣' };
const TAKE_WORK = { says: 'AI 的說明', ok: '可以', back: '退回重做', box: '哪裡要改', hint: '哪裡要改？寫了按〔退回重做〕', note: '〔可以〕按兩下才送出；AI 會寫下結論就收掉，要再改得另開一件。', noteSeen: '〔可以〕按兩下才送出；AI 會寫下結論，再停下等你看過才收掉。', send: '送出後它照著重做，跟按〔退回重做〕一樣' };
const CONCLUSION = { ok: '收掉', back: '退回重寫', box: '哪裡要改', hint: '哪裡要改？寫了按〔退回重寫〕', send: '送出後它會整份重寫、變下一版；要收掉請按〔收掉〕，還沒有那顆就先在編輯器看過' };
export function takeWords(job) {
  const d = job?.you?.detail;
  if (job?.you?.kind === 'conclusion') return { ...CONCLUSION, says: Number.isFinite(d?.n) ? `結論（第 ${d.n} 版）` : '結論' };
  const say = job?.progress?.track === 'topic' ? TAKE_TOPIC : TAKE_WORK;
  return d?.shows_conclusion === true ? { ...say, note: say.noteSeen } : say;
}
// 看結論那張卡按鈕旁邊的說明：這一版給你看過沒有（AI 在編輯器裡記的，連它記的那句話一起印），還有沒有你說了、AI 沒讀到的話。
// chat 是面板的對話；還沒抓到就先不寫那句。
export function conclusionNotes(job, chat, tz) {
  const seen = job?.you?.detail?.seen;
  const out = [seen && job.buttons?.B95
    ? `這一版在編輯器裡給你看過（${clock(seen.at, tz)}，AI 記下你說：「${seen.said}」）。〔收掉〕按兩下才送出，要接著談得另開一件。`
    : `還不能收掉：在編輯器的對話貼「接手 ${job.code ?? job.id}」，AI 會把這份結論給你看；你說可以之後，這裡才有〔收掉〕。`];
  if (listOf(chat).some((m) => m.who === 'you' && m.read === false && m.settled !== true)) out.push(unreadText(job));
  return out;
}

// 停在九種關卡、AI 沒寫在問什麼（asks 是 null）時那句：關卡是流程本來就要你點頭的地方，不是出事。
// 格式說明 `asks` 那格的第二份（format-sync 測試逐句比）。
export const GATE_SAY = {
  confirm_direction: '方向寫好了，等你確認',
  confirm_start: '要改什麼寫好了，等你按開始',
  mockup: '示意圖畫好了，等你看',
  approve_plan: '計畫寫好了，等你核准',
  first_take: 'AI 寫好了，等你看',
  conclusion: '結論寫好了，等你看過才收掉',
  scope: '超出小修範圍，先停下了',
  ci_files: '改到 GitHub 自動跑的設定，推上去前等你看',
  merge: '做完了，等你決定要不要合併',
};
// 其他等你、沒寫在問什麼（asks 是 null）時那句。格式說明 `asks` 那格的第二份（format-sync 測試比）。
export const NO_ASKS = 'AI 停下來了，沒寫原因；打開摘要看它做到哪';

// 現在能選的是哪一題：第一題不在 held（選了、還在等 10 秒）的；全部都在等、或沒有題目是 null。
// 固定取第一題的話，會把這題的選項送給 check 指的另一題。見格式說明「held」。
const listOf = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
export function askedQuestion(job) {
  const held = new Set(listOf(job?.held).map((x) => x.question));
  return listOf(job?.you?.detail?.questions).find((q) => !held.has(q.id)) ?? null;
}

// 選了某題的選項、還在等 10 秒才送出的那幾筆（見格式說明「held」），照送出時間排；〔併進〕那筆不算。
export const answerHeld = (job) => listOf(job?.held).filter((x) => x.action === 'question_answer' && Number.isFinite(x.until)).sort((a, b) => a.until - b.until);

// 那一筆選的是哪題的哪個選項：{pick, question}；題目或選項找不到（整包跟 held 對不上）寫退路字，不寫代號。
export function answerLine(job, x) {
  const q = listOf(job?.you?.detail?.questions).find((t) => t.id === x?.question);
  const o = listOf(q?.options).find((t) => t.key === x?.input?.key);
  const text = (v, fallback) => (typeof v === 'string' && v.trim() ? v : fallback);
  return { pick: text(o?.text, '你選的那個'), question: text(q?.text, '你選的那題') };
}

// 倒數字：「8 秒後送出」；時間到了、後端還沒送出時寫「正在送出」。
export function answerLeft(until, now) {
  const left = Math.ceil((until - now) / 1000);
  return left > 0 ? `${left} 秒後送出` : '正在送出';
}

// 這件有沒有任何一筆在等 10 秒（題目或〔併進〕都算）：有就要每秒更新倒數字。
export const hasHeld = (job) => listOf(job?.held).some((x) => Number.isFinite(x.until));

// 畫面上要寫的那題：現在能選的那題；全部都在等時是最後選的那題（標題才不會退回「沒寫原因」）；沒有題目是 null。
export function shownQuestion(job) {
  const q = askedQuestion(job);
  if (q) return q;
  const last = answerHeld(job).at(-1);
  return last ? listOf(job?.you?.detail?.questions).find((t) => t.id === last.question) ?? null : null;
}

// 對話輸入框裡的提示：有題目沒答時，打的一句先存著，不會叫醒 AI。
// 〔對話〕輸入框的提示：送出之後會怎樣，照後端算好的 `ai.chat_mode`（格式說明「### `ai`」），畫面不自己猜。
// 只有 AI 那一格失敗停下（retry、retry_review）送出會重新開始；其他停著的時候只是存著，不承諾之後一定會再叫 AI。
// 沒在審查時存著的（program、later）寫「審查與拍圖的 AI 除外」，不寫「會改的 AI」：合併在跑時說的，是交給合併後交接的 AI，它也不改檔。
// 停在審查或拍改完的畫面那一格的兩種（reviewing、retry_review）在合併之前，照寫交給會改的 AI。
export const CHAT_MODES = ['live', 'reviewing', 'retry', 'retry_review', 'asked', 'program', 'reply', 'wake', 'later'];
const NOT_DONE = '還沒有 AI 照做';
const LATER = '先存著，之後叫 AI 時帶給它，審查與拍圖的 AI 除外；這件之後不一定會再叫 AI';
// 停在合併那張卡：後端給的是 later，跟停在核准計畫同一個，要看停的是哪一種。
const atMerge = (job) => job?.you?.kind === 'merge';
export function chatHint(job) {
  const mode = job?.ai?.chat_mode;
  // 審查與拍圖的 AI 問的題也算：選了之後是它接著做，它不收這句，不能寫「選了之後帶給它」。
  if (mode === 'reviewing') return '打字給這件的 AI；現在這一步的 AI 不改檔。先存著，之後交給會改的 AI；到合併還沒人照做，會停下給你看';
  // 題目全選了、還在等 10 秒時後端仍給 asked（題目還沒真的答掉）：先看題目，不然會叫你去選已經選了的題。
  if (askedQuestion(job)) return '打字給這件的 AI；有題目還沒選，選了之後才會帶給它';
  if (listOf(job?.you?.detail?.questions).length) return '打字給這件的 AI；等你選的送出後一起帶給它';
  if (mode === 'asked') return '打字給這件的 AI；有題目還沒選，選了之後才會帶給它';
  switch (mode) {
    case 'live':
      return job?.ai?.blocked ? '打字給這件的 AI；它還沒起來，先存著，它起來時帶給它' : '打字給這件的 AI；它在做，做完手上這步會讀到';
    case 'retry':
      return '打字給這件的 AI；送出後會重做，帶著這句';
    case 'retry_review':
      return '打字給這件的 AI；送出後會重做這一步；它不改檔，這句先存著，之後交給會改的 AI';
    case 'reply':
      return `打字給這件的 AI；${takeWords(job).send}`;
    case 'program': {
      const d = job?.you?.detail;
      // 停在合併那格：〔送回去修〕只會先回去重看檢查，這句先送出（變成「還沒有 AI 照做的話」）才會直接交給寫程式的 AI。PR 已經合掉的不會再交給 AI，不寫。
      const back = typeof d?.send_back_to !== 'string' || (d.at_merge === true && job.pr?.state === 'merged') ? ''
        : d.at_merge === true ? '。要它照著改，先送出這句，再按〔送回去修〕，會直接交給寫程式的 AI'
          : '。要它照著改，按〔送回去修〕並寫一句';
      return `打字給這件的 AI；這一格沒有 AI，${LATER}${back}`;
    }
    // 統籌工作：你說了話，控制程式就會叫一次 AI 起來看。
    case 'wake':
      return '打字給這件的 AI；先存著，AI 下次起來看這件時會讀到';
    default:
      if (atMerge(job)) return '打字給這件的 AI；先存著。要它照著改，按〔退回去修〕，會一起帶給寫程式的 AI';
      return `打字給這件的 AI；${LATER}`;
  }
}

// 你說的那句 AI 還沒讀到時，那句下面的一行：照這件現在的 `ai.chat_mode` 寫它什麼時候會讀到。讀不出來的工作不寫（回 null）。
export function unreadText(job) {
  switch (job?.ai?.chat_mode) {
    case 'live':
      return job?.ai?.blocked ? '先存著，它起來時帶給它' : '已送到，它做完手上這步會看到';
    case 'retry':
      return '已送到，重做時會帶給它';
    case 'reviewing':
    case 'retry_review':
      return '還沒送到：這一步的 AI 不收，之後交給會改的 AI';
    case 'asked':
      return '還沒送到：選了之後才會帶給它';
    // 它交了回覆之後才到的那句：等你按哪一顆都會帶。
    case 'reply':
      if (job.you?.kind === 'conclusion') return '還沒送到：按〔退回重寫〕時一起帶給它；直接按〔收掉〕就不會有 AI 讀到';
      return `還沒送到：按〔${takeWords(job).back}〕或〔${takeWords(job).ok}〕時一起帶給它`;
    case 'wake':
      return '還沒送到：AI 下次起來看這件時會讀到';
    case 'program':
    case 'later':
      if (atMerge(job)) return `${NOT_DONE}：要改就按〔退回去修〕，會一起帶給寫程式的 AI`;
      // 停在合併那格、按下去就會合進去的：那張卡上是〔送回去修〕。
      if (waitingWords(job).length && typeof job?.you?.detail?.send_back_to === 'string') return `${NOT_DONE}：要改就按〔送回去修〕，會一起帶給寫程式的 AI`;
      return '還沒送到：之後叫 AI 時帶給它，審查與拍圖的 AI 除外';
    default:
      return ['done', 'dropped'].includes(job?.place) ? '沒送到：這件已經結束' : null;
  }
}

// 一列第一行的粗字：等你的寫它在問什麼（各類有例外；七種關卡沒寫時寫那關的固定句），其他寫標題。
// 補資料寫「要你補一項：」接它問的那句（asks），沒有問句才接資料名（fact）：資料名是步驟表裡的代號（例如 ui），使用者看不懂。
export function headline(job) {
  const y = job?.you;
  const title = typeof job?.title === 'string' ? job.title : `#${job?.id}`;
  if (!y || typeof y.kind !== 'string' || !['needs_you', 'snoozed', 'failed'].includes(job.state)) return title;
  const d = y.detail ?? {};
  switch (y.kind) {
    case 'missing_fact':
      return `要你補一項：${y.asks ?? d.fact ?? '一項資料'}`;
    case 'child_cancelled':
      return Number.isFinite(d.count) ? `${d.count} 件子工作被取消了，剩下的要照樣做完嗎？` : '有子工作被取消了，剩下的要照樣做完嗎？';
    case 'all_done':
      return `底下${Number.isFinite(job.children?.total) ? ` ${job.children.total} 件` : '的工作'}都結束了，要結束「${title}」嗎？`;
    case 'unreadable':
      return '這條讀不出來';
    case 'by_hand':
      if (d.local_update) return `合併好了，但你電腦上的 ${d.local_update.repo} repo 沒跟著更新`;
      break;
    case 'choose': {
      // 一定跟選項同一題；asks 是 AI 另外寫的一句，可能還停在前一題。全部都在等時寫最後選的那題。
      const q = shownQuestion(job);
      if (typeof q?.text === 'string' && q.text.trim()) return q.text;
      break;
    }
    case 'other':
      return own(OTHER_LABEL, y.other) ?? `等你處理（${typeof y.other === 'string' ? y.other : '沒寫種類'}）`;
    default:
      if (!own(KIND_LABEL, y.kind)) return `等你處理（${y.kind}）`;
  }
  return y.asks ?? stoppedBecause(job) ?? own(GATE_SAY, y.kind) ?? NO_ASKS;
}

// 失敗了、AI 沒寫在問什麼，但 detail.raw 有字：是控制程式自己停下的（檢查時好時壞、逾時這類），
// 列上寫「停下了：」接原文第一行（最多 60 字），不說 AI 沒寫原因。見格式說明 `asks` 那格。
export const STOPPED_MAX = 60;
export function stoppedBecause(job) {
  if (job?.you?.kind !== 'failed') return null;
  const first = typeof job.you.detail?.raw === 'string' ? withCodesFirstLine(job.you.detail.raw).split('\n').map((l) => l.trim()).find(Boolean) : null;
  if (!first) return null;
  // 照一個個字切（表情符號這類兩格的字不切壞）。
  const chars = Array.from(first);
  return `停下了：${chars.length > STOPPED_MAX ? `${chars.slice(0, STOPPED_MAX).join('')}…` : first}`;
}

// 〔併進〕按了、還在等 10 秒的那一筆（見格式說明「held」）；沒有是 null。
export const mergeHeld = (job) => listOf(job?.held).find((x) => x.action === 'job_merge_into' && Number.isFinite(x.until)) ?? null;

// 那一筆的字：「8 秒後併進「門市頁加上營業時間」」；時間到了、後端還沒送出時寫「正在併進…」。
export function heldText(until, now, into) {
  const left = Math.ceil((until - now) / 1000);
  return left > 0 ? `${left} 秒後併進「${into}」` : `正在併進「${into}」`;
}

// 另一個 AI 在查停下原因（state 是 checking）那件的字：新面板的卡與原本首頁在做組那一列共用。
export const CHECKING_SAY = '另一個 AI 在查停下的原因';
// 「最晚 18:14 有結果」（不是今天的前面接日期）；後端沒給最晚幾點回 null，不畫。
export function checkingDue(job, now, tz) {
  const due = job.you?.detail?.checkup?.due_at;
  return Number.isFinite(due) ? `最晚 ${whenLabel(due, now, tz)} 有結果` : null;
}

// 畫面要在什麼時候自己補抓一次整包：最早那個還沒到的〔併進〕送出時間、晚點提醒時間，或另一個 AI 查停下原因的最晚時間；都沒有是 null。
// 晚點提醒到期沒有寫入，後端不會通知；整包平常 2 分鐘才補抓，不補的話最晚晚 2 分鐘才回到等你區。
export function nextDue(snapshot, now) {
  let at = null;
  for (const j of listOf(snapshot?.jobs)) {
    // 另一個 AI 在查停下原因的（checking）：到了最晚幾點還沒結果，後端會改成 failed 列給你。
    const checking = j.state === 'checking' ? j.you?.detail?.checkup?.due_at : null;
    const times = [...listOf(j.held).map((x) => x.until), j.snooze?.until, j.card?.wait?.until, checking];
    for (const t of times) if (Number.isFinite(t) && t > now && (at === null || t < at)) at = t;
  }
  return at;
}

// 那個時間到了要重抓一次整包，還要等幾毫秒。setTimeout 超過約 24.8 天會變成馬上到點、一直重抓，所以最多先等一天，到了再算一次。
const DUE_SLACK_MS = 1_000;
export const dueDelay = (at, now) => Math.min(at - now + DUE_SLACK_MS, 86_400_000);

// 使用者設的等待（`card.wait`）寫成一句。條件到了卻還沒開始的，接著寫被什麼擋著。
export const HELD_BY = {
  pace: '用量超過每天進度，降下來就自己開始',
  pace_turn: '剛開始了別件，下一次讀到用量就輪到它',
  pace_unknown: '讀不到用量，先不自己開始',
  switch: '自動開始關著，要你按〔不再等待〕',
};
export function waitText(w, timeZone) {
  const what = typeof w.what === 'string' && w.what.trim() ? w.what.trim() : '';
  const base = {
    outside: `等${what || '外部回覆'}`, notice: `等到${what || '你通知'}`, date: isTime(w.until) ? `等到 ${monthDay(w.until, timeZone)}` : '等到指定的日期',
    job: `等「${w.job?.title ?? (w.job ? `#${w.job.id}` : '另一件')}」做完`,
  }[w.kind] ?? '等條件到';
  const held = own(HELD_BY, w.held_by);
  return `${typeof w.picked === 'string' && w.picked ? `你選了「${w.picked}」，` : ''}${base}。${held ? `條件到了，${held}。` : ''}`;
}

// 在等什麼：「等「A」做完，等到 12/11 09:00。」；null 是「馬上接著走。」。使用者設了等待的（wait 有值）照那一筆寫。
// yours：剩下的事裡要使用者決定的幾件；跟總數不同時一起寫，兩個數字才不會像算錯。
export function waitsText(w, timeZone, wait = null, yours = 0) {
  if (wait) return waitText(wait, timeZone);
  if (!w) return '馬上接著走。';
  if (w.leftovers > 0) return `還有 ${w.leftovers} 件剩下的事沒處理${yours > 0 && yours < w.leftovers ? `，其中 ${yours} 件要你決定` : ''}。`;
  if (w.leftovers === -1) return '沒有交過剩下的事清單，要你看過再核准。';
  // 停在收尾、剩事都處理完、還差交代或還在談（沒交代的要先補，兩種都有時寫這句）。
  if (w.settled?.left > 0) return `${w.settled.left} 件談定的事還沒交代（${w.settled.first}${w.settled.left > 1 ? '…' : ''}）。`;
  if (w.settled?.talking > 0) return `還有 ${w.settled.talking} 件還在談（${w.settled.first}${w.settled.talking > 1 ? '…' : ''}）。`;
  const parts = [];
  const jobs = (Array.isArray(w.jobs) ? w.jobs : []).filter((j) => j && typeof j === 'object');
  if (jobs.length) parts.push(`等${jobs.map((j) => `「${typeof j.title === 'string' ? j.title : `#${j.id}`}」`).join('、')}做完`);
  if (isTime(w.until)) parts.push(`等到 ${clock(w.until, timeZone)}`);
  return parts.length ? `${parts.join('，')}。` : '馬上接著走。';
}

// 「子線做完 1／共 3」
export function childLine(children) {
  if (!children || !Number.isFinite(children.total)) return null;
  return `子線做完 ${children.done ?? 0}／共 ${children.total}`;
}

// 統籌工作底下的件數（小條旁邊那句）：還有沒結束的「2／5 件結束」，全部結束「做完 3・放棄 1」（是 0 的那半不寫）；一件都沒有是 null。
export function kidsText(children) {
  if (!children || !(children.total > 0)) return null;
  const { done = 0, cancelled = 0, total } = children;
  if (done + cancelled < total) return `${done + cancelled}／${total} 件結束`;
  return [done ? `做完 ${done}` : null, cancelled ? `放棄 ${cancelled}` : null].filter(Boolean).join('・');
}

// AI 的判斷下面那行時間：什麼時候看的、幾點再看（過了、不在本週、移回本週還沒按開始的，都不會照那時間看，不寫）；
// 全部結束、但它還沒看到最後一件的，註明這段判斷是舊的。
export function judgedWhen(job, judged, now, timeZone) {
  const again = judged.next_at > now && job.place === 'this_week' && job.state !== 'not_started' ? `，${clock(judged.next_at, timeZone)} 再看一次` : '';
  return `${clock(judged.at, timeZone)} 看的${again}${job.you?.kind === 'all_done' && judged.stale === true ? '（最後一件結束前看的）' : ''}`;
}

// 進度格兩種：格式說明「`progress`」那節的第二份（format-sync 測試比）。
export const TRACKS = {
  work: ['計畫', '核准', '實作', '審查', '合併'],
  topic: ['查資料', '初步看法', '定結論'],
};

// 停在哪一格：「停在「實作」」；沒有進度格是 null。暫停清單與暫停那張卡共用。
export function stoppedText(job) {
  const p = job?.progress;
  const names = typeof p?.track === 'string' && Object.hasOwn(TRACKS, p.track) ? TRACKS[p.track] : null;
  return names && Number.isInteger(p.at) && p.at >= 0 && p.at < names.length ? `停在「${names[p.at]}」` : null;
}

// PR 五種狀態：字與顏色（等檢查黃、可以合綠、已合併藍、草稿與已關灰）。格式說明欄位表 `pr` 那列的第二份。
export const PR_STATES = {
  checking: { text: '等檢查', cls: 'y' },
  mergeable: { text: '可以合', cls: 'g' },
  merged: { text: '已合併', cls: 'm' },
  draft: { text: '草稿', cls: 'x' },
  closed: { text: '已關', cls: 'x' },
};

// 列上的 PR 號：{text, cls, title}。草稿與已關把狀態字寫出來，其他只寫號碼、狀態放顏色與滑過的說明。
export function prText(pr) {
  if (!pr || !Number.isFinite(pr.number)) return null;
  const known = own(PR_STATES, pr.state);
  const s = known ?? { text: typeof pr.state === 'string' ? pr.state : '狀態不明', cls: 'x' };
  const quiet = s.cls === 'x' || !known;
  return { text: quiet ? `#${pr.number} ${s.text}` : `#${pr.number}`, cls: s.cls, title: `PR #${pr.number}：${s.text}` };
}

// PR 裡別人推的提交分兩種：`seen` 是真的已經收進來、另一個 AI 審過；其他（沒寫的也算）都當沒審過。
// 只有沒審過的 AI 改不到、要提醒；審過的跟這件自己的改動一樣。
export const othersOf = (job, seen) => listOf(job?.pr?.others).filter((c) => (c.seen === true) === seen);
export const unseenOf = (job) => othersOf(job, false);

// 「別人推的」那格的一句：收進來審過的有幾個。
export const seenText = (n) => `PR 裡有 ${n} 個提交不是控制程式推的，已經收進來、跟這件一起審過`;

// 「沒審過」那格的兩句：有幾個、按下去會怎樣。how：card 合併卡（審查寫在下面）、press 失敗卡只缺你按〔合併〕、ahead 先勾〔檢查過了就自己合〕。
export function unreviewedText(n, how, go = '合併') {
  const these = n > 1 ? `這 ${n} 個` : '這個';
  const review = how === 'card' ? '下面寫的審查' : '程式審查';
  const when = how === 'ahead' ? '勾了〔檢查過了就自己合〕，合之前會先查' : `按〔${go}〕後會先查`;
  return [
    `PR 裡有 ${n} 個提交不是控制程式推的，沒審過`,
    `${review}沒看過${these}，要不要合請先點開看。${when}裡面有沒有金鑰，再看一次 GitHub 的自動檢查；有一樣沒過，或${these}還要收進來重審，就不會直接合，會寫是為什麼。`,
  ];
}

// 晚點提醒放到什麼時候：「已放到 12/9 17:00」或「有新動靜再說」。
export function snoozeText(snooze, timeZone) {
  if (snooze?.on_news === true) return '有新動靜再說';
  if (isTime(snooze?.until)) return `已放到 ${clock(snooze.until, timeZone)}`;
  return '晚點提醒';
}

// ---- 每週功能用的句子 ----

// 回顧選的去處：按鈕上的字（格式說明工作欄位 `review_pick` 那列的第二份，format-sync 測試比代號）。
export const REVIEW_PICK = { keep: '下週繼續', later: '以後', paused: '暫停', dropped: '放棄' };

// 選了之後按鈕後面寫的結果字；還沒選是「還沒選去處」。
export function pickResult(to) {
  if (to === null || to === undefined) return '還沒選去處';
  const known = { keep: '留在本週', later: '移到「以後」', paused: '移到「暫停」', dropped: '放棄' };
  return own(known, to) ?? `選了 ${to}`;
}

// 早會稿每段的三小段（`standup.lines` 的 `part`，順序就是畫的順序）。
export const STANDUP_PART = { done: '昨天做完', doing: '現在在做', you: '今天等我處理' };

// 記下的事從哪來（`notes` 的 `source`）。
export const NOTE_SOURCE = { mine: '你記的', said: '你說過還沒說定的', stream: '主線底下記著的' };

// 檢討與試行兩種（`checks` 的 `kind`）。
export const CHECK_KIND = { suggestion: '檢討建議', rule: '新擋下試行' };

// 試行規則的 B47 七個動作的按鈕字（格式說明動作表 B47 那幾列的第二份，format-sync 測試比）。
export const RULE_LABEL = {
  rule_enforce: '打開，開始擋',
  rule_observe_more: '再記錄',
  rule_retire: '停掉',
  rule_ack: '知道了',
  rule_keep: '留著',
  rule_reenforce: '恢復，照擋',
  rule_fix_line: '開一條線改判法',
};

// 「12/12」
export function monthDay(ms, timeZone) {
  const c = clock(ms, timeZone);
  return c === '時間不明' ? c : c.split(' ')[0];
}

function hourMin(ms, timeZone) {
  const c = clock(ms, timeZone);
  return c === '時間不明' ? c : c.split(' ')[1];
}

// 「12/7～12/11」
export function weekRange(start, end, timeZone) {
  return `${monthDay(start, timeZone)}～${monthDay(end, timeZone)}`;
}

const COUNT_WORD = { 1: '一', 2: '兩', 3: '三' };

// 規劃中那句，拆成 {lead, strong, tail}（strong 是要粗體的那段，可能是 null）。line 是 week.js planLine 的結果。
// 「12/7～12/11 這週排了 6 件；過去三週平均做完 5 件，多了 1 件。」
export function planSentence(line, timeZone) {
  if (!line) return { lead: '這週的資料還沒有。', strong: null, tail: '' };
  const head = `${weekRange(line.start, line.end, timeZone)} 這週排了 ${line.planned} 件`;
  if (line.avg === null) return { lead: `${head}。`, strong: null, tail: '' };
  const weeks = COUNT_WORD[line.weeks] ?? ` ${line.weeks} `;
  const lead = `${head}；過去${weeks}週平均做完 ${line.avg} 件，`;
  if (line.diff > 0) return { lead, strong: `多了 ${line.diff} 件`, tail: '。' };
  if (line.diff < 0) return { lead, strong: `還排得下 ${-line.diff} 件`, tail: '。' };
  return { lead, strong: '剛好', tail: '。' };
}

// 規劃中「上週沒選去處」沒選完時那行黃字；都選了回 null。
export function unpickedNote(line) {
  if (!line || !line.unpicked) return null;
  const you = line.unpickedYou ? `（其中 ${line.unpickedYou} 件在等你組）` : '';
  return `「上週沒選去處」還有 ${line.unpicked} 件沒選，選完才能全部開始。${you}`;
}

// 回顧中那句，拆成 {lead, strong, tail}。
// 「12/7～12/11 這週做完 2 件、沒做完 5 件。還有 3 件沒選去處，選完才能收工。」
export function reviewSentence(line, timeZone) {
  if (!line) return { lead: '這週的資料還沒有。', strong: null, tail: '' };
  const lead = `${weekRange(line.start, line.end, timeZone)} 這週做完 ${line.done} 件、沒做完 ${line.notDone} 件。`;
  if (line.unpicked > 0) return { lead, strong: `還有 ${line.unpicked} 件沒選去處`, tail: '，選完才能收工。' };
  return { lead: `${lead}都選了去處，可以收工。`, strong: null, tail: '' };
}

// 早會稿那行的小字：「9 句，08:00 自動寫好」；今天還沒寫好是「今天的還沒寫好」。句數不算拿掉的。
export function standupHead(standup, timeZone) {
  if (!standup || typeof standup !== 'object') return '今天的還沒寫好';
  const n = (Array.isArray(standup.lines) ? standup.lines : []).filter((l) => l && l.dropped !== true).length;
  return `${n} 句，${hourMin(standup.at, timeZone)} 自動寫好`;
}

// 目標底下那行：「做完 1／共 2」
export function goalDone(c) {
  return `做完 ${c?.done ?? 0}／共 ${c?.total ?? 0}`;
}

// 「上週沒選去處」組名後面：「（1 件已選、1 件還沒選）」。
export function leftoverCounts(picked, notPicked) {
  if (!notPicked) return '（都選了）';
  if (!picked) return `（${notPicked} 件都還沒選）`;
  return `（${picked} 件已選、${notPicked} 件還沒選）`;
}

// ---- 按鈕送出後的結果字 ----

// 做不了五種原因的字。格式說明「### 做不了」表的第二份（format-sync 測試比代號，前四句比原文）；
// failed 的原因在 raw，自己寫一句接原文。
export const REFUSED = {
  not_now: '這件現在的狀態不收這個動作',
  finished: '這件已經做完或放棄',
  in_progress: '這件有別的動作還在做',
  buttons_off: '後端的網頁按鈕沒開',
  failed: '照步驟表算出來做不了：',
};
export const DOWN_TEXT = '沒成功：連不上，這次可能沒送到';
// 送按鈕收到「沒配對」時那顆旁邊的字。格式說明「送出與回應」表「沒配對」那列的第二份（web-check 從表讀來比）。
export const UNPAIRED_TEXT = '沒成功：這個瀏覽器的配對失效了，在頁頂輸入配對碼後再按';

// 配對沒成功的四種代號 → 配對列上那句。格式說明「### 配對」表的第二份（format-sync 測試比代號與原文）。
export const PAIR_FAIL = {
  bad_code: '沒成功：配對碼不對，看你剛才在終端機取的那 8 位數',
  code_used: '沒成功：這組配對碼已經配過別的瀏覽器，要再配就在終端機再取一次碼',
  buttons_off: '沒成功：網頁按鈕沒開，先在終端機下 foreman web pair',
  locked: '沒成功：配對碼猜錯太多次，先不收新的配對；在終端機再取一次碼',
};

// 配對的回應換成 {ok, text}：成功 text 是空字串；格式外的當後端出錯。
export function pairText(reply) {
  if (!reply || typeof reply !== 'object' || typeof reply.ok !== 'boolean') return { ok: false, text: '沒成功：後端出錯：回應看不懂' };
  if (reply.ok) return typeof reply.key === 'string' && reply.key ? { ok: true, text: '' } : { ok: false, text: '沒成功：後端出錯：沒給鑰匙' };
  const known = own(PAIR_FAIL, reply.error);
  if (known) return { ok: false, text: known };
  const raw = typeof reply.raw === 'string' ? reply.raw : '';
  return { ok: false, text: `沒成功：後端出錯：${raw || `看不懂的回應（${reply.error}）`}` };
}

// 一個回應換成結果字：{phase: 'ok'|'bad'|'unpaired', text}。格式外的（不是物件、沒有 ok）當後端出錯。
export function resultText(reply) {
  if (!reply || typeof reply !== 'object' || typeof reply.ok !== 'boolean') return { phase: 'bad', text: '沒成功：後端出錯：回應看不懂' };
  if (reply.ok) return { phase: 'ok', text: '完成' };
  // 原因 told 的原文夾著使用者的原話、主線名這類別人寫的字，不換編號（見 withCodes）；其他是程式組的句子。
  const raw = typeof reply.raw !== 'string' ? '' : reply.reason === 'told' ? reply.raw : withCodes(reply.raw);
  switch (reply.error) {
    case 'stale':
      return { phase: 'bad', text: '沒成功：畫面過期，重新整理再按' };
    case 'not_paired':
      return { phase: 'unpaired', text: UNPAIRED_TEXT };
    case 'refused': {
      if (reply.reason === 'failed') return { phase: 'bad', text: raw ? `沒成功：${REFUSED.failed}${raw}` : `沒成功：${REFUSED.failed.replace(/：$/, '')}` };
      // 後端已經把原因寫成一句話的：照原文，前面不加別的。
      if (reply.reason === 'told' && raw) return { phase: 'bad', text: `沒成功：${raw}` };
      const why = own(REFUSED, reply.reason);
      if (why) return { phase: 'bad', text: `沒成功：${why}` };
      const code = typeof reply.reason === 'string' ? `（${reply.reason}）` : '';
      return { phase: 'bad', text: `沒成功：做不了${code}${raw ? `：${raw}` : ''}` };
    }
    case 'server':
      return { phase: 'bad', text: raw ? `沒成功：後端出錯：${raw}` : '沒成功：後端出錯' };
    default:
      return { phase: 'bad', text: `沒成功：後端出錯：${raw || `看不懂的回應（${reply.error}）`}` };
  }
}

// ---- 晚點提醒的選項 ----

// 某個時區裡的年月日時分與星期幾（拿 Intl 算，不靠瀏覽器時區）。
export function partsIn(ms, timeZone) {
  const p = new Intl.DateTimeFormat('en-US', { timeZone, year: 'numeric', month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', weekday: 'short', hourCycle: 'h23' }).formatToParts(new Date(ms));
  const get = (t) => p.find((x) => x.type === t)?.value;
  return { y: +get('year'), m: +get('month'), d: +get('day'), h: +get('hour'), min: +get('minute'), wd: ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'].indexOf(get('weekday')) };
}

// 那個時區的某天幾點（d 可以超出當月，Date.UTC 自己進位）換成毫秒。時區跟 now 那一刻的時差一樣（台北沒有日光節約）。
function atLocal(now, timeZone, { y, m, d, h }) {
  const local = partsIn(now, timeZone);
  const offset = Date.UTC(local.y, local.m - 1, local.d, local.h, local.min) - Math.floor(now / 60000) * 60000;
  return Date.UTC(y, m - 1, d, h, 0) - offset;
}

// 那一刻所在那週的週一 00:00（照給的時區）；不是時間回 null。做完清單依週分段用。
export function weekStartOf(ms, timeZone) {
  if (!isTime(ms)) return null;
  const t = partsIn(ms, timeZone);
  return atLocal(ms, timeZone, { y: t.y, m: t.m, d: t.d - ((t.wd + 6) % 7), h: 0 });
}

// 做完清單的段標：「本週 12/7～12/11」「上週 11/30～12/4」，更早的只寫「11/23～11/27」（週一到週五）。
export function doneWeekLabel(start, now, timeZone) {
  if (start === null) return '時間不明';
  const range = weekRange(start, start + 4 * 86_400_000, timeZone);
  const cur = weekStartOf(now, timeZone);
  if (start === cur) return `本週 ${range}`;
  if (cur !== null && start === weekStartOf(cur - 1, timeZone)) return `上週 ${range}`;
  return range;
}

// 〔晚點提醒〕攤開的選項：[{label, until, on_news}]，字後面括號寫換算後的時間。
// 「今天 18:00」過了就不列；「下週一」是今天之後的第一個週一（週一按是下一週）；onNews 為 true 多一個「有新動靜再說」。
export function snoozeChoices(now, timeZone, onNews = false) {
  const t = partsIn(now, timeZone);
  const out = [];
  const add = (label, until) => out.push({ label: `${label}（${clock(until, timeZone)}）`, until, on_news: false });
  add('1 小時後', now + 3600000);
  const six = atLocal(now, timeZone, { y: t.y, m: t.m, d: t.d, h: 18 });
  if (six > now) add('今天 18:00', six);
  add('明天 09:00', atLocal(now, timeZone, { y: t.y, m: t.m, d: t.d + 1, h: 9 }));
  const toMonday = (8 - t.wd) % 7 || 7;
  add('下週一 09:00', atLocal(now, timeZone, { y: t.y, m: t.m, d: t.d + toMonday, h: 9 }));
  if (onNews) out.push({ label: '有新動靜再說', until: null, on_news: true });
  return out;
}

// ---- 左欄清單：回報、每日整理、考題、可以上的課 ----

// 後端給的日期字（台北時間「2026-12-09」）寫成「12/9」；格式不對照原字。
export function dateLabel(date) {
  const m = typeof date === 'string' ? /^(\d{4})-(\d{2})-(\d{2})$/.exec(date) : null;
  return m ? `${Number(m[2])}/${Number(m[3])}` : String(date ?? '日期不明');
}

// 考題到哪一步：還沒答不寫；不認得的代號照寫代號（格式說明「代號」那條）。
const QUIZ_STATE = { open: null, judging: '答了，在等 AI 判', retry: '沒全對，再答一次', done: '答完了' };
export function quizStateText(state) {
  return Object.hasOwn(QUIZ_STATE, state) ? QUIZ_STATE[state] : `狀態：${state}`;
}

// 答完的那頁每題寫什麼：答完、沒答過也沒有答案的是按了〔跳過這題〕，寫「跳過，沒答」；其他照 quizStateText。
export function quizDoneText(q) {
  const tried = Array.isArray(q?.tries) && q.tries.length > 0;
  const answer = typeof q?.answer === 'string' && q.answer.trim() !== '';
  if (q?.state === 'done' && !tried && !answer) return '跳過，沒答';
  return quizStateText(q?.state);
}

// 答過的一次：「你答：…」後面接 AI 判的「→ 錯：…」；還沒判（剛送出）寫「→ 等 AI 判」。
const VERDICT = { right: '對', wrong: '錯', partly: '對一半' };
export function tryText(t) {
  const v = t?.verdict;
  const judged = v === null || v === undefined ? '等 AI 判' : Object.hasOwn(VERDICT, v) ? VERDICT[v] : `判：${v}`;
  return `你答：${t?.answer ?? ''} → ${judged}${t?.note ? `：${t.note}` : ''}`;
}

// 每日整理一則的反應鈕：時機三選一（現在就想試、有空再看、沒用），另兩顆（有趣、早就知道了）各自開關；照示意圖的順序。
export const REACTIONS = [['now', '現在就想試'], ['later', '有空再看'], ['fun', '有趣'], ['useless', '沒用'], ['known', '早就知道了']];
const TIMING = { now: '現在就想試', later: '有空再看', useless: '沒用' };
// 「你：有空再看、有趣」；一顆都沒按回 null。
export function reactionText(item) {
  const said = [Object.hasOwn(TIMING, item?.reaction) ? TIMING[item.reaction] : null, item?.fun === true ? '有趣' : null, item?.known === true ? '早就知道了' : null].filter(Boolean);
  return said.length ? `你：${said.join('、')}` : null;
}

// 可以上的課一列：右邊一句、下面幾行。照 state 四種寫；不認得的寫代號。
export function courseText(c) {
  switch (c?.state) {
    case 'ok': {
      const n = Number.isInteger(c.total) ? `${c.done ?? 0}／${c.total}` : `${c.done ?? 0}`;
      const next = c.next && Number.isInteger(c.next.no) ? `下一課 ${c.next.no}「${c.next.title ?? ''}」` : '都上完了';
      return { right: `上完 ${n} 課`, lines: [next, Number.isInteger(c.due) && c.due > 0 ? `今天要複考 ${c.due} 題` : null].filter(Boolean) };
    }
    case 'incomplete':
      return { right: '第一次還沒做完', lines: [Number.isInteger(c.missing) ? `還缺 ${c.missing} 項，貼上課指令接著做` : '貼上課指令接著做'] };
    case 'error':
      return { right: '進度讀不到', lines: [`原因：${c.why ?? '沒寫'}`] };
    case 'none':
      return { right: '還沒開課', lines: [] };
    default:
      return { right: `狀態：${c?.state}`, lines: [] };
  }
}

// ---- 檢查結果（面板 tests）的字：結論、摘要那行黃字。畫成什麼樣在 views.js 的 testsBody ----

// 測試名的清單：不是陣列當沒有，不是字串的略過。
export const testNames = (v) => (Array.isArray(v) ? v.filter((x) => typeof x === 'string') : []);
// 跳過比上一次全套多：上一次沒有（第一次跑）不算多。
export const moreSkipped = (t) => Number.isInteger(t?.skipped_before) && testNames(t.skipped).length > t.skipped_before;

// 結論與顏色 [字, 'ok'|'warn'|'bad']。不寫「全過」：有跳過時說全過會誤導。
// 零個測試、全部跳過等於沒檢查到，黃字；停下等你（同一個測試第二次不穩）時沒有紅的也不亮綠。
export function testsVerdict(t) {
  const red = testNames(t?.red);
  const total = Number.isInteger(t?.total) ? t.total : 0;
  if (red.length) return [`有 ${red.length} 個沒過`, 'bad'];
  if (total === 0) return ['一個測試都沒跑到', 'warn'];
  if (testNames(t.skipped).length >= total) return [`${total} 個全部跳過`, 'warn'];
  return ['沒有紅的', t.outcome === 'stopped' ? 'warn' : 'ok'];
}

// 摘要「檢查」那格多的一行：跳過變多、有不穩、有沒過才有，其他是 null。
export function testsNote(t) {
  if (!t || typeof t !== 'object') return null;
  const parts = [];
  if (moreSkipped(t)) parts.push(`跳過比上次多 ${testNames(t.skipped).length - t.skipped_before} 個`);
  if (testNames(t.flaky).length) parts.push(`有 ${testNames(t.flaky).length} 個不穩`);
  if (testNames(t.red).length) parts.push(`有 ${testNames(t.red).length} 個沒過`);
  return parts.length ? `${parts.join('、')}：細節在「檢查結果」分頁` : null;
}

// GitHub 上沒有這一版完整的檢查結果、改看這台電腦的結果，而且這張卡按得到〔合併〕：按之前要先看到。
export const onlyHere = (job) => !!job?.buttons?.B24 && job.pr?.local_only === true;
export const ONLY_HERE = 'GitHub 上沒有這一版完整的檢查結果，改看跑 foreman 的那台電腦檢查的結果：沒有紅的。原因和檢查了什麼，寫在 PR 的留言。';
// 同上，但這台電腦那次只查了排版和語法（`tests.left` 有關名）：測試還沒人跑，按下〔合併〕才在這台跑。
export const NOT_TESTED = 'GitHub 沒有跑這一版的測試，這台只查過排版和語法。按〔合併〕後會先在這台跑完測試，過了才合，沒過會退回去修。';
export const onlyHereText = (tests) => (leftToGithub(tests) ? NOT_TESTED : ONLY_HERE);
// 最近一次檢查留給 GitHub 跑的關名有東西：這台只查了排版和語法。
const leftToGithub = (t) => Array.isArray(t?.left) && t.left.length > 0;
export const LEFT_LINE = '這台只查排版和語法；測試在 GitHub 跑';

// ---- 合併前那三塊（誰說的）裡程式量到的幾列。畫成什麼樣在 views.js 的 sourceBlocks ----
// 每一行是 [字, 要不要黃字]。這裡只收面板的 `facts`、`tests` 與首頁那包：AI 寫的句子不能進來。

// 「測試」：幾個、紅的、跳過、不穩各一行，名字最多列三個。沒有檢查紀錄回空的。
const nameSome = (xs) => `${xs.slice(0, 3).join('、')}${xs.length > 3 ? `；另外 ${xs.length - 3} 個在「檢查結果」分頁` : ''}`;
export function testLines(t) {
  if (!t || typeof t !== 'object') return [];
  const red = testNames(t.red);
  const skipped = testNames(t.skipped);
  const flaky = testNames(t.flaky);
  const total = Number.isInteger(t.total) ? t.total : 0;
  const nothing = !red.length && skipped.length >= total;
  const more = moreSkipped(t);
  // 只查排版和語法的那次本來就沒跑測試：不說「一個都沒跑到」，改寫測試在 GitHub 跑；紅的（例如 clippy）、不穩的照列。
  const onlySyntax = leftToGithub(t) && total === 0;
  return [
    onlySyntax ? null
      : total === 0 ? ['一個測試都沒跑到', true]
      : nothing ? [`${total} 個全部跳過，等於沒檢查到`, true]
        : [`${total} 個，${red.length ? `有 ${red.length} 個沒過` : '沒有紅的'}${skipped.length ? '' : '，沒有跳過'}`, red.length > 0],
    red.length ? [`沒過：${nameSome(red)}`, true] : null,
    skipped.length && !nothing ? [`跳過 ${skipped.length} 個${more ? `（比上次多 ${skipped.length - t.skipped_before} 個）` : ''}：${nameSome(skipped)}`, more] : null,
    flaky.length ? [`${flaky.length} 個不穩（第一次沒過，重跑才過）：${nameSome(flaky)}`, true] : null,
    leftToGithub(t) ? [LEFT_LINE, false] : null,
  ].filter(Boolean);
}

// 停在合併等你：合併卡，或合併那格沒做完的失敗卡。還在做的不算，程式可能正在改。
export const stoppedAtMerge = (job) => atMerge(job) || job?.you?.detail?.at_merge === true;

// 「審程式」：審過幾次、最後一次過沒過、之後有沒有再改。還在做、還沒走到審程式的回 null。
// 「之後 AI 沒有再改」只在停下、確認過 PR 上的是最新那一版（`latest`）、裡面沒有還沒審過的提交時寫：其他時候控制程式不知道。
// 不寫「程式沒有再改」：控制程式自己把主分支併進來的那一版也走這裡。
export function reviewedLine(job, r) {
  if (!r) return null;
  if (!(r.times > 0)) return stoppedAtMerge(job) ? ['這次沒有另一個 AI 審過程式', true] : null;
  if (r.stale) return ['最後一次改完之後，還沒有另一個 AI 審過', true];
  if (r.last !== 'passed') return [`審過 ${r.times} 次，最後一次沒過`, true];
  const passed = `審過 ${r.times} 次，最後一次過`;
  const others = unseenOf(job).length;
  if (others) return [`${passed}；沒看過上面「沒審過」的${others > 1 ? `那 ${others} 個` : '那個'}提交`, true];
  if (!stoppedAtMerge(job)) return [passed, false];
  return r.latest === true ? [`${passed}；之後 AI 沒有再改`, false] : [`${passed}；沒確認 PR 上的就是審過的那一版`, true];
}

// 「退回重做」：退回寫程式那一步幾次、誰退的。一次都沒有寫「沒有」。
// 停下後按〔重試〕、或在〔對話〕送一句讓它重做，歷史裡是同一種，分不出來。
const BACK_BY = { you: '你退回', retry: '你叫它重做', program: '程式自己退回' };
export function returnedText(list) {
  const rows = listOf(list);
  if (!rows.length) return '沒有';
  const by = rows.map((x) => `${own(BACK_BY, x.by) ?? `${thenSpace(x.by)}退回`} ${x.n} 次`);
  return `${rows.reduce((sum, x) => sum + x.n, 0)} 次：${by.join('、')}`;
}

// 完成條件收得成一行：每一條都達到、判的是現在這一版條件、判完程式也沒再改。
export const allMet = (c, stale) => listOf(c?.items).length > 0 && c.items.every((i) => i?.verdict === 'met') && criteriaStale(c, false) === null && !stale;

// ---- 完成條件（面板的 criteria，格式說明「面板」那張表的 criteria 列）----

// 每條的狀態字：AI 逐條判的三種，還沒判是 null。
export const CRITERIA_VERDICT = { met: '達到', not_met: '沒達到', cant_tell: '看不出來' };
export const criteriaVerdict = (v) => (Object.hasOwn(CRITERIA_VERDICT, v ?? '') ? CRITERIA_VERDICT[v] : '還沒判');

// 標題那句：第 0 版是還沒鎖的草稿；第 1 版是核准時鎖的；之後的是你改的，或計畫重寫後你再核准一次換上的。
// `replaces` 有值是核准過、計畫重寫後條件變了：這份還沒算數，按下去才換掉原本那版。
// 小修沒有計畫，草稿是〔開始〕那張卡上寫的（kind 是 confirm_start）。
export function criteriaHead(c, kind = null) {
  const v = c?.version;
  if (c?.replaces) {
    const old = `會換掉原本的第 ${c.replaces.version} 版。`;
    return kind === 'confirm_start' ? `完成條件變了；按〔開始〕${old}` : `計畫重寫後完成條件變了；按〔核准〕${old}`;
  }
  if (v === 0 && kind === 'confirm_start') return 'AI 寫的草稿；按〔開始〕時鎖成第 1 版，之後 AI 改不了。';
  if (v === 0) return 'AI 寫在計畫裡的草稿；按〔核准〕時鎖成第 1 版。';
  if (v === 1) return '第 1 版，你點頭時鎖住；AI 寫完程式後逐條判。';
  return `第 ${v} 版，現在照這版算；AI 寫完程式後逐條判。`;
}

// 核准過、條件又變了時每條的標示：[{text, mark, cls}]，新的那份照原本順序，拿掉的排最後。平常是 null。
export function criteriaChanges(c) {
  if (!c?.replaces) return null;
  const list = (v) => (Array.isArray(v) ? v : []); // 序號與原文，不是物件，不能用 listOf
  const added = new Set(list(c.replaces.added));
  return [
    ...listOf(c.items).map((it, i) => ({ text: it?.text ?? '', ...(added.has(i) ? { mark: '新的', cls: 'new' } : { mark: '沒變', cls: 'none' }) })),
    ...list(c.replaces.gone).map((text) => ({ text, mark: '拿掉', cls: 'gone' })),
  ];
}

// ---- 計畫的上半與下半 ----

// 計畫裡分上下半的那一行。正本是控制程式 check_words.rs 的 DETAIL（format-sync 測試比）。
export const PLAN_DETAIL = '# 實作細節';

// 上半給你看（做完看到什麼），下半寫給實作的 AI。沒有那一行回 null：整份當一頁，不猜哪裡是做法。
// 認法跟 check_words.rs 的 plain 一樣：整行相等（後面的空白不算），``` 區塊裡的不算，沒有收尾的 ``` 當一般的字。
export function planHalves(text) {
  const lines = String(text ?? '').split('\n');
  const fence = (l) => l.trimStart().startsWith('```');
  for (let i = 0; i < lines.length; i += 1) {
    if (lines[i].trimEnd() === PLAN_DETAIL) return { what: lines.slice(0, i).join('\n'), how: lines.slice(i + 1).join('\n') };
    if (!fence(lines[i]) || lines[i].split('```').length !== 2) continue;
    const end = lines.findIndex((l, at) => at > i && fence(l));
    if (end > 0) i = end;
  }
  return null;
}

// 摘要的「怎麼做」分成兩份：AI 替你決定的（拿掉開頭那幾個字）、其餘的做法。沒有的那份是 null。
// AI 有時會加粗或加條列記號，一樣算：漏認的話，做法只剩一句時這條會從卡片上不見。
// 句子裡有這幾個字就算。開頭是標準寫法才拿掉那幾個字；別種寫法整句照原文，不猜粗體在哪收，才不會改到內容。
const MINE = '替你決定的';
const HEAD = /^\s*(?:(?:[-*•]\s+|\d+[.、]\s*))?(?:替你決定的[：:]|(\*\*|__)替你決定的(?:\1[：:]|[：:]\1(?=\s|$)))\s*/;
export function decided(how) {
  const all = (Array.isArray(how) ? how : [how]).filter((x) => typeof x === 'string' && x.trim());
  const some = (list) => (list.length ? list : null);
  return { mine: some(all.filter((x) => x.includes(MINE)).map((x) => x.replace(HEAD, '').trim()).filter(Boolean)), rest: some(all.filter((x) => !x.includes(MINE))) };
}

// 核准卡「做法」那格、〔做法〕那頁開頭。沒有審查全文就不說審過，也不說你不用看。
export const howRow = (reviewed) => (reviewed ? '另一個 AI 審過，你不用看；想看按上面的〔做法〕。' : '寫給實作的 AI，在上面的〔做法〕。');
export const howTop = (reviewed) => (reviewed ? '這一半寫給實作的 AI，另一個 AI 審過，你不用看。' : '這一半寫給實作的 AI。');

// 〔退回重寫〕輸入框那句。標了要你本人看的一定再停；會自動放行的（風險低、有放行），重寫完不一定再停：完成條件核准過的看有沒有變，沒核准過的不停。
export function returnAsk(job, data) {
  const auto = !job.look && (data?.risk?.value === 'low' || passedBy(job) !== null);
  const approved = !!data?.criteria?.replaces || data?.criteria?.version > 0;
  const then = !auto ? '寫好會再停在這裡給你看' : approved ? '寫好後完成條件跟核准過的不同才會再停下，一樣就直接往下做' : '審過就直接往下做，不會再停下給你看';
  return `計畫哪裡要改？寫一句按〔退回重寫〕，AI 帶著這句重寫，${then}`;
}

// 最後一次逐條判照的不是現在這一版：說一句，合併頁多說怎麼重判。都一樣或沒判過回 null。
export function criteriaStale(c, merge) {
  const j = c?.judged_version;
  if (!Number.isFinite(j) || j === c?.version) return null;
  return merge ? `上次逐條判是照第 ${j} 版；要照新條件重判，按〔退回去修〕。` : `上次逐條判是照第 ${j} 版。`;
}

// 控制程式自己那格重試中（`ai.retry`）的動作代號 → [做什麼, 做成了怎麼說]。格式說明「### `ai`」那段 `action` 的第二份
// （format-sync 測試比代號）。不認得的照原代號寫。
export const RETRY_ACTION = {
  push_branch: ['推分支到 GitHub', '推上去'],
  open_pr: ['開 PR', '開成'],
  wait_ci: ['等自動檢查', '等到結果'],
  merge: ['合併', '合成'],
};
// 控制程式自己做的那一格在做哪個動作（`ai.step.action`）→ 卡上那句；重試中的卡用 `retryName`，跟說明那句接得上。
// 格式說明「`ai`」那節 `step` 的 `action` 的第二份（format-sync 測試比代號）；名單外的寫「控制程式在做：<代號>」。
export const STEP_SAY = {
  upgrade_wait: '等改版前在跑的工作停下',
  upgrade_list: '列出要換版的舊工作',
  upgrade_check: '檢查換版的判斷',
  upgrade_apply: '把舊工作換到新版',
  open_workspace: '準備工作資料夾',
  open_branch: '開工作分支',
  check_words: '查用字',
  run_checks: '這台在跑檢查',
  probe_project: '第一次檢查專案',
  collect_changes: '收集改動',
  push_branch: '推上 GitHub',
  open_pr: '開 PR',
  wait_ci: '等 GitHub 跑自動檢查',
  merge: '合併中',
  cleanup: '收拾工作資料夾',
};
export const stepSay = (action) => own(STEP_SAY, action) ?? `控制程式在做：${typeof action === 'string' && action ? action : '不知道哪一步'}`;

// 這個動作是你按了什麼才跑的（`ai.retry.after_you`）→ [按過／勾過, 按鈕名]。同上那段 `after_you` 的第二份；不認得的當成 null。
export const RETRY_AFTER_YOU = {
  pr_merge: ['按過', '合併'],
  pr_merge_agree: ['勾過', '檢查過了就自己合'],
  job_through: ['按過', '做到好'],
};
export const retryName = (action) => own(RETRY_ACTION, action)?.[0] ?? String(action ?? '這一步');
export const retryBy = (r) => own(RETRY_AFTER_YOU, r?.after_you);
// 中文接英文字中間空一格：「開 PR 時」「合併時」。
const thenSpace = (s) => (/[A-Za-z0-9]$/.test(s) ? `${s} ` : s);

// 列上第二行：你按過的寫「你按過〔合併〕，還沒合成：…」，自己一路走的寫「推分支到 GitHub 時一直回錯：…」。
export function retrySentence(r, now, timeZone) {
  const by = retryBy(r);
  const done = own(RETRY_ACTION, r.action)?.[1] ?? '做成';
  const head = by ? `你${by[0]}〔${by[1]}〕，還沒${done}` : `${thenSpace(retryName(r.action))}時一直回錯`;
  return `${head}：已經試了 ${r.attempt} 次，${whenLabel(r.next_at, now, timeZone)} 再試一次。`;
}

// 「最晚」那行：停下後卡上照現有規則給按鈕，這裡不寫按鈕名。
export const retryLast = (r, now, timeZone) => `${whenLabel(r.give_up_at, now, timeZone)} 還不行就停下，移到「等你」。`;

// ---- 〔做到好〕（B83；每件的 through）----

// 停在合併、沒自己合的原因（`through.stopped.why`）→ [沒有原話時的句子, 有原話時接在前面的字（或怎麼組）]。
// 格式說明「### `through`」那段 `why` 的第二份（format-sync 測試比代號）。不認得的當 other。
const WORDS_WAIT = `你在〔對話〕說的話${NOT_DONE}`;
const WORDS_STOP = `${WORDS_WAIT}，看過再決定要不要合`;
const WORDS_ABOVE = '停下來了：上面那幾句還沒有 AI 照做';
const UNSORTED = '沒有人看過談定了沒';
const UNSORTED_ABOVE = `停下來了：上面那幾句${UNSORTED}`;
// 一行一件（後端的 `raw`）→ [幾件, 接成一句]。
const each = (raw) => [raw.split('\n').length, raw.split('\n').join('；')];
export const THROUGH_STOP = {
  still_talking: ['還有事情沒談定', (raw) => `還有 ${each(raw)[0]} 件沒談定：${each(raw)[1]}`],
  not_latest: ['PR 上的不是最新那一版，按〔合併〕會合進這個舊版。要最新的就按〔退回去修〕，做到好會跟著停；主分支動過、合不成的，先按〔送回去修〕，再按〔退回去修〕'],
  not_reviewed: ['最後一次改完之後，還沒有另一個 AI 審過'],
  criteria_changed: ['審過之後你改了完成條件'],
  old_table: ['這件是照舊的步驟表做的，判斷不了該不該先給你看'],
  guarded: ['改到自動檢查的設定或檢查腳本', '改到自動檢查的設定或檢查腳本：'],
  look_first: ['審的 AI 沒說要不要先給你看', '審的人說要先給你看——'],
  ui_not_seen: ['改到畫面，開工前說不用畫示意圖：先看「改完的畫面」再決定'],
  others: ['PR 裡有別人推的提交，沒有審過'],
  only_you: ['改到你指定要自己按合併的檔'],
  just_settled: ['剛談定的事，程式可能還沒照著改', (raw) => `剛談定 ${each(raw)[0]} 件，程式可能還沒照著改：${each(raw)[1]}`],
  words_waiting: [WORDS_STOP],
  unsorted: [`你在〔對話〕說的話${UNSORTED}，看過再決定要不要合`],
  other: ['停在合併，等你按'],
};
// 本來程式會自己退回、卻照舊停下的原因（`through.stopped.blocked`，格式說明「### `through`」）→ 接在原因後面的一句。不認得、沒有是空字串。
export const THROUGH_BLOCKED = {
  same_round: '。同一版已經自動退回過一次，這次停下等你',
  too_many: '。已經自動退回 3 次，這次停下等你',
};
const blockedTail = (stopped) => own(THROUGH_BLOCKED, stopped?.blocked) ?? '';
export function throughStopText(stopped) {
  const [bare, lead] = own(THROUGH_STOP, stopped?.why) ?? THROUGH_STOP.other;
  const raw = typeof stopped?.raw === 'string' ? stopped.raw.trim() : '';
  if (!lead || !raw) return `${bare}${blockedTail(stopped)}`;
  return typeof lead === 'function' ? lead(raw) : `${lead}${raw}`;
}

// 開著從幾點起；沒開、時間讀不懂是 null。
export const throughSince = (job, timeZone) => (isTime(job?.through?.at) ? `${clock(job.through.at, timeZone)} 起` : null);

// 按了就會合進去時，你在〔對話〕說過、還沒處理好的話（整包的 `words`）：還沒有 AI 照做的，與 AI 讀過、沒有人分過談定了沒的（`read` 真）。其他時候後端給空的。
export const waitingWords = (job) => listOf(job?.words);
// 其中還沒有 AI 照做的：退回去修時會帶給 AI 的只有這些。
export const unreadWords = (job) => waitingWords(job).filter((w) => w.read !== true);
// 卡片最上面那塊的標題，與每句後面要不要註明是哪一種（兩種都有才註明）：[標題, (w) => 註明或 null]。
export function wordsHead(job) {
  const [all, unread] = [waitingWords(job).length, unreadWords(job).length];
  if (unread === all) return [`你說過、${NOT_DONE}的（${all} 句）`, () => null];
  if (!unread) return [`你說過、${UNSORTED}的（${all} 句）`, () => null];
  return [`你說過、還沒處理好的（${all} 句）`, (w) => (w.read === true ? `（AI 讀過，${UNSORTED}）` : null)];
}
// 按了就會合進去、卻還有你說過沒談定的事（整包的 `talking`）：〔合併〕按了不收，先寫是哪幾件、怎麼解。沒有是 null。
export function talkingLine(job, now, timeZone) {
  const list = listOf(job?.talking);
  if (!list.length) return null;
  const all = list.map((t) => `${t.gist}（${whenLabel(t.at, now, timeZone)}「${t.quote}」）`).join('；');
  const back = atMerge(job) ? '退回去修' : job.buttons?.B77 ? '送回去修' : null;
  const how = `在編輯器打「接手 ${job.code ?? job.id}」談定`;
  return `還有 ${list.length} 件沒談定，先不合：${all}。${back ? `在〔對話〕說你的決定、再按〔${back}〕；或${how}` : `${how}它`}，再回來按。`;
}

// 會合進去的那顆叫什麼：還有沒有 AI 照做的，前面加「這幾句不用了，」；只剩沒人分過的加「這幾句看過了，」；都沒有就照原字。引用按鈕名的句子也用它，兩邊才對得上。
export const settleLabel = (job, label) => (unreadWords(job).length ? `這幾句不用了，${label}` : waitingWords(job).length ? `這幾句看過了，${label}` : label);

// 按了〔繼續〕（B38）的結果：回到本週還不會動，接著要按哪顆照後端回的那件寫。
export const resumedText = (job) => `回到本週了，再按${job?.approved_waiting_start === true ? '〔開始寫程式〕，然後按〔開始〕，' : '〔開始〕'}就從停下的地方接著走`;

// 摘要最上面「做到好」那格：停下的原因、開著，或移出本週了要怎麼接著做、怎麼停。沒開是 null。
// 還沒人照做的話列在這格上面（`waitingWords`），這裡不再講一次；引用的按鈕名跟卡上的一樣。
export function throughLine(job, timeZone) {
  const since = throughSince(job, timeZone);
  if (!since) return null;
  if (job.place === 'paused') return '開著，按〔繼續〕再按〔開始〕才接著做；要停先按〔繼續〕。';
  if (job.place !== 'this_week') return '開著，移回本週才接著做；要停先移回本週。';
  if (!job.through.stopped) return `開著（${since}）`;
  if (waitingWords(job).length && job.through.stopped.why !== 'still_talking') {
    const { why } = job.through.stopped;
    if (why === 'words_waiting') return `${WORDS_ABOVE}${blockedTail(job.through.stopped)}`;
    if (why === 'unsorted') return UNSORTED_ABOVE;
    if (why === 'not_latest') return `停下來了：PR 上的不是最新那一版，按〔${settleLabel(job, '合併')}〕會合進這個舊版。要最新的就按〔${atMerge(job) ? '退回去修' : '送回去修'}〕，做到好會跟著停`;
  }
  return `停下來了：${throughStopText(job.through.stopped)}`;
}

// 摘要最上面「自己合」那格：沒開〔做到好〕、勾了〔檢查過了就自己合〕，卻停在合併卡：還有事沒談定、有話沒照做、或改到你指定的檔（你按過〔合併〕、還算數的不是因為它）
// （`facts` 是面板的，還沒抓好時不知道）。其他是 null。
export function agreedLine(job, facts) {
  if (job.grants?.merge !== true || job.through || !atMerge(job)) return null;
  const talks = listOf(job.talking).map((t) => t.gist);
  if (talks.length) return `停下來了：${throughStopText({ why: 'still_talking', raw: talks.join('\n') })}`;
  if (waitingWords(job).length) return unreadWords(job).length ? WORDS_ABOVE : UNSORTED_ABOVE;
  const yours = facts?.only_you;
  return yours?.total > 0 && !yours.pressed ? `停下來了：${throughStopText({ why: 'only_you' })}` : null;
}

// ---- 計畫標了要你本人看（每件的 look）----

// 誰標的。格式說明「### `look`」那段 `who` 的第二份（format-sync 測試比代號）。
export const LOOK_WHO = { you: '你標的', editor: '編輯器裡的 AI 標的', review: '審計畫的 AI 標的' };
const ended = (s) => s.trim().replace(/[。.]$/, '');
// 「要你本人看」那列：[誰標的, 為什麼, 其他每行一句]；沒標是 null。
export function lookLine(look) {
  if (!look) return null;
  const why = typeof look.why === 'string' && look.why.trim() ? `：${ended(look.why)}。` : '。';
  const review = typeof look.review_why === 'string' && look.review_why.trim() ? `審計畫的 AI 也標了：${ended(look.review_why)}。` : null;
  return [own(LOOK_WHO, look.who) ?? '有人標的', why, [review, look.late === true ? '這份計畫已經過了，退回重寫時才會停下給你看。' : null].filter(Boolean)];
}

// 計畫會自己過的例外：審計畫的 AI 每一輪都能說要先給你看。
export const UNLESS_ASKED = '除非審計畫的 AI 說要先給你看';
// 方向確認卡「計畫」那列（`label_pass` 有值才有）：標了「不用管」「抓重點」，按〔方向對〕等於一起勾上〔計畫審過就直接做〕。
// `name` 是標籤的字、`button` 是那顆的字、`but` 是完成條件核准過時多的那句（沒有是空字串）。
export const labelPassText = (name, button, but) => `這件標了「${name}」：按〔${button}〕等於同時勾上〔計畫審過就直接做〕，計畫由另一個 AI 審過後就直接寫程式，不停下給你看，${UNLESS_ASKED}。${but}想先看計畫，先勾下面的〔計畫寫好先停下給我看〕再按。`;
// 沒標時計畫審過就會自己過，是因為什麼（多一種授權時加在 `PASSED_BY`，「風險」那列與拿掉前那句一起跟著）；沒有是 null。
// 上面的統籌工作勾的（`lead_plan`）排最後：這件自己有放行時寫自己的。
const byLead = (job) => `${typeof job.parent?.title === 'string' ? `「${job.parent.title}」` : '上面的指揮線'}勾了〔子線計畫審過就直接做〕`;
export const PASSED_BY = { through: () => '開著〔做到好〕', plan: () => '你勾了〔計畫審過就直接做〕', children_plan: byLead };
export const passedBy = (job) => (job.through ? PASSED_BY.through() : job.grants?.plan === true ? PASSED_BY.plan() : job.lead_plan === true ? byLead(job) : null);
// 標了的照後端算的 `look.by`：勾著的不一定過得了眼前這份（計畫交了才勾的），不能照勾了哪幾個猜。
const lookBy = (job) => (own(PASSED_BY, job.look?.by) ?? (() => '先前放行過'))(job);
// 拿掉標記之前先寫會怎樣，照後端算的 `look.off`。格式說明「### `look`」那段 `off` 的第二份；不認得的只寫拿掉標記。
// `low`（風險一起改成低）的句子要面板的風險，在 views.js 的 lowerSure。
export const LOOK_OFF = {
  low: null,
  grant: (job, but) => `${lookBy(job)}：拿掉之後，計畫審過就直接開始做，${UNLESS_ASKED}。${but}`,
  high: (job) => `只拿掉標記${job.buttons?.B76?.check?.risk === 'high' ? '，風險還是高' : ''}：計畫寫好照舊停下等你核准。`,
  once: (job, but) => `只拿掉標記：眼前這份計畫審過照舊停下等你核准；退回重寫的那份審過就直接開始做，${UNLESS_ASKED}。${but}`,
  rule: () => '只拿掉標記：計畫停不停照步驟表的條件，可能不會停下給你看。',
  go: (job) => `${lookBy(job)}：拿掉之後，這份計畫就算你核准了，會直接開始做。`,
  stay: () => '只拿掉標記：這份計畫照舊停著等你核准。',
  later: () => '只拿掉標記：正在做的不受影響，退回重寫時不會因為它停下。',
};
export const lookOff = (job, but = '') => (own(LOOK_OFF, job.look?.off) ?? (() => '只拿掉標記。'))(job, but);
// 標了、計畫還沒過：審過一定會停，哪種放行都一樣。
const willLook = (job) => !!job.look && job.look.late !== true;
// 「已放行」標籤滑過去那句。勾的時候已經交出來的那份不會自己過（後端只認勾了之後才交的），要寫出來。
export const planTip = (job) => `你勾過「計畫審過就直接做」：這件的計畫審過就動手，不等你核准。勾的時候已經交出來的那份照舊停下等你核准，退回重寫的那份才會自己過；核准過的完成條件有變會先停下給你看${willLook(job) ? '。這件標了要你本人看，還是會停' : ''}`;

// 按〔做到好〕第一下之後那句：只寫這件後面還有的關卡（後端給的 `buttons.B83.ahead`）。
export function throughSure(job) {
  const ahead = job.buttons?.B83?.ahead;
  const has = (gate) => Array.isArray(ahead) && ahead.includes(gate);
  const atPlan = job.you?.kind === 'approve_plan';
  const held = willLook(job);
  const changed = has('approve_plan_changed') && !held;
  const asks = [
    job.state === 'not_started' ? (job.waits_for ? '等到了就開始。' : '會馬上開始。') : '',
    has('confirm_direction') ? '方向還是會問你一次。' : '',
    has('confirm_start') ? 'AI 寫好要改什麼，照舊等你看過按〔開始〕。' : '',
    changed && atPlan ? '完成條件變了，這份計畫還是要你看過按〔核准〕。' : '',
  ].join('');
  const passes = [
    has('mockup') ? '示意圖不再給你看' : null,
    // 停在核准計畫時按下去，眼前這份當場過。
    !has('approve_plan') || held ? null : atPlan ? '這份計畫就算你核准了' : '計畫審過就往下做',
    changed && !atPlan ? '計畫審過、完成條件也沒變就往下做，變了會先停下給你看' : null,
  ].filter(Boolean).join('，');
  const then = has('confirm_direction') || has('confirm_start') || (changed && atPlan) ? '之後' : '';
  // 標了的，後端給的 `ahead` 不一定有核准計畫（步驟表的條件會跳過它），照樣會停。
  const stops = held ? `${passes ? `${then}${passes}。` : ''}計畫標了要你本人看，還是會停下等你按〔核准〕。之後` : `${then}${passes ? `${passes}；` : ''}`;
  return `${asks}${stops}檢查過、另一個 AI 審過就合進去。出錯或要先給你看的會停下來找你。`;
}

// ---- AI 被擋下的動作（面板的 denied）----
// 終端機的 `foreman job show` 另有一份一樣的對照（cmd_job/text.rs 的 denied_lines），兩邊的測試都照 denied-said.json 比。

const DENIED_ACT = { Bash: '想下指令', Read: '想讀', Write: '想寫', Edit: '想改' };

// 想做什麼：照工具換字；控制程式不認得的工具名是空字串。
export function deniedAct(d) {
  if (!d.tool) return '想做一件控制程式不認得的事';
  return own(DENIED_ACT, d.tool) ?? `想用 ${d.tool}`;
}

// 誰擋的。`model-off` 是模型判斷那層沒開著時清單代它擋用的規則名。
export function deniedWho(d) {
  if (!d.layer) return '沒記到是誰擋的';
  if (d.layer === 'list') return d.rule === 'model-off' ? '模型判斷沒開著' : '控制程式的清單擋的';
  if (d.layer !== 'claude_code') return `${d.layer} 擋的`;
  if (!d.by) return 'Claude Code 自己擋的';
  return d.by === 'auto_mode' ? '模型判斷擋的' : `${d.by} 擋的`;
}

// 另一個 AI 查這次停下的原因（格式說明 `failed.checkup`）：給人看的五種開頭那句、三種判斷的白話。
// 排隊那句不寫同時查幾件：那個數字只放控制程式那一份。
export const CHECKUP_STATE = {
  waiting: '等著查原因',
  queued: '排隊等著查原因（同時查的已經滿了）',
  checking: '正在查原因',
  found: '它的看法',
  not_found: '沒查出來',
};
export const CHECKUP_VERDICT = { again: '再跑一次多半會過', fixable: '做事的 AI 改得了', you: '要你決定' };
// 失敗卡「另一個 AI」那列的字，帶換行；查完而程式判成等你時，最後一行寫為什麼沒自己動手（`held`，控制程式寫好的一句）（畫面照原樣換行，當純文字放）；沒有那一筆、認不得的狀態回 null（不畫那列）。
// 還沒結果的寫最晚幾點；過了還沒結果（控制程式沒在跑、或不是用 --ai claude 開的才會）寫已經過了預計時間。
export function checkupText(c, now, tz) {
  if (!c || typeof c !== 'object') return null;
  const head = own(CHECKUP_STATE, c.state);
  if (!head) return null;
  const text = (v) => (typeof v === 'string' && v.trim() ? v : null);
  if (c.state === 'found') {
    const verdict = own(CHECKUP_VERDICT, c.verdict) ?? '（判斷讀不出來）';
    return [`${head}：${verdict}（原本的原因照舊在上下兩列）`, text(c.found) && `查到：${c.found}`, text(c.advice) && `建議：${c.advice}`, text(c.held) && `程式沒自己動手：${c.held}`].filter(Boolean).join('\n');
  }
  if (c.state === 'not_found') {
    return [`${head}：${text(c.why)?.trim().replace(/。$/, '') ?? '（沒寫原因）'}。`, text(c.found) && `查到一半寫下的：${c.found}`].filter(Boolean).join('\n');
  }
  if (!isTime(c.due_at) || (isTime(now) && now >= c.due_at)) return `${head}，已經過了預計時間，還沒有結果。`;
  return `${head}，最晚 ${clock(c.due_at, tz)} 會有結果。`;
}

// 另一個 AI 看正在做的 AI 有沒有卡住（格式說明「面板的欄位」`stall`）：給人看的五種、三種原因、三種判斷。
// 原因的白話跟控制程式那份（`Ring::words`）寫法不同：這裡寫幾點之後，終端機寫幾分幾秒，只比代號。
export const STALL_STATE = {
  waiting: '決定派它去看有沒有卡住，還沒派出去',
  looking: '派它去看有沒有卡住，正在看',
  seen: '派它去看有沒有卡住',
  not_seen: '派它去看有沒有卡住，沒看成',
  capped: '又安靜下來也不再派它去看',
};
export const STALL_RING = { quiet: '之後沒有新動作', long: '這一格做很久了', repeat: '一直做同一個動作、得到同樣結果' };
export const STALL_LOOK = { stuck: '卡住了', fine: '沒卡住', unsure: '看不出來' };
// 摘要「另一個 AI」那列的字，帶換行（畫面照原樣換行，當純文字放）；沒有那一筆、認不得的狀態回 null（不畫那列）。
// 時間同一天只寫時:分（一句裡有三個時間，`clock` 每個都帶日期太長）。看完、沒看成最後寫這次執行看完幾次；滿 3 次那行換掉它。
export function stallText(s, now, tz) {
  if (!s || typeof s !== 'object' || !own(STALL_STATE, s.state)) return null;
  const at = (ms) => whenLabel(ms, now, tz);
  const text = (v) => (typeof v === 'string' && v.trim() ? v : null);
  const looked = Number.isInteger(s.looked) && s.looked > 0 ? s.looked : 0;
  const capped = s.capped === true ? `這次執行已經看過 ${looked} 次，${STALL_STATE.capped}。` : null;
  if (s.state === 'capped') return capped;
  const ring = own(STALL_RING, s.ring);
  // 重複那種有存下細節（出現幾次、最近一次幾點、什麼動作、回來的開頭）就用細節，接成一行、句尾的句號與空白拿掉；拿完是空的照原本那句。
  const detail = s.ring === 'repeat' ? text(text(s.detail)?.replace(/\s*\n\s*/g, ' ').replace(/[。\s]+$/u, '').trim()) : null;
  const why = s.ring === 'quiet' ? `${at(s.mark)} ${ring}` : (detail ?? ring ?? '（原因讀不出來）');
  const head = `${why}，${at(s.at)} ${STALL_STATE[s.state]}`;
  const times = capped ?? (looked ? `這次執行已經看過 ${looked} 次。` : null);
  if (s.state === 'seen') {
    const look = own(STALL_LOOK, s.look) ?? '（判斷讀不出來）';
    return [`${head}，${at(s.ended_at)} 看完：${look}。這是它的看法。`, text(s.found) && `查到：${s.found}`, text(s.advice) && `建議：${s.advice}`, times].filter(Boolean).join('\n');
  }
  if (s.state === 'not_seen') {
    return [`${head}：${text(s.why)?.trim().replace(/。$/, '') ?? '（沒寫原因）'}。`, text(s.found) && `看到一半寫下的：${s.found}`, times].filter(Boolean).join('\n');
  }
  const due = !isTime(s.due_at) || (isTime(now) && now >= s.due_at) ? '已經過了預計時間，還沒有結果' : `最晚 ${at(s.due_at)} 會有結果`;
  return [`${head}，${due}。`, capped].filter(Boolean).join('\n');
}
