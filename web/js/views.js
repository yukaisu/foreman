// 右側面板的內容：一件工作的面板（摘要、計畫、審查全文、示意圖、檢查結果、產出、對話）與改版報告面板。
// 外框在 panel.js；面板內容打開時才向後端要（source.js 的 panel、file），按鈕跟列上同一套（rows.js 的 button），
// 句子怎麼組在 text.js。拿不到內容時面板照樣打開，寫原因與〔重試〕。
import { h, fill, icon, okLink, okSrc } from './dom.js';
import { asYou, fromLeftover, kindOf, onBoard, slotOf } from './board.js';
import { renderMd } from './md.js';
import { waitingWords, unreadWords, wordsHead, talkingLine, settleLabel, askedQuestion, chatHint, GATE_SAY, shownQuestion, conclusionNotes, takeWords, unreadText, childLine, clock, criteriaChanges, criteriaHead, criteriaStale, criteriaVerdict, decided, howRow, howTop, planHalves, returnAsk, deniedAct, deniedWho, headline, judgedWhen, labelPassText, lookLine, lookOff, passedBy, UNLESS_ASKED, KIND_LABEL, mergeHeld, moreSkipped, prText, resumedText, snoozeText, testNames, onlyHere, onlyHereText, testLines, testsNote, testsVerdict, reviewedLine, returnedText, allMet, stoppedAtMerge, throughLine, agreedLine, othersOf, unseenOf, seenText, unreviewedText, waitsText, whyText, retryBy, retryName, whenLabel, checkupText, stallText, withCodes, withCodesFirstLine } from './text.js';
import { draft, dropFilled, dropHint, fillDraft, hintFor, markSeen, resultFor, setDraft } from './act.js';
import * as homePanel from './panel.js';
import { file as getFile, nowMs, panel as getPanel } from './source.js';
import {
  answerWaits, button, byHandList, checkbox, DEPTH, directionLabel, DROP_SETTLES, factInputs, handItems, kidsBar, newJobActs, quizToggle, rowState, snoozeArea, stateIcon, whyLine, workButtons,
  prTag, resultSpan, retryOf, tell,
} from './rows.js';
import { quizArea, quizOf } from './quiz.js';
import { pickerBack } from './picker.js';
import { pausedReady, pausedRows, pausedText } from './paused.js';
import { afterSend, opinionNote } from './work-opinion.js';

// 面板摘要的十五個欄位：格式說明「面板的摘要」表的第二份（format-sync 測試比）。
export const SUMMARY_KEYS = ['want', 'how', 'not_doing', 'review_note', 'outcome', 'changes', 'deleted', 'take', 'opinion', 'conclusion', 'report', 'cancelled', 'others', 'steps', 'did', 'scope'];

// openList：打開左欄某一類清單（lists.js 的 openList；由 main.js 交進來，這支不 import lists.js，免得兩支互相 import）。
// flashLine：總表某一行亮一下（table.js 的 flashLine；同上由 main.js 交進來）。
// host：這些內容畫在哪個外框裡。預設是原本首頁的右側面板；新面板（work.js）交自己的一份。
//   key() 現在開著哪個、redraw() 重畫、show(分頁)、close()、snoozed() 選好晚點提醒之後、picks 選項由外框自己畫、
//   waits 這幾顆也要等內容讀到才按得動（NEEDS_PANEL 以外的）、
//   reloads 內容還沒定下來時（暫停後正在停下）那個外框會自己重抓、yours(編號) 那件剩下的事裡幾件要使用者決定（外框自己有寫這個數字才給）
const HOME = {
  key: homePanel.panelKey, redraw: homePanel.redrawPanel, show: homePanel.showTab, close: homePanel.closePanel,
  // 面板關掉、總表「晚點提醒 N 件」那行亮一下，看得到那件去了哪。
  snoozed: () => { homePanel.closePanel(); deps.flashLine?.('snoozed'); },
  picks: false,
  waits: new Set(),
};
let deps = { getView: () => null, tz: 'Asia/Taipei', reload: async () => {}, catchUp: async () => {}, openList: null, flashLine: null, host: HOME };
const { openPanel } = homePanel;
const panelKey = () => deps.host.key();
const redrawPanel = () => deps.host.redraw();
const showTab = (tab) => deps.host.show(tab);
const closePanel = () => deps.host.close();
export function setupViews(d) {
  deps = { ...deps, ...d };
}

// 面板內容快取：鍵是 job:412、rev:3；值 {state: 'loading'|'ok'|'bad', data, why}。
const cache = new Map();
// 開著的面板現在畫的是第幾版、什麼時候換上來的（這頁第一次看到它不算換；關掉再打開、中間換過版的算）：剛換上來的那 0.6 秒不收同意類的按鈕，見 act.js。
const shown = new Map();
// 每個面板自己的小狀態：攤開了什麼（晚點提醒、清單）、產出打開哪個檔。
const opened = new Set();
const files = new Map();
// 面板上最後一次按複製的：{key, say, over}。剪貼簿寫回來之前或之後面板都可能重畫（收到新資料），
// 所以結果字記在畫面外：每次畫照它填，寫回來時填到畫面上現在那一格（data-copy 是 key 的那格）。
let copied = null;
const copiedSay = (key) => (copied?.key === key ? copied.say : null);
// 〔複製原文〕那格跟按鈕的結果字共用，可能還留著紅字或綠字的樣式：寫複製的字時一起換回一般字色。
const showCopied = (el, say) => {
  el.className = 'res';
  fill(el, say);
};

const PLACE_LABEL = { undecided: '未決定', later: '延後', paused: '暫停', done: '已完成', dropped: '放棄' };
const SLOT_LABEL = { you: '需要處理', snoozed: '稍後提醒', working: '執行中', waiting: '等待中', not_started: '未開始', finished: '已完成' };
const objects = (v) => (Array.isArray(v) ? v.filter((x) => x && typeof x === 'object') : []);
const str = (v) => (typeof v === 'string' && v.trim() ? v : null);

function ctxOf(view) {
  return {
    up: view.transport === 'up', snapshot: view.snapshot, now: view.now, tz: deps.tz, children: {}, above: {}, sel: null,
    isOpen: (k) => opened.has(k),
    toggle: (k) => { opened.has(k) ? opened.delete(k) : opened.add(k); redrawPanel(); },
    openJob: (_job, tab) => showTab(tab ?? 'sum'),
    openRev: () => {},
    openReport: () => {},
  };
}

// ---- 一格一格的字 ----

// 一列「左邊小標、右邊內容」；內容是 null 不畫，陣列畫成有編號的清單。
function kv(k, v, empty = null) {
  const val = Array.isArray(v) ? (v.length ? h('ol', {}, v.map((x) => h('li', {}, x))) : null) : v ?? empty;
  if (val === null || val === undefined || val === '') return null;
  return h('div', { class: 'kv' }, h('span', { class: 'k' }, k), h('div', { class: 'v' }, val));
}
// 長文（回報、錯誤原文、不是 .md 的檔）：照原文換行，不排版。AI 的回覆、計畫、審查全文與 .md 檔排版，見 md.js。
const doc = (text) => h('div', { class: 'doc' }, text);
const maybeDoc = (text) => (text ? doc(text) : null);
const hint = (text) => h('p', { class: 'hint' }, text);
// 按鈕下面那幾句：要照著做的話，用正常字色。
const footNote = (text) => h('p', { class: 'foot-note' }, text);

// 按〔重試〕之後還是連不上：跟第一次那句不同，看得出剛才真的又試過。不寫時間：假資料的「現在」是固定的，
// 印真時鐘會跟頁頂對不上。左欄清單（lists.js）也用。
export const AGAIN_TEXT = '重試後仍無法連線';

// 「讀取中…」那行：第一次拿、還沒有內容時寫；按〔重試〕（busy）時就算手上有上次的內容也寫。
export const loadingNow = (entry) => entry?.state === 'loading' && (!entry.data || entry.busy === true);

// 拿不到內容那一行：原因＋〔重試〕。左欄清單（lists.js）也用。
export function failLine(entry, retry) {
  return h('div', { class: 'miss', role: 'status' }, h('span', {}, entry.why), h('button', { class: 'btn ghost sm', type: 'button', on: { click: retry } }, '重試'));
}

// ---- 讀面板內容 ----

async function loadEntry(key, q) {
  const view = deps.getView();
  if (view?.transport !== 'up') {
    cache.set(key, { state: 'bad', why: '連線中斷，無法取得內容', data: cache.get(key)?.data ?? null, down: true });
    return redrawIf(key);
  }
  // 重抓時先留著上次的內容照樣畫，回來再換。
  const prev = cache.get(key);
  const asked = q.job !== undefined ? view?.snapshot?.jobs?.find((j) => j?.id === q.job)?.version : undefined;
  cache.set(key, { state: 'loading', data: prev?.data ?? null, busy: prev?.busy === true });
  redrawIf(key);
  let reply;
  try {
    reply = await getPanel(q);
  } catch {
    cache.set(key, { state: 'bad', why: '無法取得內容：連線中斷', data: prev?.data ?? null, down: true });
    return redrawIf(key);
  }
  const data = q.job !== undefined ? reply?.panel : q.report !== undefined ? reply?.report_panel : reply?.revision_panel;
  // 記下抓的時候這件是第幾版：之後整包裡它變新了，jobSpec 會重抓（見那裡）。
  if (reply?.ok === true && data && typeof data === 'object') cache.set(key, { state: 'ok', data, version: asked });
  else cache.set(key, { state: 'bad', why: `無法取得內容：${reply?.error === 'not_found' ? '後端沒有此工作的內容' : str(reply?.raw) ?? '回應格式不符'}`, data: prev?.data ?? null });
  redrawIf(key);
}

function redrawIf(key) {
  if (panelKey() === key) redrawPanel();
}

// 〔重試〕：按下先寫「讀取中…」；連不上時先重抓整包，連得上了再要面板。
// 還是連不上就改寫另一句（loadEntry 斷線時會把原因蓋回第一次那句，所以等它跑完再改）。
async function retry(key, q) {
  const prev = cache.get(key);
  cache.set(key, { state: 'loading', data: prev?.data ?? null, busy: true });
  redrawIf(key);
  const view = deps.getView();
  // 重新連上時內容有變就整頁重畫（頁頂的連線燈、配對列跟著換），不只重抓。
  if (view?.transport !== 'up') await deps.catchUp();
  await loadEntry(key, q);
  const now = cache.get(key);
  if (now?.state === 'bad' && now.down) {
    cache.set(key, { ...now, why: AGAIN_TEXT });
    redrawIf(key);
  }
}

// ---- 一件工作的面板 ----

// from {label, onClick, key}：從左欄清單打開時，標題第一段換成它（點了回清單），關掉時焦點還給左欄那一項；總表打開是 null。
// 打開後那件換了去處（例：在面板裡按〔排入本週〕離開以後），標題第一段改回它現在的組名，不再指回已經沒有它的清單。
// from.place 是打開它的那份清單的去處；那件本來就不在這份清單（例：放棄清單裡〔看那件〕打開的是它被併進去、還在做的那件），
// 一打開就寫它現在的組名（「執行中 › 那件」），不寫「放棄 › 那件」。
export function openJobPanel(job, tab = null, from = null) {
  const key = `job:${job.id}`;
  const back = from ? { ...from, place: from.place ?? null } : null;
  if (!jobSpec(job.id, back)) return;
  dropHint(job);
  copied = null; // 重新打開：剪貼簿可能早就換別的了，不再寫「已複製」。
  // 每次打開都重抓一次（對話、示意圖會變），上次的內容先照樣畫；連不上時 loadEntry 當場記成拿不到，所以 spec 在它之後才組。
  loadEntry(key, { job: job.id });
  openPanel({ ...jobSpec(job.id, back), key, tab: tab ?? 'sum', back: pickerBack(), origin: from?.key ?? null, refresh: () => jobSpec(job.id, back) });
  // 打開就記成看過這件（B78）：列上「新的」亮底消失。只在配對過、按鈕開著時送，見 act.js 的 markSeen。
  markSeen(job);
}

// 新面板用：同一件的分頁、內容、按鈕區，外框與標題自己畫。parts() 是還沒排版的按鈕區；停在〔對話〕時不要叫它，
// 叫了就會記成「這一版畫給他看過了」。
// data、state 是抓到的面板內容與抓得怎樣（loading、ok、bad）；重抓時 data 是上次的。沒有這件回 null。
export function jobView(id) {
  const view = deps.getView();
  const spec = jobSpec(id);
  if (!spec) return null;
  const job = view.snapshot.jobs.find((j) => j?.id === id);
  const ctx = ctxOf(view);
  const entry = cache.get(`job:${id}`);
  return { tabs: spec.tabs, body: spec.body, foot: spec.foot, ctx, data: entry?.data ?? null, state: entry?.state ?? 'loading', parts: () => footParts(job, ctx, cache.get(`job:${id}`)) };
}
// 打開一件時叫：抓面板內容（每次打開都重抓），上次的提醒不留。
export function loadJob(job) {
  dropHint(job);
  copied = null;
  return loadEntry(`job:${job.id}`, { job: job.id });
}

// 標題第一段：那件現在在哪（總表的組名，或左欄的去處名）。點了回到那裡：在總表上的關掉面板，在左欄清單的打開那份清單。
function groupLabel(job) {
  const text = job.place !== 'this_week' && Object.hasOwn(PLACE_LABEL, job.place) && job.state !== 'failed' ? PLACE_LABEL[job.place] : SLOT_LABEL[slotOf(job)] ?? '執行中';
  if (onBoard(job)) return { text, onClick: closePanel };
  if (Object.hasOwn(PLACE_LABEL, job.place) && deps.openList) return { text, onClick: () => deps.openList(job.place) };
  return text;
}

function jobSpec(id, from = null) {
  const view = deps.getView();
  const job = view?.snapshot?.jobs?.find((j) => j?.id === id);
  if (!job) return null;
  const key = `job:${id}`;
  const entry = cache.get(key) ?? { state: 'loading' };
  // 工作往下走了（整包裡的版本號比抓面板時新）就重抓：不然面板上還是舊的計畫、風險，按鈕卻帶新的比對值送出。
  // 先把記下的版本號改成現在的，重畫時不會再排一次；真的抓放到這次畫完之後，不在畫的途中再叫重畫。
  if (entry.state === 'ok' && Number.isFinite(entry.version) && entry.version !== job.version) {
    cache.set(key, { ...entry, state: 'loading', version: job.version });
    queueMicrotask(() => loadEntry(key, { job: id }));
  }
  const data = entry.data ?? null;
  const ctx = ctxOf(view);
  const tabs = [{ key: 'sum', label: '摘要' }];
  const halves = planHalves(data?.plan?.text);
  if (halves) tabs.push({ key: 'plan', label: '預期結果' }, { key: 'how', label: '實作方式' });
  else if (data?.plan) tabs.push({ key: 'plan', label: '計畫全文' });
  if (data?.review) tabs.push({ key: 'review', label: data.review.of === 'code' ? '程式審查全文' : '計畫審查全文' });
  if (str(data?.explain?.text)) tabs.splice(1, 0, { key: 'explain', label: '講解' });
  if (data?.ci_files) tabs.push({ key: 'ci', label: '變更全文' });
  if (data?.mockup) tabs.push({ key: 'mockup', label: '示意圖' });
  if (data?.tests) tabs.push({ key: 'tests', label: '檢查結果' });
  if (data?.outputs) tabs.push({ key: 'outputs', label: '產出' });
  if (data && data.chat !== null && data.chat !== undefined) tabs.push({ key: 'chat', label: '對話' });
  return {
    crumbs: [from && (from.has ? from.has(job.id) : job.place === from.place) ? { text: from.label, onClick: from.onClick } : groupLabel(job), job.title ?? `#${job.id}`],
    tabs,
    body: (tab) => {
      const top = entry.state === 'bad' ? failLine(entry, () => retry(key, { job: id })) : loadingNow(entry) ? h('p', { class: 'hint' }, '讀取中…') : null;
      const links = fileLinks(job, data?.outputs);
      switch (data ? tab : 'sum') {
        case 'plan': return renderMd(halves ? halves.what : data.plan.text, { links });
        case 'how': return [h('p', { class: 'how-top' }, howTop(!!data.review)), renderMd(halves?.how ?? '', { links })];
        case 'review': return renderMd(data.review.text, { links });
        case 'explain': return [explainOld(data) ? warn(EXPLAIN_OLD) : null, renderMd(data.explain.text, { links })];
        case 'ci': return ciFull(data.ci_files);
        case 'mockup': return mockupBody(data.mockup);
        case 'tests': return testsBody(job, data.tests, ctx);
        case 'outputs': return outputsBody(key, job, data.outputs);
        case 'chat': return chatBody(data.chat, ctx, job, links);
        default: return [top, summaryBody(job, data, ctx)];
      }
    },
    foot: (tab) => (tab === 'chat' ? chatFoot(job, ctx, key) : actionFoot(job, ctx, entry)),
  };
}

// 停下之後條件改過了：上次逐條判照的不是現在這一版。
const criteriaChanged = (c) => Number.isFinite(c?.judged_version) && c.judged_version !== c.version;

// 失敗卡「停止原因」那句：照後端算的真正原因寫（格式說明 `failed` 那列的 why_stopped）；後端給不出來時只說沒過還是沒做完。
export function stopText(job, criteria = null) {
  const d = job.you?.detail ?? {};
  const at = `「${d.step}」`;
  // 問不到 GitHub 時還不知道合了沒：不寫已經合併。
  const merged = job.buttons?.B82 && !d.merge_doubt ? '程式已合併至主分支' : '';
  const lead = merged ? `${merged}。` : '';
  switch (d.why_stopped) {
    case 'cant_tell': {
      const some = Number.isFinite(d.count) ? `有 ${d.count} 項` : '有';
      const next = criteriaChanged(criteria) ? '條件已更新，按〔重試〕依新條件判定。' : '';
      return `${lead}${at}${some}完成條件無法判定，已停止並等待處理。本次未退回重做。${next}`;
    }
    case 'used_up': {
      const times = Number.isFinite(d.count) ? `重做 ${d.count} 次` : '重做';
      return `${lead}${at}未通過，已自動退回「${d.retry_from}」${times}，達到次數上限。`;
    }
    case 'no_way_back': return `${lead}${at}未通過${merged ? '，' : '。'}步驟表未定義此步驟未通過時的退回位置，因此已停止。`;
    case 'not_finished': return merged ? `${merged}，僅${at}未完成，原因如下。` : `${at}未完成，原因如下。`;
    case 'not_pressed': return `等待按〔${settleLabel(job, '合併')}〕，原因如下。`;
    default: return d.how === 'not_passed' ? '此步驟未通過。' : '此步驟未完成，原因如下。';
  }
}

// 失敗卡的內文。判條件那格停下的列出完成條件；看不出來、條件又沒改過時不放原文，條件那格寫的就是同一份。
// 停在合併那格的放那三塊（按下去一樣會合進去），完成條件在第二塊。
function failedRows(job, d, asks, planned, data, ctx) {
  const c = job.buttons?.B71 ? data?.criteria : null;
  const block = criteriaBlock(job, c, ctx, false, d.judged === true);
  const same = block && d.why_stopped === 'cant_tell' && !criteriaChanged(c);
  return [
    kv('停止原因', stopText(job, c)),
    kv('原因調查', maybeDoc(checkupText(d.checkup, ctx.now, ctx.tz))),
    kv('確認事項', asks),
    ...(d.at_merge === true ? [kv('原定目標', planned), ...sourceBlocks(job, data, ctx, 'press')] : [kv('完成條件', block)]),
    kv('原文', !same && str(d.raw) ? doc(withCodesFirstLine(d.raw)) : null),
    kv('PR 草稿', Number.isFinite(d.pr_draft) ? `#${d.pr_draft}` : null),
  ];
}

// 方向確認與小修〔開始〕：按鈕送出時核對的是方向全文，卡上就放全文；沒有全文的（舊工作）照舊畫四句短句。
function directionRows(S, data, w, links = null) {
  const text = str(data?.direction?.text);
  if (text) return [h('div', { class: 'kv full' }, h('span', { class: 'k' }, '方向全文'), h('div', { class: 'v' }, renderMd(text, { eachLine: true, links })))];
  return [kv('需求', S.want, w), kv('預期結果', S.outcome, w), kv('不包含', S.not_doing, w), kv('執行方式', S.how, w)];
}

// 你在〔對話〕說過、還沒有 AI 照做的話，與 AI 讀過、沒有人分過談定了沒的：合併卡、停在合併那格的卡都列出來。跟按鈕帶的編號是整包裡的同一份，不從面板的 chat 算。
function wordsBlock(job, ctx) {
  const words = waitingWords(job);
  if (!words.length) return null;
  const [title, note] = wordsHead(job);
  return h('div', { class: 'kv full words' }, h('span', { class: 'k' }, title),
    h('ul', { class: 'v' }, words.map((w) => h('li', {}, h('span', { class: 'at' }, whenLabel(w.at, ctx.now, ctx.tz)), h('span', {}, w.text, note(w))))));
}

// ---- 誰說的：合併卡、停在合併那格的卡、勾得到〔檢查通過後自動合併〕的摘要共用這三塊 ----
// 只放「會讓你改變要不要合」的，其他放分頁；之後要加的列一律有才出現。
// 第一塊不能放 AI 寫的句子：你就是靠標題分得出這幾行是誰說的（「採用預設」的題目原文是唯一的例外）。
function sourceBlock(name, title, rows) {
  const shown = rows.filter(Boolean);
  return shown.length ? h('section', { class: 'src', 'data-src': name }, h('h3', {}, title), shown) : null;
}
const warn = (text) => h('div', { class: 'tr-note' }, text);
// [字, 要不要黃字] 的清單，一行一句；空的不畫。
const said = (lines) => (lines.length ? h('div', {}, lines.map(([text, yellow]) => (yellow ? warn(text) : h('div', {}, text)))) : null);
// 改到你指定要自己按〔合併〕的檔：一行一個，沒列完的寫總數；沒改到不畫。
function onlyYou(y) {
  const files = Array.isArray(y?.files) ? y.files : [];
  const n = y?.total ?? 0;
  if (!(n > 0)) return null;
  const more = n > files.length ? `，先列出 ${files.length} 個` : '';
  return h('div', {}, warn(`修改了 ${n} 個指定由本人合併的檔案${more}：`), files.map((f) => h('div', {}, f)));
}

function sourceBlocks(job, data, ctx, how) {
  const S = data?.summary ?? {};
  const f = data?.facts ?? {};
  const t = data?.tests;
  const stopped = stoppedAtMerge(job);
  const measured = Number.isFinite(f.changed_lines);
  const reviewed = reviewedLine(job, f.review);
  const back = f.returned && (stopped || measured || f.returned.length) ? returnedText(f.returned) : null;
  const deleted = objects(S.deleted);
  return [
    sourceBlock('measured', '系統檢測結果', [
      kv('指定檔案', onlyYou(f.only_you)),
      kv('未審查', unreviewed(job, how)),
      kv('外部提交', taken(job)),
      kv('變更', measured ? `${f.changed_lines} 行` : null),
      kv('測試', t ? said(testLines(t)) : data && stopped ? warn('尚無檢查紀錄') : null),
      kv('檢查腳本', t?.script_changed === true ? warn(SCRIPT_CHANGED) : null),
      kv('程式審查', reviewed && said([reviewed])),
      kv('退回紀錄', back),
      kv('採用預設', said(objects(f.defaulted).map((x) => [`「${x.q}」未回覆，已採用「${x.a}」`, false]))),
    ]),
    sourceBlock('reviewer', 'AI 審查結果', [
      shotsBody(data?.shots),
      kv('講解', explainRow(data)),
      // 還沒審程式時，這句是審計畫的，不放在這裡。
      kv('審查', data?.review?.of === 'code' ? S.review_note : null),
      kv('完成條件', criteriaFold(job, data?.criteria, f.review?.stale === true, stopped, ctx)),
    ]),
    sourceBlock('writer', '實作 AI 說明', [
      kv('變更內容', S.changes),
      // 控制程式沒有去比對少了哪些測試：沒說就只寫「它沒有說」，不寫「沒有刪」。
      kv('已刪除的測試', deleted.length ? said(deleted.map((x) => [`${x.test}：${x.why}`, false])) : S.changes ? 'AI 未說明刪除項目' : null),
    ]),
  ];
}

// 標了懂透的工作才有的講解（格式說明「面板的欄位」`explain`）：null 不提，`text` 是空的寫沒有寫成。改了程式、還沒重審時講的是上一版，要寫明。
const EXPLAIN_OLD = '內容為修改前的版本';
const explainOld = (data) => data?.facts?.review?.stale === true;
function explainRow(data) {
  if (!data?.explain) return null;
  if (!str(data.explain.text)) return warn('本次未產生講解，不影響合併');
  return h('div', { class: 'r' }, explainOld(data) ? warn(EXPLAIN_OLD) : h('span', {}, '說明本次成果的運作方式'),
    h('button', { class: 'btn ghost sm', type: 'button', 'data-explain': 'open', on: { click: () => showTab('explain') } }, '檢視講解'));
}

// 第二塊的完成條件：全達到收成一行，按〔檢視各項條件〕攤開；有一條不是、條件改過、判完程式又改過就自動攤開。還在做、一條都沒判過的不寫。
function criteriaFold(job, c, stale, stopped, ctx) {
  const items = objects(c?.items);
  if (!items.length || (!stopped && !items.some((i) => i.verdict))) return null;
  const k = `critall:${job.id}`;
  const fold = allMet(c, stale);
  const all = ctx.isOpen(k);
  const toggle = fold ? h('button', { class: 'btn ghost sm', type: 'button', 'data-crit': 'toggle', 'data-k': k, 'aria-expanded': String(all), on: { click: () => ctx.toggle(k) } }, all ? '收起' : '檢視各項條件') : null;
  if (fold && !all) return h('div', { class: 'r' }, h('span', {}, `${items.length} 項，AI 判定皆符合`), toggle, criteriaEdit(job, c, ctx));
  const merge = job.you?.kind === 'merge';
  return h('div', {}, stale ? h('div', { class: 'crit-stale' }, '判定後程式已再修改') : null, criteriaBlock(job, c, ctx, merge), toggle ? h('div', { class: 'r crit-act' }, toggle) : null);
}

// 摘要分頁：照等你的類別挑要寫哪幾格；沒在等你的寫一般摘要。
function summaryBody(job, data, ctx) {
  const s = data?.summary ?? null;
  const S = s && typeof s === 'object' ? s : {};
  const none = data ? 'AI 尚未填寫' : null;
  const slot = slotOf(job);
  // 另一個 AI 還在查停下原因的（checking）分組在做組，點開照樣畫失敗卡。
  const kind = asYou(job) ? kindOf(job) : null;
  const y = job.you ?? {};
  const d = y.detail ?? {};
  const asks = str(y.asks);
  const rows = [];
  if (kind) rows.push(h('div', { class: 'kindline' }, h('span', { class: `kind${kind === 'failed' || kind === 'unreadable' ? ' f' : ''}` }, KIND_LABEL[kind])));
  if (slot === 'snoozed') rows.push(kv('稍後提醒', snoozeText(job.snooze, ctx.tz)));
  const top = rows.length;
  const planned = str(job.intended) ?? str(S.want);
  switch (kind) {
    case 'approve_plan': {
      // 你核的是做完會有什麼；計畫分得出做法那一半時，做法只留一句。
      const { mine, rest } = decided(S.how);
      const how = planHalves(data?.plan?.text) ? kv('實作方式', howRow(!!data.review)) : kv('執行方式', rest);
      rows.push(kv('確認事項', asks ?? GATE_SAY[kind]), lookRow(job), kv('原定目標', planned), kv('預期結果', S.outcome), kv('完成條件', criteriaBlock(job, data?.criteria, ctx, false)), kv('不包含', S.not_doing), kv('代為決定事項', mine), how, kv('審查', S.review_note));
      break;
    }
    case 'merge':
      rows.push(kv('原定目標', planned), ...sourceBlocks(job, data, ctx, job.buttons?.B24 ? 'card' : 'ahead'), kv('PR', prLine(job)));
      break;
    case 'choose': {
      const q = askedQuestion(job);
      // 全部都在等 10 秒時，「確認事項」寫最後選的那題（跟列上標題同一句），不退回 asks。
      rows.push(kv('確認事項', str(shownQuestion(job)?.text) ?? asks), kv('背景', q?.context));
      for (const o of deps.host.picks ? [] : objects(q?.options)) rows.push(kv(o.recommended ? `${o.text}（建議）` : o.text, o.outcome ?? 'AI 未說明此選項的結果'));
      if (q?.due && Number.isFinite(q.due.at)) {
        const def = objects(q.options).find((o) => o.key === q.due.default)?.text;
        rows.push(kv('回覆期限', q.due.undoable === true && def ? `${clock(q.due.at, ctx.tz)} 前未回覆，將採用「${def}」。` : `${clock(q.due.at, ctx.tz)} 前未回覆會再次提醒，並持續等待。`));
      }
      break;
    }
    case 'mockup':
      rows.push(kv('確認事項', asks ?? GATE_SAY[kind]), kv('需求', S.want), kv('預期結果', S.outcome), kv('示意圖', data?.mockup ? '請見「示意圖」分頁，點擊圖片可放大。' : null),
        // 小修才有：完成條件已經鎖了，AI 在這句寫哪一條要跟著圖改。
        kv('AI 說明', job.buttons?.B71 ? S.did : null), kv('完成條件', criteriaBlock(job, data?.criteria, ctx, false)));
      break;
    case 'first_take':
    case 'conclusion': {
      const text = str(kind === 'conclusion' ? S.conclusion : S.take);
      rows.push(kv('確認事項', asks ?? GATE_SAY[kind]), kv(takeWords(job).says, text ? renderMd(text, { links: fileLinks(job, data?.outputs) }) : null, none), aboutRow(data));
      break;
    }
    case 'failed':
      rows.push(...failedRows(job, d, asks, planned, data, ctx));
      break;
    case 'unreadable':
      rows.push(kv('停止原因', '無法讀取此工作的狀態，AI 不會繼續執行。'), kv('原文', str(d.raw) ? doc(withCodes(d.raw)) : null));
      break;
    case 'confirm_direction':
      rows.push(kv('確認事項', asks ?? GATE_SAY[kind]), ...directionRows(S, data, none, fileLinks(job, data?.outputs)), kv('風險', riskLine(job, data?.risk, data?.criteria?.version > 0)), planRow(job, data?.criteria?.version > 0), lookRow(job));
      break;
    case 'confirm_start':
      rows.push(kv('確認事項', asks ?? GATE_SAY[kind]), ...directionRows(S, data, none, fileLinks(job, data?.outputs)), kv('完成條件', criteriaBlock(job, data?.criteria, ctx, false), none));
      break;
    case 'scope':
      rows.push(...scopeRows(S.scope), kv('原定目標', planned));
      break;
    case 'ci_files':
      rows.push(...ciRows(data, S), kv('需求', planned));
      break;
    case 'missing_fact':
      rows.push(kv('確認事項', asks ?? `需補充：${d.fact ?? '資料'}`), kv('詢問原因', d.why), kv('所屬工作', job.title));
      break;
    case 'child_cancelled':
      rows.push(kv('確認事項', headline(job)), kv('已取消的工作', cancelledList(S.cancelled, ctx)), kv('其他子工作', S.others ? `已完成 ${S.others.done} 件，共 ${S.others.total} 件` : childLine(job.children)));
      break;
    case 'all_done':
      rows.push(kv('原定目標', planned), ...leadRows(job, data, ctx));
      break;
    case 'report':
      rows.push(kv('回報', str(S.report) ? doc(S.report) : asks));
      break;
    case 'by_hand':
      if (d.local_update) rows.push(kv('停止原因', headline(job)), kv('錯誤內容', str(d.local_update.raw) ? doc(d.local_update.raw) : null), kv('待辦事項', S.steps));
      else rows.push(kv('待辦事項', handItems(job).length === 1 ? handItems(job)[0].text : asks ?? '請見下方清單，完成後逐項按〔標示完成〕。'));
      break;
    case 'other':
      rows.push(kv('待辦事項', headline(job)), kv('確認事項', asks));
      rows.push(...generalRows(job, S, data, ctx));
      break;
    default:
      rows.push(...generalRows(job, S, data, ctx));
  }
  // 跳過變多、有不穩、有沒過的那行黃字放在摘要最後；有那三塊的不放，「測試」那列已經寫了。
  const note = rows.some((r) => r?.dataset?.src) ? null : testsNote(data?.tests);
  rows.push(kv('檢查', note && warn(note)));
  // 做到好放最上面（沒開的是「自動合併」，兩格不會同時有）。
  // 按得到〔合併〕、GitHub 上又沒有完整檢查結果的那句接在後面，排在三塊上面：放塊裡不捲就看不到，〔合併〕卻按得到。
  rows.splice(top, 0,
    kv('做到好', throughLine(job, ctx.tz)), kv('自動合併', agreedLine(job, data?.facts)), kv('檢查', onlyHere(job) ? warn(onlyHereText(data?.tests)) : null));
  // 沒人照做的話排最上面：按鈕寫「忽略留言」，一打開就要看得到是哪幾句。
  rows.splice(top, 0, wordsBlock(job, ctx));
  rows.push(...deniedBlock(job, data?.denied, ctx));
  const shown = rows.filter(Boolean);
  return shown.length ? shown : hint(s ? '沒有其他內容。' : '');
}

// ---- AI 被擋下的動作（面板資料的 denied）----

// 摘要最後一行「遭拒操作 N 次」，按了攤開最近幾次；一次都沒有不畫。字是 AI 寫的，一律用 h() 放成純文字。
function deniedBlock(job, d, ctx) {
  if (!d || !(d.total > 0)) return [];
  const k = `denied:${job.id}`;
  const open = ctx.isOpen(k);
  const line = kv('遭拒操作', h('div', { class: 'r' }, h('b', {}, `${d.total} 次`),
    // data-k：新面板重畫後靠它把焦點還給這顆（work.js 的 remember）；data-denied 給原本首頁與檢查用。
    h('button', { class: 'btn ghost sm', type: 'button', 'data-denied': 'toggle', 'data-k': k, 'aria-expanded': String(open), on: { click: () => ctx.toggle(k) } }, open ? '收起' : '檢視遭拒操作')));
  if (!open) return [line];
  const list = objects(d.recent);
  const order = d.total > list.length ? `以下為最近 ${list.length} 次，由新到舊排列。` : list.length > 1 ? '由新到舊排列。' : '';
  return [line, h('div', { class: 'denied' },
    h('p', {}, `以下操作皆未執行。${order}`),
    h('ul', {}, list.map((x) => h('li', {},
      h('div', {}, h('span', { class: 'at' }, whenLabel(x.at, ctx.now, ctx.tz)), h('b', {}, deniedAct(x))),
      x.what ? h('code', { class: 'raw' }, x.what) : null,
      h('div', {}, x.why ? `${deniedWho(x)}：${x.why}` : deniedWho(x))))))];
}

// ---- 完成條件（面板資料的 criteria）----

// 摘要「完成條件」那格：版號那句、每條一行（狀態字、原文、憑什麼這樣判）、逐條結果照的是舊版時那一句、
// 有 B71 時一顆〔修改完成條件〕攤開下面的編輯框（編輯框在按鈕區，見 criteriaEditor）。原文一律照字放。
// 核准過、計畫重寫後條件變了（`replaces` 有值）：每條改標「新增」「未變更」「已移除」。
// `fresh` 不是真：判定是更早那次的，跟這次停下無關，不寫判定與憑什麼、不重排，下面說一句。
function criteriaBlock(job, c, ctx, merge, fresh = true) {
  if (!c || typeof c !== 'object' || !Array.isArray(c.items)) return null;
  // 失敗卡上有問題的排前面。只排這份複本：編輯框填的、送出的照原本的順序。
  const bad = (it) => (['cant_tell', 'not_met'].includes(it.verdict) ? 0 : 1);
  const all = fresh ? objects(c.items) : objects(c.items).map((it) => ({ text: it.text }));
  const listed = job.you?.kind === 'failed' ? [...all].sort((x, y) => bad(x) - bad(y)) : all;
  const changes = criteriaChanges(c);
  const items = changes ? changes.map((it) => [h('span', { class: `vd ${it.cls}` }, it.mark), h('div', {}, it.text)]) : listed.map((it) => [
    h('span', { class: `vd ${it.verdict ?? 'none'}` }, criteriaVerdict(it.verdict)),
    h('div', {}, str(it.text) ?? '', str(it.evidence) ? h('div', { class: 'ev' }, `依據：${it.evidence}`) : null),
  ]);
  const stale = fresh ? criteriaStale(c, merge) : '本次停止前未逐項判定。';
  const toggle = criteriaEdit(job, c, ctx);
  return h('div', {},
    h('div', {}, criteriaHead(c, job.you?.kind)),
    items.length ? h('div', { class: 'crit' }, items.flat()) : null,
    stale ? h('div', { class: 'crit-stale' }, stale) : null,
    toggle ? h('div', { class: 'r crit-act' }, toggle) : null,
  );
}

// 〔修改完成條件〕那顆（有 B71 才有）：攤開下面的編輯框。
function criteriaEdit(job, c, ctx) {
  const k = `crit:${job.id}`;
  const open = ctx.isOpen(k);
  return button(ctx, rowState(job.id), job, 'B71', open ? '收起修改完成條件' : '修改完成條件', {
    attrs: { 'aria-expanded': String(open) },
    local: () => {
      // 攤開時把現在的條件填進格子（一行一條）；收起時留著打到一半的字。
      if (!open && !draft(k)) setDraft(k, objects(c.items).map((it) => it.text).join('\n'));
      if (open) dropHint(job); // 那幾格收起來了，就不叫人寫
      ctx.toggle(k);
    },
  });
}

// 〔修改完成條件〕攤開的編輯框：一行一條的整份條件、為什麼要改（必填）、〔送出完成條件〕。
// 送出時空行不算、頭尾空白拿掉；理由空白不送（後端也擋）。成功後收起、清掉打的字。
function criteriaEditor(job, ctx, rs, b) {
  const k = `crit:${job.id}`;
  if (!job.buttons?.B71 || !ctx.isOpen(k)) return null;
  const why = `critwhy:${job.id}`;
  const send = b('B71', '送出完成條件', {
    cls: '', attrs: { 'data-option': '送出' }, // 跟〔收起修改完成條件〕分得開，重畫後焦點才找得回這一顆
    input: () => {
      const items = draft(k).split('\n').map((l) => l.trim()).filter(Boolean);
      if (!items.length) {
        tell(rs, '請至少輸入一項完成條件', k);
        return null;
      }
      if (!draft(why).trim()) {
        tell(rs, '請輸入修改原因', why);
        return null;
      }
      return { items, reason: draft(why).trim() };
    },
    draftKeys: [k, why],
    onOk: () => opened.delete(k),
    okText: () => '完成：完成條件已更新',
  });
  return h('div', { class: 'crit-edit' },
    h('label', { for: `crit-items-${job.id}` }, '完成條件（每行一項，修改後整份送出）'),
    h('textarea', { id: `crit-items-${job.id}`, rows: 4, 'data-draft': k, on: { input: (e) => setDraft(k, e.target.value) } }, draft(k)),
    h('label', { for: `crit-why-${job.id}` }, '修改原因（必填）'),
    h('textarea', { id: `crit-why-${job.id}`, rows: 2, 'data-draft': why, on: { input: (e) => setDraft(why, e.target.value) } }, draft(why)),
    send ? h('div', { class: 'r' }, send) : null,
  );
}

// ---- 檢查結果（面板資料的 tests，格式說明「面板」那張表的 tests 列）----

const SCRIPT_CHANGED = '本次修改了檢查腳本，執行的是主分支版本；新版於合併後生效。';

// 「檢查結果」分頁：一句結論與總數、時間；底下跳過、不穩、沒過三段，有沒過時沒過那段排最前面。
function testsBody(job, t, ctx) {
  const red = testNames(t.red);
  const skipped = testNames(t.skipped);
  const flaky = testNames(t.flaky);
  const total = Number.isInteger(t.total) ? t.total : 0;
  const stopped = t.outcome === 'stopped';
  const [big, tone] = testsVerdict(t);
  const count = [`通過 ${Math.max(total - red.length - skipped.length, 0)}`, ...(skipped.length ? [`略過 ${skipped.length}`] : []), ...(red.length ? [`未通過 ${red.length}`] : [])];
  const head = h('div', { class: 'tr-head' },
    h('span', { class: `tr-big ${tone}` }, big),
    h('span', { class: 'tr-when' }, `共 ${total} 個${total ? `：${count.join('、')}` : ''}・${clock(t.at, ctx.tz)} 執行${t.full === false ? '・僅執行部分測試' : ''}`));
  const list = (xs) => (xs.length ? h('ul', {}, xs.map((x) => h('li', {}, h('code', {}, x)))) : null);
  const why = (text) => (text ? h('p', { class: 'tr-why' }, text) : null);
  const sec = (key, title, cls, xs, text, flag = null) => h('section', { class: 'tr-sec', 'data-tests': key },
    h('h3', { class: `tr-t${xs.length || flag ? ` ${cls}` : ''}` }, flag ? h('span', { class: 'tr-flag' }, flag) : null, title),
    list(xs), xs.length ? why(text) : null);

  const before = Number.isInteger(t.skipped_before) ? `（上次 ${t.skipped_before} 個）` : '（首次執行，無前次可比較）';
  const skipSec = sec('skipped', [`略過 ${skipped.length} 個 `, h('span', { class: 'n' }, before)], 'warn', skipped,
    '略過的測試並未執行，等同未檢查。合併前請確認是否為 AI 為通過檢查而略過。', moreSkipped(t) ? '較上次增加' : null);
  const flakySec = sec('flaky', `不穩定 ${flaky.length} 個`, 'warn', flaky, stopped
    ? '同一測試在此工作中第二次出現不穩定，已停止並等待處理。'
    : '首次未通過，單獨重新執行後通過，本輪視為通過。同一測試若再次發生，將停止並通知。');
  // 工作現在停著（停在檢查那格，或退回次數用完）就寫停下的原因；還在修就寫已退回。不寫第幾次：面板資料沒有退回次數。
  // 另一個 AI 還在查原因的（checking）也是停著，不寫「已退回給 AI 修」。
  const halted = job.state === 'failed' || job.state === 'checking';
  const stopWhy = halted ? str(withCodesFirstLine(job.you?.detail?.raw))?.split('\n')[0] ?? null : null;
  const redSec = sec('red', `未通過 ${red.length} 個`, 'bad', red, halted
    ? `單獨重新執行仍未通過，已停止並等待處理${stopWhy ? `：${stopWhy}` : '。'}`
    : t.outcome === 'failed' ? '單獨重新執行仍未通過，已退回由 AI 修正。' : null);
  const empty = !red.length && (total === 0 || skipped.length >= total);
  const extra = [
    empty && stopped ? h('p', { class: 'tr-why tr-top' }, '等同未檢查，本輪不視為通過，已停止並等待處理。') : null,
    t.script_changed === true ? h('p', { class: 'tr-why tr-top' }, SCRIPT_CHANGED) : null,
  ];
  return [head, ...extra, ...(red.length ? [redSec, skipSec, flakySec] : [skipSec, flakySec, redSec])];
}

// 方向確認頁的「風險」：高低照 value，會不會停下給你看照 will_stop（後端照步驟表算，不看高低猜）；
// 做到好開著時不看 will_stop，那個只照步驟表算，不知道計畫審過會自己過。
// AI 寫的理由當純文字放；只有開工作時那一份，所以你改過之後只有「標高、現在改低」才接，並寫明是當時標高的理由；
// 其他改過的不放（標低的理由接在「高」後面會讀反）。不是你改的卻變高，是標了要你本人看時一起改的。沒標風險不寫這一行。
const riskWhy = (risk) => str(risk?.why)?.trim().replace(/[。.]$/, '') || null;
// 取消勾〔計畫完成後由我檢視〕（＝改成低）按之前給你看的：會怎樣、當初為什麼標高。
// 開工作時標低、你自己勾高又要改回的，那份理由是標低的，不能當成標高的理由。
export function lowerSure(risk, but = '') {
  const why = riskWhy(risk);
  return [
    `降為低風險後，計畫審查通過即直接開始實作，不會停止等待檢視，${UNLESS_ASKED}。${but}${risk?.first === 'high' ? '風險將降為低，不會恢復為建立工作時標記的高。' : ''}`, // 兩句同一段：分開的話原本首頁那個框（最高 200px）放不下、要捲
    '若上方的方向不夠明確，降為低風險後請按〔修改方向〕，由 AI 補充完整。',
    ...(risk?.first === 'high' ? [why ? `建立工作時標為高風險的理由：${why}。` : '建立工作時未說明標為高風險的理由。'] : []),
  ];
}
// 「指定本人檢視」：誰標的、為什麼；沒標不寫這一行。
function lookRow(job) {
  const [who, why, more] = lookLine(job.look) ?? [];
  return who ? kv('指定本人檢視', h('div', { class: 'risk' }, h('div', {}, h('b', {}, who), why), ...more.map((t) => h('div', {}, t)))) : null;
}
// 〔計畫完成後由我檢視〕：勾著＝標了，勾上當下就送；取消勾先寫會怎樣、按紅色那顆才送。列不列由後端給。
// 會改低風險的那種，後果與標高的理由要面板的風險：還沒讀到（`wait`）就按不動。
function lookBox(job, ctx, rs, data, wait) {
  const low = job.look?.off === 'low';
  const but = data?.criteria?.version > 0 ? CHANGED_STOPS : '';
  const off = low ? { word: '降為低風險', sure: lowerSure(data?.risk, but), wait } : { word: '移除標記', sure: [lookOff(job, but)] };
  return checkbox(ctx, rs, job, 'B76', '計畫完成後由我檢視', !!job.look, { off });
}
// 「風險」第一行：[粗體的高低, 後面那句]。
export function riskSays(job, risk) {
  const level = risk.value === 'low' ? '低' : '高';
  const why = riskWhy(risk);
  if (risk.by_you === true) return [level, `（已手動變更）。${risk.value === 'low' && risk.first === 'high' && why ? `建立工作時標為高風險的理由：${why}。` : ''}`];
  if (risk.first === 'low' && risk.value === 'high') return [level, job.look ? '：因指定本人檢視，已調整為高。' : '：曾因指定本人檢視調整為高，標記移除後風險未恢復為低。'];
  return [level, why ? `：${why}。` : '。'];
}
function riskLine(job, risk, locked) {
  if (!risk || (risk.value !== 'low' && risk.value !== 'high')) return null;
  const [level, after] = riskSays(job, risk);
  const [say, bold, rest] = riskStopShown(job, risk, locked) ?? [];
  return h('div', { class: 'risk' }, h('div', {}, h('b', {}, level), after), say ? h('div', {}, say, bold ? h('b', {}, bold) : null, rest) : null);
}

// 按〔確認方向〕會照標籤一起勾上〔計畫審查通過後直接執行〕的，標籤的字（後端給 `label_pass`）；其他是 null。
// 只認前兩種（不用管、抓重點）：後端給了別的也不畫、不送。
const labelName = (job) => DEPTH.slice(0, 2).find(([code]) => code === job.label_pass)?.[1] ?? null;
// 方向確認卡「風險」那格的停不停：照標籤會一起勾上的不寫，寫在下面「計畫」那列。
export const riskStopShown = (job, risk, locked) => (labelName(job) ? null : riskStop(job, risk, locked));
// 方向確認卡「計畫」那列的字：只有 `label_pass` 有值才有，其他是 null。
export function planSay(job, locked = false) {
  const name = labelName(job);
  return name ? labelPassText(name, directionLabel(job), locked ? CHANGED_STOPS : '') : null;
}
// 緊接在「風險」下面，正常黑字。
const planRow = (job, locked) => kv('計畫', planSay(job, locked));
// 〔方向對…〕（B57）的選項：卡上畫了「計畫」那列才多送記號，後端照它同一筆勾上〔計畫審查通過後直接執行〕。
export const directionOpts = (job) => ({ cls: '', ...(labelName(job) ? { input: () => ({ plan_pass: true }) } : {}) });

// PR 裡不是控制程式推的提交，每個一行（點了到 GitHub 看那一個）。沒審過的一句黃字、再一句按下去會怎樣；收進來審過的只說有幾個。
// 只放在按下去會合進去的那三種卡。
// 標題是外面來的文字，只當純文字放。網址不是 GitHub 的就不給連結（同 prTag）。
const LISTED = 5;
function unreviewed(job, how) {
  const list = unseenOf(job);
  if (!list.length) return null;
  const [head, rest] = unreviewedText(list.length, how, settleLabel(job, goLabel(job)));
  return h('div', { class: 'unrev' }, h('div', { class: 'tr-note' }, head), commitList(job, list), h('div', {}, rest));
}
function taken(job) {
  const list = othersOf(job, true);
  return list.length ? h('div', { class: 'unrev' }, h('div', {}, seenText(list.length)), commitList(job, list)) : null;
}
function commitList(job, list) {
  const more = list.length - LISTED;
  const link = (path, text) => (okLink(job.pr.url) ? h('a', { href: `${job.pr.url}/${path}` }, text) : text);
  return h('ul', {}, list.slice(0, LISTED).map((c) => h('li', {}, link(`commits/${c.sha}`, str(c.title) ?? '（無標題）'), ' ', h('code', {}, String(c.sha).slice(0, 7)))),
    more > 0 ? h('li', {}, link('commits', `另有 ${more} 個，請至 GitHub 查看`)) : null);
}

function prLine(job) {
  const p = prText(job.pr);
  return p ? prTag(job, p, p.title.replace(/^PR /, '')) : null;
}

// 停在超出小修範圍的那兩關（面板摘要的 scope）：為什麼停、程式在哪、怎麼抓回你的 repo。
// 按了〔移交編輯器〕移到「暫停」之後這三格還在，照著它就接得下去；抓得到改到一半的（pausedBlock）時，後兩格由那邊寫。
function scopeRows(s, onlyWhy = false) {
  if (!s || typeof s !== 'object') return [];
  const gate = str(s.gate);
  const why = str(s.why);
  return [
    kv('停止原因', gate || why ? h('div', {}, gate ? h('b', {}, gate) : null, why ? h('div', {}, `${why}。`) : null) : null),
    ...(onlyWhy ? [] : [kv('程式位置', str(s.at)), kv('取回指令', str(s.fetch) ? pasteLine('在本機 repo 執行以下指令，即可取得此分支：', s.fetch) : null)]),
  ];
}
const pasteLine = (say, line) => h('div', { class: 'paste' }, h('div', {}, say), h('code', { class: 'raw' }, line));

// 暫停的工作做到一半的程式在哪、怎麼抓回去，加〔複製給編輯器的 AI〕（B84，只在畫面上動）。字在 paused.js。
function pausedBlock(job, data) {
  const rows = pausedRows(job, data, deps.host.reloads).map(([k, say, line]) => kv(k, str(line) ? pasteLine(say, line) : say));
  const text = pausedText(job, data);
  if (!text) return rows;
  const key = `paused:${job.id}`;
  const copy = () => copyText(job.id, key, text, '已複製，請貼至新對話', '複製失敗：請手動選取「取回指令」該行');
  return [...rows, kv('接手方式', h('div', { class: 'r' },
    h('button', { class: 'btn ghost sm', type: 'button', 'data-button': 'B84', on: { click: copy } }, '複製給編輯器的 AI'),
    h('span', { class: 'res', 'aria-live': 'polite', 'data-copy': key }, copiedSay(key))))];
}

// ---- 推上去前看一眼（面板的 ci_files）：AI 改到 .github/，推上 GitHub 之前先給你看 ----

const CI_WHAT = { added: '新增', changed: '已修改', deleted: '已刪除' };
const CI_HEAD = 40; // 卡上先放幾行改動，其餘在「變更全文」分頁
// 認得出是哪個檔就好：最常見的那個資料夾省掉，別的照寫全（不同資料夾的檔名可能一樣）。
const ciName = (path) => String(path).replace(/^\.github\/workflows\//, '');

// `git diff` 的原文換成畫面上一行一行：{cls, text}。每個檔開頭只留檔名（新加、刪掉的寫在後面），
// git 自己用的那幾行（index、---、+++）不列；換了執行權限的照原文留著。
export function diffLines(diff) {
  const out = [];
  let head = false;
  for (const l of diff ? diff.replace(/\n$/, '').split('\n') : []) {
    const at = /^@@ -(\d+)\S* \+(\d+)\S* @@/.exec(l);
    if (l.startsWith('diff --git ')) {
      head = true;
      out.push({ cls: 'fh', text: /^diff --git a\/(.+) b\/\1$/.exec(l)?.[1] ?? l.slice(11) });
    } else if (at) {
      head = false;
      out.push({ cls: 'at', text: `第 ${at[2] === '0' ? at[1] : at[2]} 行起` });
    } else if (!head) out.push({ cls: l[0] === '+' ? 'add' : l[0] === '-' ? 'del' : '', text: l });
    else if (l === 'new file mode 100644') out.at(-1).text += '（新增的檔案）';
    else if (/^Binary files .* differ$/.test(l)) out.push({ cls: 'bin', text: '非文字檔案，無法顯示內容' });
    else if (l.startsWith('deleted file mode ')) out.at(-1).text += '（已刪除的檔案）';
    else if (!/^(index |--- |\+\+\+ )/.test(l)) out.push({ cls: '', text: l });
  }
  return out;
}
// 有沒有看不到內容的檔。全文太大時後面的檔不在 `diff` 裡，要看檔案清單的 `binary`；升級前存的那份沒有這欄，再看全文。
export const ciBlind = (c) => objects(c?.files).some((f) => f.binary === true) || diffLines(c?.diff).some((l) => l.cls === 'bin');
const diffBox = (lines, attrs = {}) => h('div', { class: 'cidiff', ...attrs }, lines.map((l) => h('div', { class: l.cls || null }, l.text || ' ')));

function ciRows(data, S) {
  const why = kv('停止原因', 'AI 修改了 .github/ 中的檔案。此處定義 GitHub 自動執行的內容，推送後即使尚未合併也可能生效。目前尚未推送。');
  const c = data?.ci_files;
  if (!c) return [why];
  const count = (f) => [f.add ? `新增 ${f.add} 行` : '', f.del ? `刪除 ${f.del} 行` : '', f.main_too ? '主分支亦修改了此檔案' : ''].filter(Boolean).join('、');
  const files = objects(c.files).map((f) => h('li', {}, h('b', {}, CI_WHAT[f.what] ?? '已修改'), ' ', h('code', { class: 'path' }, f.path), count(f) ? `（${count(f)}）` : null));
  const hot = objects(c.hot);
  const more = Number.isFinite(c.hot_more) ? c.hot_more : 0;
  const lines = diffLines(c.diff);
  const blind = ciBlind(c) ? '含非文字檔案，無法顯示與比對內容。' : '';
  const left = Math.max(0, lines.length - CI_HEAD) + (c.cut_lines > 0 ? c.cut_lines : 0);
  return [
    why,
    kv('變更檔案', h('ul', { class: 'cifiles' }, files)),
    kv('AI 說明', S.changes ?? 'AI 未說明修改原因，可按〔退回修改〕要求補充。'),
    kv('需留意的內容', h('div', { class: 'cihot' },
      h('div', {}, hot.length ? `系統在變更中找到 ${hot.length + more} 行與登入、金鑰或權限有關的內容：` : blind ? '可顯示的部分未找到與登入、金鑰或權限有關的內容。' : '系統在變更中未找到與登入、金鑰或權限有關的內容。'),
      blind ? h('div', {}, h('b', {}, blind)) : null,
      hot.map((x) => h('code', { class: 'raw' }, `${ciName(x.path)} 第 ${x.line} 行${x.gone ? '（已移除）' : ''}\n${x.text}`)),
      more > 0 ? h('div', {}, `另外 ${more} 行未列出，請按下方〔檢視全文〕。`) : null,
      h('div', {}, '系統僅比對常見關鍵字，未列出不代表安全。'))),
    h('div', { class: 'kv full' }, h('span', { class: 'k' }, '變更內容'), h('div', { class: 'v' },
      diffBox(lines.slice(0, CI_HEAD), { tabindex: 0, role: 'region', 'aria-label': '變更內容開頭' }),
      left > 0 ? h('div', { class: 'r cimore' }, h('b', {}, `還有 ${left} 行`), h('button', { class: 'btn sm line', type: 'button', 'data-more': 'ci', on: { click: () => showTab('ci') } }, '檢視全文')) : null)),
  ];
}

// 「變更全文」分頁：全部攤開，不另外捲。
const ciFull = (c) => [
  c.cut_lines > 0 ? h('p', { class: 'cicut' }, `內容過大，尚有 ${c.cut_lines} 行未顯示。建議按〔退回修改〕，要求 AI 拆分。`) : null,
  diffBox(diffLines(c.diff)),
];

// 開工作時寫的說明（`about`），全文；沒寫不列。
const aboutRow = (data) => kv('工作說明', str(data?.about) ? doc(data.about) : null);

// 統籌工作才有的兩格：底下幾件、AI 最近一次的判斷（AI 寫的，只當文字放；沒看過整格不出現）。
function leadRows(job, data, ctx) {
  const j = data?.judged;
  return [
    kv('子工作', kidsBar(job)),
    j ? kv('AI 判斷', h('div', { class: 'judged' }, h('div', {}, j.text), h('div', { class: 'at' }, judgedWhen(job, j, ctx.now, ctx.tz)))) : null,
  ];
}

// 沒在等你的工作：原本想做、交代、現在在做什麼、底下幾件與 AI 的判斷（統籌工作）、在等什麼、成果、PR、放棄原因、併入、已併入的工作。
function generalRows(job, S, data, ctx) {
  const slot = slotOf(job);
  const retry = slot === 'working' ? retryOf(job) : null;
  const mi = objects(job.merged_in);
  return [
    ...scopeRows(S.scope, pausedReady(job, data)),
    ...pausedBlock(job, data),
    kv('原定目標', str(job.intended) ?? str(S.want)),
    // 框拿不掉的時候（還在問你別的、已經合併）這列也不寫。
    job.buttons?.B76 ? lookRow(job) : null,
    aboutRow(data),
    kv('目前執行', retry ? retryDoing(job, retry) : job.state === 'working' || job.state === 'ai_gone' ? str(job.ai?.doing) ?? (kidsBar(job) ? null : childLine(job.children)) : null),
    // 另一個 AI 看有沒有卡住：只在正在做時畫，寫這次執行最近一次的結果（面板資料 `stall`，工作不在做是 null）。
    kv('卡住檢查', job.state === 'working' ? maybeDoc(stallText(data?.stall, ctx.now, ctx.tz)) : null),
    ...leadRows(job, data, ctx),
    kv('阻礙', retry ? retryBox(retry, ctx) : null),
    kv('等待事項', slot === 'waiting' && (job.place === 'this_week' || job.card?.wait) ? waitsText(job.waits_for, ctx.tz, job.card?.wait, deps.host.yours?.(job.id)) : null),
    kv('成果', job.delivered),
    ...(job.buttons?.B25 ? sourceBlocks(job, data, ctx, 'ahead') : []),
    kv('PR', prLine(job)),
    kv('放棄原因', job.place === 'dropped' && !job.merged_into ? job.dropped_reason : null),
    kv('併入', job.merged_into ? `「${job.merged_into.title}」（${clock(job.merged_into.at, ctx.tz)}）` : null),
    kv('已併入的工作', mi.length ? mi.map((m) => h('div', { class: 'card' }, icon('drop', 'drop'), h('div', {}, h('b', {}, m.title), h('div', {}, `${clock(m.at, ctx.tz)} 併入。${str(m.original) ? `原始內容：「${m.original}」` : ''}`)))) : null),
  ];
}

// 重試中的「目前執行」：動作名加 PR 號，你按過的寫按了哪顆。
function retryDoing(job, r) {
  const by = retryBy(r);
  const pr = Number.isFinite(job.pr?.number) ? ` PR #${job.pr.number}` : '';
  return `${retryName(r.action)}${pr}（${by ? `${by[0]}〔${by[1]}〕，` : ''}系統自動執行）`;
}

// 「阻礙」：從幾點起試了幾次、下一次幾點、最後一次錯的原文（全文）、幾點停下。
function retryBox(r, ctx) {
  const at = (ms) => whenLabel(ms, ctx.now, ctx.tz);
  return h('div', { class: 'rtbox' },
    h('div', {}, `GitHub 持續回傳錯誤。自 ${at(r.since)} 起已重試 ${r.attempt} 次，下次為 ${at(r.next_at)}。`),
    h('div', { class: 'k2' }, '最近一次錯誤（原文）'),
    h('code', { class: 'raw' }, String(r.raw ?? '')),
    h('div', {}, `至 ${at(r.give_up_at)} 仍未成功即停止，此工作會移至「需要處理」，原因即為上述錯誤。`));
}

function cancelledList(list, ctx) {
  const items = objects(list);
  if (!items.length) return null;
  return items.map((c) => h('div', { class: 'card' }, icon('drop', 'drop'),
    h('div', {}, h('b', {}, c.title), h('div', {}, `${c.by === 'you' ? '你' : 'AI'} ${clock(c.at, ctx.tz)} 放棄：「${c.reason}」`))));
}

// 送出成功的那句先接在對話最後；下次重抓面板時以後端為準。這一版是自己剛送的，不為它重抓
// （重抓會把剛接上的那則蓋掉），記下的版本號換成它；AI 交了下一版才重抓（見 jobSpec）。
function pushMine(key, text, reply) {
  const entry = cache.get(key);
  if (entry?.state !== 'ok' || !Array.isArray(entry.data.chat)) return;
  entry.data.chat.push({ who: 'you', at: deps.getView()?.now ?? null, text, read: false });
  if (Number.isFinite(reply?.job?.version)) entry.version = reply.job.version;
}

// 〔送出選擇〕（work-opinion.js）送完跟〔回覆〕一樣接在對話最後、切到對話分頁。
afterSend.said = (job, text, reply) => {
  pushMine(`job:${job.id}`, text, reply);
  showTab('chat');
};

// 寫一段話的格子（送意見、提意見、改方向、對話）：字存在 act.js，重畫照填回。
function textBox(key, label, placeholder) {
  return h('textarea', {
    rows: 3, 'aria-label': label, placeholder, 'data-draft': key,
    on: { input: (e) => setDraft(key, e.target.value) },
  }, draft(key));
}
// 送一段話：空白不送，旁邊寫一句。
const textInput = (key, rs) => () => {
  if (draft(key).trim()) return { text: draft(key).trim() };
  tell(rs, '請輸入內容', key);
  return null;
};

// 送一句給這件的 AI 的按鈕：送出後切到對話分頁、最後接一則「你：…」，看得到自己送了什麼（下次打開面板重抓時以後端為準，同 chatFoot）。
function sayTo(job, key, rs) {
  let said = '';
  return {
    input: () => {
      const v = textInput(key, rs)();
      said = v?.text ?? '';
      return v;
    },
    draftKeys: [key],
    onOk: (reply) => {
      if (said) pushMine(`job:${job.id}`, said, reply);
      showTab('chat');
    },
  };
}

// 面板內容還沒抓好（剛打開、這件換了一版正在重抓）或抓不到時，這幾顆先按不動：
// 它們是看著面板上的計畫、示意圖、AI 的回覆、結論、檢查結果、方向才按的，面板上可能還是上一版。
export const NEEDS_PANEL = new Set(['B14', 'B17', 'B19', 'B20', 'B24', 'B57', 'B71', 'B95', 'B96']);
// 這幾顆也是同意，但第一次打開、內容還沒到就按得動；面板上已經有字、卻是上一版的時候才按不動。勾〔檢查通過後自動合併〕也是（見 mergeAhead）。
const NOT_ON_OLD = new Set(['B51', 'B72', 'B73', 'B82']);
// 推上去前看一眼的那兩顆：比對值跟著整包來、改動另外抓，要兩邊是同一份才按得下去，不然會放行沒看過的那一版。
export const seenCi = (job, code, data) => {
  const sha = job.buttons?.[code]?.check?.ci_files;
  return typeof sha === 'string' && sha !== '' && data?.ci_files?.sha === sha;
};
export const PANEL_LOADING = '內容更新中';
export const PANEL_BAD = '無法取得內容，請重新整理後再試';

// 失敗了、能〔送回修正〕的那種卡（控制程式自己停下）：兩顆各一句說明，退到哪一格照 detail.send_back_to 寫。
export function sendBackNotes(to, again = '放行重跑') {
  return [
    `〔送回修正〕：退回${to ? `「${to}」` : '實作步驟'}，AI 依此說明修正後重新檢查；不計入自動退回次數。`,
    `〔${again}〕：確認後於目前步驟重新執行，通過才會繼續；測試不穩定的次數重新計算。`,
  ];
}

// 開著〔做到好〕、停在合併那格時按〔送回修正〕。
const MAY_MERGE = '檢查通過後可能依〔做到好〕自動合併，不一定會再次詢問';
// 只講還沒審過的：收進來審過的 AI 改得到。
const NOT_OURS = 'AI 無法修改外部提交，請先在 GitHub 處理。';
// 停在合併那格、PR 裡有不是控制程式推的提交（查到金鑰、檢查沒過、沒查完）：上面那兩句在這裡是錯的，AI 改不到別人推的，
// 重跑是從頭再查、不是放它過。
// unseen：還有幾個沒審過。都審過的 AI 改得到，〔送回修正〕那句跟沒有別人推的卡一樣；重跑一樣會再查一次金鑰。
export function sendBackFromOthers(to, again = '放行重跑', through = null, unseen = 1) {
  return [
    unseen ? `〔送回修正〕：退回${to ? `「${to}」` : '前面的步驟'}重新確認檢查${through ? `，${MAY_MERGE}` : ''}；${NOT_OURS}` : sendBackFromMerge(to, { through })[0],
    `〔${again}〕：從頭重新檢查；全部通過且仍為已同意的版本時直接合併；${unseen ? `未通過，或${unseen > 1 ? '那幾個提交' : '該提交'}需要重新審查時，不會直接合併` : '未通過則不合併'}。`,
  ];
}

// 〔檢查通過後自動合併〕：兩處面板同一格。`listed`：專案登記了要你自己按〔合併〕的檔；面板還沒抓好時不知道，照沒登記寫。
const mergeAhead = (job, ctx, rs, listed, opts) => checkbox(ctx, rs, job, 'B25', '檢查通過後自動合併', job.grants?.merge, { ...opts, sure: `檢查通過後立即合併，不再詢問${listed ? '，修改到指定檔案時除外' : ''}；〔對話〕中有未處理的留言、或尚未確認是否定案時會先停止。` });

// 〔合併〕的提醒：合併卡、停在合併那格只缺你按的失敗卡共用。
const mergeNote = (job) => `需再按一次〔確定${settleLabel(job, '合併')}？〕才會送出；合併後無法復原。`;

// ---- 你說過、還沒有 AI 照做的話（unreadWords）列在卡上時，合併那兩張卡換的字 ----

// 退回時先填好的那句：他要說的已經在〔對話〕說過了，不用再打一次。
const AS_SAID = '請依對話中的留言修改';
const WORDS_RETURN = '〔退回修改〕：上方留言會一併交給實作 AI。';
// 停在合併那格的〔送回修正〕：有這種話時後端直接退到寫程式那格，不先回等檢查。
export function sendBackWords(job) {
  return `〔送回修正〕：上方留言與此說明會直接交給實作 AI。${unseenOf(job).length ? NOT_OURS : ''}`;
}
// 停在合併那格、下一步是重查一次（主要的那顆是〔放行重跑〕）：有沒審過的；或都審過、但那格沒做完：
// 停下的多半是外面的事（查金鑰沒查完、要人審），處理好再查一次就好。
export function rechecks(job) {
  const d = job.you?.detail;
  return d?.at_merge === true && (unseenOf(job).length > 0 || (d.why_stopped === 'not_finished' && objects(job.pr?.others).length > 0));
}
// 會合進去的那顆原本叫什麼：〔合併〕、〔放行重跑〕（能送回去修、或下一步是重查）、〔重試〕。
function goLabel(job) {
  if (job.buttons?.B24 || job.you?.kind === 'merge') return '合併';
  return job.buttons?.B77 || rechecks(job) ? '放行重跑' : '重試';
}
// 他自己先到 GitHub 上合掉的那句。沒有這種話時照舊只有停在合併的卡寫短的；卡上沒有那一顆（暫停中的）就不寫，不叫他按不存在的按鈕。
function mergedOutside(job, merging) {
  const go = settleLabel(job, goLabel(job));
  if (!unreadWords(job).length) return merging ? `若已在 GitHub 上合併，請改按〔${go}〕。` : '';
  if (!merging && !job.buttons?.B21) return '';
  const back = job.you?.kind === 'merge' ? '退回修改' : job.buttons?.B77 ? '送回修正' : null;
  return `若已在 GitHub 上合併，請按〔${go}〕繼續收尾${back ? `，請勿按〔${back}〕` : ''}；留言若仍需處理，請另建工作。若合併的並非此版本，會再次停止，此時僅能〔放棄〕。`;
}
// 〔送回修正〕那格先填好的字：一張卡只填一次，他清掉就不再填回來；話處理掉之後沒改過的收掉，別留到下一張卡（他自己打的不收）。
const prefilled = new Set();
function prefill(job, key) {
  if (!unreadWords(job).length) return dropFilled(key);
  const card = `${key}|${job.version}`;
  if (prefilled.has(card)) return;
  prefilled.add(card);
  if (!draft(key)) fillDraft(key, AS_SAID);
}

// 停在合併那格的失敗卡：送回去修不會馬上叫 AI 動（退回的那格通常是等檢查），講清楚下一步在哪按。回 [那顆旁邊的說明, 輸入框的提示]。
// 開著〔做到好〕時檢查過了可能就自己合進去、不再停：會不會停要看重跑之後的 PR，現在算不準（別人的提交會被拿掉、AI 會再改），一律提醒。
export function sendBackFromMerge(to, job = null) {
  const back = `〔送回修正〕：先退回${to ? `「${to}」` : '前面的步驟'}`;
  if (job?.through) return [`${back}，${MAY_MERGE}；如需 AI 修改，請先在〔對話〕送出，再按此按鈕。`, '請輸入備註，不會立即交給 AI；如需 AI 修改，請先在〔對話〕送出'];
  return [`${back}，完成後停在合併階段，需在該處按〔退回修改〕才會交給 AI。`, '請輸入修改說明，下一階段才會交給 AI'];
}

// 「其他」兩種與讀不出來：第一顆做什麼的說明（示意圖 4）。
const OTHER_NOTE = {
  gate_unknown: '〔放行〕：視為已檢視並同意此階段，需按兩次確認，送出後無法復原。',
  after_cancelled: '〔仍要開始〕：不再等待前置工作並直接開始，需按兩次確認。',
};
export const UNREADABLE_NOTE = '無法讀取此工作，僅能放棄；〔複製原文〕可複製錯誤內容，供 AI 或自行查詢。';

// 失敗卡〔重試〕從哪一步重來；後端算不出來（步驟表讀不出來）就不寫。
export function retryNote(d, again = '重試') {
  if (!str(d?.step) || !str(d?.retry_from)) return null;
  return d.retry_from === d.step ? `〔${again}〕：僅重新執行「${d.step}」步驟。` : `〔${again}〕：退回「${d.retry_from}」，從該步驟起重新執行。`;
}

// 〔跳過〕合併後的步驟（B82）：[按鈕的字, 旁邊那句]，照 detail.skip 分。
export function skipSay(d) {
  const next = '工作進入「收尾」，並新增一項';
  if (d?.skip === 'handoff') return ['跳過交接，列入遺留事項', `〔跳過交接〕：${next}「交接沒寫成」待決定；處理後此工作才會結束。`];
  if (d?.skip === 'cleanup') return ['保留不清理，列入遺留事項', `〔保留不清理〕：保留資料夾與 GitHub 分支，${next}「資料夾與分支沒清」待決定；處理後此工作才會結束。`];
  const step = str(d?.step) ? `「${d.step}」` : '此步驟';
  return [`跳過${step}，列入遺留事項`, `〔跳過${step}〕：${next}待決定事項：${step}沒做完。處理後此工作才會結束。`];
}

// 小修的〔開始〕、改太多行的〔忽略行數上限〕旁邊那句：〔做到好〕開著時最後不會再等你按〔合併〕。
export const startNote = (job) => `按〔開始〕後 AI 直接修改，不另提計畫；${job.through ? '完成並通過檢查與 AI 審查後自動合併' : '完成並通過審查後，等待按〔合併〕'}。`;
export const oversizeNote = (job) => `〔忽略行數上限〕：本次不限制行數，繼續測試與審查，${job.through ? '通過檢查與 AI 審查後自動合併' : '最後仍會等待按〔合併〕'}；需按兩次確認。`;
const CHANGED_STOPS = '已核准的完成條件若有變更，會先停止。';
// 「風險」那格的停不停，由上往下第一個對到的：標了一定停，再看放行，最後才照步驟表。[開頭, 粗體, 後面]，後兩個可以沒有；算不出來回 null，不寫這句。
export function riskStop(job, risk, locked = false) {
  const but = locked ? CHANGED_STOPS : '';
  if (job.look) return ['已指定本人檢視：計畫完成後', '一律等待檢視', '。'];
  const by = job.through ? '做到好已開啟' : risk.will_stop === true ? passedBy(job) : null;
  if (by) return [`${by}：計畫審查通過後直接執行，不會等待檢視，${UNLESS_ASKED}。${but}`];
  if (risk.will_stop === true) return ['計畫完成後會停止並等待檢視。'];
  return risk.will_stop === false ? ['因此計畫完成後', '不再等待檢視', `，審查通過即直接開始實作，${UNLESS_ASKED}。${but}`] : null;
}
// 在合併那關按〔退回修改〕會一起關掉做到好：開著時結果字多說一句。
export const sentBackSay = (job) => (job.through ? () => '完成：做到好已停止，修改完成後會等待檢視' : undefined);

// 沒停下等你的工作的〔暫停〕：正在做的會把 AI 停下來，其他的只是移開。
export function pauseNote(job) {
  return ['working', 'ai_gone'].includes(job.state)
    ? '〔暫停〕：停止 AI 並保留目前進度，移至「暫停」；之後按〔繼續〕再按〔開始〕，即可從此步驟重新執行。'
    : `〔暫停〕：移至「暫停」；要繼續時依序按〔繼續〕${job.approved_waiting_start === true ? '、〔開始實作〕' : ''}、〔開始〕。`;
}

// 〔放棄〕旁邊寫的幾句；那件沒有這顆就是空的。從剩事來的要寫那件剩事會去哪：後端在那顆標了 settles 的一起記成不用做，
// 其他的回到「收尾」（按下去做的是同一次判斷，見 press/table.rs）。
export function dropNotes(job, ctx) {
  const drop = job.buttons?.B23;
  if (!drop) return [];
  const kind = job.you?.kind ?? null;
  const merging = kind === 'merge' || (kind === 'failed' && !!job.buttons.B24);
  const out = [];
  // 紀錄寫已合併、GitHub 說沒有：照沒合併寫。
  const unmerged = job.you?.detail?.merge_doubt === 'not_merged';
  if (fromLeftover(ctx.snapshot, job)) {
    if (drop.settles === true) {
      const instead = kind === 'confirm_start' ? '如需調整做法，請按〔修改方向〕。'
        : kind === 'merge' ? '如需修改，請按〔退回修改〕。'
          : merging && job.buttons.B77 ? '如需修改，請按〔送回修正〕。'
            : job.you?.other === 'after_cancelled' ? '如需繼續，請按〔仍要開始〕。' : '';
      out.push(`${DROP_SETTLES}${instead}`);
    } else if (job.pr?.state === 'merged' && !unmerged) out.push('修改已合併，放棄不會還原；對應的遺留事項會回到「收尾」，待決定標記為完成或再次處理。');
    else out.push('放棄僅結束本次修改，對應的遺留事項會回到「收尾」，待決定不處理或調整做法。');
  }
  if (unmerged) out.push('若此工作的 PR 仍開啟，放棄會將其關閉；無法確認歸屬時不會變更，請自行至 GitHub 確認。工作資料夾保留一天後刪除，未完成的程式碼會先推送至 GitHub 分支。', '交接時列出的遺留事項會一併標記為不處理，三天內可在「收尾」取回。');
  else if (merging || ['draft', 'checking', 'mergeable'].includes(job.pr?.state)) {
    out.push(`放棄會關閉 PR，工作資料夾保留一天後刪除。未完成的程式碼會先推送至 GitHub 分支。${mergedOutside(job, merging)}`);
  } else if (mergedOutside(job, merging)) out.push(mergedOutside(job, merging));
  if (drop.drops_list === true) out.push('放棄時，結論所列的遺留事項會一併標記為不處理。');
  const kids = job.children;
  if (kids && kids.done + kids.cancelled < kids.total) out.push('未完成的子工作會一併放棄，處於收尾階段者除外。');
  out.push('放棄需填寫原因，並按兩次確認。');
  return out;
}

async function copyText(jobId, key, text, done, failed) {
  let say = done;
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    say = failed;
  }
  copied = { key, say, over: resultFor(jobId) };
  const el = document.querySelector(`[data-copy="${key}"]`);
  if (el) showCopied(el, say);
  // 新面板那格沒字時不在畫面上：重畫一次，copyRaw 照 copied 把字寫上去。
  else redrawPanel();
}

// 〔複製原文〕（B75，只在畫面上動）：讀不出來那件的錯誤原文複製起來；複製不了寫一句。
function copyRaw(jobId, raw, rs) {
  const text = str(raw);
  if (!text) return null;
  const key = `raw:${jobId}`;
  rs.res.setAttribute('data-copy', key);
  // 這格跟按鈕的結果字共用：複製之後又有新的結果，就寫新的那句；舊的複製字丟掉，那個結果之後被清掉也不跑回來。
  const now = resultFor(jobId);
  if (copiedSay(key) && now && now !== copied.over) copied = null;
  if (copiedSay(key)) showCopied(rs.res, copied.say);
  const copy = () => copyText(jobId, key, text, '已複製原文', '複製失敗：請在上方「原文」欄手動選取');
  return h('button', { class: 'btn sm ghost', type: 'button', 'data-button': 'B75', on: { click: copy } }, '複製原文');
}

// 底部按鈕區分兩步：footParts 算有哪些按鈕、說明、什麼時候按不動；actionFoot 排成原本首頁的樣子（新面板的排法在 work-act.js）。
//   line 按鈕排、more 按鈕上面的（打字格、勾選框）、notes 說明句、rs 結果字與停用原因、tip 沒送出的提醒、kind 停在哪一種
// 照類別放會改東西的按鈕；結果字、停用原因、原因框都在這裡，按鈕按完不見了也看得到「完成」。
// entry 是這件面板內容的快取（見 loadEntry）：還沒抓好時 NEEDS_PANEL 那幾顆按不動。
export function footParts(job, ctx, entry = null) {
  const rs = { ...rowState(job.id), job };
  const tip = hintFor(job);
  const slot = slotOf(job);
  // 另一個 AI 還在查停下原因的（checking）分組在做組，按鈕照等你的給（〔重試〕、〔送回去修〕這些）。
  const isYou = asYou(job);
  const kind = isYou ? kindOf(job) : null;
  const d = job.you?.detail ?? {};
  const line = [];
  const more = [];
  const notes = [];
  const fresh = entry?.state === 'ok';
  const was = shown.get(`job:${job.id}`);
  // 記的是內容那一版：第一次打開的途中就換版時，先畫上來的舊內容也要記，新的到了才認得是換上來的。
  if (entry?.state === 'ok' && was?.version !== entry.version) shown.set(`job:${job.id}`, { version: entry.version, at: was ? nowMs() : -Infinity });
  const now = shown.get(`job:${job.id}`);
  const swapped = now?.at;
  // 面板上有字、但現在這一版還沒在這裡畫給他看過。看過、只是這次重抓失敗的不算；
  // 停在〔對話〕時才換的版沒看過，重抓失敗就先按不動，按〔重試〕抓到就好。
  const old = !!entry?.data && now?.version !== job.version;
  const notYet = entry?.state === 'bad' ? PANEL_BAD : PANEL_LOADING;
  const b = (code, label, opts) => {
    const el = button(ctx, rs, job, code, label, { ...opts, swapped });
    const wait = kind === 'ci_files' && (code === 'B73' || code === 'B77') ? !seenCi(job, code, entry?.data) : ((NEEDS_PANEL.has(code) || deps.host.waits?.has(code)) && !fresh) || (NOT_ON_OLD.has(code) && old);
    if (el && wait && !el.disabled) {
      el.disabled = true;
      rs.whys.add(notYet);
    }
    return el;
  };
  const ahead = () => mergeAhead(job, ctx, rs, entry?.data?.facts?.only_you?.listed === true, { swapped, wait: old ? notYet : null });
  const look = () => lookBox(job, ctx, rs, entry?.data, !fresh ? notYet : entry?.data?.risk ? null : '無法讀取風險紀錄，目前無法降為低風險');
  switch (kind) {
    case 'approve_plan': {
      const k = `plan:${job.id}`;
      more.push(criteriaEditor(job, ctx, rs, b));
      more.push(look());
      const pass = checkbox(ctx, rs, job, 'B15', '計畫審查通過後直接執行', job.grants?.plan);
      // 勾了不等於核准眼前這份（核准要按兩下、比對你看到的全文）：旁邊說清楚，免得以為勾了就過。
      if (pass) more.push(h('div', { class: 'r' }, pass, h('span', {}, '勾選不會核准目前的計畫；按〔退回重寫〕後，重寫的計畫審查通過即直接執行。已核准的完成條件若有變更，會先停止並等待檢視。')));
      if (job.buttons?.B70) more.push(textBox(k, '計畫修改意見', returnAsk(job, entry?.data)));
      const reason = () => {
        const v = textInput(k, rs)();
        return v && { reason: v.text };
      };
      line.push(b('B14', '核准', { cls: '' }), b('B70', '退回重寫', { input: reason, draftKeys: [k] }));
      notes.push('需再按一次〔確定核准？〕才會送出。');
      break;
    }
    case 'merge': {
      more.push(criteriaEditor(job, ctx, rs, b));
      // 有話還沒人照做：〔退回修改〕排第一、藍的那顆，原因先填好；〔合併〕改叫〔忽略留言並合併〕。
      const words = unreadWords(job).length > 0;
      // 還有沒談定的：〔合併〕照留、按了不收，第一句先寫是哪一件。
      const talks = [talkingLine(job, ctx.now, ctx.tz)].filter(Boolean);
      const back = b('B26', '退回修改', { ...(words ? { cls: '', fill: AS_SAID } : {}), reason: true, okText: sentBackSay(job) });
      if (words) line.push(back);
      if (job.buttons?.B24) {
        line.push(b('B24', settleLabel(job, '合併'), { cls: words ? 'line' : '' }));
        notes.push(...talks, ...(words ? [WORDS_RETURN] : []), mergeNote(job));
      } else more.push(ahead());
      line.push(b('B51', '併回 main', { cls: '', input: { on: true } }));
      if (job.buttons?.B51) notes.push('需再按一次〔確定併回 main？〕才會送出；開始執行後無法復原。');
      line.push(words ? null : back, b('B23', '放棄', { reason: true }));
      notes.push(...dropNotes(job, ctx));
      break;
    }
    case 'choose':
      // 選了、還在等 10 秒的那幾題：每題一行倒數加〔復原〕，放在選項上面（同總表那列）。
      more.push(...answerWaits(job, ctx, rs));
      for (const o of objects(askedQuestion(job)?.options)) line.push(b('B12', o.recommended ? [o.text, h('em', {}, '建議')] : o.text, { cls: o.recommended ? 'rec' : 'line', key: o.key, input: { key: o.key }, okText: () => `完成：已選擇「${o.text}」`, attrs: { 'data-option': o.key } }));
      line.push(b('B13', '再討論', { input: { on: true }, onOk: () => showTab('chat') }), b('B23', '放棄', { reason: true }));
      notes.push(...dropNotes(job, ctx));
      break;
    case 'mockup': {
      const k = `mockup:${job.id}`;
      // 小修這關已經鎖了完成條件：看圖改了主意就在這裡改。編輯框打開時藍的只留送出那顆，同失敗卡。
      const editor = criteriaEditor(job, ctx, rs, b);
      more.push(editor);
      line.push(b('B17', '示意圖確認，繼續', { cls: editor ? 'line' : '' }));
      if (job.buttons?.B18) more.push(textBox(k, '示意圖修改意見', '請說明需修改之處，再按〔送出意見〕；AI 將依此製作下一版'));
      line.push(b('B18', '送出意見', sayTo(job, k, rs)));
      break;
    }
    case 'first_take':
    case 'conclusion': {
      // 兩關各記各的草稿：看法那關打了沒送出的字，不能跑進〔退回重寫〕的框。
      const k = `${kind === 'conclusion' ? kind : 'take'}:${job.id}`;
      const say = takeWords(job);
      const [ok, back] = kind === 'conclusion' ? ['B95', 'B96'] : ['B19', 'B20'];
      line.push(b(ok, say.ok, { cls: '' }));
      if (job.buttons?.[back]) more.push(textBox(k, say.box, say.hint));
      line.push(b(back, say.back, sayTo(job, k, rs)));
      line.push(b('B22', '暫停', { okText: () => '完成：已移至「暫停」' }), b('B23', '放棄', { reason: true }));
      if (kind === 'conclusion') notes.push(...conclusionNotes(job, entry?.data?.chat, ctx.tz));
      else if (job.buttons?.B19) notes.push(say.note + opinionNote(entry?.data?.summary?.opinion));
      notes.push(...dropNotes(job, ctx));
      break;
    }
    case 'failed': {
      notes.push(...[talkingLine(job, ctx.now, ctx.tz)].filter(Boolean));
      // 控制程式自己停下、表裡寫了退回到哪：多一格寫一句與〔送回修正〕，〔重試〕改叫〔放行重跑〕。
      const back = job.buttons?.B77 ? `back:${job.id}` : null;
      // 停在合併那格、只缺你按〔合併〕：後端這時給 B24、不給 B21，〔送回修正〕照給、改成次要的那顆。
      const press = !!job.buttons?.B24;
      // 停在合併那格、PR 裡有別人推的提交：下一步是處理好再重查，所以〔放行重跑〕是主要的那顆。
      const others = !press && rechecks(job);
      // 按了就會合進去、有話還沒人照做：〔送回修正〕排第一、藍的那顆，連那幾句直接交給 AI。
      const words = unreadWords(job).length > 0;
      if (back) prefill(job, back);
      const fromMerge = press || d.at_merge === true ? sendBackFromMerge(d.send_back_to, job) : null;
      if (back) more.push(words ? textBox(back, '修改說明', '請輸入修改說明，將與上方留言一併交給 AI') : others && unseenOf(job).length ? textBox(back, '修改說明', '請輸入修改說明（可能不會使用）') : fromMerge ? textBox(back, '修改說明', fromMerge[1]) : textBox(back, '修正說明', '請說明需修正的內容，再按〔送回修正〕'));
      const send = back ? b('B77', '送回修正', { action: 'job_send_back', cls: !words && (press || others) ? 'line' : '', input: textInput(back, rs), draftKeys: [back], okText: words ? sentBackSay(job) : undefined }) : null;
      if (press) {
        if (words) line.push(send);
        line.push(b('B24', settleLabel(job, '合併'), { cls: words && send ? 'line' : '' }));
        notes.push(...(words && back ? [sendBackWords(job)] : []), mergeNote(job));
      }
      // 改條件的框打開時，藍的只留〔送出完成條件〕，免得沒送出就按到〔重試〕。
      const editor = criteriaEditor(job, ctx, rs, b);
      more.push(editor);
      const goName = settleLabel(job, goLabel(job));
      const again = b('B21', goName, { cls: (back && (words || !others)) || editor ? 'line' : '' });
      const [skipLabel, skipNote] = skipSay(d);
      const skip = b('B82', skipLabel, { cls: 'line' });
      line.push(...(others && !words ? [again, send] : [press && words ? null : send, again]), skip, b('B22', '暫停'), b('B23', '放棄', { reason: true }));
      const c = job.buttons?.B71 ? entry?.data?.criteria : null;
      if (d.why_stopped === 'cant_tell' && c && !criteriaChanged(c)) notes.push('若條件不明確，請先按〔修改完成條件〕再按〔重試〕；若條件無誤，請直接按〔重試〕。');
      if (again && !back && !others && retryNote(d)) notes.push(retryNote(d, goName));
      if (skip) notes.push(skipNote);
      if (others || (back && !press)) {
        const [sent, ran] = others ? sendBackFromOthers(d.send_back_to, goName, job.through, unseenOf(job).length) : sendBackNotes(d.send_back_to, goName);
        if (back) notes.push(words ? sendBackWords(job) : others || !fromMerge ? sent : fromMerge[0]);
        notes.push(ran);
      } else if (back && !words) notes.push(fromMerge[0]);
      notes.push(...dropNotes(job, ctx));
      break;
    }
    case 'other': {
      const other = job.you?.other;
      if (other === 'gate_unknown') line.push(b('B73', '放行', { cls: '', action: 'gate_pass' }));
      if (other === 'after_cancelled') line.push(b('B72', '仍要開始', { cls: '' }));
      line.push(b('B23', '放棄', { reason: true }));
      if (Object.hasOwn(OTHER_NOTE, other) && (job.buttons?.B73 || job.buttons?.B72)) notes.push(OTHER_NOTE[other]);
      notes.push(...dropNotes(job, ctx));
      break;
    }
    case 'unreadable': {
      line.push(b('B23', '放棄', { reason: true }), copyRaw(job.id, d.raw, rs));
      notes.push(UNREADABLE_NOTE);
      notes.push(...dropNotes(job, ctx));
      break;
    }
    case 'confirm_direction': {
      const k = `direction:${job.id}`;
      line.push(b('B57', directionLabel(job), directionOpts(job)));
      if (job.buttons?.B58) more.push(textBox(k, '方向修改意見', '請說明需修改之處，AI 將依此重寫方向'));
      more.push(look());
      line.push(b('B58', '修改方向', { input: textInput(k, rs), draftKeys: [k] }));
      break;
    }
    case 'confirm_start': {
      const k = `direction:${job.id}`;
      line.push(b('B57', '開始', { cls: '', okText: () => '完成：AI 已開始修改' }));
      if (job.buttons?.B58) more.push(textBox(k, '修改意見', '請說明需修改之處，再按〔修改方向〕；AI 重寫後會再次等待檢視'));
      line.push(b('B58', '修改方向', { input: textInput(k, rs), draftKeys: [k] }), b('B23', '放棄', { reason: true }));
      notes.push(startNote(job), ...dropNotes(job, ctx));
      break;
    }
    case 'scope':
      // 改太多行時後端才給 B73；改到小修不能改的地方（.github/、檢查腳本）的不收核准，只剩交回與放棄。
      line.push(b('B73', '忽略行數上限', { cls: '', action: 'gate_pass' }));
      line.push(b('B22', '移交編輯器', { cls: job.buttons?.B73 ? 'line' : '', okText: () => '完成：已移至「暫停」，並保留程式與分支' }), b('B23', '放棄', { reason: true }));
      if (job.buttons?.B73) notes.push(oversizeNote(job));
      if (job.buttons?.B22) notes.push('〔移交編輯器〕：移至「暫停」並保留程式與分支；請於編輯器中由 AI 依上方分支繼續。');
      notes.push(...dropNotes(job, ctx));
      break;
    case 'ci_files': {
      const k = `ci:${job.id}`;
      line.push(b('B73', '確認並推送', { cls: '', action: 'ci_pass', okText: () => '完成：將推送至 GitHub' }));
      if (job.buttons?.B77) more.push(textBox(k, '修改意見', '請說明需修改之處，再按〔退回修改〕；AI 修改並通過檢查後，會再次等待檢視'));
      line.push(b('B77', '退回修改', { cls: 'line', action: 'ci_return', input: textInput(k, rs), draftKeys: [k] }), b('B23', '放棄', { reason: true }));
      notes.push('〔確認並推送〕：接著建立 PR、由另一個 AI 審查並等待 GitHub 檢查；需按兩次確認，推送後無法復原。之後 AI 若再修改這些檔案，會再次停止等待檢視。');
      notes.push(...dropNotes(job, ctx));
      break;
    }
    case 'missing_fact':
      line.push(...factInputs(job, ctx, rs));
      if (d.type === 'int') notes.push('僅接受整數。');
      break;
    case 'child_cancelled':
      line.push(b('B60', '繼續其餘子工作', { cls: '' }), b('B23', '放棄整件工作', { reason: true }));
      if (job.buttons?.B23) notes.push('放棄整件工作需填寫原因，並按兩次確認。');
      break;
    case 'all_done':
      line.push(b('B85', '結束工作', { cls: '' }), b('B23', '放棄', { reason: true }));
      notes.push(...dropNotes(job, ctx));
      break;
    case 'report':
      line.push(b('B27', '標示已讀', { cls: '', action: 'report_seen' }), quizToggle(ctx, rs, job));
      // 看完答案後 B28 會拿掉，那題照樣展開答案與〔確認〕（quizOf 照看過的那題找），按了才收起。
      if (ctx.isOpen(`quiz:${job.id}`) && quizOf(ctx.snapshot, job)) more.push(quizArea({ button, whyLine, ctx, job, rs: rowState(`quiz:${quizOf(ctx.snapshot, job)?.id}`), close: () => ctx.toggle(`quiz:${job.id}`) }));
      break;
    case 'by_hand':
      if (handItems(job).length > 1) more.push(byHandList(job, ctx, rs));
      else line.push(b('B29', '標示完成', { cls: '', input: { n: d.local_update ? null : handItems(job)[0]?.n ?? null } }));
      break;
    default:
      line.push(...workButtons(job, slot, ctx, rs));
      if (job.buttons?.B25 && !isYou) more.push(ahead());
      if (job.look) more.push(look());
      if (job.kind === 'umbrella' && slot !== 'finished') more.push(checkbox(ctx, rs, job, 'B16', '子工作計畫審查通過後直接執行', job.grants?.children_plan), checkbox(ctx, rs, job, 'B55', '子工作審查通過後自動合併', job.grants?.children_merge));
      line.push(b('B38', '繼續', { cls: '', okText: (r) => `完成：${resumedText(r.job)}` }), b('B39', '移至本週', { cls: '', okText: () => '完成：已移至本週' }));
      if (job.place === 'undecided' && (job.buttons?.B31 || mergeHeld(job))) line.push(...newJobActs(job, ctx, rs));
      // 還沒合併的都停得掉；哪些有哪顆由後端給（press/table.rs）。
      line.push(b('B22', '暫停', { okText: () => '完成：已移至「暫停」' }), b('B23', '放棄', { reason: true }));
      if (job.buttons?.B22) notes.push(pauseNote(job));
      notes.push(...dropNotes(job, ctx));
  }
  if (isYou) {
    const sk = `snooze:${job.id}`;
    // 晚點提醒裡的那件：直接給〔取回〕〔變更時間〕；其他等你的給〔稍後提醒〕攤開時間。
    const snoozed = slot === 'snoozed';
    const back = snoozed ? b('B11', '取回', { cls: 'end', action: 'snooze_clear', key: 'clear', okText: () => '完成：已取回' }) : null;
    const s = b('B11', snoozed ? '變更時間' : '稍後提醒', { cls: snoozed ? 'line' : 'line end', attrs: { 'aria-expanded': String(ctx.isOpen(sk)) }, local: () => ctx.toggle(sk) });
    line.push(back, s);
    const onSet = () => {
      opened.delete(sk);
      deps.host.snoozed();
    };
    if (s && !s.disabled && ctx.isOpen(sk)) more.push(snoozeArea(job, { ...ctx, toggle: (k) => ctx.toggle(k) }, rs, { fromChange: snoozed, onSet }));
  }
  return { line: line.filter(Boolean), more: more.filter(Boolean), notes, rs, tip, kind };
}

function actionFoot(job, ctx, entry = null) {
  const { line: btns, more: extra, notes, rs, tip } = footParts(job, ctx, entry);
  if (!btns.length && !extra.length && !rs.res.textContent && !rs.whys.size) return null;
  const why = whyLine(rs);
  return [
    extra.length ? extra : null,
    btns.length ? h('div', { class: 'r over' }, btns, rs.below) : rs.below,
    why ? h('div', { class: 'r' }, why) : null,
    rs.res.textContent || rs.res.dataset.room ? h('div', { class: 'r' }, rs.res) : rs.res,
    tip ? h('div', { class: 'r' }, resultSpan(tip)) : null,
    notes.length && btns.some((x) => x.tagName === 'BUTTON' && !x.disabled && x.dataset.button !== 'B75') ? notes.map(footNote) : null,
  ];
}

// ---- 對話 ----

// 你說的那句 AI 還沒讀到（`read` 是 false）時，下面多一行它什麼時候會讀到（照這件的 `ai.chat_mode`），一般字色。
// AI 說的照計畫全文那套排版（md.js）；你打的照原字。兩邊都照原文換行，頭尾的空行拿掉：不然一句短話上下會空一大塊。
function chatBody(chat, ctx, job, links = null) {
  const list = objects(chat);
  if (!list.length) return hint('尚無對話。');
  const unread = unreadText(job);
  const said = (m) => {
    const text = String(m.text ?? '').replace(/^\s*\n/, '').trimEnd();
    return m.who === 'you' ? h('div', { class: 'tx' }, text) : renderMd(text, { links });
  };
  return list.map((m) => h('div', { class: `msg${m.who === 'you' ? ' me' : ''}` },
    icon(m.who === 'you' ? 'me' : 'chat', m.who === 'you' ? 'plain' : 'run'),
    h('div', {},
      h('div', { class: 'l1' }, h('span', { class: 'hd' }, m.who === 'you' ? '你' : '此工作的 AI'), h('span', { class: 'right' }, h('span', { class: 'n' }, clock(m.at, ctx.tz)))),
      said(m),
      m.who === 'you' && m.settled ? h('div', { class: 'tx' }, '已忽略此留言，不會再提供給 AI') : m.who === 'you' && m.read === false && unread ? h('div', { class: 'tx' }, unread) : null)));
}

function chatFoot(job, ctx, key) {
  const rs = rowState(job.id);
  const k = `chat:${job.id}`;
  let sent = '';
  const send = button(ctx, rs, job, 'B37', '送出', {
    cls: '', draftKeys: [k],
    input: () => {
      sent = draft(k).trim();
      if (!sent) fill(rs.res, '請輸入內容');
      return sent ? { text: sent } : null;
    },
    onOk: (reply) => pushMine(key, sent, reply),
  });
  if (!send) return rs.res.textContent ? h('div', { class: 'r' }, rs.res) : null;
  return [
    textBox(k, '輸入訊息給此工作的 AI', chatHint(job)),
    h('div', { class: 'r' }, whyLine(rs), rs.res, h('span', { class: 'sp' }), send),
    rs.below,
  ];
}

// ---- 示意圖 ----

// 圖：網址照格式說明「圖的網址」，不合的那張不畫、寫一句。
function img(url, alt, cls = null) {
  return okSrc(url) ? h('img', { class: cls, src: url, alt }) : h('p', { class: 'miss' }, '圖片網址無效');
}

// 「完成畫面」那格：手機在左、桌機在右，點了照原本大小看。沒改到畫面的工作是 null，不畫。
// 檔名帶 phone 的是手機，其他是桌機（後端收圖時查過，兩種都有才會走到合併）。
function shotsBody(m) {
  const images = objects(m?.images);
  if (!images.length) return null;
  return h('div', { class: 'kv full' }, h('span', { class: 'k' }, '完成畫面（點擊圖片可放大）'), h('div', { class: 'v shots' }, images.map((i, n) => {
    const phone = str(i.name)?.toLowerCase().includes('phone');
    const label = phone ? '手機' : '桌機';
    return h('button', { class: `thumb ${phone ? 'shot-ph' : 'shot-dt'}`, type: 'button', 'data-shot': n, on: { click: (e) => openZoom(images, n, '完成畫面', e.currentTarget) } },
      img(i.url, `完成畫面：${label}`), h('span', {}, label));
  })));
}

function mockupBody(m) {
  const images = objects(m.images);
  return [
    hint(`第 ${m.n} 版，共 ${images.length} 張；點擊圖片可放大。`),
    h('div', { class: 'thumbs' }, images.map((i, n) => h('button', { class: 'thumb', type: 'button', 'data-zoom': n, on: { click: (e) => openZoom(images, n, `示意圖第 ${m.n} 版`, e.currentTarget) } },
      img(i.url, `示意圖：${i.name}`), h('span', {}, i.name)))),
  ];
}

// 圖放大（`title` 是哪一組圖）：蓋滿整個視窗、後面變暗，圖照原本大小，比視窗大就能捲。頂端一條：圖名、第幾張、〔上一張〕〔下一張〕〔關閉〕。
// 點圖外面、按〔關閉〕或 Esc 關掉，焦點還給點的那張縮圖。用原生 <dialog> 的 showModal：焦點自動進去，後面按不到。
export function openZoom(images, index, title, thumb = null) {
  document.querySelector('dialog.zoom')?.remove();
  let at = index;
  const name = h('b', { class: 'zt' });
  const count = h('span', { class: 'n' });
  const pic = h('div', { class: 'zp' });
  const prev = h('button', { class: 'btn ghost sm', type: 'button', 'data-zoom-go': 'prev', on: { click: () => go(at - 1) } }, '上一張');
  const next = h('button', { class: 'btn ghost sm', type: 'button', 'data-zoom-go': 'next', on: { click: () => go(at + 1) } }, '下一張');
  const close = h('button', { class: 'btn sm', type: 'button', 'data-zoom-go': 'close', on: { click: () => box.close() } }, '關閉');
  const scroller = h('div', { class: 'zs' }, pic);
  const box = h('dialog', { class: 'zoom', 'aria-label': title },
    h('div', { class: 'zb' }, name, count, h('span', { class: 'sp' }), images.length > 1 ? [prev, next] : null, close),
    scroller);
  function go(i) {
    if (i < 0 || i >= images.length) return;
    at = i;
    const it = images[at];
    fill(name, `${title}：${it.name}`);
    fill(count, `${at + 1}／${images.length}`);
    fill(pic, img(it.url, `${title}：${it.name}`, 'full'));
    scroller.scrollTo(0, 0);
    prev.disabled = at === 0;
    next.disabled = at === images.length - 1;
  }
  // 點在圖外面（暗底、捲動區的空白）就關；點到圖或頂端那條不關。
  box.addEventListener('click', (e) => {
    if (e.target === box || e.target === scroller || e.target === pic) box.close();
  });
  box.addEventListener('close', () => {
    box.remove();
    if (thumb?.isConnected) thumb.focus();
  });
  go(at);
  document.body.append(box);
  box.showModal();
  close.focus();
  return box;
}

// ---- 產出 ----

const KIND_TEXT = { text: '文字', table: '表格', image: '圖片', other: '其他' };
const KIND_ICON = { text: 'note', table: 'report', image: 'digest', other: 'note' };

function sizeText(n) {
  if (!Number.isFinite(n)) return '';
  return n < 1024 ? `${n} B` : n < 1048576 ? `${Math.round(n / 1024)} KB` : `${(n / 1048576).toFixed(1)} MB`;
}

// 〔產出〕分頁給不給〔打開〕；內文裡的檔名點不點得動也照它。
const openable = (f) => f.kind !== 'other';

// 內文裡點得動的產出檔（renderMd 的 links）：沒有打得開的檔回 null。點了先記下要開哪個（畫面先變讀取中），再切到〔產出〕。
export function fileLinks(job, out) {
  const names = new Set(objects(out?.files).filter(openable).map((f) => f.name));
  if (!names.size) return null;
  return { names, open: (name) => { openFile(`job:${job.id}`, job, name); showTab('outputs'); } };
}

function outputsBody(key, job, out) {
  const open = files.get(key);
  if (open) return fileBody(key, open, fileLinks(job, out));
  const copyKey = `path:${job.id}`;
  const res = h('span', { class: 'res', 'aria-live': 'polite', 'data-copy': copyKey }, copiedSay(copyKey));
  const copy = () => copyText(job.id, copyKey, out.dir, '已複製', '複製失敗：請手動選取');
  return [
    kv('檔案位置', h('span', { class: 'path' }, out.dir)),
    h('div', { class: 'r' }, h('button', { class: 'btn ghost sm', type: 'button', 'data-button': 'B64', on: { click: copy } }, '複製路徑'), res),
    objects(out.files).map((f) => h('div', { class: 'card file' }, icon(KIND_ICON[f.kind] ?? 'note', 'plain'),
      h('div', {}, h('b', {}, f.name), h('div', { class: 'n' }, [KIND_TEXT[f.kind] ?? f.kind, f.rows !== null && Number.isFinite(f.rows) ? `${f.rows} 列` : sizeText(f.size), clock(f.modified_at, deps.tz)].filter(Boolean).join('，'))),
      !openable(f) ? null : h('button', { class: 'btn ghost sm', type: 'button', 'data-button': 'B65', on: { click: () => openFile(key, job, f.name) } }, '開啟'))),
    hint('按〔開啟〕可在此檢視：.md 檔以標題、清單、表格呈現，其他文字檔顯示原文，圖片直接顯示。'),
  ];
}

async function openFile(key, job, name) {
  files.set(key, { name, state: 'loading' });
  redrawPanel();
  let reply;
  try {
    reply = await getFile(job.id, name);
  } catch {
    reply = null;
  }
  if (files.get(key)?.name !== name) return;
  files.set(key, { name, state: reply?.ok === true ? 'ok' : 'bad', reply });
  redrawIf(key);
}

function fileBody(key, f, links) {
  const back = h('button', { class: 'btn ghost sm', type: 'button', on: { click: () => { files.delete(key); redrawPanel(); } } }, '返回清單');
  const head = h('div', { class: 'r' }, h('b', {}, f.name), h('span', { class: 'sp' }), back);
  if (f.state === 'loading') return [head, hint('讀取中…')];
  if (f.state === 'bad') return [head, h('div', { class: 'miss' }, `無法開啟：${f.reply ? str(f.reply.raw) ?? '後端沒有此檔案' : '連線中斷'}`)];
  const r = f.reply;
  if (r.kind === 'image') return [head, img(r.url, f.name, 'big')];
  return [head, r.cut ? hint('檔案過大，僅顯示前 200 KB。') : null, /\.md$/i.test(f.name) ? renderMd(r.text ?? '', { links }) : doc(r.text ?? '')];
}

// ---- 改版報告面板 ----

export function openRevisionPanel(rev) {
  const key = `rev:${rev.id}`;
  loadEntry(key, { revision: rev.id });
  openPanel({ ...revSpec(rev.id), key, tab: 'sum', back: null, refresh: () => revSpec(rev.id) });
}

const VERDICT = {
  keep_old: '沿用舊版完成',
  move_on: '更新後繼續',
  move_back: '更新並退回上一步重做',
  unsure: 'AI 無法判定，請選擇處理方式',
};
const MARK = { changed: '已修改', added: '新增', removed: '已移除' };

function revSpec(id) {
  const view = deps.getView();
  const rev = view?.snapshot?.revisions?.find((r) => r?.id === id);
  if (!rev) return null;
  const key = `rev:${id}`;
  const entry = cache.get(key) ?? { state: 'loading' };
  const data = entry.data ?? null;
  const ctx = ctxOf(view);
  const rs = rowState(key);
  const refetch = () => loadEntry(key, { revision: id });
  const items = objects(data?.items);
  // 選了照舊版那個做法的也不換（跟控制程式算列上「N 件要換過去」同一個判法）。
  const pickedOld = (it) => objects(it.choices).some((c) => c.key === it.picked && c.verdict === 'keep_old');
  const open = items.filter((it) => !it.settled && !it.kept_old && it.verdict !== 'keep_old' && !pickedOld(it));
  const undecided = items.filter((it) => it.verdict === 'unsure' && !it.picked && !it.kept_old && !it.settled);
  return {
    crumbs: [{ text: '需要處理', onClick: closePanel }, `步驟表「${revTitle(rev)}」更新`],
    tabs: data ? [{ key: 'sum', label: '摘要' }, { key: 'cells', label: '新舊對照' }] : [{ key: 'sum', label: '摘要' }],
    body: (tab) => {
      if (tab === 'cells' && data) return cellsBody(data.cells);
      return [
        entry.state === 'bad' ? failLine(entry, () => retry(key, { revision: id })) : loadingNow(entry) ? hint('讀取中…') : null,
        kv('更新內容', `${str(rev.summary) ?? ''}（步驟表「${revTitle(rev)}」（${rev.table}）第 ${rev.from} 版 → 第 ${rev.to} 版）`),
        kv('檢視原因', '有 AI 無法判定的工作。編輯器中的 AI 會代為選擇並於完成後通知；也可在此自行選擇。判定有誤者請退回，該工作會沿用舊版完成。'),
        items.map((it) => revCard(it, ctx, rs, key, refetch)),
        skippedBlock(data?.skipped),
      ];
    },
    foot: () => {
      if (!data) return rs.res.textContent ? h('div', { class: 'r' }, rs.res) : null;
      const apply = button(ctx, rs, null, 'B62', '套用新版', { cls: '', list: data.buttons ?? {}, scope: key });
      if (apply && undecided.length) {
        apply.disabled = true;
        // 後端給的是通用的「現在不收」；這裡換成說得出差哪幾件的那句，不兩句都寫。
        rs.whys.delete(whyText('not_now'));
        rs.whys.add(`尚有 ${undecided.length} 件未選擇處理方式`);
      }
      const kept = items.filter((it) => it.kept_old).length;
      return [
        h('div', { class: 'r' }, apply, whyLine(rs), rs.res),
        hint(`未退回的 ${open.length} 件將更新${kept ? `，已退回的 ${kept} 件沿用舊版完成` : ''}。`),
      ];
    },
  };
}

// 新面板用：改版報告與系統通知的內容，外框自己畫（{title, tabs, body, foot}）；沒有這份回 null。打開時叫 loadOther。
export function revisionView(id) {
  const spec = revSpec(id);
  return spec && { ...spec, title: spec.crumbs.at(-1) };
}
export function loadOther(key) {
  const [kind, id] = key.split(':');
  return loadEntry(key, { [kind === 'rev' ? 'revision' : 'report']: Number(id) });
}
// 一則系統通知的內容。seen：新面板〔系統通知〕「看過的」那頁點開的，看過的回報都收（掛在工作上的也算），沒有〔看完了〕；
// 內容另存一份（seen:編號），跟還沒看的那份分開，看完了之後還沒看那份照舊退回清單。
export function noticeView(id, { seen = false } = {}) {
  const view = deps.getView();
  const note = objects(view?.snapshot?.reports).find((r) => r.id === id && (seen ? r.seen === true : r.job === null));
  if (!note || (!seen && note.seen === true)) return null;
  const key = `${seen ? 'seen' : 'report'}:${id}`;
  const entry = cache.get(key) ?? { state: 'loading' };
  const rs = rowState(key);
  return {
    title: str(note.title) ?? `${seen ? '回報' : '通知'} ${id}`,
    tabs: [{ key: 'sum', label: '內容' }],
    body: () => [
      entry.state === 'bad' ? failLine(entry, () => retry(key, { report: id })) : loadingNow(entry) ? hint('讀取中…') : null,
      kv('時間', clock(note.at, deps.tz)),
      str(entry.data?.text) ? doc(entry.data.text) : str(note.gist) ? doc(note.gist) : null,
    ],
    foot: () => (seen ? null : h('div', { class: 'r' }, button(ctxOf(view), rs, null, 'B27', '標示已讀', { cls: '', list: note.buttons ?? {}, scope: key, action: 'notice_seen' }), whyLine(rs), rs.res)),
  };
}

// 步驟表給人看的名字：後端給的中文名，舊資料沒有就用代號。
export const revTitle = (rev) => str(rev?.title) ?? rev?.table ?? '';

// 讀不回來、這次跳過沒換的那幾件：照舊版不動、不給 AI 判，修好後下次改版再判。
function skippedBlock(list) {
  const items = objects(list);
  if (!items.length) return null;
  return h('div', { class: 'card rev skipped', 'data-rev-skipped': items.length },
    h('span', { 'aria-hidden': 'true' }),
    h('div', {},
      h('b', {}, `本次未更新的 ${items.length} 件：無法讀取狀態`),
      h('div', {}, '維持舊版，不交由 AI 判定；修復後於下次更新時再判定。'),
      items.map((k) => h('div', { 'data-rev-job': k.job }, `#${k.job} ${k.title ?? ''}　原文：${k.raw ?? ''}`))));
}

function revCard(it, ctx, rs, key, refetch) {
  const list = it.buttons ?? {};
  const fake = { id: it.job, state: it.state, you: it.state === 'needs_you' ? { kind: 'other' } : null };
  let acts = null;
  if (it.settled) acts = h('span', { class: 'n' }, '已沿用舊版完成，無需更新');
  else if (it.kept_old) acts = h('b', { class: 'ok-y' }, '已退回：沿用舊版完成');
  else if (it.verdict === 'unsure') {
    acts = objects(it.choices).map((c) => button(ctx, rs, null, 'B67', c.text, { cls: it.picked === c.key ? 'rec' : 'line', list, scope: key, attrs: { 'data-item': `${it.job}-${c.key}` }, key: `${it.job}:${c.key}`, input: { job: it.job, choice: c.key }, onOk: refetch }));
  } else acts = button(ctx, rs, null, 'B61', '判定有誤，退回', { list, scope: key, attrs: { 'data-item': String(it.job) }, key: String(it.job), input: { job: it.job }, onOk: refetch });
  return h('div', { class: 'card rev', 'data-rev-job': it.job },
    stateIcon(fake, slotOf(fake)),
    h('div', {},
      h('b', {}, it.title),
      h('div', {}, `舊版位於「${it.old_cell}」→ 新版「${it.new_cell}」。${VERDICT[it.verdict] ?? it.verdict}。`),
      h('div', {}, `AI：${it.ai}`),
      h('div', { class: 'r' }, acts)));
}

function cellsBody(cells) {
  const col = (title, list) => h('div', { class: 'col' }, h('b', {}, title), h('ol', {}, objects(list).map((c) =>
    h('li', { class: c.mark ? `mk ${c.mark}` : null }, c.name, c.mark ? h('span', { class: 'n' }, `（${MARK[c.mark] ?? c.mark}）`) : null))));
  return h('div', { class: 'cells' }, col('舊版', cells?.old), col('新版', cells?.new));
}

// 測試與重新整理用：清掉讀過的面板內容。
export function forgetPanels() {
  cache.clear();
  files.clear();
  copied = null;
}

