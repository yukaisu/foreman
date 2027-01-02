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

// 「3 分鐘前」「2 小時前」「4 天前」；from 比 now 晚時當 0 分鐘，不寫負數；不是數字就寫「時間不明」。
export function ago(from, now) {
  if (!Number.isFinite(from) || !Number.isFinite(now)) return '時間不明';
  const min = Math.max(0, Math.floor((now - from) / 60000));
  if (min < 60) return `${min} 分鐘前`;
  const hr = Math.floor(min / 60);
  if (hr < 24) return `${hr} 小時前`;
  return `${Math.floor(hr / 24)} 天前`;
}

// 停用原因。WHY 是格式說明「按鈕」那節 `why` 表的第二份（format-sync 測試逐項比）；
// GLOBAL_WHY 是畫面自己判的三種（連不上、沒配對、按鈕沒開），不在格式裡。
export const WHY = {
  not_now: '此工作目前無法執行這項操作',
  finished: '此工作已完成或已放棄',
  in_progress: '此工作有其他操作進行中',
  needs_pick: '尚有工作未選擇去處',
  checks_running: '檢查尚未完成',
  not_wired: '尚未支援',
};
export const GLOBAL_WHY = {
  offline: '連線中斷，暫時無法操作',
  unpaired: '尚未配對，暫時無法操作',
  buttons_off: '網頁按鈕未啟用，暫時無法操作',
};

// 連線中斷、未配對時頁頂那條補的一句：會改東西的按鈕全停用，只在這裡寫一次，各列不再寫。
export const LOCKED_TEXT = '變更類按鈕暫時停用，仍可檢視內容。';

// 連不上時頁頂那條的最後一句：網頁是控制程式自己送的，分不出「控制程式停了」還是「你這邊的連線斷了」，兩種都寫。
// 服務名字不是 foreman 時這句照樣寫 foreman（連不上時問不到服務叫什麼）。
export const DOWN_HINT = '系統可能已停止，請在終端機執行 systemctl --user status foreman 查看原因；若由其他裝置連線，也可能是該連線中斷。';

// 控制程式有回、但讀不到資料檔：它手上可能還留著完整的內容，一關就沒了，所以不能寫「可能停了」。
// 原因要寫：資料檔不在、壞了、跟程式的版本對不上都走這裡。
export function unreadableHint(raw) {
  const why = typeof raw === 'string' && raw ? `（原因：${raw}）` : '';
  return `系統仍在執行，但無法讀取資料檔：請勿關閉或更新系統，並請編輯器中的 AI 依 README〈備份與還原〉處理。${why}`;
}

// 新工作選好去處之後那句的後半（左欄清單最上面那行、總表那列的結果字都用）。
export const UNDECIDED_WHERE = { place_this_week: '已移至本週', place_later: '已移至延後', place_drop: '已移至放棄', job_merge_into: '等待 10 秒後併入' };

export function whyText(code) {
  return own(WHY, code) ?? own(GLOBAL_WHY, code) ?? `目前無法操作（${code}）`;
}

// 右上小燈旁的字。連不上時頁頂那條（sysLines 的 stale）開頭用同一個詞，兩處不會各說各的。
export function connText(up, stalled = false) {
  if (!up) return '連線中斷';
  return stalled ? '系統沒有回應' : '連線正常';
}

// 系統橫條（頁頂下面，一則一行，由上往下）。每行 {kind, bold, text, refresh}：
// refresh 是右邊要不要放〔重新整理〕。view 是 source.load() 回的東西加上 versionChanged。
// timeZone 是「資料停在幾點」用的時區（跟畫面其他時刻同一個）。
export function sysLines(view, timeZone = 'Asia/Taipei') {
  const { transport, now, snapshot: s, error, versionChanged } = view;
  const unreadable = error?.kind === 'unreadable';
  if (!s) {
    const why = error?.kind === 'missing' ? `找不到資料「${error.name}」。` : unreadable ? unreadableHint(error.raw) : '連線中斷。';
    return [{ kind: 'no_data', bold: '無法取得資料。', text: why, refresh: true }];
  }
  const lines = [];
  if (transport !== 'up') {
    const bold = isTime(s.at) ? `${connText(false)}，資料更新至 ${clock(s.at, timeZone)}（${ago(s.at, now)}）。` : `${connText(false)}，資料更新時間不明。`;
    lines.push({ kind: 'stale', bold, text: `中斷期間的操作可能未送出。${LOCKED_TEXT}${unreadable ? unreadableHint(error.raw) : DOWN_HINT}`, refresh: true });
  }
  // 連得上、但控制程式從那個時間起沒動。不給 key，所以沒有〔收起〕：還停著時一定看得到。
  if (transport === 'up' && isTime(s.stalled_since)) {
    lines.push({ kind: 'stalled', bold: `${connText(true, true)}。`, text: `自 ${clock(s.stalled_since, timeZone)} 起沒有回應（${ago(s.stalled_since, now).replace('前', '前開始')}），所有工作暫停。操作會先保存，待系統恢復後執行。此時「AI 已停止」的狀態不準確，請勿按〔重新開始〕。若持續未恢復，請由編輯器中的 AI 檢查。`, refresh: false });
  }
  if (s.buttons_open !== true) {
    lines.push({ kind: 'buttons_off', bold: '網頁按鈕未啟用。', text: s.buttons_off_raw ?? '', refresh: false });
  }
  // 換新版沒換成、系統提醒：這兩種可以〔收起〕，key 認得是哪一則（種類加原文），收起後新來的另一則照樣攤開。
  if (s.upgrade_raw !== null && s.upgrade_raw !== undefined) {
    lines.push({ kind: 'upgrade', bold: '更新失敗。', text: s.upgrade_raw, refresh: false, key: `upgrade:${s.upgrade_raw}` });
  }
  // 格式外的那筆（不是物件、沒有 raw 原文）略過，不讓整排橫條畫不出來。
  const health = (Array.isArray(s.health) ? s.health : []).filter((x) => typeof x?.raw === 'string');
  for (const item of health) {
    lines.push({ kind: 'health', bold: '系統提醒：', text: item.link ? item.raw : `${item.raw}（${ago(item.since, now).replace('前', '前開始')}）`, refresh: false, key: `health:${item.raw}`, ...(item.link ? { link: item.link } : {}) });
  }
  if (versionChanged) {
    lines.push({ kind: 'web_version', bold: '網頁已更新。', text: '重新整理後生效。', refresh: true });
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

// 「已等待 3 小時」
export function waited(since, now) {
  const s = span(since, now);
  return s === null ? null : `已等待 ${s}`;
}

// 「3 分鐘沒動」
export function idle(at, now) {
  const s = span(at, now);
  return s === null ? null : `${s}沒動`;
}

// 為什麼現在沒去叫 AI（`ai.blocked.why`）→ 列上的標籤字。格式說明「### `ai`」那段 `why` 的第二份（format-sync 測試比代號）。
// 額度擋住的會自己接著做，寫〔等待額度〕；電腦忙、或前一件剛起，也會自己接著做，寫〔等待運算資源〕〔等待前一件工作〕；這台有別的本機檢查在跑，跑完就換這件，寫〔等待本機檢查〕（握著的那條可能卡住時也是這個標籤，卡片另寫看原因）；你在編輯器開著那段對話，關掉就接著做，寫〔請先關閉對話〕；其他是少了東西、要人補，寫〔AI 未啟動〕。
export const BLOCKED_LABEL = {
  quota: '等待額度',
  quota_unknown: '等待額度',
  quota_near: '等待額度',
  busy: '等待運算資源',
  queued: '等待前一件工作',
  local_checks: '等待本機檢查',
  local_checks_stuck: '等待本機檢查',
  no_age_gate: 'AI 未啟動',
  claude_unverified: 'AI 未啟動',
  editor_open: '請先關閉對話',
  bad_guard: 'AI 未啟動',
  bad_handbook: 'AI 未啟動',
  bad_handbook_part: 'AI 未啟動',
};
export const blockedLabel = (why) => own(BLOCKED_LABEL, why) ?? 'AI 未啟動';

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

// 「13:00 重置」「12/12（六）重置」：時刻後面空一格，全形括號後面不空。原本首頁左欄與新面板頁尾共用。
export function resetText(at, now, timeZone) {
  const t = resetLabel(at, now, timeZone);
  return `${t}${/\d$/.test(t) ? ' ' : ''}重置`;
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
  choose: '選擇方案',
  confirm_direction: '方向確認',
  confirm_start: '等待開始',
  approve_plan: '核准計畫',
  missing_fact: '補充資料',
  mockup: '檢視示意圖',
  first_take: '檢視 AI 回覆',
  conclusion: '檢視結論',
  scope: '超出小修範圍',
  ci_files: '推送前確認',
  child_cancelled: '子工作被取消',
  all_done: '全部結束',
  failed: '執行失敗',
  unreadable: '無法讀取',
  revision: '改版報告',
  merge: '合併',
  report: '檢視回報',
  by_hand: '需手動處理',
  other: '待確認',
};

// `you.other` 認得的兩種，直接寫白話句；不認得的寫「待確認（代號）」。格式說明 `you.other` 那段的第二份（format-sync 測試比）。
export const OTHER_LABEL = {
  gate_unknown: 'AI 正在等待核准，但未說明事項',
  after_cancelled: '前置工作已取消，是否仍要執行？',
};
// 停著等你看 AI 回覆（first_take）那張卡的字：討論（進度條是討論那種）與量測、寫文件用同一張卡、同兩顆按鈕，只有字不同。
// `noteSeen`：步驟表後面還有看結論那一關（後端標 `detail.shows_conclusion`）時的說明。看結論（conclusion）也用這張卡，字另一組。
const TAKE_TOPIC = { says: 'AI 看法', ok: '結束討論', back: '回覆', box: '回覆 AI', hint: '請輸入問題或不同意見，再按〔回覆〕', note: '〔結束討論〕需按兩次確認；AI 會撰寫結論並結束工作，如需繼續討論請另建工作。', noteSeen: '〔結束討論〕需按兩次確認；AI 會撰寫結論，經檢視後才結束工作。', send: '送出後 AI 會繼續回覆，與按〔回覆〕相同' };
const TAKE_WORK = { says: 'AI 說明', ok: '確認完成', back: '退回重做', box: '修改意見', hint: '請說明需修改之處，再按〔退回重做〕', note: '〔確認完成〕需按兩次確認；AI 會撰寫結論並結束工作，如需再修改請另建工作。', noteSeen: '〔確認完成〕需按兩次確認；AI 會撰寫結論，經檢視後才結束工作。', send: '送出後 AI 會依此重做，與按〔退回重做〕相同' };
const CONCLUSION = { ok: '接受結論', back: '退回重寫', box: '修改意見', hint: '請說明需修改之處，再按〔退回重寫〕', send: '送出後 AI 會整份重寫為下一版；要接受請按〔接受結論〕，尚未出現該按鈕時請先在編輯器檢視' };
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
    ? `此版本已在編輯器中檢視（${clock(seen.at, tz)}，AI 記錄的回覆：「${seen.said}」）。〔接受結論〕需按兩次確認，如需繼續討論請另建工作。`
    : `尚無法接受結論：請在編輯器的對話貼上「接手 ${job.code ?? job.id}」，AI 會呈現這份結論；確認後此處才會出現〔接受結論〕。`];
  if (listOf(chat).some((m) => m.who === 'you' && m.read === false && m.settled !== true)) out.push(unreadText(job));
  return out;
}

// 停在九種關卡、AI 沒寫在問什麼（asks 是 null）時那句：關卡是流程本來就要你點頭的地方，不是出事。
// 格式說明 `asks` 那格的第二份（format-sync 測試逐句比）。
export const GATE_SAY = {
  confirm_direction: '方向已完成，等待確認',
  confirm_start: '修改內容已擬定，等待開始',
  mockup: '示意圖已完成，等待檢視',
  approve_plan: '計畫已完成，等待核准',
  first_take: 'AI 已回覆，等待檢視',
  conclusion: '結論已完成，等待檢視後確認',
  scope: '超出小修範圍，已停止',
  ci_files: '修改了 GitHub 自動檢查設定，推送前需確認',
  merge: '已完成，等待決定是否合併',
};
// 其他等你、沒寫在問什麼（asks 是 null）時那句。格式說明 `asks` 那格的第二份（format-sync 測試比）。
export const NO_ASKS = 'AI 已停止，未說明原因；請開啟摘要查看進度';

// 現在能選的是哪一題：第一題不在 held（選了、還在等 10 秒）的；全部都在等、或沒有題目是 null。
// 固定取第一題的話，會把這題的選項送給 check 指的另一題。見格式說明「held」。
const listOf = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
export function askedQuestion(job) {
  const held = new Set(listOf(job?.held).map((x) => x.question));
  return listOf(job?.you?.detail?.questions).find((q) => !held.has(q.id)) ?? null;
}

// 選了某題的選項、還在等 10 秒才送出的那幾筆（見格式說明「held」），照送出時間排；〔併入〕那筆不算。
export const answerHeld = (job) => listOf(job?.held).filter((x) => x.action === 'question_answer' && Number.isFinite(x.until)).sort((a, b) => a.until - b.until);

// 那一筆選的是哪題的哪個選項：{pick, question}；題目或選項找不到（整包跟 held 對不上）寫退路字，不寫代號。
export function answerLine(job, x) {
  const q = listOf(job?.you?.detail?.questions).find((t) => t.id === x?.question);
  const o = listOf(q?.options).find((t) => t.key === x?.input?.key);
  const text = (v, fallback) => (typeof v === 'string' && v.trim() ? v : fallback);
  return { pick: text(o?.text, '所選項目'), question: text(q?.text, '所選題目') };
}

// 倒數字：「8 秒後送出」；時間到了、後端還沒送出時寫「送出中」。
export function answerLeft(until, now) {
  const left = Math.ceil((until - now) / 1000);
  return left > 0 ? `${left} 秒後送出` : '送出中';
}

// 這件有沒有任何一筆在等 10 秒（題目或〔併入〕都算）：有就要每秒更新倒數字。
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
// 沒在審查時存著的（program、later）寫「審查與截圖的 AI 除外」，不寫「負責修改的 AI」：合併在跑時說的，是交給合併後交接的 AI，它也不改檔。
// 停在審查或拍改完的畫面那一格的兩種（reviewing、retry_review）在合併之前，照寫交給會改的 AI。
export const CHAT_MODES = ['live', 'reviewing', 'retry', 'retry_review', 'asked', 'program', 'reply', 'wake', 'later'];
const NOT_DONE = '尚未處理';
const LATER = '訊息會先保存，之後啟動 AI 時提供，審查與截圖的 AI 除外；此工作之後不一定會再啟動 AI';
// 停在合併那張卡：後端給的是 later，跟停在核准計畫同一個，要看停的是哪一種。
const atMerge = (job) => job?.you?.kind === 'merge';
export function chatHint(job) {
  const mode = job?.ai?.chat_mode;
  // 審查與拍圖的 AI 問的題也算：選了之後是它接著做，它不收這句，不能寫「選擇後才會提供」。
  if (mode === 'reviewing') return '輸入訊息給此工作的 AI；目前步驟的 AI 不修改檔案。訊息會先保存，之後交給負責修改的 AI；到合併時仍未處理，會停止並等待檢視';
  // 題目全選了、還在等 10 秒時後端仍給 asked（題目還沒真的答掉）：先看題目，不然會叫你去選已經選了的題。
  if (askedQuestion(job)) return '輸入訊息給此工作的 AI；尚有題目未選擇，選擇後才會提供';
  if (listOf(job?.you?.detail?.questions).length) return '輸入訊息給此工作的 AI；選擇送出後一併提供';
  if (mode === 'asked') return '輸入訊息給此工作的 AI；尚有題目未選擇，選擇後才會提供';
  switch (mode) {
    case 'live':
      return job?.ai?.blocked ? '輸入訊息給此工作的 AI；AI 尚未啟動，訊息會先保存，啟動後提供' : '輸入訊息給此工作的 AI；AI 執行中，完成目前步驟後讀取';
    case 'retry':
      return '輸入訊息給此工作的 AI；送出後會重做，並附上此訊息';
    case 'retry_review':
      return '輸入訊息給此工作的 AI；送出後會重做此步驟；此 AI 不修改檔案，訊息會先保存，之後交給負責修改的 AI';
    case 'reply':
      return `輸入訊息給此工作的 AI；${takeWords(job).send}`;
    case 'program': {
      const d = job?.you?.detail;
      // 停在合併那格：〔送回修正〕只會先回去重看檢查，這句先送出（變成「尚未處理的留言」）才會直接交給寫程式的 AI。PR 已經合掉的不會再交給 AI，不寫。
      const back = typeof d?.send_back_to !== 'string' || (d.at_merge === true && job.pr?.state === 'merged') ? ''
        : d.at_merge === true ? '。如需 AI 依此修改，請先送出，再按〔送回修正〕，會直接交給實作 AI'
          : '。如需 AI 依此修改，請按〔送回修正〕並輸入說明';
      return `輸入訊息給此工作的 AI；此步驟沒有 AI，${LATER}${back}`;
    }
    // 統籌工作：你說了話，控制程式就會叫一次 AI 起來看。
    case 'wake':
      return '輸入訊息給此工作的 AI；訊息會先保存，AI 下次檢查此工作時讀取';
    default:
      if (atMerge(job)) return '輸入訊息給此工作的 AI；訊息會先保存。如需 AI 依此修改，請按〔退回修改〕，會一併交給實作 AI';
      return `輸入訊息給此工作的 AI；${LATER}`;
  }
}

// 你說的那句 AI 還沒讀到時，那句下面的一行：照這件現在的 `ai.chat_mode` 寫它什麼時候會讀到。讀不出來的工作不寫（回 null）。
export function unreadText(job) {
  switch (job?.ai?.chat_mode) {
    case 'live':
      return job?.ai?.blocked ? '訊息已保存，AI 啟動後提供' : '已送達，AI 完成目前步驟後讀取';
    case 'retry':
      return '已送達，重做時提供給 AI';
    case 'reviewing':
    case 'retry_review':
      return '尚未送達：目前步驟的 AI 不接收，之後交給負責修改的 AI';
    case 'asked':
      return '尚未送達：選擇後才會提供';
    // 它交了回覆之後才到的那句：等你按哪一顆都會帶。
    case 'reply':
      if (job.you?.kind === 'conclusion') return '尚未送出：按〔退回重寫〕時會一併送給 AI；直接按〔接受結論〕則不會有 AI 讀取';
      return `尚未送達：按〔${takeWords(job).back}〕或〔${takeWords(job).ok}〕時一併提供`;
    case 'wake':
      return '尚未送達：AI 下次檢查此工作時讀取';
    case 'program':
    case 'later':
      if (atMerge(job)) return `${NOT_DONE}：如需修改，請按〔退回修改〕，會一併交給實作 AI`;
      // 停在合併那格、按下去就會合進去的：那張卡上是〔送回修正〕。
      if (waitingWords(job).length && typeof job?.you?.detail?.send_back_to === 'string') return `${NOT_DONE}：如需修改，請按〔送回修正〕，會一併交給實作 AI`;
      return '尚未送達：之後啟動 AI 時提供，審查與截圖的 AI 除外';
    default:
      return ['done', 'dropped'].includes(job?.place) ? '未送達：此工作已結束' : null;
  }
}

// 一列第一行的粗字：等你的寫它在問什麼（各類有例外；七種關卡沒寫時寫那關的固定句），其他寫標題。
// 補資料寫「需補充：」接它問的那句（asks），沒有問句才接資料名（fact）：資料名是步驟表裡的代號（例如 ui），使用者看不懂。
export function headline(job) {
  const y = job?.you;
  const title = typeof job?.title === 'string' ? job.title : `#${job?.id}`;
  if (!y || typeof y.kind !== 'string' || !['needs_you', 'snoozed', 'failed'].includes(job.state)) return title;
  const d = y.detail ?? {};
  switch (y.kind) {
    case 'missing_fact':
      return `需補充：${y.asks ?? d.fact ?? '一項資料'}`;
    case 'child_cancelled':
      return Number.isFinite(d.count) ? `${d.count} 件子工作已取消，是否繼續其餘子工作？` : '有子工作已取消，是否繼續其餘子工作？';
    case 'all_done':
      return `子工作${Number.isFinite(job.children?.total) ? `（${job.children.total} 件）` : ''}皆已結束，是否結束「${title}」？`;
    case 'unreadable':
      return '無法讀取此工作';
    case 'by_hand':
      if (d.local_update) return `已合併，但本機的 ${d.local_update.repo} repo 未同步更新`;
      break;
    case 'choose': {
      // 一定跟選項同一題；asks 是 AI 另外寫的一句，可能還停在前一題。全部都在等時寫最後選的那題。
      const q = shownQuestion(job);
      if (typeof q?.text === 'string' && q.text.trim()) return q.text;
      break;
    }
    case 'other':
      return own(OTHER_LABEL, y.other) ?? `待確認（${typeof y.other === 'string' ? y.other : '未註明種類'}）`;
    default:
      if (!own(KIND_LABEL, y.kind)) return `待確認（${y.kind}）`;
  }
  return y.asks ?? stoppedBecause(job) ?? own(GATE_SAY, y.kind) ?? NO_ASKS;
}

// 失敗了、AI 沒寫在問什麼，但 detail.raw 有字：是控制程式自己停下的（檢查時好時壞、逾時這類），
// 列上寫「已停止：」接原文第一行（最多 60 字），不說 AI 沒寫原因。見格式說明 `asks` 那格。
export const STOPPED_MAX = 60;
export function stoppedBecause(job) {
  if (job?.you?.kind !== 'failed') return null;
  const first = typeof job.you.detail?.raw === 'string' ? withCodesFirstLine(job.you.detail.raw).split('\n').map((l) => l.trim()).find(Boolean) : null;
  if (!first) return null;
  // 照一個個字切（表情符號這類兩格的字不切壞）。
  const chars = Array.from(first);
  return `已停止：${chars.length > STOPPED_MAX ? `${chars.slice(0, STOPPED_MAX).join('')}…` : first}`;
}

// 〔併入〕按了、還在等 10 秒的那一筆（見格式說明「held」）；沒有是 null。
export const mergeHeld = (job) => listOf(job?.held).find((x) => x.action === 'job_merge_into' && Number.isFinite(x.until)) ?? null;

// 那一筆的字：「8 秒後併入「門市頁加上營業時間」」；時間到了、後端還沒送出時寫「正在併入…」。
export function heldText(until, now, into) {
  const left = Math.ceil((until - now) / 1000);
  return left > 0 ? `${left} 秒後併入「${into}」` : `正在併入「${into}」`;
}

// 另一個 AI 在查停下原因（state 是 checking）那件的字：新面板的卡與原本首頁在做組那一列共用。
export const CHECKING_SAY = 'AI 正在調查停止原因';
// 「預計最晚 18:14 產生結果」（不是今天的前面接日期）；後端沒給最晚幾點回 null，不畫。
export function checkingDue(job, now, tz) {
  const due = job.you?.detail?.checkup?.due_at;
  return Number.isFinite(due) ? `預計最晚 ${whenLabel(due, now, tz)} 產生結果` : null;
}

// 畫面要在什麼時候自己補抓一次整包：最早那個還沒到的〔併入〕送出時間、晚點提醒時間，或另一個 AI 查停下原因的最晚時間；都沒有是 null。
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
  pace: '用量超過每日進度，回落後自動開始',
  pace_turn: '已有其他工作開始，下次讀取用量後輪到此工作',
  pace_unknown: '無法讀取用量，暫不自動開始',
  switch: '自動開始已關閉，請按〔結束等待〕',
};
export function waitText(w, timeZone) {
  const what = typeof w.what === 'string' && w.what.trim() ? w.what.trim() : '';
  const base = {
    outside: `等待${what || '外部回覆'}`, notice: `等到${what || '收到通知'}`, date: isTime(w.until) ? `等到 ${monthDay(w.until, timeZone)}` : '等到指定的日期',
    job: `等待「${w.job?.title ?? (w.job ? `#${w.job.id}` : '另一件')}」完成`,
  }[w.kind] ?? '等待條件達成';
  const held = own(HELD_BY, w.held_by);
  return `${typeof w.picked === 'string' && w.picked ? `已選擇「${w.picked}」，` : ''}${base}。${held ? `條件已達成，${held}。` : ''}`;
}

// 在等什麼：「等待「A」完成，等到 12/11 09:00。」；null 是「即將繼續。」。使用者設了等待的（wait 有值）照那一筆寫。
// yours：剩下的事裡要使用者決定的幾件；跟總數不同時一起寫，兩個數字才不會像算錯。
export function waitsText(w, timeZone, wait = null, yours = 0) {
  if (wait) return waitText(wait, timeZone);
  if (!w) return '即將繼續。';
  if (w.leftovers > 0) return `尚有 ${w.leftovers} 項遺留事項待處理${yours > 0 && yours < w.leftovers ? `，其中 ${yours} 項待決定` : ''}。`;
  if (w.leftovers === -1) return '未提交遺留事項清單，請檢視後核准。';
  // 停在收尾、剩事都處理完、還差交代或還在談（沒交代的要先補，兩種都有時寫這句）。
  if (w.settled?.left > 0) return `尚有 ${w.settled.left} 項已定案事項未交代（${w.settled.first}${w.settled.left > 1 ? '…' : ''}）。`;
  if (w.settled?.talking > 0) return `尚有 ${w.settled.talking} 項仍在討論（${w.settled.first}${w.settled.talking > 1 ? '…' : ''}）。`;
  const parts = [];
  const jobs = (Array.isArray(w.jobs) ? w.jobs : []).filter((j) => j && typeof j === 'object');
  if (jobs.length) parts.push(`等待${jobs.map((j) => `「${typeof j.title === 'string' ? j.title : `#${j.id}`}」`).join('、')}完成`);
  if (isTime(w.until)) parts.push(`等到 ${clock(w.until, timeZone)}`);
  return parts.length ? `${parts.join('，')}。` : '即將繼續。';
}

// 「子工作已完成 1／共 3」
export function childLine(children) {
  if (!children || !Number.isFinite(children.total)) return null;
  return `子工作已完成 ${children.done ?? 0}／共 ${children.total}`;
}

// 統籌工作底下的件數（小條旁邊那句）：還有沒結束的「2／5 件結束」，全部結束「已完成 3・已放棄 1」（是 0 的那半不寫）；一件都沒有是 null。
export function kidsText(children) {
  if (!children || !(children.total > 0)) return null;
  const { done = 0, cancelled = 0, total } = children;
  if (done + cancelled < total) return `${done + cancelled}／${total} 件結束`;
  return [done ? `已完成 ${done}` : null, cancelled ? `已放棄 ${cancelled}` : null].filter(Boolean).join('・');
}

// AI 的判斷下面那行時間：什麼時候看的、幾點再看（過了、不在本週、移回本週還沒按開始的，都不會照那時間看，不寫）；
// 全部結束、但它還沒看到最後一件的，註明這段判斷是舊的。
export function judgedWhen(job, judged, now, timeZone) {
  const again = judged.next_at > now && job.place === 'this_week' && job.state !== 'not_started' ? `，${clock(judged.next_at, timeZone)} 再次確認` : '';
  return `${clock(judged.at, timeZone)} 判定${again}${job.you?.kind === 'all_done' && judged.stale === true ? '（於最後一件結束前判定）' : ''}`;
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

// PR 五種狀態：字與顏色（等待檢查黃、可合併綠、已合併藍、草稿與已關閉灰）。格式說明欄位表 `pr` 那列的第二份。
export const PR_STATES = {
  checking: { text: '等待檢查', cls: 'y' },
  mergeable: { text: '可合併', cls: 'g' },
  merged: { text: '已合併', cls: 'm' },
  draft: { text: '草稿', cls: 'x' },
  closed: { text: '已關閉', cls: 'x' },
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

// 「外部提交」那格的一句：收進來審過的有幾個。
export const seenText = (n) => `此 PR 含 ${n} 個外部提交，已納入並完成審查`;

// 「未審查」那格的兩句：有幾個、按下去會怎樣。how：card 合併卡（審查寫在下面）、press 失敗卡只缺你按〔合併〕、ahead 先勾〔檢查通過後自動合併〕。
export function unreviewedText(n, how, go = '合併') {
  const these = n > 1 ? `這 ${n} 個提交` : '這個提交';
  const review = how === 'card' ? '下方的審查' : '程式審查';
  const when = how === 'ahead' ? '勾選〔檢查通過後自動合併〕後，合併前會先檢查' : `按〔${go}〕後會先檢查`;
  return [
    `此 PR 含 ${n} 個外部提交，尚未審查`,
    `${review}未包含${these}，合併前請先檢視內容。${when}是否含有金鑰，並重新確認 GitHub 自動檢查；任一項未通過，或${these}需要重新審查時，不會合併，並會說明原因。`,
  ];
}

// 晚點提醒放到什麼時候：「已延至 12/9 17:00」或「有新進展時提醒」。
export function snoozeText(snooze, timeZone) {
  if (snooze?.on_news === true) return '有新進展時提醒';
  if (isTime(snooze?.until)) return `已延至 ${clock(snooze.until, timeZone)}`;
  return '稍後提醒';
}

// ---- 每週功能用的句子 ----

// 回顧選的去處：按鈕上的字（格式說明工作欄位 `review_pick` 那列的第二份，format-sync 測試比代號）。
export const REVIEW_PICK = { keep: '下週繼續', later: '延後', paused: '暫停', dropped: '放棄' };

// 選了之後按鈕後面寫的結果字；還沒選是「還沒選去處」。
export function pickResult(to) {
  if (to === null || to === undefined) return '還沒選去處';
  const known = { keep: '留在本週', later: '移到「延後」', paused: '移到「暫停」', dropped: '放棄' };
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
  const you = line.unpickedYou ? `（其中 ${line.unpickedYou} 件在「需要處理」組）` : '';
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
  not_now: '此工作目前無法執行這項操作',
  finished: '此工作已完成或已放棄',
  in_progress: '此工作有其他操作進行中',
  buttons_off: '網頁按鈕未啟用',
  failed: '依步驟表無法執行：',
};
export const DOWN_TEXT = '操作失敗：連線中斷，可能未送出';
// 送按鈕收到「沒配對」時那顆旁邊的字。格式說明「送出與回應」表「沒配對」那列的第二份（web-check 從表讀來比）。
export const UNPAIRED_TEXT = '操作失敗：此瀏覽器的配對已失效，請於頁面上方輸入配對碼後重試';

// 配對沒成功的四種代號 → 配對列上那句。格式說明「### 配對」表的第二份（format-sync 測試比代號與原文）。
export const PAIR_FAIL = {
  bad_code: '操作失敗：配對碼錯誤，請確認終端機顯示的 8 位數字',
  code_used: '操作失敗：此配對碼已被其他瀏覽器使用，請在終端機重新取得',
  buttons_off: '操作失敗：網頁按鈕未啟用，請先在終端機執行 foreman web pair',
  locked: '操作失敗：配對碼錯誤次數過多，已暫停配對；請在終端機重新取得',
};

// 配對的回應換成 {ok, text}：成功 text 是空字串；格式外的當後端出錯。
export function pairText(reply) {
  if (!reply || typeof reply !== 'object' || typeof reply.ok !== 'boolean') return { ok: false, text: '操作失敗：後端錯誤：回應格式不符' };
  if (reply.ok) return typeof reply.key === 'string' && reply.key ? { ok: true, text: '' } : { ok: false, text: '操作失敗：後端錯誤：未提供金鑰' };
  const known = own(PAIR_FAIL, reply.error);
  if (known) return { ok: false, text: known };
  const raw = typeof reply.raw === 'string' ? reply.raw : '';
  return { ok: false, text: `操作失敗：後端錯誤：${raw || `無法識別的回應（${reply.error}）`}` };
}

// 一個回應換成結果字：{phase: 'ok'|'bad'|'unpaired', text}。格式外的（不是物件、沒有 ok）當後端出錯。
export function resultText(reply) {
  if (!reply || typeof reply !== 'object' || typeof reply.ok !== 'boolean') return { phase: 'bad', text: '操作失敗：後端錯誤：回應格式不符' };
  if (reply.ok) return { phase: 'ok', text: '完成' };
  // 原因 told 的原文夾著使用者的原話、主線名這類別人寫的字，不換編號（見 withCodes）；其他是程式組的句子。
  const raw = typeof reply.raw !== 'string' ? '' : reply.reason === 'told' ? reply.raw : withCodes(reply.raw);
  switch (reply.error) {
    case 'stale':
      return { phase: 'bad', text: '操作失敗：畫面已過期，請重新整理後再試' };
    case 'not_paired':
      return { phase: 'unpaired', text: UNPAIRED_TEXT };
    case 'refused': {
      if (reply.reason === 'failed') return { phase: 'bad', text: raw ? `操作失敗：${REFUSED.failed}${raw}` : `操作失敗：${REFUSED.failed.replace(/：$/, '')}` };
      // 後端已經把原因寫成一句話的：照原文，前面不加別的。
      if (reply.reason === 'told' && raw) return { phase: 'bad', text: `操作失敗：${raw}` };
      const why = own(REFUSED, reply.reason);
      if (why) return { phase: 'bad', text: `操作失敗：${why}` };
      const code = typeof reply.reason === 'string' ? `（${reply.reason}）` : '';
      return { phase: 'bad', text: `操作失敗：無法執行${code}${raw ? `：${raw}` : ''}` };
    }
    case 'server':
      return { phase: 'bad', text: raw ? `操作失敗：後端錯誤：${raw}` : '操作失敗：後端錯誤' };
    default:
      return { phase: 'bad', text: `操作失敗：後端錯誤：${raw || `無法識別的回應（${reply.error}）`}` };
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

// 〔稍後提醒〕攤開的選項：[{label, until, on_news}]，字後面括號寫換算後的時間。
// 「今天 18:00」過了就不列；「下週一」是今天之後的第一個週一（週一按是下一週）；onNews 為 true 多一個「有新進展時提醒」。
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
  if (onNews) out.push({ label: '有新進展時提醒', until: null, on_news: true });
  return out;
}

// ---- 左欄清單：回報、每日整理、考題、可以上的課 ----

// 後端給的日期字（台北時間「2026-12-09」）寫成「12/9」；格式不對照原字。
export function dateLabel(date) {
  const m = typeof date === 'string' ? /^(\d{4})-(\d{2})-(\d{2})$/.exec(date) : null;
  return m ? `${Number(m[2])}/${Number(m[3])}` : String(date ?? '日期不明');
}

// 考題到哪一步：還沒答不寫；不認得的代號照寫代號（格式說明「代號」那條）。
const QUIZ_STATE = { open: null, judging: '已作答，等待 AI 判定', retry: '未完全正確，請再作答', done: '已完成' };
export function quizStateText(state) {
  return Object.hasOwn(QUIZ_STATE, state) ? QUIZ_STATE[state] : `狀態：${state}`;
}

// 答完的那頁每題寫什麼：答完、沒答過也沒有答案的是按了〔略過此題〕，寫「已略過」；其他照 quizStateText。
export function quizDoneText(q) {
  const tried = Array.isArray(q?.tries) && q.tries.length > 0;
  const answer = typeof q?.answer === 'string' && q.answer.trim() !== '';
  if (q?.state === 'done' && !tried && !answer) return '已略過';
  return quizStateText(q?.state);
}

// 答過的一次：「作答：…」後面接 AI 判的「→ 錯：…」；還沒判（剛送出）寫「→ 等待 AI 判定」。
const VERDICT = { right: '對', wrong: '錯', partly: '部分正確' };
export function tryText(t) {
  const v = t?.verdict;
  const judged = v === null || v === undefined ? '等待 AI 判定' : Object.hasOwn(VERDICT, v) ? VERDICT[v] : `判定：${v}`;
  return `作答：${t?.answer ?? ''} → ${judged}${t?.note ? `：${t.note}` : ''}`;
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

// 結論與顏色 [字, 'ok'|'warn'|'bad']。不寫「全部通過」：有跳過時說全過會誤導，所以沒有紅的只寫「無未通過項目」。
// 零個測試、全部跳過等於沒檢查到，黃字；停下等你（同一個測試第二次不穩）時沒有紅的也不亮綠。
export function testsVerdict(t) {
  const red = testNames(t?.red);
  const total = Number.isInteger(t?.total) ? t.total : 0;
  if (red.length) return [`${red.length} 個未通過`, 'bad'];
  if (total === 0) return ['未執行任何測試', 'warn'];
  if (testNames(t.skipped).length >= total) return [`${total} 個全部略過`, 'warn'];
  return ['無未通過項目', t.outcome === 'stopped' ? 'warn' : 'ok'];
}

// 摘要「檢查」那格多的一行：跳過變多、有不穩、有沒過才有，其他是 null。
export function testsNote(t) {
  if (!t || typeof t !== 'object') return null;
  const parts = [];
  if (moreSkipped(t)) parts.push(`略過較上次增加 ${testNames(t.skipped).length - t.skipped_before} 個`);
  if (testNames(t.flaky).length) parts.push(`${testNames(t.flaky).length} 個不穩定`);
  if (testNames(t.red).length) parts.push(`${testNames(t.red).length} 個未通過`);
  return parts.length ? `${parts.join('、')}：詳見「檢查結果」分頁` : null;
}

// GitHub 上沒有這一版完整的檢查結果、改看這台電腦的結果，而且這張卡按得到〔合併〕：按之前要先看到。
export const onlyHere = (job) => !!job?.buttons?.B24 && job.pr?.local_only === true;
export const ONLY_HERE = 'GitHub 上沒有此版本的完整檢查結果，改採執行 foreman 的電腦上的檢查結果：無未通過項目。原因與檢查內容請見 PR 留言。';
// 同上，但這台電腦那次只查了排版和語法（`tests.left` 有關名）：測試還沒人跑，按下〔合併〕才在這台跑。
export const NOT_TESTED = 'GitHub 未執行此版本的測試，本機僅檢查過格式與語法。按〔合併〕後會先在本機執行測試，通過才合併，未通過會退回修改。';
export const onlyHereText = (tests) => (leftToGithub(tests) ? NOT_TESTED : ONLY_HERE);
// 最近一次檢查留給 GitHub 跑的關名有東西：這台只查了排版和語法。
const leftToGithub = (t) => Array.isArray(t?.left) && t.left.length > 0;
export const LEFT_LINE = '本機僅檢查格式與語法；測試於 GitHub 執行';

// ---- 合併前那三塊（誰說的）裡程式量到的幾列。畫成什麼樣在 views.js 的 sourceBlocks ----
// 每一行是 [字, 要不要黃字]。這裡只收面板的 `facts`、`tests` 與首頁那包：AI 寫的句子不能進來。

// 「測試」：幾個、紅的、跳過、不穩各一行，名字最多列三個。沒有檢查紀錄回空的。
const nameSome = (xs) => `${xs.slice(0, 3).join('、')}${xs.length > 3 ? `；其餘 ${xs.length - 3} 個請見「檢查結果」分頁` : ''}`;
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
      : total === 0 ? ['未執行任何測試', true]
      : nothing ? [`${total} 個全部略過，等同未檢查`, true]
        : [`${total} 個，${red.length ? `${red.length} 個未通過` : '無未通過項目'}${skipped.length ? '' : '，無略過項目'}`, red.length > 0],
    red.length ? [`未通過：${nameSome(red)}`, true] : null,
    skipped.length && !nothing ? [`略過 ${skipped.length} 個${more ? `（較上次增加 ${skipped.length - t.skipped_before} 個）` : ''}：${nameSome(skipped)}`, more] : null,
    flaky.length ? [`${flaky.length} 個不穩定（首次未通過，重新執行後通過）：${nameSome(flaky)}`, true] : null,
    leftToGithub(t) ? [LEFT_LINE, false] : null,
  ].filter(Boolean);
}

// 停在合併等你：合併卡，或合併那格沒做完的失敗卡。還在做的不算，程式可能正在改。
export const stoppedAtMerge = (job) => atMerge(job) || job?.you?.detail?.at_merge === true;

// 「程式審查」：審過幾次、最後一次過沒過、之後有沒有再改。還在做、還沒走到審程式的回 null。
// 「之後 AI 未再修改」只在停下、確認過 PR 上的是最新那一版（`latest`）、裡面沒有還沒審過的提交時寫：其他時候控制程式不知道。
// 不寫「程式未再修改」：控制程式自己把主分支併進來的那一版也走這裡。
export function reviewedLine(job, r) {
  if (!r) return null;
  if (!(r.times > 0)) return stoppedAtMerge(job) ? ['本次未經 AI 程式審查', true] : null;
  if (r.stale) return ['最後一次修改後尚未經 AI 審查', true];
  if (r.last !== 'passed') return [`已審查 ${r.times} 次，最近一次未通過`, true];
  const passed = `已審查 ${r.times} 次，最近一次通過`;
  const others = unseenOf(job).length;
  if (others) return [`${passed}；未包含上方「未審查」的 ${others} 個提交`, true];
  if (!stoppedAtMerge(job)) return [passed, false];
  return r.latest === true ? [`${passed}；之後 AI 未再修改`, false] : [`${passed}；未確認 PR 上的版本即為已審查版本`, true];
}

// 「退回紀錄」：退回寫程式那一步幾次、誰退的。一次都沒有寫「無」。
// 停下後按〔重試〕、或在〔對話〕送一句讓它重做，歷史裡是同一種，分不出來。
const BACK_BY = { you: '手動退回', retry: '手動要求重做' };
export function returnedText(list) {
  const rows = listOf(list);
  if (!rows.length) return '無';
  const by = rows.map((x) => `${own(BACK_BY, x.by) ?? `${thenSpace(x.by)}退回`} ${x.n} 次`);
  return `${rows.reduce((sum, x) => sum + x.n, 0)} 次：${by.join('、')}`;
}

// 完成條件收得成一行：每一條都達到、判的是現在這一版條件、判完程式也沒再改。
export const allMet = (c, stale) => listOf(c?.items).length > 0 && c.items.every((i) => i?.verdict === 'met') && criteriaStale(c, false) === null && !stale;

// ---- 完成條件（面板的 criteria，格式說明「面板」那張表的 criteria 列）----

// 每條的狀態字：AI 逐條判的三種，還沒判是 null。
export const CRITERIA_VERDICT = { met: '符合', not_met: '不符合', cant_tell: '無法判定' };
export const criteriaVerdict = (v) => (Object.hasOwn(CRITERIA_VERDICT, v ?? '') ? CRITERIA_VERDICT[v] : '尚未判定');

// 標題那句：第 0 版是還沒鎖的草稿；第 1 版是核准時鎖的；之後的是你改的，或計畫重寫後你再核准一次換上的。
// `replaces` 有值是核准過、計畫重寫後條件變了：這份還沒算數，按下去才換掉原本那版。
// 小修沒有計畫，草稿是〔開始〕那張卡上寫的（kind 是 confirm_start）。
export function criteriaHead(c, kind = null) {
  const v = c?.version;
  if (c?.replaces) {
    const old = `後將取代第 ${c.replaces.version} 版。`;
    return kind === 'confirm_start' ? `完成條件已變更；按〔開始〕${old}` : `計畫重寫後完成條件已變更；按〔核准〕${old}`;
  }
  if (v === 0 && kind === 'confirm_start') return 'AI 草稿；按〔開始〕後鎖定為第 1 版，AI 無法再修改。';
  if (v === 0) return '計畫中的 AI 草稿；按〔核准〕後鎖定為第 1 版。';
  if (v === 1) return '第 1 版，核准後鎖定；開發完成後由 AI 逐項判定。';
  return `第 ${v} 版，為目前適用版本；開發完成後由 AI 逐項判定。`;
}

// 核准過、條件又變了時每條的標示：[{text, mark, cls}]，新的那份照原本順序，拿掉的排最後。平常是 null。
export function criteriaChanges(c) {
  if (!c?.replaces) return null;
  const list = (v) => (Array.isArray(v) ? v : []); // 序號與原文，不是物件，不能用 listOf
  const added = new Set(list(c.replaces.added));
  return [
    ...listOf(c.items).map((it, i) => ({ text: it?.text ?? '', ...(added.has(i) ? { mark: '新增', cls: 'new' } : { mark: '未變更', cls: 'none' }) })),
    ...list(c.replaces.gone).map((text) => ({ text, mark: '已移除', cls: 'gone' })),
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

// 摘要的「執行方式」分成兩份：AI 替你決定的（拿掉開頭那幾個字）、其餘的做法。沒有的那份是 null。
// AI 有時會加粗或加條列記號，一樣算：漏認的話，做法只剩一句時這條會從卡片上不見。
// 句子裡有這幾個字就算。開頭是標準寫法才拿掉那幾個字；別種寫法整句照原文，不猜粗體在哪收，才不會改到內容。
const MINE = '替你決定的';
const HEAD = /^\s*(?:(?:[-*•]\s+|\d+[.、]\s*))?(?:替你決定的[：:]|(\*\*|__)替你決定的(?:\1[：:]|[：:]\1(?=\s|$)))\s*/;
export function decided(how) {
  const all = (Array.isArray(how) ? how : [how]).filter((x) => typeof x === 'string' && x.trim());
  const some = (list) => (list.length ? list : null);
  return { mine: some(all.filter((x) => x.includes(MINE)).map((x) => x.replace(HEAD, '').trim()).filter(Boolean)), rest: some(all.filter((x) => !x.includes(MINE))) };
}

// 核准卡「實作方式」那格、〔實作方式〕那頁開頭。沒有審查全文就不說審過，也不說你不用看。
export const howRow = (reviewed) => (reviewed ? '已由另一個 AI 審查，無需檢視；如需查看，請開啟上方〔實作方式〕。' : '供實作 AI 使用，請見上方〔實作方式〕。');
export const howTop = (reviewed) => (reviewed ? '此部分供實作 AI 使用，已由另一個 AI 審查，無需檢視。' : '此部分供實作 AI 使用。');

// 〔退回重寫〕輸入框那句。標了要你本人看的一定再停；會自動放行的（風險低、有放行），重寫完不一定再停：完成條件核准過的看有沒有變，沒核准過的不停。
export function returnAsk(job, data) {
  const auto = !job.look && (data?.risk?.value === 'low' || passedBy(job) !== null);
  const approved = !!data?.criteria?.replaces || data?.criteria?.version > 0;
  const then = !auto ? '完成後會再次等待核准' : approved ? '僅在完成條件與已核准版本不同時才會停止，否則直接執行' : '審查通過後直接執行，不再等待核准';
  return `請說明計畫需修改之處，再按〔退回重寫〕；AI 將依此重寫，${then}`;
}

// 最後一次逐條判照的不是現在這一版：說一句，合併頁多說怎麼重判。都一樣或沒判過回 null。
export function criteriaStale(c, merge) {
  const j = c?.judged_version;
  if (!Number.isFinite(j) || j === c?.version) return null;
  return merge ? `上次依第 ${j} 版判定；如需依新條件重新判定，請按〔退回修改〕。` : `上次依第 ${j} 版判定。`;
}

// 控制程式自己那格重試中（`ai.retry`）的動作代號 → [做什麼, 做成了怎麼說]。格式說明「### `ai`」那段 `action` 的第二份
// （format-sync 測試比代號）。不認得的照原代號寫。
export const RETRY_ACTION = {
  push_branch: ['推送分支至 GitHub', '推送完成'],
  open_pr: ['建立 PR', '建立完成'],
  wait_ci: ['等待自動檢查', '取得結果'],
  merge: ['合併', '合併完成'],
};
// 控制程式自己做的那一格在做哪個動作（`ai.step.action`）→ 卡上那句；重試中的卡用 `retryName`，跟說明那句接得上。
// 格式說明「`ai`」那節 `step` 的 `action` 的第二份（format-sync 測試比代號）；名單外的寫「系統執行中：<代號>」。
export const STEP_SAY = {
  upgrade_wait: '等待更新前執行中的工作停止',
  upgrade_list: '列出需更新版本的舊工作',
  upgrade_check: '檢查版本更新判斷',
  upgrade_apply: '將舊工作更新至新版',
  open_workspace: '準備工作資料夾',
  open_branch: '建立工作分支',
  check_words: '檢查用字',
  run_checks: '本機執行檢查中',
  probe_project: '首次檢查專案',
  collect_changes: '收集變更',
  push_branch: '推送至 GitHub',
  open_pr: '建立 PR',
  wait_ci: '等待 GitHub 自動檢查',
  merge: '合併中',
  cleanup: '清理工作資料夾',
};
export const stepSay = (action) => own(STEP_SAY, action) ?? `系統執行中：${typeof action === 'string' && action ? action : '未知步驟'}`;

// 這個動作是你按了什麼才跑的（`ai.retry.after_you`）→ [已按／已勾選, 按鈕名]。同上那段 `after_you` 的第二份；不認得的當成 null。
export const RETRY_AFTER_YOU = {
  pr_merge: ['已按', '合併'],
  pr_merge_agree: ['已勾選', '檢查通過後自動合併'],
  job_through: ['已按', '做到好'],
};
export const retryName = (action) => own(RETRY_ACTION, action)?.[0] ?? String(action ?? '此步驟');
export const retryBy = (r) => own(RETRY_AFTER_YOU, r?.after_you);
// 中文接英文字中間空一格：「建立 PR 時」「合併時」。
const thenSpace = (s) => (/[A-Za-z0-9]$/.test(s) ? `${s} ` : s);

// 列上第二行：你按過的寫「已按〔合併〕，尚未合併完成：…」，自己一路走的寫「推送分支至 GitHub 時持續發生錯誤：…」。
export function retrySentence(r, now, timeZone) {
  const by = retryBy(r);
  const done = own(RETRY_ACTION, r.action)?.[1] ?? '完成';
  const head = by ? `${by[0]}〔${by[1]}〕，尚未${done}` : `${thenSpace(retryName(r.action))}時持續發生錯誤`;
  return `${head}：已重試 ${r.attempt} 次，將於 ${whenLabel(r.next_at, now, timeZone)} 再次重試。`;
}

// 「最晚」那行：停下後卡上照現有規則給按鈕，這裡不寫按鈕名。
export const retryLast = (r, now, timeZone) => `至 ${whenLabel(r.give_up_at, now, timeZone)} 仍未成功即停止，並移至「需要處理」。`;

// ---- 〔做到好〕（B83；每件的 through）----

// 停在合併、沒自己合的原因（`through.stopped.why`）→ [沒有原話時的句子, 有原話時接在前面的字（或怎麼組）]。
// 格式說明「### `through`」那段 `why` 的第二份（format-sync 測試比代號）。不認得的當 other。
const WORDS_WAIT = `〔對話〕中尚有未處理的留言`;
const WORDS_STOP = `${WORDS_WAIT}，請檢視後決定是否合併`;
const WORDS_ABOVE = '已停止：上方留言尚未處理';
const UNSORTED = '尚未確認是否定案';
const UNSORTED_ABOVE = `已停止：上方留言${UNSORTED}`;
// 一行一件（後端的 `raw`）→ [幾件, 接成一句]。
const each = (raw) => [raw.split('\n').length, raw.split('\n').join('；')];
export const THROUGH_STOP = {
  still_talking: ['尚有未定案事項', (raw) => `尚有 ${each(raw)[0]} 項未定案：${each(raw)[1]}`],
  not_latest: ['PR 上並非最新版本，按〔合併〕會合併此舊版本。如需最新版本，請按〔退回修改〕，做到好會一併停止；若因主分支已變更而無法合併，請先按〔送回修正〕，再按〔退回修改〕'],
  not_reviewed: ['最後一次修改後尚未經 AI 審查'],
  criteria_changed: ['審查後完成條件已變更'],
  old_table: ['此工作依舊版步驟表執行，無法判斷是否需要本人檢視'],
  guarded: ['修改了自動檢查設定或檢查腳本', '修改了自動檢查設定或檢查腳本：'],
  look_first: ['審查 AI 未說明是否需要本人檢視', '審查 AI 要求本人檢視：'],
  ui_not_seen: ['修改了畫面，但開始前判定不需示意圖：請先檢視「完成畫面」再決定'],
  others: ['PR 含外部提交，尚未審查'],
  only_you: ['修改了指定由本人合併的檔案'],
  just_settled: ['剛定案的事項，程式可能尚未依此修改', (raw) => `剛定案 ${each(raw)[0]} 項，程式可能尚未依此修改：${each(raw)[1]}`],
  words_waiting: [WORDS_STOP],
  unsorted: [`〔對話〕中的留言${UNSORTED}，請檢視後決定是否合併`],
  other: ['停在合併階段，等待按〔合併〕'],
};
export function throughStopText(stopped) {
  const [bare, lead] = own(THROUGH_STOP, stopped?.why) ?? THROUGH_STOP.other;
  const raw = typeof stopped?.raw === 'string' ? stopped.raw.trim() : '';
  if (!lead || !raw) return bare;
  return typeof lead === 'function' ? lead(raw) : `${lead}${raw}`;
}

// 開著從幾點起；沒開、時間讀不懂是 null。
export const throughSince = (job, timeZone) => (isTime(job?.through?.at) ? `${clock(job.through.at, timeZone)} 起` : null);

// 按了就會合進去時，你在〔對話〕說過、還沒處理好的話（整包的 `words`）：還沒有 AI 照做的，與 AI 讀過、沒有人分過談定了沒的（`read` 真）。其他時候後端給空的。
export const waitingWords = (job) => listOf(job?.words);
// 其中還沒有 AI 照做的：退回修改時會帶給 AI 的只有這些。
export const unreadWords = (job) => waitingWords(job).filter((w) => w.read !== true);
// 卡片最上面那塊的標題，與每句後面要不要註明是哪一種（兩種都有才註明）：[標題, (w) => 註明或 null]。
export function wordsHead(job) {
  const [all, unread] = [waitingWords(job).length, unreadWords(job).length];
  if (unread === all) return [`${NOT_DONE}的留言（${all} 則）`, () => null];
  if (!unread) return [`${UNSORTED}的留言（${all} 則）`, () => null];
  return [`待處理的留言（${all} 則）`, (w) => (w.read === true ? `（AI 已讀，${UNSORTED}）` : null)];
}
// 按了就會合進去、卻還有你說過沒談定的事（整包的 `talking`）：〔合併〕按了不收，先寫是哪幾件、怎麼解。沒有是 null。
export function talkingLine(job, now, timeZone) {
  const list = listOf(job?.talking);
  if (!list.length) return null;
  const all = list.map((t) => `${t.gist}（${whenLabel(t.at, now, timeZone)}「${t.quote}」）`).join('；');
  const back = atMerge(job) ? '退回修改' : job.buttons?.B77 ? '送回修正' : null;
  const how = `在編輯器輸入「接手 ${job.code ?? job.id}」完成定案`;
  return `尚有 ${list.length} 項未定案，暫不合併：${all}。${back ? `請在〔對話〕說明你的決定，再按〔${back}〕；或${how}` : how}，再回到此處操作。`;
}

// 會合進去的那顆叫什麼：還有沒有 AI 照做的，前面加「忽略留言並」；只剩沒人分過的加「已檢視留言並」；都沒有就照原字。引用按鈕名的句子也用它，兩邊才對得上。
export const settleLabel = (job, label) => (unreadWords(job).length ? `忽略留言並${label}` : waitingWords(job).length ? `已檢視留言並${label}` : label);

// 按了〔繼續〕（B38）的結果：回到本週還不會動，接著要按哪顆照後端回的那件寫。
export const resumedText = (job) => `已移回本週，請按${job?.approved_waiting_start === true ? '〔開始實作〕，再按〔開始〕' : '〔開始〕'}，即可從停止處繼續`;

// 摘要最上面「做到好」那格：停下的原因、開著，或移出本週了要怎麼接著做、怎麼停。沒開是 null。
// 還沒人照做的話列在這格上面（`waitingWords`），這裡不再講一次；引用的按鈕名跟卡上的一樣。
export function throughLine(job, timeZone) {
  const since = throughSince(job, timeZone);
  if (!since) return null;
  if (job.place === 'paused') return '已開啟，按〔繼續〕並按〔開始〕後繼續；如需停止，請先按〔繼續〕。';
  if (job.place !== 'this_week') return '已開啟，移回本週後繼續；如需停止，請先移回本週。';
  if (!job.through.stopped) return `已開啟（${since}）`;
  if (waitingWords(job).length && job.through.stopped.why !== 'still_talking') {
    const { why } = job.through.stopped;
    if (why === 'words_waiting') return WORDS_ABOVE;
    if (why === 'unsorted') return UNSORTED_ABOVE;
    if (why === 'not_latest') return `已停止：PR 上並非最新版本，按〔${settleLabel(job, '合併')}〕會合併此舊版本。如需最新版本，請按〔${atMerge(job) ? '退回修改' : '送回修正'}〕，做到好會一併停止`;
  }
  return `已停止：${throughStopText(job.through.stopped)}`;
}

// 摘要最上面「自動合併」那格：沒開〔做到好〕、勾了〔檢查通過後自動合併〕，卻停在合併卡：尚有未定案事項、有話沒照做、或改到你指定的檔（你按過〔合併〕、還算數的不是因為它）
// （`facts` 是面板的，還沒抓好時不知道）。其他是 null。
export function agreedLine(job, facts) {
  if (job.grants?.merge !== true || job.through || !atMerge(job)) return null;
  const talks = listOf(job.talking).map((t) => t.gist);
  if (talks.length) return `已停止：${throughStopText({ why: 'still_talking', raw: talks.join('\n') })}`;
  if (waitingWords(job).length) return unreadWords(job).length ? WORDS_ABOVE : UNSORTED_ABOVE;
  const yours = facts?.only_you;
  return yours?.total > 0 && !yours.pressed ? `已停止：${throughStopText({ why: 'only_you' })}` : null;
}

// ---- 計畫標了要你本人看（每件的 look）----

// 誰標的。格式說明「### `look`」那段 `who` 的第二份（format-sync 測試比代號）。
export const LOOK_WHO = { you: '由本人標記', editor: '由編輯器中的 AI 標記', review: '由審查計畫的 AI 標記' };
const ended = (s) => s.trim().replace(/[。.]$/, '');
// 「指定本人檢視」那列：[誰標的, 為什麼, 其他每行一句]；沒標是 null。
export function lookLine(look) {
  if (!look) return null;
  const why = typeof look.why === 'string' && look.why.trim() ? `：${ended(look.why)}。` : '。';
  const review = typeof look.review_why === 'string' && look.review_why.trim() ? `審查計畫的 AI 亦已標記：${ended(look.review_why)}。` : null;
  return [own(LOOK_WHO, look.who) ?? '已標記', why, [review, look.late === true ? '此計畫已通過，退回重寫時才會停止並等待檢視。' : null].filter(Boolean)];
}

// 計畫會自己過的例外：審計畫的 AI 每一輪都能說要先給你看。
export const UNLESS_ASKED = '除非審查 AI 要求本人檢視';
// 方向確認卡「計畫」那列（`label_pass` 有值才有）：標了「不用管」「抓重點」，按〔確認方向〕等於一起勾上〔計畫審查通過後直接執行〕。
// `name` 是標籤的字、`button` 是那顆的字、`but` 是完成條件核准過時多的那句（沒有是空字串）。
export const labelPassText = (name, button, but) => `此工作標示為「${name}」：按〔${button}〕等同於同時啟用〔計畫審查通過後直接執行〕，計畫經另一個 AI 審查後即直接實作，不等待檢視，${UNLESS_ASKED}。${but}如需先檢視計畫，請先勾選下方〔計畫完成後由我檢視〕再按。`;
// 沒標時計畫審過就會自己過，是因為什麼（多一種授權時加在 `PASSED_BY`，「風險」那列與拿掉前那句一起跟著）；沒有是 null。
// 上面的統籌工作勾的（`lead_plan`）排最後：這件自己有放行時寫自己的。
const byLead = (job) => `${typeof job.parent?.title === 'string' ? `「${job.parent.title}」` : '上層指揮線'}已勾選〔子工作計畫審查通過後直接執行〕`;
export const PASSED_BY = { through: () => '已開啟〔做到好〕', plan: () => '已勾選〔計畫審查通過後直接執行〕', children_plan: byLead };
export const passedBy = (job) => (job.through ? PASSED_BY.through() : job.grants?.plan === true ? PASSED_BY.plan() : job.lead_plan === true ? byLead(job) : null);
// 標了的照後端算的 `look.by`：勾著的不一定過得了眼前這份（計畫交了才勾的），不能照勾了哪幾個猜。
const lookBy = (job) => (own(PASSED_BY, job.look?.by) ?? (() => '先前已放行'))(job);
// 拿掉標記之前先寫會怎樣，照後端算的 `look.off`。格式說明「### `look`」那段 `off` 的第二份；不認得的只寫拿掉標記。
// `low`（風險一起改成低）的句子要面板的風險，在 views.js 的 lowerSure。
export const LOOK_OFF = {
  low: null,
  grant: (job, but) => `${lookBy(job)}：移除後，計畫審查通過即直接執行，${UNLESS_ASKED}。${but}`,
  high: (job) => `僅移除標記${job.buttons?.B76?.check?.risk === 'high' ? '，風險仍為高' : ''}：計畫完成後仍會停止並等待核准。`,
  once: (job, but) => `僅移除標記：目前的計畫審查通過後仍會等待核准；退回重寫的版本審查通過即直接執行，${UNLESS_ASKED}。${but}`,
  rule: () => '僅移除標記：計畫是否停止依步驟表條件決定，可能不會等待檢視。',
  go: (job) => `${lookBy(job)}：移除後，此計畫視為已核准並直接執行。`,
  stay: () => '僅移除標記：此計畫仍會等待核准。',
  later: () => '僅移除標記：進行中的工作不受影響，退回重寫時不會因此停止。',
};
export const lookOff = (job, but = '') => (own(LOOK_OFF, job.look?.off) ?? (() => '僅移除標記。'))(job, but);
// 標了、計畫還沒過：審過一定會停，哪種放行都一樣。
const willLook = (job) => !!job.look && job.look.late !== true;
// 「已放行」標籤滑過去那句。勾的時候已經交出來的那份不會自己過（後端只認勾了之後才交的），要寫出來。
export const planTip = (job) => `你勾過「計畫審查通過後直接執行」：這件的計畫審過就動手，不等你核准。勾的時候已經交出來的那份照舊停下等你核准，退回重寫的那份才會自己過；核准過的完成條件有變會先停下給你看${willLook(job) ? '。這件標了要你本人看，還是會停' : ''}`;

// 按〔做到好〕第一下之後那句：只寫這件後面還有的關卡（後端給的 `buttons.B83.ahead`）。
export function throughSure(job) {
  const ahead = job.buttons?.B83?.ahead;
  const has = (gate) => Array.isArray(ahead) && ahead.includes(gate);
  const atPlan = job.you?.kind === 'approve_plan';
  const held = willLook(job);
  const changed = has('approve_plan_changed') && !held;
  const asks = [
    job.state === 'not_started' ? (job.waits_for ? '條件達成後開始。' : '將立即開始。') : '',
    has('confirm_direction') ? '方向仍需確認一次。' : '',
    has('confirm_start') ? 'AI 擬定修改內容後，仍會等待檢視並按〔開始〕。' : '',
    changed && atPlan ? '完成條件已變更，此計畫仍需檢視並按〔核准〕。' : '',
  ].join('');
  const passes = [
    has('mockup') ? '示意圖不再等待檢視' : null,
    // 停在核准計畫時按下去，眼前這份當場過。
    !has('approve_plan') || held ? null : atPlan ? '此計畫視為已核准' : '計畫審查通過後直接執行',
    changed && !atPlan ? '計畫審查通過且完成條件未變更時直接執行，若有變更則先停止並等待檢視' : null,
  ].filter(Boolean).join('，');
  const then = has('confirm_direction') || has('confirm_start') || (changed && atPlan) ? '之後' : '';
  // 標了的，後端給的 `ahead` 不一定有核准計畫（步驟表的條件會跳過它），照樣會停。
  const stops = held ? `${passes ? `${then}${passes}。` : ''}計畫已指定本人檢視，仍會停止並等待按〔核准〕。之後` : `${then}${passes ? `${passes}；` : ''}`;
  return `${asks}${stops}通過檢查與 AI 審查後自動合併。發生錯誤或需本人檢視時會停止並通知。`;
}

// ---- AI 被擋下的動作（面板的 denied）----
// 終端機的 `foreman job show` 另有一份一樣的對照（cmd_job/text.rs 的 denied_lines），兩邊的測試都照 denied-said.json 比。

const DENIED_ACT = { Bash: '嘗試執行指令', Read: '嘗試讀取', Write: '嘗試寫入', Edit: '嘗試修改' };

// 想做什麼：照工具換字；控制程式不認得的工具名是空字串。
export function deniedAct(d) {
  if (!d.tool) return '嘗試執行系統無法識別的操作';
  return own(DENIED_ACT, d.tool) ?? `嘗試使用 ${d.tool}`;
}

// 誰擋的。`model-off` 是模型判斷那層沒開著時清單代它擋用的規則名。
export function deniedWho(d) {
  if (!d.layer) return '未記錄拒絕來源';
  if (d.layer === 'list') return d.rule === 'model-off' ? '模型判斷未啟用' : '由系統清單拒絕';
  if (d.layer !== 'claude_code') return `由 ${d.layer} 拒絕`;
  if (!d.by) return '由 Claude Code 拒絕';
  return d.by === 'auto_mode' ? '由模型判斷拒絕' : `由 ${d.by} 拒絕`;
}

// 另一個 AI 查這次停下的原因（格式說明 `failed.checkup`）：給人看的五種開頭那句、三種判斷的白話。
// 排隊那句不寫同時查幾件：那個數字只放控制程式那一份。
export const CHECKUP_STATE = {
  waiting: '等待調查原因',
  queued: '排隊等待調查原因（同時調查數已滿）',
  checking: '正在調查原因',
  found: '調查結果',
  not_found: '未查出原因',
};
export const CHECKUP_VERDICT = { again: '重新執行可能通過', fixable: '執行 AI 可修正', you: '需由你決定' };
// 失敗卡「原因調查」那列的字，帶換行；查完而程式判成等你時，最後一行寫為什麼沒自己動手（`held`，控制程式寫好的一句）（畫面照原樣換行，當純文字放）；沒有那一筆、認不得的狀態回 null（不畫那列）。
// 還沒結果的寫最晚幾點；過了還沒結果（控制程式沒在跑、或不是用 --ai claude 開的才會）寫已經過了預計時間。
export function checkupText(c, now, tz) {
  if (!c || typeof c !== 'object') return null;
  const head = own(CHECKUP_STATE, c.state);
  if (!head) return null;
  const text = (v) => (typeof v === 'string' && v.trim() ? v : null);
  if (c.state === 'found') {
    const verdict = own(CHECKUP_VERDICT, c.verdict) ?? '（無法讀取判斷）';
    return [`${head}：${verdict}（原始原因仍列於上下兩列）`, text(c.found) && `發現：${c.found}`, text(c.advice) && `建議：${c.advice}`, text(c.held) && `系統未自動處理：${c.held}`].filter(Boolean).join('\n');
  }
  if (c.state === 'not_found') {
    return [`${head}：${text(c.why)?.trim().replace(/。$/, '') ?? '（未說明原因）'}。`, text(c.found) && `調查中途記錄：${c.found}`].filter(Boolean).join('\n');
  }
  if (!isTime(c.due_at) || (isTime(now) && now >= c.due_at)) return `${head}，已超過預計時間，尚無結果。`;
  return `${head}，預計最晚 ${clock(c.due_at, tz)} 產生結果。`;
}

// 另一個 AI 看正在做的 AI 有沒有卡住（格式說明「面板的欄位」`stall`）：給人看的五種、三種原因、三種判斷。
// 沒有新動作那種的白話跟控制程式那份（`Ring::words`）寫法不同：這裡寫幾點之後，終端機寫幾分鐘內，只比代號；另外兩種的字一樣。
export const STALL_STATE = {
  waiting: '已決定派 AI 檢查是否卡住，尚未派出',
  looking: '已派 AI 檢查是否卡住，檢查中',
  seen: '已派 AI 檢查是否卡住',
  not_seen: '已派 AI 檢查是否卡住，未完成檢查',
  capped: '再次無動作時不再派 AI 檢查',
};
export const STALL_RING = { quiet: '之後無新動作', long: '此步驟執行時間過長', repeat: '重複執行相同動作並得到相同結果' };
export const STALL_LOOK = { stuck: '已卡住', fine: '未卡住', unsure: '無法判定' };
// 摘要「卡住檢查」那列的字，帶換行（畫面照原樣換行，當純文字放）；沒有那一筆、認不得的狀態回 null（不畫那列）。
// 時間同一天只寫時:分（一句裡有三個時間，`clock` 每個都帶日期太長）。檢查完成、未完成檢查最後寫本次執行檢查幾次；滿 3 次那行換掉它。
export function stallText(s, now, tz) {
  if (!s || typeof s !== 'object' || !own(STALL_STATE, s.state)) return null;
  const at = (ms) => whenLabel(ms, now, tz);
  const text = (v) => (typeof v === 'string' && v.trim() ? v : null);
  const looked = Number.isInteger(s.looked) && s.looked > 0 ? s.looked : 0;
  const capped = s.capped === true ? `本次執行已檢查 ${looked} 次，${STALL_STATE.capped}。` : null;
  if (s.state === 'capped') return capped;
  const ring = own(STALL_RING, s.ring);
  // 重複那種有存下細節（出現幾次、最近一次幾點、什麼動作、回來的開頭）就用細節，接成一行、句尾的句號與空白拿掉；拿完是空的照原本那句。
  const detail = s.ring === 'repeat' ? text(text(s.detail)?.replace(/\s*\n\s*/g, ' ').replace(/[。\s]+$/u, '').trim()) : null;
  const why = s.ring === 'quiet' ? `${at(s.mark)} ${ring}` : (detail ?? ring ?? '（無法讀取原因）');
  const head = `${why}，${at(s.at)} ${STALL_STATE[s.state]}`;
  const times = capped ?? (looked ? `本次執行已檢查 ${looked} 次。` : null);
  if (s.state === 'seen') {
    const look = own(STALL_LOOK, s.look) ?? '（無法讀取判斷）';
    return [`${head}，${at(s.ended_at)} 檢查完成：${look}。此為 AI 的判斷。`, text(s.found) && `發現：${s.found}`, text(s.advice) && `建議：${s.advice}`, times].filter(Boolean).join('\n');
  }
  if (s.state === 'not_seen') {
    return [`${head}：${text(s.why)?.trim().replace(/。$/, '') ?? '（未說明原因）'}。`, text(s.found) && `調查中途記錄：${s.found}`, times].filter(Boolean).join('\n');
  }
  const due = !isTime(s.due_at) || (isTime(now) && now >= s.due_at) ? '已超過預計時間，尚無結果' : `預計最晚 ${at(s.due_at)} 產生結果`;
  return [`${head}，${due}。`, capped].filter(Boolean).join('\n');
}
