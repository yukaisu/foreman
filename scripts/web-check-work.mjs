// 新面板（web/work.html）的真瀏覽器檢查。由 web-check.mjs 的 runFixtures 叫，開頁與量字級、對比的工具由它交進來。
//   每份假資料 × 寬 845（VSCode 側邊瀏覽器）、1200、1920 × 三種排法：每件剛好一張卡（指揮線在自己那排剛好一格）、件數、橫向捲動、切到的字、字級、對比、主控台錯誤；截圖 work-*.png
//   〔做到好〕：開著、停下來的卡有圖示加字，沒按過的沒有；寬 1920 四欄的底框一樣長
//   塞長字：60 字標題、很長的英文字、12 條長名字的指揮線、最長的頁尾，同樣的寬度與排法都量
//   每件點開：每個分頁與浮框都量一次，後端給的每顆按鈕都要有地方按；截圖 work-in-*.png
//   按鈕：選一個、暫不處理五種、核准與合併按兩下、要求修改、重新開啟、開關、沒配對，查送出的內容與按完的樣子；截圖 work-act-*.png
//   從原本首頁搬來的按鈕行為：每件打開後的分頁與每顆該能按還是停用（照面板假資料，寬 1200）、拿不到這件的內容、每種回應的字、斷線、配對、
//   手滑（連點、按住 Enter 都不送）與〔檢查過了就自己合〕、原因框、〔做到好〕（寬 845、1920，含子工作）、面板的複製、暫停的卡、收尾的複製；
//   截圖 work-pair-*、work-merge-grant-*、work-through-*、work-paused-*、work-wrap-*.png
//   新增工作：沒填、填好、沒成功各截一張，填到一半關掉再開、送出成功打開那件；說明裡的〔開指揮線〕
//   看得到原因：送出途中關掉表、到編輯器處理、答題時暫停、按住時結果回來、另開的說明、改條件時的主要那顆、自動開始擋著哪幾件，寬 390 與 1200 各走一遍；截圖 work-why-*.png
//   小事清單：四種寬度各打開量一次，點編號、收起來、資料變了跟著更新、空的、後端沒給；有事要決定的來源那張卡；寬 390 的標題與搜尋；截圖 work-small-*.png
//   選字：注音選到一半收到新資料，兩個首頁的打字格都不被換掉（瀏覽器的模擬事件，不是真的輸入法）
//   新的與看過的：連按〔下一件〕走過每一件新的、開著不跳走、關掉才變；看過還沒回篩得出來；停了幾天，寬 390 與 1200；截圖 work-turns-*.png
//   搜尋清單：寬 390、845、1920 開著時量字級、對比、切字，不碰標題、搜尋框、〔新增工作〕、不超出畫面；截圖 work-find-*.png
//   搬過來的：最上面的提醒寫全文與〔複製〕、頁尾額度、不重新整理也跟著變、重新整理後記得排法與篩選，寬 390 與 1200；截圖 work-moved-*.png
//   每日整理：〔新〕、停在最新那天、換一天、按反應鈕後重畫、自動送一次看過、Esc 焦點回那顆，寬 390 與 1200；截圖 work-digest-*.png
//   系統通知：件數、還沒看與看過的兩頁、〔看完了〕後移到看過的、看過那則看全文再回清單，寬 390 與 1200；截圖 work-notice-*.png
//   截止日與後面幾件在等它：三種排法的字、剩 3 天以內才紅、收著的標題寫幾件快到期、小卡不寫後面幾件、點開的說明那列，寬 390 與 1200；截圖 work-due-*.png
//   小條與攤開鈕：底下超過 10 件的小條每段看得到、字不變大、頁名照舊；〔看被擋了什麼〕〔看每一條〕鍵盤按完焦點不跑掉，寬 390 與 1200；截圖 work-panel-fix-*.png
//   另一個 AI 在查停下的原因：卡在執行中那區、寫最晚幾點有結果，點開有失敗卡與〔重試〕，寬 390 與 1200；截圖 work-checking-*.png
//   還沒開成工作的事：入口件數、照專案分組、看全部時每組收著、記一句、劃掉、拿回來後清單跟著變、不分專案不帶專案、〔帶我討論〕複製那組那句、
//   〔開成工作〕打開填好的表、送出後那條不見、展開、焦點回入口、沒配對按不動，寬 390 與 1280；截圖 work-notes-*.png
//   要你本人看與另一個 AI：原本首頁的要你本人看、另一個 AI 查到的、看卡住、統籌工作的勾、統籌工作全部結束，點開那件在說明欄查，寬 390 與 1200；
//   截圖 work-look-*、work-checkup-*、work-stall-*、work-lead-*.png
//   停下的路：停下的工作每種都有下一步、每顆按鈕在哪一堆、說明句與字色、按得出去，寬 390 與 1200；截圖 work-way-out-*.png
//   試用後的修正：計畫全文排版、關卡句、缺你按合併的卡、核准計畫先看做完、照原字、示意圖原尺寸、改完的畫面、看示意圖時改完成條件、
//   盯著的檔被改了、白話句、被擋了什麼，寬 390 與 1200（原本只量一種寬的只在 1200）；截圖 work-tryout-*.png
//   按第一下不移位：〔放棄〕三種視窗、〔做到好〕兩種寬度、勾選框、〔複製原文〕，用真的滑鼠座標按，量第一下前後按鈕位置；截圖 work-still-*.png
//   原本首頁還在用的六樣：每日整理、步驟表換新版、系統通知、收尾、系統提醒全文、帳號額度，在新面板各找得到
//   操作：點開、上下一件、展開、Esc、篩選（含從指揮線的說明只看它底下）、搜尋清單（已結束的、鍵盤、照清單走上下一件、找不到）、已結束、去別頁再按上一頁、頁尾不再連回原本的首頁、重抓後都還在、按住時不重畫、連不上
import { ARM_MS, CONFIRM_GAP_MS, NEXT_QUESTION_MS } from '../web/js/act.js';
import { LONGEST_MS } from '../web/js/hold.js';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { NOT_DRAWN } from '../web/js/work-act.js';
import { LOCAL_ONLY, pressable } from '../web/js/rules.js';
import { stoppedBecause } from '../web/js/text.js';
import { PAIR_BAD, PAIR_CODE, WEB_ROOT } from './web-dev.mjs';

const WIDTHS = [845, 1200, 1920];
const LAYOUTS = ['1', '2', '3'];
const FULL_TEXT = '兩條都已改用新的分支名重推'; // 假資料那則系統通知，只在全文裡有的那句
// 測試介面最小的字是 12px。
const MIN_PX = 12;
// 縮圖、計畫全文這類要等圖或大段字的：照原本首頁那份放寬過的值。
const SLOW_MS = 10_000;
// 停下的工作「你要做的」那列該寫的白話句（格式說明 `asks` 那格；這裡另抄一份，畫面改錯才比得出來）。
const OTHER_SAY = { gate_unknown: 'AI 停在一個要你點頭的地方，但沒說是什麼事', after_cancelled: '這件原本要等的那件被取消了，還要做嗎？' };
const NO_ASKS_SAY = 'AI 停下來了，沒寫原因；打開摘要看它做到哪';
// 停在每種關卡、AI 沒寫那句時寫的。
const GATE_SAY = {
  confirm_direction: '方向寫好了，等你確認', confirm_start: '要改什麼寫好了，等你按開始', scope: '超出小修範圍，先停下了', ci_files: '改到 GitHub 自動跑的設定，推上去前等你看', mockup: '示意圖畫好了，等你看', approve_plan: '計畫寫好了，等你核准',
  first_take: 'AI 寫好了，等你看', conclusion: '結論寫好了，等你看過才收掉', merge: '做完了，等你決定要不要合併',
};

const ready = (page) => page.waitForSelector('body[data-ready="yes"]', { timeout: 20_000 });
const loadFx = async (name) => JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', `${name}.json`), 'utf8'));

// 看不出在等什麼：本週、沒有自己那句的狀態（在等待、在做、不認得的狀態、停在關卡卻沒有 you），也對不上任何認得的等法
// （要等的東西、收尾在等你談完、被擋、重試中、AI 或控制程式真的在跑、等底下的工作），
// 從 changed_at 與 ai.step.since 較晚那刻起停滿 10 分鐘（格式說明「`ai`」的 `step`）。
const ODD_MS = 10 * 60_000;
function odd(j, now) {
  if (!Number.isFinite(now) || j.you || j.card?.wait) return false;
  // 有自己那句的去處與狀態；其他（含不認得的狀態、停在關卡卻沒有 you）往下照停在哪一步判。
  if (['done', 'dropped', 'paused', 'undecided', 'later'].includes(j.place) || ['not_started', 'snoozed', 'ai_gone', 'finished', 'checking'].includes(j.state)) return false;
  const w = j.waits_for;
  const a = j.ai ?? {};
  if (j.state === 'waiting') {
    if (w?.jobs?.length || Number.isFinite(w?.until) || w?.leftovers || a.step?.kind === 'wrap_up') return false;
  } else {
    if (j.kind === 'umbrella' && a.running === false && !a.blocked) return false;
    if (a.blocked) return false;
    if (j.state === 'working' && (Number.isFinite(a.retry?.attempt) || a.step?.kind === 'children' || (['ai', 'program'].includes(a.step?.kind) && a.running === true))) return false;
  }
  const times = [j.changed_at, a.step?.since].filter(Number.isFinite);
  return !times.length || now - Math.max(...times) >= ODD_MS;
}

// 期望值從假資料原文算，不經過 work-data.js。now 是那份假資料的 now（畫面照它算停了多久）。
function expected(s, now) {
  const unreadable = (j) => j.state === 'failed' && j.you?.kind === 'unreadable';
  const stuck = (j) => !Number.isFinite(s.stalled_since) && odd(j, now);
  // 停在收尾、談定的事還差交代或還在談的，也算需要你處理（state 是 waiting、you 是 null）。
  const settled = (j) => j.state === 'waiting' && !!j.waits_for?.settled;
  const need = (j) => unreadable(j) || (['needs_you', 'failed'].includes(j.state) && !!j.you) || settled(j) || stuck(j);
  const over = (j) => !unreadable(j) && (['done', 'dropped'].includes(j.place) || j.state === 'finished');
  // 新的：停下等你、還沒看過這一輪的（看過＝這件的 seen_at 與整包的 last_seen_all_at 較晚那個晚於開始等你的時間）；
  // 開好沒人動過（沒搬來、去處沒換過）、也還沒看過的也算。看過還沒回：停下等你、看過了的。
  const marks = (j) => [j.seen_at, s.last_seen_all_at].filter(Number.isFinite);
  const unseen = (j, since) => !marks(j).length || (Number.isFinite(since) && Math.max(...marks(j)) < since);
  const untouched = (j) => !j.card?.wait && j.moved_from === null && j.place_since <= j.created_at && unseen(j, j.created_at)
    && (j.place === 'undecided' || (j.place === 'this_week' && j.state === 'not_started' && j.approved_waiting_start !== true));
  const since = (j) => (stuck(j) ? Math.max(...[j.changed_at, j.ai?.step?.since].filter(Number.isFinite)) : Number.isFinite(j.you?.since) ? j.you.since : j.changed_at);
  const fresh = (j) => untouched(j) || (need(j) && unseen(j, since(j)));
  const seen = (j) => need(j) && !fresh(j);
  // 指揮線不出卡，在自己那排；need、fresh、seen 只算卡片，needLeads、freshLeads、seenLeads 是那排裡的。
  const open = s.jobs.filter((j) => !over(j) && j.kind !== 'umbrella');
  const leads = s.jobs.filter((j) => !over(j) && j.kind === 'umbrella');
  return {
    open, leads, need: open.filter(need), needLeads: leads.filter(need), fresh: open.filter(fresh), freshLeads: leads.filter(fresh), seen: open.filter(seen), seenLeads: leads.filter(seen),
    untouched: open.filter(untouched), ended: s.jobs.filter(over),
  };
}

// 切到的字、疊到〔已結束〕的頁尾、被頁尾蓋住的最後一張卡、壓到頁尾的已結束清單。
function layoutFaults() {
  const bad = [];
  const box = (sel) => document.querySelector(sel)?.getBoundingClientRect();
  for (const el of document.querySelectorAll('.dline, .drawer .due, .behind, .soon-n, .ttl, .newb, .moved, .seen, .halt, .hs2, .ld-k, .ld-s, .rowname, .g-n, .need, .why, .age, .tag, .through, .step, .pill, .id, .seg, .needbtn, .fold-h, .cnt, .dh h3, .sts span, dd, #counts, .en, #small :is(h3, .way, b), #find :is(.fh b, .fnm, .fst), .entry, .wg :is(h4, h5, .n, .btn), .nt-add .btn, .nt-g .nt-fold :is(b, .n), .nt-h .talk .btn, .nt-g .it .btn, .alert :is(.at, .go), .quota :is(b, .qn, .qs)')) {
    if (!el.getClientRects().length) continue;
    const r = el.getBoundingClientRect();
    const holder = el.closest('.card, .mini, .lrow, .lead, .leadbar, .tray, .band, .grp, .drawer, .foot, #ended, #small, #find, .scope, #entries, .alert') ?? document.body;
    const h = holder.getBoundingClientRect();
    if (el.scrollWidth > el.clientWidth + 1 && getComputedStyle(el).display !== 'inline') bad.push(`字超出自己的框：${el.className}「${el.textContent.slice(0, 16)}」`);
    if (r.right > h.right + 1 || r.left < h.left - 1) bad.push(`字超出外面的框：${el.className}「${el.textContent.slice(0, 16)}」`);
  }
  const text = document.createRange();
  text.selectNodeContents(document.getElementById('counts'));
  const corner = box('.corners');
  for (const r of text.getClientRects()) if (r.right > corner.left && r.bottom > corner.top) bad.push('頁尾的字疊到〔小事清單〕〔已結束〕');
  if (box('#counts').bottom > box('#foot').bottom + 1) bad.push('頁尾的字超出頁尾');
  if (!document.getElementById('ended').hidden && box('#ended').bottom > box('#foot').top + 1) bad.push('已結束清單壓到頁尾');
  if (!document.getElementById('small').hidden && box('#small').bottom > box('#foot').top + 1) bad.push('小事清單壓到頁尾');
  const y = scrollY;
  scrollTo(0, document.documentElement.scrollHeight);
  if (Math.max(0, ...[...document.querySelectorAll('.tray, .band, .grp')].map((e) => e.getBoundingClientRect().bottom)) > box('#foot').top + 1) bad.push('最下面的卡被頁尾蓋住');
  scrollTo(0, y);
  return [...new Set(bad)].slice(0, 6);
}

// ---- 從原本首頁搬來的按鈕行為：每件打開後的分頁與按鈕停不停用 ----

// 面板假資料的欄位名 → 分頁的鍵；沒寫的兩個同名。
const PANEL_TABS = ['explain', 'plan', 'review', 'ci_files', 'mockup', 'tests', 'outputs'];
const TAB_KEY = { ci_files: 'ci' };
const loadPanels = async (name) => JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'panels', `${name}.json`), 'utf8').catch(() => 'null'));
// 一件打開後該有的分頁：只看面板假資料原文。計畫有「# 實作細節」多一個 how、有 chat 多一個 chat。
const tabsOf = (p) => ['sum', ...PANEL_TABS.filter((k) => p[k] !== null && p[k] !== undefined && (k !== 'explain' || p.explain.text)).flatMap((k) => [TAB_KEY[k] ?? k, ...(k === 'plan' && /^# 實作細節$/m.test(p.plan.text) ? ['how'] : [])]), ...(p.chat !== null && p.chat !== undefined ? ['chat'] : [])];

// 在頁面裡跑：說明現在畫的分頁、標題、拿不到內容那行、按鈕（改版報告裡每件那張卡另外收）。
function readDrawer() {
  const d = document.querySelector('#drawer .drawer');
  if (!d) return null;
  // first：要先在旁邊寫字或選一項才按得動的（浮框裡的、新工作那排的〔併進〕要先在下拉選一件、交看法的〔送出選的〕要先點一項）。
  const btns = (els) => [...els].map((e) => ({ code: e.dataset.button, disabled: e.disabled, first: !!e.closest('.pop') || e.textContent === '併進' || e.dataset.k === 'opn:send' }));
  const all = [...d.querySelectorAll('button[data-button], input[data-button]')];
  return {
    tabs: [...d.querySelectorAll('[data-k^="tab:"]')].map((e) => e.dataset.k.slice(4)),
    title: d.querySelector('.dh h3')?.textContent ?? '',
    miss: d.querySelector('.miss')?.textContent ?? null,
    retry: [...d.querySelectorAll('.miss button')].some((b) => b.textContent === '再試一次'),
    btns: btns(all.filter((e) => !e.closest('[data-rev-job]'))),
    cards: [...d.querySelectorAll('[data-rev-job]')].map((c) => ({ job: Number(c.dataset.revJob), btns: btns(c.querySelectorAll('button[data-button], input[data-button]')) })),
  };
}

// 畫出來的每顆照後端給的那份算該能按還是停用；後端沒列卻畫了也算錯。
// 要先寫字、先選一項才按得動的，與還有拿不準沒選的〔照這樣換〕，只比「不能按的一定停用」。
function buttonFaults(btns, list, fx, where, onlyOff = () => false) {
  const bad = [];
  let n = 0;
  for (const b of btns) {
    if (LOCAL_ONLY.has(b.code)) continue;
    const st = pressable({ up: fx.transport === 'up', snapshot: fx.snapshot, button: list?.[b.code] });
    n++;
    if (st === null) bad.push(`${where}的 ${b.code} 後端沒列，不該畫`);
    else if (onlyOff(b) ? !st.can && !b.disabled : st.can === b.disabled) bad.push(`${where}的 ${b.code} 該${st.can ? '能按' : '停用'}，畫面${b.disabled ? '停用' : '能按'}`);
  }
  return { bad, n };
}
const sameTabs = (got, want) => (got.length ? got : ['sum']).slice().sort().join(',') === want.slice().sort().join(',');

// ---- 從原本首頁搬來的按鈕行為：每種回應的字、配對沒成功的字（從格式說明讀回來） ----

// 按鈕送出後旁邊該寫的字：從格式說明「送出與回應」表的「畫面」欄讀「」括起來的那句，「### 做不了」表讀六種原因的「意思」。
// 原本首頁的兩次確認、按鈕停用比對也用（web-check.mjs 從這裡借）。
export async function replyTextsFromDoc() {
  const doc = await readFile(join(WEB_ROOT, 'format', 'README.md'), 'utf8');
  const sec = doc.split('## 送出與回應')[1]?.split('\n## ')[0] ?? '';
  const quoted = (label) => {
    const row = sec.split('\n').find((l) => l.startsWith(`| ${label} |`));
    return row?.split('|').map((c) => c.trim())[3]?.match(/「(.+?)」/)?.[1] ?? null;
  };
  // 表頭兩行（欄名、分隔線）不算。
  const table = (sec.split('### 做不了')[1]?.split('`reason` 六種：')[1]?.split('\n\n')[1] ?? '').split('\n').slice(2).join('\n');
  const reasons = Object.fromEntries([...table.matchAll(/^\| `([a-z_]+)` \| (.+?) \|$/gm)].map((m) => [m[1], m[2]]));
  const out = { ok: quoted('成功'), stale: quoted('畫面過期'), unpaired: quoted('沒配對'), refused: quoted('做不了'), server: quoted('後端出錯'), down: quoted('斷線'), reasons };
  for (const [k, v] of Object.entries(out)) if (!v) throw new Error(`格式說明「送出與回應」表讀不到 ${k} 那句`);
  if (Object.keys(reasons).length !== 6) throw new Error(`格式說明「### 做不了」表只讀到 ${Object.keys(reasons).length} 種原因`);
  return out;
}

// 一筆回應該寫的字。failed 的那句格式說明沒有原文，這裡自己寫。
function expectedReplyText(reply, doc) {
  const raw = typeof reply.raw === 'string' ? reply.raw : '';
  if (reply.ok === true) return doc.ok;
  if (reply.error === 'stale') return doc.stale;
  if (reply.error === 'not_paired') return doc.unpaired;
  if (reply.error === 'refused' && reply.reason === 'told') return `${doc.refused}${raw}`;
  if (reply.error === 'refused') return reply.reason === 'failed' ? `${doc.refused}照步驟表算出來做不了：${raw}` : `${doc.refused}${doc.reasons[reply.reason]}`;
  if (reply.error === 'server') return `${doc.server}：${raw}`;
  throw new Error(`act-replies 有格式外的回應：${JSON.stringify(reply)}`);
}

// 格式說明「### 配對」表每種沒成功該寫的字：{代號: 「」裡那句}。
async function pairFailsFromDoc() {
  const doc = await readFile(join(WEB_ROOT, 'format', 'README.md'), 'utf8');
  const sec = doc.split('\n### 配對\n')[1]?.split('\n### ')[0] ?? '';
  return Object.fromEntries([...sec.matchAll(/error: "([a-z_]+)"\}` \| 「(.+?)」 \|$/gm)].map((m) => [m[1], m[2]]));
}

// 〔做到好〕第一下的確認句：照規格原句另寫一份，不 import 畫面的 text.js（一起改壞就抓不到）。
const THROUGH_LAST = '檢查過、另一個 AI 審過就合進去。出錯或要先給你看的會停下來找你。';
const THROUGH_SURE = {
  421: `會馬上開始。方向還是會問你一次。之後示意圖不再給你看，計畫審過就往下做；${THROUGH_LAST}`,
  414: `示意圖不再給你看，計畫審過就往下做；${THROUGH_LAST}`,
  470: `AI 寫好要改什麼，照舊等你看過按〔開始〕。之後${THROUGH_LAST}`,
};

export function workCheck({ openPage, setClock, measure, snap, refetch, fileRefRoutes, base, out }) {
  const openWork = (b, width, f, opts = {}) => openPage(b, width, `${base}?f=${f}`, opts);
  // 攔下整包換成 tweak 過的；之後改 box.edit 再叫 catchUp 就是「資料更新了」。
  const serve = (box) => async (page) => {
    await page.addInitScript(() => {
      const Real = window.EventSource;
      window.EventSource = class extends Real { constructor(...a) { super(...a); window.__line = this; } };
      // 頁面照第幾包畫完了（window.__drawn）。頁面抓到一半又有人要，會抓完再抓一次、最後才畫：還有沒讀完的就先不記。
      // 讀完接著就畫，畫完（或又去抓下一次）才輪得到 setTimeout。
      const real = window.fetch;
      let asking = 0;
      let last = 0;
      const read = (nth) => {
        asking--;
        last = Math.max(last, nth);
        setTimeout(() => { if (!asking) window.__drawn = last; }, 0);
      };
      window.fetch = async (url, ...more) => {
        if (!String(url).includes('api/home')) return real.call(window, url, ...more);
        asking++;
        try {
          const res = await real.call(window, url, ...more);
          const json = res.json.bind(res);
          res.json = () => json().finally(() => read(Number(res.headers.get('x-nth'))));
          return res;
        } catch (e) {
          read(0);
          throw e;
        }
      };
    });
    await page.route('**/api/home?*', async (route) => {
      if (box.down) return route.abort();
      const res = await refetch(route);
      if (!res) return;
      const s = await res.json();
      box.edit?.(s);
      box.homes = (box.homes ?? 0) + 1;
      const nth = box.homes;
      await route.fulfill({ response: res, json: s, headers: { ...res.headers(), 'x-nth': `${nth}` } });
    });
  };
  const changed = async (page, box) => {
    const n = box.homes;
    await page.evaluate(() => window.__line.dispatchEvent(new Event('changed')));
    for (let i = 0; i < 100 && box.homes === n && !box.down; i++) await page.waitForTimeout(50);
    // 送出去不等於畫好了：電腦忙時頁面晚一點才收到，只等固定的時間會讀到舊畫面。等不到就照讀，由後面比的那句報。
    // 上限只防卡死，平常不到 1 秒；要比 hold.js 按住時的保險短，不然按住時該不該重畫會跟保險補畫的混在一起。
    if (box.homes !== n) await page.waitForFunction((nth) => window.__drawn >= nth, box.homes, { timeout: LONGEST_MS / 2 }).catch(() => {});
    // 故意斷線時沒有新的一包可等：等頁面自己寫出「連不上」。
    if (box.down) await page.waitForFunction(() => document.querySelector('#alerts [data-sys="stale"]')?.textContent.includes('連不上'), null, { timeout: LONGEST_MS / 2 }).catch(() => {});
    await page.waitForTimeout(150);
  };
  const finish = async ({ page, consoleErrors }, r) => {
    r.consoleErrors.push(...consoleErrors);
    await page.close();
  };
  // 〔新增工作〕的表量版面再截圖：橫向捲動、字級、對比、表裡有沒有東西超出畫面。
  const lookNew = async (page, r, at, what, width) => {
    await page.waitForTimeout(300); // 滑進來的過場做完再量
    const { hscroll, csp, findings } = await measure(page, MIN_PX);
    if (hscroll) r.bad.push(`${at} ${what}：橫向捲動`);
    for (const c of csp) r.bad.push(`${at} ${what}：安全設定攔截 ${c}`);
    // 手機寬度的三顆排法只剩圖示、字收成 0（名字在 aria-label），不算字太小。
    for (const f of findings.filter((x) => !(width < 640 && x.detail === '0px')).slice(0, 5)) r.bad.push(`${at} ${what}：${f.type === 'small' ? '字太小' : '對比不夠'} ${f.label} ${f.detail}`);
    const over = await page.$$eval('.nw *', (els) => els.filter((e) => e.getClientRects().length && e.getBoundingClientRect().right > innerWidth + 1).map((e) => e.className));
    if (over.length) r.bad.push(`${at} ${what}：超出畫面 ${over}`);
    r.n++;
    await snap(page, { path: join(out, `work-new-${what}-${width}.png`) });
  };

  // 一頁三種排法各量一次；each(排法) 是那種排法另外要對的。
  // narrow：手機寬度，排法按鈕只剩圖示（字藏起來，量到 0px），不算字太小。
  async function measureAll(page, where, r, { shot = null, each = async () => {}, narrow = false } = {}) {
    for (const l of LAYOUTS) {
      await page.click(`[data-go="${l}"]`);
      while (await page.locator('.fold-h[aria-expanded="false"]').count()) await page.locator('.fold-h[aria-expanded="false"]').first().click();
      await page.mouse.move(0, 0);
      await page.waitForTimeout(200); // 顏色與位置的過場做完再量
      const at = `${where} 排法 ${l}`;
      const { hscroll, csp, findings } = await measure(page, MIN_PX);
      if (hscroll) r.bad.push(`${at}：橫向捲動`);
      for (const c of csp) r.bad.push(`${at}：安全設定攔截 ${c}`);
      for (const f of findings.filter((x) => !narrow || x.detail !== '0px').slice(0, 5)) r.bad.push(`${at}：${f.type === 'small' ? '字太小' : '對比不夠'} ${f.label} ${f.detail}`);
      for (const f of await page.evaluate(layoutFaults)) r.bad.push(`${at}：${f}`);
      await each(l, at);
      r.n++;
      if (shot) await snap(page, { path: join(out, `work-${shot}-${l}.png`) });
    }
    await page.click('[data-go="1"]');
  }

  async function fixture(b, name, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const { snapshot, now } = await loadFx(name);
    const want = expected(snapshot, now);
    const p = await openWork(b, width, name);
    const { page } = p;
    await ready(page);
    const where = `${name} 寬 ${width}`;
    const ids = want.open.map((j) => j.id).sort((x, y) => x - y).join();
    const leadIds = want.leads.map((j) => j.id).sort((x, y) => x - y).join();
    await measureAll(page, where, r, {
      shot: name === 'many' ? null : `${name}-${width}`,
      each: async (l, at) => {
        const got = await page.$$eval('#main [data-id]:not(.lead)', (els) => els.map((e) => [Number(e.dataset.id), e.querySelector('.id')?.textContent]));
        if (got.map((g) => g[0]).sort((x, y) => x - y).join() !== ids) r.bad.push(`${at}：該有 ${want.open.length} 張卡、每件剛好一張，現在 ${got.length} 張`);
        if (got.some(([id, text]) => text !== `#${id}`)) r.bad.push(`${at}：有卡沒寫編號`);
        // 指揮線：每條在那排剛好一格、寫編號；一條都沒有時整排不出現。
        const leads = await page.$$eval('#main .leadbar .lead[data-id]', (els) => els.map((e) => [Number(e.dataset.id), e.querySelector('.id')?.textContent]));
        if (leads.map((g) => g[0]).sort((x, y) => x - y).join() !== leadIds) r.bad.push(`${at}：指揮線那排該有 ${leadIds || '0 條'}，現在 ${leads.map((g) => g[0])}`);
        if (leads.some(([id, text]) => text !== `#${id}`)) r.bad.push(`${at}：有指揮線沒寫編號`);
        if (!want.leads.length && (await page.locator('.leadbar').count())) r.bad.push(`${at}：沒有指揮線時整排不該出現`);
        // 〔做到好〕的標示：每張卡寫的字與圖示，跟假資料原文對。
        const marks = await page.$$eval('#main [data-id]', (els) => els.filter((e) => e.textContent.includes('做到好') || e.querySelector('.through, [href$="#i-w-through"]'))
          .map((e) => `${e.dataset.id} ${e.querySelector('.through')?.textContent} ${e.querySelector('.through use')?.getAttribute('href').split('#')[1]}`));
        const due = want.open.filter((j) => j.through).map((j) => `${j.id} ${j.through.stopped ? '做到好，停下來了 i-w-pause' : '做到好 i-w-through'}`);
        if (marks.sort().join() !== due.sort().join()) r.bad.push(`${at}：〔做到好〕的標示該是「${due}」，現在「${marks}」`);
        if (l === '1' && width === 1920) {
          const trays = await page.$$eval('.tray', (els) => els.map((e) => { const b = e.getBoundingClientRect(); return { bottom: b.bottom, height: b.height }; }));
          const ends = trays.map((t) => t.bottom);
          if (trays.length !== 4 || Math.max(...ends) - Math.min(...ends) >= 1) r.bad.push(`${at}：四欄底框該一樣長，現在底邊在 ${ends.map(Math.round)}`);
          // 沒有一欄超過一個畫面時，最低高度會讓四欄本來就一樣長，等於沒量到。
          if (name === 'many' && Math.max(...trays.map((t) => t.height)) <= page.viewportSize().height) r.bad.push(`${at}：沒有一欄超過一個畫面，量不到底框`);
        }
      },
    });
    const counts = await page.evaluate(() => ['.needbtn .n', '#only-seen .n', '.seg[data-k="project:null"] .n', '#corner .n'].map((sel) => Number(document.querySelector(sel).textContent)));
    const due = [want.fresh.length + want.freshLeads.length, want.seen.length + want.seenLeads.length, want.open.length, want.ended.length];
    if (counts.join() !== due.join()) r.bad.push(`${where}：需要處理（新的，含指揮線）、看過還沒回（含指揮線）、未結束、已結束該是 ${due}，現在 ${counts}`);
    if (name === 'many' && width === 1200) {
      const ms = await page.evaluate(() => Math.min(...Array.from({ length: 5 }, () => { const t = performance.now(); document.querySelector('[data-go="1"]').click(); void document.body.offsetHeight; return performance.now() - t; })));
      r.drawn = Math.round(ms); // 只印出來，不算對錯：電腦忙時會慢好幾倍，不代表改壞了。一般電腦約 45 毫秒
    }
    await finish(p, r);
    return r;
  }

  // 真的資料標題比測試介面長很多：塞最壞的情況量版面。
  async function long(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const zh = '這是一個非常長的標題用來確認卡片與名稱都不會被切掉'.repeat(3).slice(0, 60);
    const box = {
      edit(s) {
        // 有說明卡名稱的寫名稱、不寫標題，長標題就量不到：這裡都當成還沒有說明卡。
        for (const j of s.jobs) if (j.card) j.card.name = null;
        const [first] = s.jobs;
        // 〔做到好〕的標示也一起擠：開著、停下來、沒按過輪著來。
        // 截止日框與「後面 N 件」也一起擠：過了、快到期、還早輪著來。
        s.jobs.forEach((j, i) => { j.card = { ...j.card, name: null, due: ['2026-12-07', '2026-12-11', '2026-12-17'][i % 3], behind: i % 2 ? 12 : 0 }; });
        s.jobs.forEach((j, i) => { j.through = [null, { at: s.at, stopped: null }, { at: s.at, stopped: { why: 'other', raw: null } }][i % 3]; });
        s.jobs.forEach((j, i) => { j.title = i % 2 ? zh : `feat(${'verylongunbrokenword'.repeat(4)}): ${j.title}`; });
        for (let i = 0; i < 12; i++) s.jobs.push({ ...first, id: 9001 + i, kind: 'umbrella', state: 'working', you: null, title: i ? zh : 'x'.repeat(90) });
        s.jobs.forEach((j, i) => { if (j.id < 9000 && i % 3 === 0) j.parent = { id: 9001 + (i % 12), title: '' }; });
        s.health = [1, 2, 3].map((n) => ({ raw: `${n}${'備份沒做成要你看'.repeat(8)}`, since: s.at }));
        if (box.fresh) s.web_version = 'next';
      },
    };
    const p = await openWork(b, width, 'normal', { before: serve(box) });
    const { page } = p;
    await ready(page);
    box.fresh = true; // 第二包換了版本碼：頁尾三段一起出現，是最長的樣子
    await changed(page, box);
    if (!(await page.locator('[data-k="entry:notice"] .n').count()) || (await page.locator('#alerts .alert[data-sys="health"]').count()) !== 3 || !(await page.locator('#fresh').count())) r.bad.push(`長字 寬 ${width}：最上面該有三則提醒，〔系統通知〕該有件數，頁尾該有換新版`);
    await measureAll(page, `長字 寬 ${width}`, r, { shot: `long-${width}` });
    await page.click('#corner');
    for (const f of await page.evaluate(layoutFaults)) r.bad.push(`長字 寬 ${width} 開著已結束：${f}`);
    await page.keyboard.press('Escape');
    await page.locator('#main [data-id]').first().click();
    await page.waitForTimeout(400);
    for (const f of await page.evaluate(layoutFaults)) r.bad.push(`長字 寬 ${width} 開著說明：${f}`);
    if ((await page.locator('#main .leadbar .lead').count()) < 12) r.bad.push(`長字 寬 ${width}：指揮線那排該至少有塞進去的 12 格`);
    await finish(p, r);
    return r;
  }

  // 截止日與後面幾件在等它：假資料原本只有 412 有（剩 8 天、1 件），另外塞剩 2 天、過了 1 天，收著的區塊塞快到期與不快到期的各一。
  // 假資料的 now 是台北 12/9。期望值照塞進去的寫，不經過 work-data.js。
  async function dues(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`截止日 寬 ${width}：${what}`); };
    const set = { 412: ['2026-12-17', 1], 414: ['2026-12-11', 2], 416: ['2026-12-08', 0], 420: ['2026-12-11', 2], 443: ['2026-12-17', 0], 418: ['2026-12-17', 0], 461: [null, 3] };
    // 418、461 拿掉類型與進度：卡片最下面那行只剩截止日、只剩「後面 N 件」時，整行照樣要畫。
    const bare = { 418: 'make', 461: 'result' };
    const box = {
      edit(s) {
        for (const j of s.jobs) {
          if (bare[j.id]) { j.progress = null; j.through = null; j.card = { column: bare[j.id] }; }
          // 416 的說明裡放一段「做到好，停下來了」的長原因（class 叫 due），截止日的樣式不能蓋到它。
          if (j.id === 416) j.through = { at: s.at, stopped: { why: 'look_first', raw: '很長的停下原因'.repeat(20) } };
          if (set[j.id]) j.card = { ...j.card, due: set[j.id][0], behind: set[j.id][1] };
        }
      },
    };
    const p = await openWork(b, width, 'normal', { before: serve(box) });
    const { page } = p;
    await ready(page);
    await changed(page, box);
    const text = { 412: '剩 8 天（12/17）', 414: '剩 2 天（12/11）', 416: '過了 1 天（12/8）', 418: '剩 8 天（12/17）', 420: '剩 2 天（12/11）', 443: '剩 8 天（12/17）', 461: '' };
    const soon = [414, 416, 420];
    await measureAll(page, `截止日 寬 ${width}`, r, {
      shot: `due-${width}`,
      narrow: width < 640,
      each: async (l, at) => {
        const got = await page.$$eval('#main [data-id]:not(.lead)', (els) => els.flatMap((e) => {
          const due = e.querySelector('.dline');
          const behind = e.querySelector('.behind');
          return due || behind ? [[Number(e.dataset.id), due?.textContent ?? '', due?.classList.contains('soon') ?? false, behind?.textContent ?? '', e.classList.contains('mini')]] : [];
        }));
        // 四欄與橫帶收著的是小卡，只寫截止日；分組清單收著的是一列，「後面 N 件」照寫。
        const want = Object.keys(set).map(Number).map((id) => {
          const mini = l !== '2' && (id === 420 || id === 443);
          return [id, text[id], soon.includes(id), !mini && set[id][1] ? `後面 ${set[id][1]} 件在等它` : '', mini];
        });
        const sorted = (rows) => JSON.stringify(rows.sort((x, y) => x[0] - y[0]));
        if (sorted(got) !== sorted(want)) r.bad.push(`${at}：卡上的截止日與後面幾件該是 ${sorted(want)}，現在 ${sorted(got)}`);
        const reds = await page.$$eval('#main .dline', (els) => els.map((e) => getComputedStyle(e).backgroundColor === 'rgb(122, 43, 40)' ? 1 : 0).reduce((a, b) => a + b, 0));
        if (reds !== soon.length) r.bad.push(`${at}：紅底的截止日框該有 ${soon.length} 個（剩 3 天以內、過了），現在 ${reds}`);
        // 收著的標題：只有裡面有快到期的那一個寫幾件（420 在等待中；443 剩 8 天，暫停那組不寫）。
        const heads = await page.$$eval('#main .fold', (els) => els.map((e) => [e.querySelector('.soon-n')?.textContent ?? '', !!e.querySelector('[data-id="420"]')]));
        const marked = heads.filter(([t]) => t);
        if (marked.length !== 1 || marked[0][0] !== '・1 件快到期' || !marked[0][1]) r.bad.push(`${at}：只有裝著 420 的那個收著標題該寫「・1 件快到期」，現在 ${JSON.stringify(heads)}`);
      },
    });
    await page.click('#main [data-id="414"]');
    // 秒數只防卡死：等點開的內容畫出截止日那列；沒等到由下一句報。
    await page.waitForFunction(() => document.querySelector('.drawer')?.innerText.includes('截止日'), null, { timeout: 10_000 }).catch(() => {});
    const row = (await page.locator('.drawer').innerText()).replace(/\s+/g, ' ');
    ok(row.includes('截止日 剩 2 天（12/11）・後面 2 件在等它'), `點開 414 該有截止日那列，現在「${row.slice(0, 120)}」`);
    await page.keyboard.press('Escape');
    await page.click('#main [data-id="416"]');
    // 秒數只防卡死：等說明畫出停下原因那段；沒等到由下一句報。
    await page.waitForFunction(() => document.querySelector('.drawer')?.innerText.includes('停下來了'), null, { timeout: 10_000 }).catch(() => {});
    const held = await page.$$eval('.drawer .due', (els) => els.map((e) => e.scrollWidth - e.clientWidth));
    ok(held.length > 0 && held.every((over) => over <= 1), `說明裡的停下原因該換行、不超出框，現在各超出 ${JSON.stringify(held)}`);
    await finish(p, r);
    return r;
  }

  async function walk(b) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`操作：${what}`); };
    const card = { type: 'document', column: 'goal', name: '補好的短名', change: '改完會更快', origin: '起因那句', progress: '進度那句', stuck: '卡住那句', todo: '要做那句\n'.repeat(60), after: '之後那句', note: '備註那句', incomplete: true };
    const { snapshot, now } = await loadFx('normal');
    const want = expected(snapshot, now);
    const merge = want.need.find((j) => j.you?.kind === 'merge');
    const lead = snapshot.jobs.find((j) => j.kind === 'umbrella' && snapshot.jobs.some((k) => k.parent?.id === j.id));
    const box = { edit: (s) => { for (const j of s.jobs) j.card = null; } };
    const p = await openWork(b, 1200, 'normal', { before: serve(box) });
    const { page } = p;
    await ready(page);
    const cardOf = (id) => page.locator(`#main [data-id="${id}"]`);
    const count = (sel) => page.locator(sel).count();
    const text = async (sel) => ((await count(sel)) ? page.locator(sel).first().innerText() : null);
    const unfold = async () => { while (await count('.fold-h[aria-expanded="false"]')) await page.locator('.fold-h[aria-expanded="false"]').first().click(); };

    ok((await count('.fold-h')) > 0 && (await count('.fold-h[aria-expanded="true"]')) === 0, '等待中、暫停平常該收著');
    await unfold();

    // 點開、連結、上下一件、展開、Esc。沒有補資料的列不出現。
    await cardOf(merge.id).click();
    ok((await text('.dh .id')) === `#${merge.id}`, '點開的說明該是那一件、寫編號');
    ok((await page.$$eval('.drawer [data-row]', (e) => e.map((x) => x.dataset.row).join())) === 'todo', '沒有資料的列不該出現');
    const order = await page.$$eval('#main [data-id]', (e) => e.map((x) => x.dataset.id));
    await page.click('[data-k="bar:next"]');
    ok((await page.getAttribute('.drawer', 'data-job')) === order[order.indexOf(String(merge.id)) + 1], '〔下一件〕該照畫面順序');
    await page.click('[data-k="bar:prev"]');
    ok((await page.getAttribute('.drawer', 'data-job')) === String(merge.id), '〔上一件〕該回到剛才那件');

    // 補了資料：照補的顯示，所在的欄以補的為準。重抓之後：說明（展開、捲到哪）、收合、搜尋的字都還在。
    box.edit = (s) => { for (const j of s.jobs) j.card = j.id === merge.id ? card : null; };
    await page.click('[data-k="bar:big"]');
    await changed(page, box);
    ok((await page.$$eval('.drawer [data-row]', (e) => e.map((x) => x.dataset.row).join())) === 'origin,progress,stuck,todo,after,note', '補了資料該每列都出現');
    ok((await text('.dh h3')) === card.name && (await text('.drawer .m')).includes('資料不完整') && (await text('.drawer .tag')) === '文件', '名稱、類型、資料不完整該照補的寫');
    ok(await page.locator(`[data-col="goal"] [data-id="${merge.id}"]`).count(), '所在的欄該以補的為準');
    ok((await count('.drawer.wide')) === 1, '重抓後說明該還是放大的');
    await page.evaluate(() => { document.querySelector('.cards').scrollTop = 200; });
    box.edit = (s) => { for (const j of s.jobs) { j.card = j.id === merge.id ? card : null; if (j.id === merge.id) j.title = '換過'; if (j.id !== merge.id) j.title += '改'; } };
    await changed(page, box);
    ok((await page.evaluate(() => document.querySelector('.cards').scrollTop)) === 200, '重抓後說明該停在原本捲到的地方');
    ok((await count('.fold-h[aria-expanded="false"]')) === 0, '重抓後展開的等待中該還開著');
    await snap(page, { path: join(out, 'work-detail-wide.png') });
    await page.click('[data-k="bar:big"]');
    await page.waitForTimeout(300);
    await snap(page, { path: join(out, 'work-detail.png') });
    await page.keyboard.press('Escape');
    ok((await count('.drawer')) === 0 && (await page.evaluate(() => document.activeElement.dataset.id)) === String(merge.id), 'Esc 該關掉說明、焦點回到那張卡');

    // 篩選。
    const shown = async () => { await unfold(); return count('#main [data-id]:not(.lead)'); };
    const kidsOf = (id) => want.open.filter((j) => j.parent?.id === id);
    await page.click('#only-need');
    ok((await shown()) === want.fresh.length, '只看需要你處理（新的）的件數');
    await page.click('#only-seen');
    ok((await shown()) === want.seen.length && (await count('#only-need[aria-pressed="true"]')) === 0, '按看過還沒回：只列看過的、需要你處理不再按著');
    await page.click('#only-seen');
    ok((await shown()) === want.open.length, '再按一次看過還沒回該回到全部');
    await page.click('#only-need');
    await page.click('#only-need');
    ok((await shown()) === want.open.length, '再按一次該回到全部');
    await page.click('[data-k="project:findmybook"]');
    ok((await shown()) === want.open.filter((j) => j.project === 'findmybook').length, '點專案後的件數');
    await page.click('[data-k="project:null"]');
    // 只看指揮線底下：點那一格打開說明，從說明裡的按鈕進去；按了說明關掉。
    const onlyUnder = async (id) => { await page.click(`.lead[data-id="${id}"]`); await page.click('[data-k="under"]'); };
    await page.click(`.lead[data-id="${lead.id}"]`);
    ok((await text('[data-k="under"]')) === `在看板只看底下沒結束的 ${kidsOf(lead.id).length} 件`, `指揮線的說明該有只看底下的按鈕、寫 ${kidsOf(lead.id).length} 件`);
    await page.click('[data-k="under"]');
    ok((await shown()) === kidsOf(lead.id).length && (await count('.lead.on')) === 1 && (await count('.drawer')) === 0, '只看指揮線底下的件數，那一格標著、說明關掉');
    ok((await text('.seg.on')).startsWith(lead.project), '只看指揮線底下時，上面那排亮著它的專案');
    await page.click(`.lead[data-id="${lead.id}"]`);
    ok((await text('[data-k="under"]')) === '不只看底下的', '已經在篩時按鈕該寫不只看底下的');
    await page.click('[data-k="under"]');
    ok((await shown()) === want.open.filter((j) => j.project === lead.project).length && (await count('.lead.on')) === 0, '再按一次該回到它那個專案');
    await onlyUnder(lead.id);
    await page.click('#only-need');
    ok((await shown()) === want.fresh.length && (await count('.lead.on')) === 0, '按需要你處理時該蓋過只看指揮線底下');
    // 只看需要你處理時，停下等你的指揮線還在那排；底下沒有沒結束的、又沒在篩，不出只看底下的按鈕。
    const asks = want.freshLeads.find((j) => !kidsOf(j.id).length);
    ok(!!asks && (await count(`.leadbar .lead[data-id="${asks.id}"].is-new`)) === 1, '只看需要你處理時，停下等你的指揮線該還在那排');
    if (asks) {
      await page.click(`.lead[data-id="${asks.id}"]`);
      ok((await count('[data-k="under"]')) === 0, '底下沒有沒結束的、又沒在篩，不該有只看底下的按鈕');
      await page.keyboard.press('Escape');
    }
    // 正在只看需要你處理時按只看底下也有效：把有底下的那條改成停下等你。
    box.edit = (s) => { for (const j of s.jobs) if (j.id === lead.id) Object.assign(j, { state: 'needs_you', you: { kind: 'child_cancelled', since: s.at, asks: null, other: null, detail: null, more: [], blocks_ai: false } }); };
    await changed(page, box);
    await onlyUnder(lead.id);
    ok((await shown()) === kidsOf(lead.id).length && (await count('#only-need[aria-pressed="true"]')) === 0 && (await count('.lead.on')) === 1, '只看需要你處理時按只看底下也該有效');
    box.edit = null;
    await changed(page, box);
    await page.click('[data-k="project:null"]');
    await onlyUnder(lead.id);
    await page.click('[data-k="project:findmybook"]');
    ok((await count('.lead.on')) === 0 && (await shown()) === want.open.filter((j) => j.project === 'findmybook').length, '點任何專案該清掉只看指揮線底下');
    await page.click('[data-k="project:null"]');

    // 選著的專案、指揮線不見了：退回看得到卡的樣子，不停在空的一頁。
    const gone = async (what, go, edit, check = async () => true) => {
      await go();
      ok((await shown()) > 0, `${what}：一開始該有卡`);
      box.edit = edit;
      await changed(page, box);
      ok((await shown()) > 0 && (await count('.lead.on')) === 0 && (await check()), `${what}不見了，該退回看得到卡的樣子`);
      box.edit = null;
      await changed(page, box);
      await page.click('[data-k="project:null"]');
    };
    await gone('選著的專案', () => page.click('[data-k="project:findmybook"]'), (s) => { s.jobs = s.jobs.filter((j) => j.project !== 'findmybook'); });
    await gone('選著的指揮線結束了', () => onlyUnder(lead.id), (s) => { for (const j of s.jobs) if (j.id === lead.id) Object.assign(j, { state: 'finished', you: null }); },
      async () => (await text('.seg.on'))?.startsWith(lead.project) && (await count(`.lead[data-id="${lead.id}"]`)) === 0);
    // 底下最後一件做完：看板空了，打開它還按得回來。
    await onlyUnder(lead.id);
    box.edit = (s) => { for (const j of s.jobs) if (j.parent?.id === lead.id) Object.assign(j, { state: 'finished', you: null }); };
    await changed(page, box);
    ok((await shown()) === 0 && (await count('.lead.on')) === 1, '底下全部做完時看板該是空的、那一格還標著');
    await page.click(`.lead[data-id="${lead.id}"]`);
    ok((await text('[data-k="under"]')) === '不只看底下的', '底下全部做完時，說明裡還按得回來');
    await page.click('[data-k="under"]');
    ok((await shown()) === want.open.filter((j) => j.project === lead.project && j.parent?.id !== lead.id).length, '按了該回到它那個專案');
    box.edit = null;
    await changed(page, box);
    await page.click('[data-k="project:null"]');

    // 搜尋：打字跳出清單（含已結束的），點一列打開；找不到有一句；面板不變暗；重抓後字與清單還在。
    const rowsOf = () => page.$$eval('#find [role="option"]', (els) => els.map((e) => Number(e.id.slice('find-'.length))));
    const drawerJob = async () => Number(await page.getAttribute('.drawer', 'data-job'));
    const tabsOf = (pg) => pg.$$eval('.drawer :is([role="tab"], [data-row])', (els) => els.map((e) => e.id || e.dataset.row).join());
    const over = want.ended[0];
    await page.keyboard.press('/');
    await page.keyboard.type(`#${over.id}`);
    ok((await page.isVisible('#find')) && JSON.stringify(await rowsOf()) === `[${over.id}]` && (await text('#find .fst')).startsWith('已結束'), '打已結束那件的編號，清單該只列那件、寫已結束');
    ok((await page.getAttribute('#search', 'aria-expanded')) === 'true' && (await page.getAttribute('#search', 'aria-activedescendant')) === `find-${over.id}`, '清單開著時搜尋框該標開著、選著第一列');
    ok(!(await page.$$eval('[data-id]', (els) => els.some((e) => Number(getComputedStyle(e).opacity) < 1))), '有字時面板上的卡不該變淡');
    await page.click(`#find-${over.id}`);
    await page.waitForSelector(`.drawer[data-job="${over.id}"]`);
    ok((await drawerJob()) === over.id && (await page.isHidden('#find')) && (await page.inputValue('#search')) === `#${over.id}`, '點已結束那列：打開那件、清單收起、字留著');
    const direct = await openWork(b, 1200, `normal&job=${over.id}`);
    await ready(direct.page);
    // 分頁是打開後另外抓的：兩邊都等「讀取中」那行不見了再比。
    const loaded = () => { const d = document.querySelector('.drawer'); return !!d && !d.textContent.includes('讀取中'); };
    await Promise.all([page.waitForFunction(loaded), direct.page.waitForFunction(loaded)]);
    ok((await tabsOf(page)) === (await tabsOf(direct.page)), '從清單打開已結束的，分頁與內容列該跟網址帶 ?job= 打開的一樣');
    await direct.page.close();
    await page.keyboard.press('Escape');
    ok((await count('.drawer')) === 0 && (await page.evaluate(() => document.activeElement.id)) === 'search' && (await page.isVisible('#find')), '關掉從清單打開的，焦點回搜尋框、清單再出來');

    // 多列：上下鍵換列、Enter 打開；〔下一件〕照清單順序走，之後從卡片打開的照面板順序。
    const word = '書目';
    await page.fill('#search', word);
    const rows = await rowsOf();
    const endedIds = new Set(want.ended.map((j) => j.id));
    ok(rows.length >= 3 && rows.some((id) => endedIds.has(id)) && endedIds.has(rows.at(-1)), `打「${word}」該列三件以上、已結束的排在最後`);
    await page.keyboard.press('ArrowDown');
    ok((await page.getAttribute('#search', 'aria-activedescendant')) === `find-${rows[1]}` && (await count('#find .fr.on')) === 1, '下鍵該選第二列');
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('ArrowUp');
    ok((await page.getAttribute('#search', 'aria-activedescendant')) === `find-${rows[0]}`, '上鍵到第一列就停');
    await page.keyboard.press('Enter');
    ok((await drawerJob()) === rows[0], 'Enter 該打開選著那列');
    await page.click('[data-k="bar:next"]');
    ok((await drawerJob()) === rows[1], '從清單打開的，〔下一件〕該走清單第二列');
    await page.click('[data-k="bar:next"]');
    ok((await drawerJob()) === rows[2], '再按〔下一件〕該走清單第三列');
    await page.keyboard.press('Escape');
    await page.click(`#find-${rows.at(-1)}`);
    ok((await page.isDisabled('[data-k="bar:next"]')) && (await drawerJob()) === rows.at(-1), '清單最後一列（已結束）的〔下一件〕該按不動');
    await page.click('[data-k="bar:prev"]');
    await page.click('[data-k="bar:prev"]');
    ok((await drawerJob()) === rows.at(-3), '從清單打開已結束的，連按兩次〔上一件〕該照清單倒著走');
    await page.keyboard.press('Escape');
    await page.mouse.click(5, 300);
    ok(await page.isHidden('#find'), '點清單外面該收起來');
    await page.focus('#search');
    ok(await page.isVisible('#find'), '回到搜尋框、有字時清單該再出來');
    await page.keyboard.press('Tab');
    ok((await page.isHidden('#find')) && (await page.getAttribute('#search', 'aria-expanded')) === 'false', '按 Tab 離開搜尋框，清單該收起來');
    await unfold();
    await cardOf(merge.id).click();
    const board = await page.$$eval('#main [data-id]', (e) => e.map((x) => Number(x.dataset.id)));
    await page.click('[data-k="bar:next"]');
    ok((await drawerJob()) === board[board.indexOf(merge.id) + 1], '從卡片打開的，〔下一件〕照舊照面板順序');
    await page.keyboard.press('Escape');

    // 找不到、重抓後還在、Esc 清掉。
    await page.click('#search');
    await page.fill('#search', '對不到任何工作的字');
    ok((await text('#find')).startsWith('找不到「對不到任何工作的字」') && (await rowsOf()).length === 0, '對不到時清單該寫找不到那句');
    // 每件的內部編號前面都有 #：打 # 全部對到，只列 20 列、寫還有幾件。
    await page.fill('#search', '#');
    const all = snapshot.jobs.length;
    ok((await rowsOf()).length === 20 && (await text('#find .fm')) === `還有 ${all - 20} 件沒列出來，多打幾個字縮小範圍` && (await text('#find .fh b')) === `找到 ${all} 件，含已結束的`, `對到 ${all} 件時該只列 20 列、寫還有 ${all - 20} 件`);
    for (let i = 0; i < 19; i++) await page.keyboard.press('ArrowDown');
    ok(await page.locator('#find .fr.on').evaluate((e) => { const f = e.closest('#find').getBoundingClientRect(); const r = e.getBoundingClientRect(); return r.top >= f.top && r.bottom <= f.bottom + 1; }), '下鍵選到最後一列，清單該捲到看得到它');
    await page.fill('#search', word);
    box.edit = null;
    await changed(page, box);
    ok((await page.inputValue('#search')) === word && (await page.evaluate(() => document.activeElement.id)) === 'search' && JSON.stringify(await rowsOf()) === JSON.stringify(rows), '重抓後搜尋的字、游標與清單該還在');
    await page.keyboard.press('Escape');
    ok((await page.inputValue('#search')) === '' && (await page.isHidden('#find')), 'Esc 該清掉搜尋、收起清單');

    // 搜尋後去別頁再按上一頁：搜尋框的字跟清單要一致。頁尾已經不連回原本的首頁，直接開原本的首頁當那個別頁。
    await page.fill('#search', `#${merge.id}`);
    ok((await count('#old-home')) === 0 && !(await text('#foot'))?.includes('原本的首頁'), '頁尾不該再有原本的首頁的連結');
    await page.goto(new URL('./index.html?f=normal', page.url()).href);
    await page.waitForSelector('#board');
    await page.goBack();
    await ready(page);
    await page.waitForTimeout(300);
    if ((await page.inputValue('#search')) !== '') await page.focus('#search');
    ok(((await page.inputValue('#search')) === '') === (await page.isHidden('#find')), '按上一頁回來，搜尋框有字就該有清單，沒字就沒有');
    if (await count('.drawer')) await page.keyboard.press('Escape');
    await page.keyboard.press('Escape');
    await unfold();

    // 連點兩下卡片照樣打開；鍵盤連按〔下一件〕一直往下走。
    // 點最左邊那欄的：第二下要落在遮罩上，不是說明上，才試得到。
    const row = await page.$$eval('#main [data-id]', (e) => e.map((x) => x.dataset.id));
    await cardOf(row[0]).dblclick();
    ok((await count('.drawer')) === 1, '連點兩下卡片，說明該開著');
    await page.waitForTimeout(400);
    // 說明開著時連點兩下外面：關掉就好，第二下不能又打開底下那張卡。
    const under = await cardOf(row[0]).boundingBox();
    await page.mouse.dblclick(under.x + 20, under.y + 12);
    ok((await count('.drawer')) === 0, '連點兩下說明外面，說明該關著');
    if (await count('.drawer')) await page.keyboard.press('Escape');
    // 窄的時候說明幾乎蓋滿：第二下會落在說明的按鈕或連結上，不能變成別件、也不能按到要送出的那顆。
    await page.setViewportSize({ width: 845, height: 900 });
    let sent = 0;
    page.on('request', (q) => { if (q.url().includes('/api/press') && q.postDataJSON()?.action !== 'job_seen') sent++; });
    for (const [k, what] of [['bar:next', '〔下一件〕'], ['go', '主要的那顆']]) {
      // 先開一次問那顆在哪，再把一張卡捲到同一個位置。
      await cardOf(merge.id).click();
      await page.waitForTimeout(400);
      const over = await page.locator(k === 'go' ? '.dfoot .go.pri' : `[data-k="${k}"]`).boundingBox();
      await page.keyboard.press('Escape');
      // 卡片點得到的最下面是頁尾上緣：按鈕比頁尾高一點，就點露出來的那幾像素。
      const [x, y] = [over.x + over.width / 2, Math.min(over.y + over.height / 2, (await page.locator('#foot').boundingBox()).y - 2)];
      const id = await page.evaluate(([px, py]) => {
        for (let top = 0; top < document.documentElement.scrollHeight; top += 20) {
          scrollTo(0, top);
          const hit = document.elementFromPoint(px, py)?.closest('#main [data-id]');
          if (hit) return hit.dataset.id;
        }
        return null;
      }, [x, y]);
      ok(id !== null && y > over.y, `寬 845：${what}的位置該捲得到一張卡`);
      await page.mouse.move(x, y);
      for (const clickCount of [1, 2]) {
        await page.mouse.down({ clickCount });
        await page.mouse.up({ clickCount });
        await page.waitForTimeout(250); // 人連點兩下的間隔：說明這時已經滑出來
      }
      ok(sent === 0 && !(await count('.dfoot .confirm')) && (await page.locator(`.drawer[data-job="${id}"]`).count()) === 1, `寬 845 連點兩下，第二下落在${what}上，該還是打開那一件`);
      await page.keyboard.press('Escape');
    }
    // 〔展開〕〔還原〕會讓整排按鈕移位：第二下不能按到移過來的那顆。
    for (const [width, big] of [[1040, false], [1920, true]]) {
      await page.setViewportSize({ width, height: 900 });
      await cardOf(row[1]).click();
      if (big) await page.click('[data-k="bar:big"]');
      await page.waitForTimeout(400);
      const b = await page.locator('[data-k="bar:big"]').boundingBox();
      await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
      for (const clickCount of [1, 2]) {
        await page.mouse.down({ clickCount });
        await page.mouse.up({ clickCount });
        await page.waitForTimeout(250);
      }
      ok((await page.locator(`.drawer[data-job="${row[1]}"]`).count()) === 1 && (await count('.drawer.wide')) === (big ? 0 : 1), `寬 ${width} 連點兩下〔${big ? '還原' : '展開'}〕，說明該還開著同一件`);
      if (await count('.drawer.wide')) await page.click('[data-k="bar:big"]');
      if (await count('.drawer')) await page.keyboard.press('Escape');
    }
    await page.setViewportSize({ width: 1200, height: 900 });
    await cardOf(row[0]).click();
    await page.focus('[data-k="bar:next"]');
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    ok((await count('.drawer')) === 1 && (await page.getAttribute('.drawer', 'data-job')) === row[2], '鍵盤按兩次〔下一件〕該往下走兩件');
    await page.keyboard.press('Escape');

    // 開著已結束時點別的地方：清單收起來，點到的照樣做；按一次 Esc 就關掉說明。
    await page.click('#corner');
    await cardOf(merge.id).click();
    ok(!(await page.locator('#ended').isVisible()) && (await count('.drawer')) === 1, '開著已結束時點卡，該收起清單、打開說明');
    await page.keyboard.press('Escape');
    ok((await count('.drawer')) === 0, '那時按一次 Esc 該關掉說明');
    await page.click('#corner');
    await page.click('[data-k="project:null"]');
    ok(!(await page.locator('#ended').isVisible()), '開著已結束時點專案，清單該收起來');
    await page.click('#corner');
    await page.click('h1');
    ok(!(await page.locator('#ended').isVisible()), '開著已結束時點空白的地方，清單該收起來');

    // 按住卡片時剛好更新：放開後說明照樣打開。
    await page.evaluate(() => scrollTo(0, 0));
    await cardOf(merge.id).evaluate((e) => e.scrollIntoView({ block: 'center' }));
    const at = await cardOf(merge.id).boundingBox();
    await page.mouse.move(at.x + 40, at.y + 12);
    await page.mouse.down();
    // 有說明卡名稱的卡寫名稱、不寫標題，兩個都要變。
    box.edit = (s) => { for (const j of s.jobs) { j.title += '＋更新'; if (j.card?.name) j.card.name += '＋更新'; } };
    await changed(page, box);
    ok(!(await cardOf(merge.id).innerText()).includes('＋更新'), '按住時不該重畫');
    await page.mouse.up();
    ok((await page.locator(`.drawer[data-job="${merge.id}"]`).count()) === 1, '按住時剛好更新，放開後說明該照樣打開');
    await page.waitForTimeout(100);
    ok((await cardOf(merge.id).innerText()).includes('＋更新'), '放開後該補畫新的內容');
    // 打開的那件做完了：說明留著、寫已結束；整包沒有那件了就關掉。
    box.edit = (s) => { for (const j of s.jobs) if (j.id === merge.id) Object.assign(j, { state: 'finished', you: null }); };
    await changed(page, box);
    ok((await text('.now-h'))?.includes('已結束'), '打開的那件結束了，說明該留著、寫已結束');
    box.edit = (s) => { s.jobs = s.jobs.filter((j) => j.id !== merge.id); };
    await changed(page, box);
    ok((await count('.drawer')) === 0, '整包沒有那件了，說明該關掉');

    // 已結束：新的在上、展開看得到結論、重抓後還開著。
    box.edit = null;
    await changed(page, box);
    await page.click('#corner');
    const when = (j) => (j.place === 'this_week' ? j.changed_at : j.place_since);
    const ended = [...want.ended].sort((x, y) => when(y) - when(x) || y.id - x.id);
    ok((await page.$$eval('[data-ended]', (e) => e.map((x) => x.dataset.ended).join())) === ended.map((j) => j.id).join(), '已結束該照結束時間、新的在上');
    const told = ended.find((j) => j.delivered);
    await page.click(`[data-ended="${told.id}"] summary`);
    ok((await text(`[data-ended="${told.id}"] p`)) === told.delivered, '展開已結束該看得到結論');
    box.edit = (s) => { for (const j of s.jobs) j.title += '改'; };
    await changed(page, box);
    ok((await count(`[data-ended="${told.id}"][open]`)) === 1, '重抓後已結束清單與展開的那件該還開著');
    await page.keyboard.press('Escape');
    ok(!(await page.locator('#ended').isVisible()), 'Esc 該關掉已結束');

    // 連不上：手上的還在，頁尾寫明。
    p.consoleErrors.length = 0;
    box.down = true;
    await changed(page, box);
    ok((await text('#alerts [data-sys="stale"]'))?.includes('連不上') && (await shown()) === want.open.length, '連不上時卡片該還在、最上面寫連不上');
    p.consoleErrors.length = 0; // 故意斷線，瀏覽器自己會印一行
    await finish(p, r);

    // 第一次就拿不到資料：寫原因，連上後自己畫出來。
    const cold = { down: true };
    const q = await openWork(b, 845, 'normal', { expectNet: true, before: serve(cold) });
    await ready(q.page);
    ok((await q.page.locator('#main').innerText()).includes('拿不到資料') && (await q.page.locator('.tray').count()) === 0, '第一次就拿不到資料該寫原因、不畫空的四欄');
    await snap(q.page, { path: join(out, 'work-no-data.png') });
    cold.down = false;
    await changed(q.page, cold);
    ok((await q.page.locator('.tray').count()) === 4, '連上後該自己畫出來');
    await finish(q, r);

    // 原本的首頁：有入口；帶編號打開就是那件；亂帶的不出錯。
    const h = await openPage(b, 1200, `${base}index.html?f=normal&job=${merge.id}`);
    await ready(h.page);
    ok((await h.page.locator('#to-work').getAttribute('href')) === './', '原本的首頁該有〔新面板〕');
    ok((await h.page.waitForSelector('#panel:not([hidden])', { timeout: 5000 }).then(() => true, () => false)) && (await h.page.locator('#panel').innerText()).includes(merge.title), '帶編號打開原本的首頁該直接打開那件');
    await finish(h, r);
    for (const job of ['999999', 'abc', '']) {
      const x = await openPage(b, 1200, `${base}index.html?f=normal&job=${job}`);
      await ready(x.page);
      ok(await x.page.locator('#panel').isHidden(), `編號是「${job}」時不該打開面板`);
      await finish(x, r);
      const y = await openWork(b, 1200, `normal&job=${job}`);
      await ready(y.page);
      ok((await y.page.locator('.drawer').count()) === 0 && (await y.page.locator('.tray').count()) === 4, `新面板：編號是「${job}」時不該打開說明`);
      await finish(y, r);
    }
    // 舊書籤 /?job=編號：新面板直接打開那件；關掉之後資料更新不會又跳出來。
    const mark = {};
    const z = await openWork(b, 1200, `normal&job=${merge.id}`, { before: serve(mark) });
    await ready(z.page);
    ok((await z.page.locator(`.drawer[data-job="${merge.id}"]`).count()) === 1, '新面板：帶編號打開網址該直接打開那件');
    await z.page.click('[data-k="bar:close"]');
    await changed(z.page, mark);
    ok((await z.page.locator('.drawer').count()) === 0, '新面板：帶編號打開的那件關掉後不該又打開');
    await finish(z, r);
    return r;
  }

  // 〔新增工作〕：三種寬度量版面，寬 1200 再走一遍填、關掉再開、送出沒成功、送出成功。送出用攔下來的回應，後端收不收由 tests/web_lane.rs 守。
  async function adding(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const at = `新增工作 寬 ${width}`;
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`${at}：${what}`); };
    const why = '專案 vfa 還沒查過跑不跑得起來';
    const new_job = { projects: [{ name: 'findmybook', why: null }, { name: 'vfa', why }], types: ['feature', 'fix', 'topic', 'measure', 'document'] };
    const { snapshot } = await loadFx('normal');
    const lead = snapshot.jobs.find((j) => j.kind === 'umbrella' && j.project === 'findmybook');
    const made = { ...snapshot.jobs.find((j) => j.kind !== 'umbrella' && j.state === 'working'), id: 9500, title: '搜尋結果加上庫存' };
    const box = { edit: (s) => { s.new_job = null; } };
    const p = await openWork(b, width, 'normal', { expectNet: true, before: serve(box) }); // 新的那件是檢查造的，假後端沒有它的內容
    const { page } = p;
    const sent = [];
    let reply = { format: 4, ok: false, error: 'refused', reason: 'told', raw: '指揮線「門市庫存上線」已經結束了，加不進去，換一條或不選' };
    let gate = null;
    await page.route('**/api/press*', async (route) => {
      const body = route.request().postDataJSON();
      if (!['B91', 'B92'].includes(body.button)) return route.continue();
      sent.push(body);
      await gate;
      await route.fulfill({ json: reply });
    });
    await ready(page);
    ok(!(await page.locator('#new-open').isVisible()), '一種都開不了時不該有入口');
    box.edit = (s) => { s.new_job = new_job; };
    await changed(page, box);
    const count = (sel) => page.locator(sel).count();
    await snap(page, { path: join(out, `work-new-入口-${width}.png`) });
    // 連點兩下：第二下不能落在剛滑出來的表上、把它關掉。
    await page.dblclick('#new-open');
    await page.waitForTimeout(400);
    ok((await count('dialog.nw[open]')) === 1, '連點兩下該打開、不會又關掉');
    await page.keyboard.press('Escape');
    await page.click('#new-open');
    ok((await page.evaluate(() => document.activeElement.id)) === 'nw-title', '打開時游標該在第一格');
    await page.waitForTimeout(300);

    const look = (what) => lookNew(page, r, at, what, width);
    // 什麼都沒填就按：不送，每格寫原因。
    await page.click('[data-k="new:start"]');
    ok(sent.length === 0 && (await page.$$eval('.nw-bad', (e) => e.filter((x) => x.textContent).length)) === 3, '沒填就按，不該送出、三格都要寫原因');
    await look('沒填');
    ok(await page.locator('#nw-project option[value="vfa"]').evaluate((e) => e.disabled) && (await page.locator('.nw-whys').innerText()).includes(why), '不能開工作的專案該選不到、寫原因');
    await page.locator('.nw-type', { hasText: '量測' }).click();
    ok(!(await page.locator('#nw-project option[value="vfa"]').evaluate((e) => e.disabled)) && (await count('#nw-project option[value="不分專案"]')) === 1, '量測該每個專案都選得到，也能不分專案');
    await page.locator('.nw-type', { hasText: '功能開發' }).click();
    await page.fill('#nw-title', '搜尋結果加上庫存');
    await page.fill('#nw-purpose', '顧客搜到書，還要再點進去才知道這家店有沒有。');
    await page.selectOption('#nw-parent', String(lead.id));
    ok((await page.inputValue('#nw-project')) === 'findmybook', '選了指揮線，專案該帶成它的');
    await look('填好');
    // 打到一半資料更新、關掉再打開：字與選的都還在。
    const filled = () => page.evaluate(() => ['title', 'purpose', 'project', 'parent'].map((k) => document.getElementById(`nw-${k}`).value).join('|'));
    const was = await filled();
    await page.focus('#nw-title');
    box.edit = (s) => { s.new_job = new_job; for (const j of s.jobs) j.title += '改'; };
    await changed(page, box);
    ok((await filled()) === was && (await page.evaluate(() => document.activeElement.id)) === 'nw-title', '資料更新後字、選的與游標都該還在');
    await page.keyboard.press('Escape');
    ok((await count('dialog.nw')) === 0, 'Esc 該關掉');
    await page.click('#new-open');
    ok((await filled()) === was, '關掉再打開，填的該還在');
    // 點表外面也關；連點兩下，第二下不能打開底下的卡。
    await page.waitForTimeout(400);
    await page.mouse.dblclick(60, 300);
    ok((await count('dialog.nw')) === 0 && (await count('.drawer')) === 0, '點外面該只關掉這張表');
    await page.click('#new-open');

    // 沒成功：原因寫在按鈕上面，字還在。送出中兩顆都不能按。
    let free;
    gate = new Promise((go) => { free = go; });
    await page.click('[data-k="new:hold"]');
    ok(await page.$$eval('[data-k^="new:"]', (e) => e.length === 2 && e.every((x) => x.disabled)), '送出中兩顆都不該能按');
    free();
    await page.waitForFunction(() => document.querySelector('.nw-said')?.textContent.includes('沒成功'), null, { timeout: 5000 }).catch(() => {});
    ok((await page.locator('.nw-said').allInnerTexts()).join() === `沒成功：${reply.raw}` && (await filled()) === was, '沒成功該寫後端的原因、填的還在');
    await look('沒成功');
    // 成功：關掉表、打開新的那件；再開一張是空的，也沒有上一件的結果。
    gate = null;
    reply = { format: 4, ok: true, job: made };
    box.edit = (s) => { s.new_job = new_job; s.jobs.push(made); };
    await page.click('[data-k="new:start"]');
    await page.waitForSelector('.drawer[data-job="9500"]', { timeout: 5000 }).catch(() => {});
    ok((await count('dialog.nw')) === 0 && (await count('.drawer[data-job="9500"]')) === 1, '成功該關掉表、打開新的那件');
    const want = { title: '搜尋結果加上庫存', purpose: '顧客搜到書，還要再點進去才知道這家店有沒有。', project: 'findmybook', stream: null, type: 'feature', parent: lead.id, note: null };
    ok(JSON.stringify(sent.map((x) => [x.action, x.job, x.input])) === JSON.stringify([['job_new', null, { ...want, start: false }], ['job_new', null, { ...want, start: true }]]), `送出的內容不對：${JSON.stringify(sent)}`);
    await page.keyboard.press('Escape');
    await page.click('#new-open');
    ok((await page.inputValue('#nw-title')) === '' && (await count('.nw-said')) === 0, '成功後再打開該是空的');
    await page.keyboard.press('Escape');

    // 開指揮線：在右側說明的〔更多〕裡。名字沒寫不送；資料更新後字還在；送出的是那件與名字。
    const one = snapshot.jobs.find((j) => j.kind !== 'umbrella' && !j.parent && j.you?.kind === 'merge');
    const more = (s) => { for (const j of s.jobs) if (j.id === one.id) j.buttons = { ...j.buttons, B91: { can: true } }; };
    box.edit = more;
    await changed(page, box);
    sent.length = 0;
    await page.locator(`#main [data-id="${one.id}"]`).click();
    await page.click('[data-k="pop:more"]');
    await page.click('[data-button="B91"]');
    ok(sent.length === 0 && (await page.locator('#drawer').innerText()).includes('先寫指揮線的名字'), '沒寫名字就按，不該送出、要寫原因');
    await page.fill(`#wrap-${one.id}`, '結帳改版');
    box.edit = (s) => { more(s); for (const j of s.jobs) if (j.id === one.id) j.title += '改'; };
    await changed(page, box);
    ok((await page.inputValue(`#wrap-${one.id}`)) === '結帳改版', '資料更新後指揮線的名字該還在');
    await look('開指揮線');
    reply = { format: 4, ok: true, job: { ...one, version: one.version + 1 } };
    await page.click('[data-button="B91"]');
    await page.waitForFunction(() => document.querySelector('#drawer')?.innerText.includes('「結帳改版」了'), null, { timeout: 5000 }).catch(() => {});
    ok((await page.locator('#drawer').innerText()).includes('完成：開了指揮線「結帳改版」，這件放在它底下了') && JSON.stringify(sent.map((x) => [x.action, x.job, x.input])) === JSON.stringify([['lane_wrap', one.id, { title: '結帳改版' }]]), `開指揮線該送出那件與名字、寫完成：${JSON.stringify(sent)}`);
    await finish(p, r);
    return r;
  }

  // 登記了主線的〔新增工作〕：不分專案一條主線一項、沒對到主線的專案選不到並寫原因、表單沒多一格；
  // 選了掛著名單上主線的子專案，沒對到主線的專案改成選得到。送出用攔下來的回應，後端收不收由 tests/web_lane.rs 守。
  async function mainlines(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const at = `新增工作有主線 寬 ${width}`;
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`${at}：${what}`); };
    const lines = ['工具與流程主線', '找書', '個人事務與生活雜項主線'];
    const unmapped = (name) => `專案「${name}」還沒對到主線`;
    const types = ['feature', 'fix', 'topic', 'measure', 'document'];
    const new_job = { projects: [{ name: 'findmybook', why: null, line: null }, { name: 'vfa', why: null, line: unmapped('vfa') }], types, mainlines: lines };
    const box = { edit: (s) => { s.new_job = new_job; } };
    const p = await openWork(b, width, 'normal', { expectNet: true, before: serve(box) });
    const { page } = p;
    const sent = [];
    await page.route('**/api/press*', async (route) => {
      const body = route.request().postDataJSON();
      if (body.button !== 'B92') return route.continue();
      sent.push(body);
      await route.fulfill({ json: { format: 4, ok: false, error: 'refused', reason: 'told', raw: '這裡只看送了什麼' } });
    });
    await ready(page);
    await page.click('#new-open');
    await page.locator('.nw-type', { hasText: '討論與選型' }).click();
    const options = () => page.$$eval('#nw-project option', (els) => els.map((e) => [e.textContent, e.disabled]));
    const want = [['選一個', false], ['findmybook', false], ['vfa（選不到）', true], ...lines.map((m) => [`不分專案（${m}）`, false])];
    ok(JSON.stringify(await options()) === JSON.stringify(want), `選單的項目不對：${JSON.stringify(await options())}`);
    ok((await page.locator('.nw-whys').innerText()).includes(unmapped('vfa')), '沒對到主線的專案該寫原因');
    ok((await page.locator('dialog.nw .nw-f').count()) === 5, '表單不該多一格');
    await page.fill('#nw-title', '整理每週回顧的格式');
    await page.fill('#nw-purpose', '每週回顧越寫越長，想固定成幾段。');
    await page.selectOption('#nw-project', { label: `不分專案（${lines[2]}）` });
    await lookNew(page, r, at, '主線', width);
    await page.click('[data-k="new:hold"]');
    await page.waitForFunction(() => document.querySelector('.nw-said')?.textContent.includes('沒成功'), null, { timeout: 5000 }).catch(() => {});
    const input = sent[0]?.input ?? {};
    ok(input.project === '不分專案' && input.stream === lines[2], `選不分專案（某條）該把那條送出：${JSON.stringify(input)}`);
    // findmybook 也沒對到主線；選指揮線 435（findmybook，掛著「找書」）之後跟著指揮線，改成選得到。
    box.edit = (s) => { s.new_job = { ...new_job, projects: [{ name: 'findmybook', why: null, line: unmapped('findmybook') }, new_job.projects[1]] }; };
    await changed(page, box);
    const off = () => page.locator('#nw-project option[value="findmybook"]').evaluate((e) => e.disabled);
    ok((await off()) && (await page.locator('.nw-whys').innerText()).includes(unmapped('findmybook')), '沒選指揮線時 findmybook 該選不到');
    await page.selectOption('#nw-parent', '435');
    ok(!(await off()) && !(await page.locator('.nw-whys').innerText()).includes(unmapped('findmybook')), '選了掛著登記過主線的指揮線，findmybook 該選得到、不再寫原因');
    ok((await page.inputValue('#nw-project')) === 'findmybook', '選了指揮線，專案該帶成它的');
    await finish(p, r);
    return r;
  }

  // 點開一件就看得完、按得完：看板與按鈕由假後端照順序改，這裡只查畫面送了什麼、換成什麼樣子。
  // 照測試介面的〈走一遍〉改寫；件數從假資料原文算。
  async function presses(b) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`按鈕：${what}`); };
    const fx = await loadFx('normal');
    const { snapshot } = fx;
    const want = expected(snapshot, fx.now);
    const raw = (id) => structuredClone(snapshot.jobs.find((j) => j.id === id));
    const can = (...codes) => Object.fromEntries(codes.map((c) => [c, { can: true }]));
    const wait = (o) => ({ kind: 'outside', what: null, until: null, job: null, set_by: 'user', picked: null, since: fx.now, met_at: null, held_by: null, ...o });
    const bump = (j, o = {}) => ({ ...j, ...o, version: j.version + 1 });
    const parked = (id, w) => { const j = raw(id); return bump(j, { place: 'paused', state: 'waiting', you: null, held: [], card: { ...j.card, wait: wait(w) }, buttons: can('B10', 'B88', 'B89') }); };
    const box = { sent: [], answer: null };
    const back = (job) => ({ format: 4, ok: true, job });
    const route = async (page) => {
      await serve(box)(page);
      await page.route('**/api/press*', async (x) => {
        const body = x.request().postDataJSON();
        if (body.action === 'job_seen') return x.fulfill({ json: { format: 4, ok: false, error: 'refused', reason: 'not_now' } });
        box.sent.push(body);
        if (box.slow) await new Promise((go) => setTimeout(go, box.slow));
        await x.fulfill({ json: box.answer(body) });
      });
    };
    // 每段各開一頁：假後端回過的那件會一直疊在整包上，混在一起就分不出是誰改的。
    const open = async (width, go, opts = {}) => {
      Object.assign(box, { sent: [], answer: null, edit: null, slow: 0 });
      const p = await openWork(b, width, opts.fixture ?? 'normal', { before: route });
      const { page } = p;
      page.setDefaultTimeout(8000);
      await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
      await ready(page);
      const at = {
        page,
        count: (sel) => page.locator(sel).count(),
        text: async (sel) => ((await page.locator(sel).count()) ? page.locator(sel).first().innerText() : ''),
        unfold: async () => { while (await page.locator('.fold-h[aria-expanded="false"]').count()) await page.locator('.fold-h[aria-expanded="false"]').first().click(); },
        off: async () => { for (let i = 0; i < 4 && (await page.locator('.drawer').count()); i++) await page.keyboard.press('Escape'); },
        see: async (id) => { await at.off(); await at.unfold(); await page.locator(`#main [data-id="${id}"]`).click(); await page.waitForTimeout(350); },
        btn: (code) => page.locator(`#drawer [data-button="${code}"]`),
        pop: (k) => page.click(`[data-k="pop:${k}"]`),
        need: async () => Number(await page.locator('.needbtn .n').innerText()),
        ended: async () => Number(await page.locator('#corner .n').innerText()),
        // 送完：結果那行出現才往下；按的可能是右側說明，也可能是已結束清單，整頁都看。
        done: async (n) => { for (let i = 0; i < 100 && (box.sent.length < n || (await page.locator('.res', { hasText: '處理中' }).count())); i++) await page.waitForTimeout(30); await page.waitForTimeout(80); },
      };
      try { await go(at, p); } catch (e) { r.bad.push(`按鈕：走到一半停下：${String(e?.message ?? e).split('\n').slice(0, 3).join(' ')}`); }
      await finish(p, r);
    };
    const [N, E] = [want.fresh.length + want.freshLeads.length, want.ended.length];

    // 選一個：字跟著去向、資料更新後選到的還在、送出後倒數與〔復原〕、選「不做」就移到已結束、從兩個地方重新開啟。
    const goes = (s) => { const j = s.jobs.find((x) => x.id === 413); j.held = []; const q = j.you.detail.questions[0]; q.options = [{ ...q.options[0], text: '延後', goes: { to: 'outside', what: '設備到貨' } }, { ...q.options[1], text: '開始' }, { key: 'c', text: '不做', outcome: '維持現狀', recommended: false, goes: { to: 'end' } }]; j.you.detail.questions = [q]; };
    const asked = () => { const s = structuredClone(snapshot); goes(s); return s.jobs.find((j) => j.id === 413); };
    await open(1200, async (at) => {
      const { page } = at;
      box.edit = goes;
      await changed(page, box);
      await at.see(413);
      const pri = () => at.text('.dfoot .go.pri');
      ok((await pri()) === '確定，收進等待中' && (await at.text('.op.on')).startsWith('延後'), '預選建議的「延後」，按鈕該寫收進等待中');
      await page.locator('.op').nth(1).click();
      ok((await pri()) === '確定，交回 AI', '改選「開始」該寫交回 AI');
      await page.locator('.op').nth(2).click();
      ok((await pri()) === '確定，移到已結束', '改選「不做」該寫移到已結束');
      box.edit = (s) => { goes(s); s.jobs[0].title += '改'; s.jobs.find((j) => j.id === 413).version++; };
      await changed(page, box);
      ok((await at.text('.op.on')).startsWith('不做') && box.sent.length === 0, '資料更新後，選到的該還在');
      await page.locator('.op').nth(0).click();
      const held = { ...asked(), version: raw(413).version + 2, held: [{ id: 50, button: 'B12', action: 'question_answer', question: 88, input: { key: 'a' }, until: fx.now + 60_000 }], buttons: { ...raw(413).buttons, ...can('B74') } };
      box.answer = () => back(held);
      await page.click('.dfoot .go.pri');
      await at.done(1);
      ok(box.sent.length === 1 && box.sent[0].action === 'question_answer' && box.sent[0].input.key === 'a', '確定該送出選的那個，只送一次');
      const left = await at.text('#drawer [data-until]');
      ok(/\d+ 秒後送出/.test(left) && (await at.btn('B74').count()) === 1, '送出後該有倒數與〔復原〕');
      await page.waitForTimeout(2300);
      ok((await at.text('#drawer [data-until]')) !== left, '倒數的字該每秒換');
      box.answer = () => back({ ...asked(), version: held.version + 1 });
      await at.btn('B74').click();
      await at.done(2);
      ok(box.sent[1].action === 'press_undo' && (await at.count('.op')) === 3, '按〔復原〕，題目該回來');
      const gone = bump(asked(), { version: held.version + 2, place: 'dropped', place_since: fx.now + 9e8, state: null, you: null, dropped_reason: '選了不做', buttons: can('B90', 'B10') });
      box.answer = () => back(gone);
      await page.locator('.op').nth(2).click();
      await page.click('.dfoot .go.pri');
      await at.done(3);
      ok((await at.need()) === N - 1 && (await at.ended()) === E + 1 && (await at.count('#main [data-id="413"]')) === 0, '選「不做」：卡片該消失、已結束多一件');
      ok((await at.text('.now-h')).includes('已結束') && (await at.btn('B90').count()) === 1, '說明該留著、寫已結束、有〔重新開啟〕');
      await snap(page, { path: join(out, 'work-act-ended.png') });
      box.answer = () => back({ ...asked(), version: held.version + 3 });
      await at.btn('B90').click();
      await at.done(4);
      ok((await at.need()) === N && (await at.text('.now-h')).includes('需要你處理'), '從說明重新開啟，該回到原本的位置');
      // 選成功之後 0.6 秒內同一件不收第二個答案（防連點答到下一題）：這裡按得比人快，等過了再選。
      await page.waitForTimeout(NEXT_QUESTION_MS + 100);
      box.answer = () => back({ ...gone, version: held.version + 4 });
      await page.locator('.op').nth(2).click();
      await page.click('.dfoot .go.pri');
      await at.done(5);
      await at.off();
      await page.click('#corner');
      ok((await page.locator('#ended details').first().getAttribute('data-ended')) === '413', '剛結束的該排在清單最前');
      await page.locator('#ended summary').first().click();
      await snap(page, { path: join(out, 'work-act-ended-list.png') });
      box.answer = () => back({ ...asked(), version: held.version + 5 });
      await page.click('[data-ended="413"] [data-button="B90"]');
      await at.done(6);
      ok((await at.need()) === N && (await page.getAttribute('.drawer', 'data-job')) === '413' && !(await page.locator('#ended').isVisible()), '從清單重新開啟，該打開那件、收起清單');
    });

    // 延後：收進等待中，卡片與說明寫在等什麼；不再等待就回來。
    await open(1200, async (at) => {
      const { page } = at;
      box.edit = goes;
      await changed(page, box);
      await at.see(413);
      box.answer = () => back(parked(413, { what: '設備到貨', set_by: 'option', picked: '延後' }));
      await page.click('.dfoot .go.pri');
      await at.done(1);
      ok((await at.need()) === N - 1 && (await at.text('.now-h')).includes('等待外部'), '選「延後」：說明該留著、寫等待外部');
      ok((await at.text('[data-row="stuck"]')).includes('你選了「延後」，等設備到貨'), '說明該寫選了延後、在等什麼');
      ok(await page.locator('.dfoot .go.pri[data-button="B88"]').count(), '等待中主要的那顆該是〔不再等待〕');
      await snap(page, { path: join(out, 'work-act-waiting.png') });
      await at.off();
      await at.unfold();
      ok((await at.text('#main [data-id="413"]')).includes('設備到貨'), '卡片該寫在等什麼');
      await at.see(413);
      box.answer = () => back(bump(asked(), { version: raw(413).version + 5 }));
      await at.btn('B88').first().click();
      await at.done(2);
      ok(box.sent[1].action === 'wait_clear' && (await at.need()) === N, '〔不再等待〕：該回到需要處理');
    });

    // 〔暫不處理〕五種各送一次；打到一半資料更新，字、游標、選單都還在。
    await open(845, async (at) => {
      const { page } = at;
      await at.see(471);
      ok((await at.count('.pop')) === 0, '選單平常該收著');
      await at.pop('wait');
      ok((await at.count('.pop .mi')) === 5, '暫不處理該有五種');
      await page.click('[data-k="way:outside"]');
      ok(await page.evaluate(() => document.activeElement.dataset.draft === 'wait:outside:471'), '選了等待外部，游標該在那格');
      await page.keyboard.press('Enter');
      ok(box.sent.length === 0 && (await at.text('.pop .res, .fa .res')).includes('先寫等誰'), '沒寫等誰：不送、寫一句');
      await page.keyboard.type('線上團隊');
      await page.keyboard.press('ArrowLeft');
      box.edit = (s) => { for (const j of s.jobs) { j.title += '改'; if (j.id === 471) j.version++; } };
      await changed(page, box);
      ok(await page.evaluate(() => { const e = document.activeElement; return e.dataset.draft === 'wait:outside:471' && e.value === '線上團隊' && e.selectionStart === 3; }), '打到一半資料更新，字與游標該還在');
      await snap(page, { path: join(out, 'work-act-wait-menu.png') });
      box.answer = () => back({ ...parked(471, { what: '線上團隊' }), version: raw(471).version + 2 });
      box.slow = 150;
      await page.locator('.pop [data-button="B87"]').dblclick();
      await at.done(1);
      await page.waitForTimeout(300);
      ok(box.sent.length === 1 && JSON.stringify(box.sent[0].input) === JSON.stringify({ kind: 'outside', what: '線上團隊', until: null, job: null }), '連點兩下該只送一次，內容是等誰');
      ok((await at.count('.pop')) === 0 && (await at.text('.dfoot')).includes('等線上團隊') && (await at.need()) === N - 1, '送完選單該收起來、寫結果');
    });
    const day = await (async () => new Date(fx.now + 40 * 86_400_000 + 8 * 3_600_000).toISOString().slice(0, 10))();
    for (const [kind, value, shown, input] of [
      ['notice', '主管看過', '主管看過', { what: '主管看過' }], ['date', day, '等到某日', { until: Date.parse(`${day}T00:00:00+08:00`) }], ['job', '#418', '#418', { job: 418 }], ['pause', null, '暫停', null],
    ]) {
      await open(1200, async (at) => {
        const { page } = at;
        await at.see(471);
        await at.pop('wait');
        if (value) {
          await page.click(`[data-k="way:${kind}"]`);
          await page.fill(`[data-draft="wait:${kind}:471"]`, value);
          box.answer = (q) => back(parked(471, { kind, ...q.input, job: q.input.job ? { id: q.input.job, title: '別件' } : null }));
          await page.click('.pop [data-button="B87"]');
        } else {
          box.answer = () => back(bump(raw(471), { place: 'paused', state: null, you: null, buttons: can('B10', 'B38') }));
          await page.locator('.pop [data-button="B22"]').click();
        }
        await at.done(1);
        ok(value ? JSON.stringify(box.sent[0].input) === JSON.stringify({ kind, what: null, until: null, job: null, ...input }) : box.sent[0].action === 'place_pause', `暫不處理・${kind}：送出的內容`);
        await at.off();
        await at.unfold();
        ok((await at.text(`#main .f-${value ? 'wait' : 'paused'} [data-id="471"], #main [data-id="471"]`)).includes(shown) && (await at.need()) === N - 1, `暫不處理・${kind}：卡片該寫「${shown}」`);
        await at.see(471);
        await page.waitForTimeout(kind === 'date' ? 1500 : 0);
        const asks = box.sent.length;
        const got = box.homes;
        await at.btn(value ? 'B88' : 'B38').first().waitFor();
        ok(asks === 1 && (kind !== 'date' || got === box.homes), '等著時該按得到反向的那顆');
        if (kind !== 'pause') return;
        ok((await page.locator('.acts [data-button="B38"]').innerText()) === '繼續', '暫停中的主要那顆該叫〔繼續〕');
        box.answer = () => back(bump(raw(471), { place: 'this_week', state: 'not_started', you: null, buttons: can('B10', 'B33') }));
        await page.locator('.acts [data-button="B38"]').click();
        await at.done(2);
        ok((await at.text('.dfoot')).includes('完成：回到本週了，再按〔開始〕就從停下的地方接著走'), '按了〔繼續〕該寫接著要按〔開始〕');
      });
    }

    // 併回 main、這次照樣審完合併：內容一直沒讀到就按不動，隔開按兩下也送不出去；讀到了才按得動。
    await open(1200, async (at) => {
      const { page } = at;
      let free;
      const hold = new Promise((go) => { free = go; });
      await page.route('**/api/panel?*', async (x) => { await hold; await x.fallback(); });
      for (const [id, code] of [[471, 'B73'], [433, 'B51']]) {
        await at.see(id);
        for (const _ of [1, 2]) { await at.btn(code).click({ force: true }); await page.waitForTimeout(700); }
        ok((await at.btn(code).isDisabled()) && box.sent.length === 0, `內容還沒讀到，#${id} 的 ${code} 該按不動、送不出去`);
        if (id === 471) await page.keyboard.press('Escape');
      }
      free();
      await page.waitForFunction(() => document.querySelector('#drawer [data-button="B51"]')?.disabled === false);
    });

    // 核准：內容沒讀到按不動；連點兩下不送，隔開按兩下才送；換了一版、停在〔對話〕時換版，都要重看過。
    await open(1200, async (at) => {
      const { page } = at;
      let hold = null;
      await page.route('**/api/panel?*job=412*', async (x) => { if (hold) await hold; await x.fallback(); });
      let free;
      hold = new Promise((go) => { free = go; });
      await at.see(412);
      ok(await at.btn('B14').isDisabled(), '內容還沒讀到，〔核准〕該按不動');
      free();
      await page.waitForFunction(() => document.querySelector('#drawer [data-button="B14"]')?.disabled === false);
      await page.waitForTimeout(700);
      await at.btn('B14').dblclick();
      await page.waitForTimeout(200);
      ok(box.sent.length === 0 && (await at.text('#drawer [data-button="B14"]')).includes('確定'), '連點兩下〔核准〕不該送出，只變成確定');
      await snap(page, { path: join(out, 'work-act-confirm.png') });
      box.edit = (s) => { const j = s.jobs.find((x) => x.id === 412); j.version++; j.buttons.B14.check = { ...j.buttons.B14.check, plan: 'another' }; };
      await changed(page, box);
      await page.waitForTimeout(100);
      if (await at.btn('B14').isEnabled()) await at.btn('B14').click();
      ok(box.sent.length === 0, '剛換過一版，第二下不該送出');
      await page.waitForTimeout(6500); // 〔確定…？〕自己收回去
      hold = new Promise((go) => { free = go; });
      await page.click('[data-k="tab:chat"]');
      ok((await at.count('#drawer [data-button="B14"]')) === 0, '停在〔對話〕分頁時不該畫〔核准〕');
      box.edit = (s) => { const j = s.jobs.find((x) => x.id === 412); j.version += 2; };
      await changed(page, box);
      await page.click('[data-k="tab:sum"]');
      ok(await at.btn('B14').isDisabled(), '停在〔對話〕時換了版：切回來，內容沒讀到新的之前〔核准〕該按不動');
      free();
      hold = null;
      await page.waitForFunction(() => document.querySelector('#drawer [data-button="B14"]')?.disabled === false);
      await page.waitForTimeout(900);
      box.answer = () => back(bump(raw(412), { version: raw(412).version + 3, state: 'working', you: null, ai: { running: true, doing: null, blocked: null, step: { kind: 'ai', action: null, since: null } }, buttons: can('B10', 'B87') }));
      await at.btn('B14').click();
      await page.waitForTimeout(800);
      await at.btn('B14').click();
      await at.done(1);
      ok(box.sent.length === 1 && box.sent[0].action === 'plan_approve' && box.sent[0].check, '隔開按兩下該送出，帶著看到的那一版');
      ok((await at.text('.now-h')).includes('AI 執行中') && (await at.need()) === N - 1 && (await at.count('[data-option="back"]')) === 0, '核准後說明該留著、寫 AI 執行中，沒有〔復原〕');
    });

    // 合併兩下、要求修改、下一件、到編輯器處理、做到好看得到。
    await open(1920, async (at) => {
      const { page } = at;
      await at.see(416);
      await page.waitForFunction(() => document.querySelector('#drawer [data-button="B24"]')?.disabled === false);
      await page.waitForTimeout(700);
      box.answer = () => back(bump(raw(416), { state: 'finished', you: null, changed_at: fx.now + 9e8, buttons: can('B90', 'B10') }));
      await at.btn('B24').click();
      ok(box.sent.length === 0, '合併按第一下不該送出');
      await page.waitForTimeout(800);
      await at.btn('B24').click();
      await at.done(1);
      ok(box.sent[0]?.action === 'pr_merge' && (await at.text('.now-h')).includes('已結束'), '合併按第二下該送出、說明留著');
      const next = await page.locator('#main [data-id]').first().getAttribute('data-id');
      await page.click('[data-k="bar:next"]');
      ok((await page.getAttribute('.drawer', 'data-job')) === next, '送完接著按〔下一件〕該打開看板上還在的那件');
      await at.see(412);
      await at.pop('revise');
      const box1 = page.locator('.pop textarea').first();
      await box1.fill('保留第一件');
      await snap(page, { path: join(out, 'work-act-revise.png') });
      await page.waitForFunction(() => document.querySelector('#drawer .pop [data-button="B70"]')?.disabled === false);
      box.answer = () => back(bump(raw(412), { state: 'working', you: null, ai: { ...raw(412).ai, running: true, step: { kind: 'ai', action: null, since: null } }, buttons: can('B10', 'B87') }));
      await at.btn('B70').click();
      await page.waitForTimeout(800);
      ok(box.sent.length === 1 && (await at.count('.pop')) === 1, '〔退回重寫〕第一下不該送出，框還開著');
      await at.btn('B70').click();
      await at.done(2);
      ok(box.sent[1]?.action === 'plan_return' && box.sent[1].input.reason === '保留第一件' && (await at.text('.now-h')).includes('AI 執行中'), '要求修改該送出寫的那段');
      await page.click('[data-k="session"]');
      await page.waitForTimeout(150);
      ok((await page.evaluate(() => navigator.clipboard.readText())) === '接手 412' && (await at.text('.dfoot')).includes('已複製'), '〔到編輯器處理〕該複製接手那一句');
      await at.see(414);
      ok(await at.btn('B83').isVisible(), '〔做到好〕該直接看得到');
      // 放棄：要先寫原因，框在按鈕上面看得到。
      await at.see(422);
      await at.pop('more');
      await at.btn('B23').click();
      ok((await page.locator('.pop .reason').isVisible()) && box.sent.length === 2, '〔放棄〕第一下該打開寫原因的框、不送');
    });

    // 開關、後端不收、回應說沒配對、連不上。
    await open(845, async (at, p) => {
      const { page } = at;
      await page.click('#auto-btn');
      ok((await at.count('.autop [role="switch"]')) === 2, '自動開始該有兩個開關');
      await snap(page, { path: join(out, 'work-act-auto.png') });
      box.answer = () => { box.edit = (s) => { s.when_met.on = false; }; return { format: 4, ok: true, job: null }; };
      await page.click('.autop [data-button="B93"]');
      await page.waitForFunction(() => document.getElementById('auto-btn').textContent.includes('關'));
      ok(JSON.stringify([box.sent[0].action, box.sent[0].job, box.sent[0].input]) === '["start_when_met_set",null,{"on":false}]' && (await page.getAttribute('.autop [data-button="B93"]', 'aria-checked')) === 'false', '關掉自動開始該送出、開關換成關');
      await page.keyboard.press('Escape');
      ok((await at.count('.autop')) === 0, 'Esc 該收起開關');
      await page.click('#corner');
      await page.click('[data-ended="405"] summary');
      box.answer = () => ({ format: 4, ok: false, error: 'refused', reason: 'told', raw: '已經併進 #12' });
      await page.click('[data-ended="405"] [data-button="B90"]');
      await page.waitForFunction(() => document.querySelector('[data-ended="405"]').textContent.includes('沒成功：已經併進 #12'));
      ok(true, '');
      await page.keyboard.press('Escape');
      await at.see(421);
      box.answer = () => { box.edit = (s) => { s.paired = false; }; return { format: 4, ok: false, error: 'not_paired' }; };
      await page.locator('.dfoot .go.pri').click();
      await at.done(3);
      ok((await page.locator('#drawer [data-button]:enabled').count()) === 0 && (await at.text('.dfoot')).includes('配對'), '沒配對時該全部按不動、寫原因');
      await page.click('[data-k="to-pair"]');
      ok(await page.evaluate(() => document.activeElement.closest('#pairbar') !== null), '〔輸入配對碼〕該把游標放進配對那格');
      await snap(page, { path: join(out, 'work-act-pair.png') });
      p.consoleErrors.length = 0;
      box.down = true;
      await changed(page, box);
      await at.see(421);
      ok((await page.locator('#drawer [data-button]:enabled').count()) === 0 && (await at.text('.dfoot')).includes('連不上'), '連不上時該按不動、寫原因');
      box.down = false;
      p.consoleErrors.length = 0; // 故意斷線，瀏覽器自己會印一行
    });
    return r;
  }

  // 按了沒成功、還在等的，看得到原因。寬 390（手機）與 1200 各走一遍，每一處都量橫向捲動、字級、對比並截圖。
  async function reasons(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const at = `看得到原因 寬 ${width}`;
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`${at}：${what}`); };
    const { snapshot } = await loadFx('normal');
    const raw = (id) => structuredClone(snapshot.jobs.find((j) => j.id === id));
    const new_job = { projects: [{ name: 'findmybook', why: null }], types: ['feature', 'fix'] };
    const box = { sent: [], gate: null, answer: null, paused: null };
    const open = async (fixture, go, { clock = false } = {}) => {
      Object.assign(box, { sent: [], gate: null, answer: null, edit: null, paused: null });
      const p = await openWork(b, width, fixture, { expectNet: true, clock, before: async (page) => {
        await serve(box)(page);
        await page.route('**/api/press*', async (x) => {
          const body = x.request().postDataJSON();
          if (body.action === 'job_seen') return x.fulfill({ json: { format: 4, ok: false, error: 'refused', reason: 'not_now' } });
          box.sent.push(body);
          await box.gate;
          await x.fulfill({ json: box.answer(body) });
        });
        await page.route('**/api/panel?*job=443*', (x) => (box.paused ? x.fulfill({ json: { format: 4, ok: true, panel: { paused_work: box.paused } } }) : x.fallback()));
      } });
      const { page } = p;
      page.setDefaultTimeout(8000);
      await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
      await ready(page);
      const t = {
        page,
        text: async (sel) => ((await page.locator(sel).count()) ? page.locator(sel).first().innerText() : ''),
        see: async (id) => {
          while (await page.locator('.fold-h[aria-expanded="false"]').count()) await page.locator('.fold-h[aria-expanded="false"]').first().click();
          await page.locator(`#main [data-id="${id}"]`).click();
          await page.waitForTimeout(350);
        },
        has: (sel, words) => page.waitForFunction(([s, w]) => document.querySelector(s)?.textContent.includes(w), [sel, words], { timeout: 5000 }).then(() => true, () => false),
        look: async (what) => {
          await page.waitForTimeout(300); // 過場做完再量
          const { hscroll, csp, findings } = await measure(page, MIN_PX);
          if (hscroll) r.bad.push(`${at} ${what}：橫向捲動`);
          for (const c of csp) r.bad.push(`${at} ${what}：安全設定攔截 ${c}`);
          // 手機寬度的三顆排法只剩圖示、字收成 0（名字在 aria-label），不算字太小。
          for (const f of findings.filter((x) => !(width < 640 && x.detail === '0px')).slice(0, 5)) r.bad.push(`${at} ${what}：${f.type === 'small' ? '字太小' : '對比不夠'} ${f.label} ${f.detail}`);
          r.n++;
          await snap(page, { path: join(out, `work-why-${what}-${width}.png`) });
        },
      };
      try { await go(t); } catch (e) { r.bad.push(`${at}：走到一半停下：${String(e?.message ?? e).split('\n').slice(0, 3).join(' ')}`); }
      await finish(p, r);
    };
    const told = (text) => ({ format: 4, ok: false, error: 'refused', reason: 'told', raw: text });

    // 新增工作送出途中關掉表，結果沒成功：再打開看得到，看過的不再寫。
    await open('normal', async ({ page, has, text, look }) => {
      box.edit = (s) => { s.new_job = new_job; };
      await changed(page, box);
      await page.click('#new-open');
      await page.fill('#nw-title', '搜尋結果加上庫存');
      await page.fill('#nw-purpose', '不用再點進去才知道有沒有。');
      await page.selectOption('#nw-project', 'findmybook');
      let free;
      box.gate = new Promise((go) => { free = go; });
      box.answer = () => told('專案 findmybook 正在換版，等一下再送');
      await page.click('[data-k="new:start"]');
      await page.keyboard.press('Escape');
      await page.click('#new-open');
      ok((await text('.nw-said')).includes('處理中'), '送出途中再打開，該看得到還在處理');
      await page.keyboard.press('Escape');
      const back = page.waitForResponse('**/api/press*');
      free();
      await back;
      await page.waitForTimeout(200);
      await page.click('#new-open');
      ok(await has('.nw-said', '沒成功：專案 findmybook 正在換版'), '關著時才沒成功的，再打開該看得到原因');
      ok((await page.inputValue('#nw-title')) === '搜尋結果加上庫存', '填的字該還在');
      await look('新增沒成功');
      await page.keyboard.press('Escape');
      await page.click('#new-open');
      ok((await page.locator('.nw-said').count()) === 0, '看過的那次再打開不該重複寫');
    });

    // 到編輯器處理：暫停的也只複製那一句；要抓程式回來的那段在〔摘要〕，停好後自己出現、按得到。
    await open('normal', async ({ page, has, see, look }) => {
      const clip = () => page.evaluate(() => navigator.clipboard.readText());
      box.paused = { state: 'stopping' };
      await see(443);
      await page.waitForFunction(() => !document.querySelector('#sheet-body')?.textContent.includes('讀取中'));
      await page.click('[data-k="session"]');
      ok(await has('.dfoot', '已複製，貼到編輯器的對話。要把程式抓回編輯器改：等 AI 停好'), '正在停下該寫等停好');
      ok((await clip()) === '接手 443', '正在停下時一樣複製那一句');
      await look('正在停下');
      // 停好了不會有通知：說明開著會自己重抓，那句與〔摘要〕都要跟著換。
      box.paused = { state: 'ready', branch: 'feat/shelf', at: '/repo', fetch: 'git fetch /repo feat/shelf:feat/shelf', on_github: false, unsaved: false };
      // 平常約 10 秒（work-act.js 的 SETTLE_MS）；60 秒只防卡死。
      ok(await page.waitForFunction(() => document.querySelector('#sheet-body')?.textContent.includes('git fetch'), null, { timeout: 60_000 }).then(() => true, () => false), '停好後說明該自己換成抓得回來的樣子');
      ok(await has('.dfoot', '抓回編輯器改：到〔摘要〕按〔複製給編輯器的 AI〕'), '停好後那句該跟著換');
      await look('停好了');
      await page.click('#sheet-body [data-button="B84"]');
      ok(await has('#sheet-body', '已複製，貼到新對話'), '〔摘要〕那顆該按得到');
      ok(/暫停中[^]*git fetch \/repo feat\/shelf/.test(await clip()), '〔摘要〕那顆複製到的該有分支與抓回來的指令');
      // 〔繼續〕：核准過、還沒開始寫程式的那句最長，用它量。
      box.answer = () => ({ format: 4, ok: true, job: { ...raw(443), version: raw(443).version + 1, place: 'this_week', state: 'not_started', approved_waiting_start: true, buttons: { B10: { can: true }, B63: { can: true } } } });
      await page.click('.acts [data-button="B38"]');
      ok(await has('.dfoot', '完成：回到本週了，再按〔開始寫程式〕，然後按〔開始〕，就從停下的地方接著走'), '按了〔繼續〕該寫接著要按哪兩顆');
      ok(box.sent.at(-1)?.action === 'place_this_week', '〔繼續〕送出的動作不變');
      await look('按了繼續');
    });

    // 停在答題：暫停那格寫明題目不留。資料是控制程式真的算出來的那份。
    await open('from-store', async ({ page, text, see, look }) => {
      const id = await page.evaluate(async () => (await (await fetch('/api/home?f=from-store')).json()).jobs.find((j) => j.you?.kind === 'choose' && j.buttons.B22)?.id);
      ok(Number.isFinite(id), '該有一件停在答題、能暫停的');
      await see(id);
      await page.click('[data-k="pop:wait"]');
      ok((await text('.pop [data-button="B22"]')).includes('這題不留，回來時 AI 從這一步重做') && (await text('.pop')).includes('要留著這題，選〔等你通知〕'), '暫停該寫明題目不留、留得住的是哪個');
      await look('答題時暫停');
    });

    // 按著別顆時，按鈕的結果與新資料都到了；拖到別處才放開（那一下沒有按到東西，不會自己重畫）。
    await open('normal', async ({ page, text, has, see }) => {
      await see(421);
      let free;
      box.gate = new Promise((go) => { free = go; });
      box.answer = () => told('現在開始不了');
      await page.click('.dfoot .go.pri');
      ok(await has('.dfoot', '處理中'), '送出後該先寫處理中');
      const more = await page.locator('[data-k="session"]').boundingBox();
      await page.mouse.move(more.x + 10, more.y + 10);
      await page.mouse.down();
      const back = page.waitForResponse('**/api/press*');
      free();
      await back;
      await page.waitForTimeout(100);
      await changed(page, box);
      ok((await text('.dfoot')).includes('處理中'), '按著時不該重畫');
      await page.mouse.move(more.x + 10, more.y - 60);
      await page.mouse.up();
      ok(await has('.dfoot', '沒成功：現在開始不了'), '放開後該換成結果，不能停在處理中');
    });

    // 另開的那件：還沒開始才叫他按〔開始〕。
    await open('normal', async ({ page, text, has, look }) => {
      const fresh = (o) => ({ ...raw(421), id: 9600, title: '另開的那件', ...o });
      box.answer = () => ({ format: 4, ok: true, job: fresh() });
      box.edit = (s) => { if (box.sent.length) s.jobs.push(fresh()); };
      await page.click('#corner');
      await page.click('[data-ended="405"] summary');
      await page.click('[data-ended="405"] [data-button="B90"]');
      await page.waitForSelector('.drawer[data-job="9600"]');
      await page.waitForTimeout(400);
      ok((await text('.dfoot')).includes('從 #405 另開的，按〔開始〕才會動。'), '還沒開始的該叫他按〔開始〕');
      box.answer = () => ({ format: 4, ok: true, job: fresh({ state: 'working', version: raw(421).version + 1, buttons: { B10: { can: true }, B87: { can: true } } }) });
      await page.click('.dfoot .go.pri');
      await has('.dfoot', '完成');
      ok((await text('.dfoot')).includes('從 #405 另開的。'), `開始之後不該還叫他按〔開始〕：${await text('.dfoot')}`);
      await look('另開的已開始');
    });

    // 改完成條件的框開著：〔核准〕不搶眼、照樣按得到；關掉就變回來。
    await open('normal', async ({ page, see, look }) => {
      const main = () => page.locator('.dfoot .acts [data-button="B14"]').evaluate((e) => [e.classList.contains('pri'), e.disabled]).then(String);
      await see(412);
      await page.waitForFunction(() => document.querySelector('#drawer [data-button="B14"]')?.disabled === false);
      const edit = page.locator('#drawer [data-button="B71"]').first();
      ok((await main()) === 'true,false', '平常〔核准〕是主要那顆');
      await edit.click();
      await page.waitForSelector('.crit-edit');
      ok((await main()) === 'false,false', '改條件時〔核准〕該是一般樣子、照樣按得到');
      await look('改條件');
      await edit.click();
      ok((await main()) === 'true,false', '框關掉後〔核准〕該變回主要那顆');
    });

    // 看結論：沒看過寫怎麼看、沒有〔收掉〕；AI 記下看過之後（版本號不變）自己多出來，按兩下才送。
    await open('review', async ({ page, see, text, has, look }) => {
      const keep = (what) => snap(page, { path: join(out, `conclusion-${what}-${width}.png`) });
      const close = page.locator('.dfoot [data-button="B95"]');
      await see(461);
      await has('.sb', '結論（第 1 版）');
      ok((await text('.sb')).includes('先不換引擎') && !(await close.count()), '沒看過時該看得到結論全文、沒有〔收掉〕');
      ok((await text('.dfoot')).includes('在編輯器的對話貼「接手 461」'), `沒看過該寫怎麼看：${await text('.dfoot')}`);
      await look('看結論沒看過');
      await keep('還沒看過');
      box.edit = (s) => { const j = s.jobs.find((x) => x.id === 461); j.you.detail.seen = { at: s.at, said: '可以' }; j.buttons.B95 = { can: true, check: j.buttons.B96.check }; };
      await changed(page, box);
      ok((await text('.dfoot')).includes('AI 記下你說：「可以」') && !(await text('.dfoot')).includes('還不能收掉'), `看過了該寫記下的那句：${await text('.dfoot')}`);
      await look('看結論看過了');
      // 討論、量測的 AI 交的談定的事去處接在結論全文最後，按〔收掉〕才寫進主線：卡片照全文顯示就看得到。
      ok((await text('.sb')).includes('談定的事去了哪裡（你按〔收掉〕才算數）'), `結論全文該看得到談定的事去處那段：${await text('.sb')}`);
      await keep('看過了');
      box.answer = () => told('測試');
      await close.click();
      ok(!box.sent.length && (await close.innerText()) === '確定收掉？', '第一下只該變成確認');
      // 離第一下太近的不算第二下：把頁面的時鐘撥過去，不真的等。
      await setClock(page, (await page.evaluate(() => Date.now())) + 1000);
      await close.click();
      await has('.dfoot', '測試');
      ok(box.sent.length === 1 && box.sent[0].action === 'conclusion_accept' && box.sent[0].check.conclusion === '9c1f27aa', `〔收掉〕送的不對：${JSON.stringify(box.sent)}`);
    }, { clock: true });

    // 自動開始：擋著的是哪幾件、為什麼。
    await open('normal', async ({ page, text, look }) => {
      box.edit = (s) => { for (const j of s.jobs) if ([421, 422].includes(j.id)) j.card = { ...j.card, wait: { kind: 'notice', what: '主管看過', until: null, job: null, set_by: 'you', picked: null, since: s.at, met_at: s.at, held_by: 'pace' } }; };
      await changed(page, box);
      await page.click('#auto-btn');
      ok(/有 2 件條件到了、還沒開始：#422、#421。用量超過每天進度，降下來就自己開始。/.test(await text('.autop')), `該列出哪幾件、為什麼：${await text('.autop')}`);
      await look('自動開始');
    });
    return r;
  }

  // 每件點開、每個分頁與每個浮框各量一次：橫向捲動、切到的字、字級、對比；後端給的每顆都要找得到地方按。
  // compare：另照面板假資料比分頁、標題、每顆該能按還是停用，沒有內容的那件比「拿不到這件的內容」那行；有改版報告的逐份打開比。
  // looks 是 false 時只比、不量版面不截圖（另外那幾份情境用）。
  async function every(b, name, width, { compare = false, looks = true } = {}) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const fx = await loadFx(name);
    const { snapshot } = fx;
    const panels = compare ? await loadPanels(name) : null;
    let compared = 0;
    const p = await openWork(b, width, name, { expectNet: true }); // normal 的 419 故意沒有面板內容，瀏覽器會自己印一行 404
    const { page } = p;
    page.setDefaultTimeout(8000);
    await ready(page);
    while (await page.locator('.fold-h[aria-expanded="false"]').count()) await page.locator('.fold-h[aria-expanded="false"]').first().click();
    const seen = new Set(); // 同一種停下、同一個分頁只截一張
    for (const id of await page.$$eval('#main [data-id]', (e) => e.map((x) => Number(x.dataset.id)))) {
      const job = snapshot.jobs.find((j) => j.id === id);
      const kind = job.you?.kind ?? job.state ?? job.place;
      const own = panels?.jobs && Object.hasOwn(panels.jobs, String(id)) ? panels.jobs[String(id)] : null;
      await page.locator(`#main [data-id="${id}"]`).click();
      await page.waitForFunction(() => !document.querySelector('#sheet-body')?.textContent.includes('讀取中')).catch(() => r.bad.push(`${name} #${id}：內容一直在讀取`));
      await page.waitForTimeout(320);
      const drawn = new Set();
      const sameAs = async (what, first) => {
        if (!compare) return;
        const at = `${name} #${id}（${kind}）${what}`;
        const got = await page.evaluate(readDrawer);
        r.n++;
        compared++;
        if (!got) return r.bad.push(`${at}：說明沒打開`);
        if (!own) {
          if (first && !(got.miss ?? '').includes('拿不到這件的內容')) r.bad.push(`${at}：面板假資料沒有這件，說明該寫「拿不到這件的內容」，現在「${got.miss}」`);
          if (first && !got.retry) r.bad.push(`${at}：拿不到內容那行沒有〔再試一次〕`);
          return;
        }
        if (got.miss) r.bad.push(`${at}：說明寫「${got.miss}」`);
        if (first && !sameTabs(got.tabs, tabsOf(own))) r.bad.push(`${at}：分頁是 [${got.tabs}]，該是 [${tabsOf(own)}]`);
        // 卡上的短名（card.name）沒有才用標題。
        const short = job.card?.name || job.title;
        if (first && !got.title.includes(short)) r.bad.push(`${at}：標題是「${got.title}」，該含「${short}」`);
        r.bad.push(...buttonFaults(got.btns, job.buttons, fx, at, (x) => x.first).bad);
      };
      const look = async (what) => {
        if (!looks) return;
        r.n++;
        const at = `${name} 寬 ${width} #${id}（${kind}）${what}`;
        const { hscroll, csp, findings } = await measure(page, MIN_PX);
        if (hscroll) r.bad.push(`${at}：橫向捲動`);
        for (const c of csp) r.bad.push(`${at}：安全設定攔截 ${c}`);
        for (const f of findings.slice(0, 3)) r.bad.push(`${at}：${f.type === 'small' ? '字太小' : '對比不夠'} ${f.label} ${f.detail}`);
        const got = await page.evaluate(() => {
          const bad = [];
          for (const sel of ['.drawer', '.cards', '.sb', '.dfoot', '.fa', '.acts', '.dfoot>.pop']) { const e = document.querySelector(sel); if (e && e.scrollWidth > e.clientWidth + 1) bad.push(`${sel} 橫向捲動 ${e.scrollWidth}>${e.clientWidth}`); }
          const edge = document.querySelector('.drawer').getBoundingClientRect();
          for (const e of document.querySelectorAll('.dfoot button, .dfoot input, .dfoot textarea, .dfoot select')) {
            const q = e.getBoundingClientRect();
            if (q.width && (q.right > edge.right + 1 || q.left < edge.left - 1)) bad.push(`「${e.textContent.slice(0, 12)}」超出說明`);
            if (e.scrollWidth > e.clientWidth + 1 && e.tagName === 'BUTTON') bad.push(`「${e.textContent.slice(0, 12)}」的字被切到`);
          }
          const pop = document.querySelector('.dfoot>.pop')?.getBoundingClientRect();
          if (pop && pop.top < 0) bad.push('浮框超出畫面上緣');
          if (pop && !document.querySelector('.dfoot>.pop').textContent.trim()) bad.push('浮框是空的');
          if (/畫不出來/.test(document.querySelector('.sb').textContent)) bad.push(document.querySelector('.sb').textContent);
          return bad;
        });
        for (const x of got) r.bad.push(`${at}：${x}`);
      };
      const codes = async () => { for (const c of await page.evaluate(() => [...[...document.querySelectorAll('#drawer [data-button]')].map((e) => e.dataset.button), ...(document.querySelector('.ops') ? ['B12'] : [])])) drawn.add(c); };
      const keep = async (what) => { const k = `${kind}-${what}`; if (!looks || width === 1920 || seen.has(k)) return; seen.add(k); if (width === 845) await snap(page, { path: join(out, `work-in-${name}-${k}.png`) }); };
      await look('');
      await sameAs('', true);
      await codes();
      await keep('sum');
      for (const k of ['revise', 'wait', 'more']) {
        if (!(await page.locator(`[data-k="pop:${k}"]`).count())) continue;
        await page.click(`[data-k="pop:${k}"]`);
        if (k === 'wait' && (await page.locator('[data-k="way:outside"]:enabled').count())) await page.click('[data-k="way:outside"]');
        await look(`的浮框 ${k}`);
        await sameAs(`的浮框 ${k}`, false);
        await codes();
        await keep(k);
        await page.click(`[data-k="pop:${k}"]`);
      }
      const tabs = await page.$$eval('[data-k^="tab:"]', (e) => e.map((x) => x.dataset.k));
      for (const t of tabs.slice(1)) {
        await page.click(`[data-k="${t}"]`);
        await look(`分頁 ${t.slice(4)}`);
        await codes();
        await keep(t.slice(4));
      }
      const miss = Object.keys(job.buttons ?? {}).filter((c) => !drawn.has(c) && !NOT_DRAWN.has(c) && !(c === 'B31' && (job.held ?? []).length));
      if (miss.length) r.bad.push(`${name} #${id}（${kind}）：沒地方按 ${miss}`);
      await page.keyboard.press('Escape');
      if (await page.locator('.drawer').count()) await page.keyboard.press('Escape');
    }
    if (compare) compared += await revisions(page, fx, panels, r);
    if (compare && !compared) r.bad.push(`${name}：一件都沒比到分頁與按鈕`);
    await finish(p, r);
    return r;
  }

  // 不是工作的那幾件：排法那排右邊的〔系統通知〕〔收尾〕打開，步驟表換新版、系統通知、剩下的事都在說明裡看完、按完。
  async function others(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const at = `其他要處理的事 寬 ${width}`;
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`${at}：${what}`); };
    const look = async (page, what) => {
      const { hscroll, csp, findings } = await measure(page, MIN_PX);
      if (hscroll) r.bad.push(`${at} ${what}：橫向捲動`);
      for (const c of csp) r.bad.push(`${at} ${what}：安全設定攔截 ${c}`);
      // 手機寬度的三顆排法只剩圖示、字收成 0（名字在 aria-label），不算字太小。
      for (const f of findings.filter((x) => !(width < 640 && x.detail === '0px')).slice(0, 5)) r.bad.push(`${at} ${what}：${f.type === 'small' ? '字太小' : '對比不夠'} ${f.label} ${f.detail}`);
      const wide = await page.evaluate(() => [...document.querySelectorAll('.drawer, .cards, .sb, .dfoot, .sb .row, .wb, .sb .btn')].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.className));
      ok(!wide.length, `${what}：字超出框 ${wide}`);
      // 同一列的按鈕（〔做好了〕〔不用做〕〔帶我討論〕這種）不能疊在一起。
      const piled = await page.evaluate(() => [...document.querySelectorAll('.drawer .acts, .drawer .wh')].filter((row) => {
        const rs = [...row.querySelectorAll('button')].filter((x) => x.getClientRects().length).map((x) => x.getBoundingClientRect());
        return rs.some((p, i) => rs.slice(i + 1).some((q) => p.left < q.right - 1 && q.left < p.right - 1 && p.top < q.bottom - 1 && q.top < p.bottom - 1));
      }).length);
      ok(!piled, `${what}：有 ${piled} 列按鈕疊在一起`);
      for (const f of await page.evaluate(layoutFaults)) ok(false, `${what}：${f}`);
      await snap(page, { path: join(out, `work-other-${what}-${width}.png`) });
    };
    const start = async (f) => {
      const box = {};
      const p = await openWork(b, width, f, { before: serve(box) });
      const sent = [];
      p.page.on('request', (q) => { if (q.url().includes('/api/press') && q.postDataJSON()?.action !== 'job_seen') sent.push(q.postDataJSON()); });
      await ready(p.page);
      const text = (sel) => p.page.locator(sel).first().innerText().catch(() => '');
      const press = async (sel) => { const n = sent.length; await p.page.locator(sel).first().click(); for (let i = 0; i < 60 && sent.length === n; i++) await p.page.waitForTimeout(50); await p.page.waitForTimeout(600); return sent[n]; };
      return { p, page: p.page, box, sent, text, press };
    };

    const a = await start('normal');
    ok((await a.text('[data-k="entry:notice"] .n')) === '2', '〔系統通知〕該寫 2 件');
    await a.page.click('[data-k="entry:notice"]');
    await a.page.waitForTimeout(400);
    ok((await a.page.locator('[data-rev]').count()) === 1 && (await a.page.locator('[data-report]').count()) === 1, '清單該有一份改版、一則通知');
    await look(a.page, '清單');
    // 改版報告：沒選完按不動、選做法、退回、新舊對照。
    await a.page.locator('[data-rev] [data-button="B10"]').click();
    await a.page.waitForSelector('[data-rev-job]');
    ok((await a.page.locator('.dfoot [data-button="B62"]').isDisabled()) && (await a.text('.dfoot')).includes('沒選做法'), '拿不準的還沒選，〔照這樣換〕該按不動、寫原因');
    await look(a.page, '改版');
    const pick = await a.press('[data-rev-job="422"] [data-button="B67"]');
    ok(pick?.action === 'upgrade_pick' && pick.input.job === 422 && pick.check.revision === 3, `選做法送的不對：${JSON.stringify(pick)}`);
    const back = await a.press('[data-rev-job="418"] [data-button="B61"]');
    ok(back?.action === 'upgrade_keep_old' && back.input.job === 418, `退回送的不對：${JSON.stringify(back)}`);
    await a.page.click('[data-k="tab:cells"]');
    ok((await a.page.locator('.cells ol').count()) === 2, '〔新舊對照〕該有兩欄');
    // 那份在別處處理掉了：退回清單，不留空白的說明。
    a.box.edit = (s) => { s.revisions = []; };
    await changed(a.page, a.box);
    ok((await a.text('.dh')) === '系統通知' && (await a.page.locator('[data-rev]').count()) === 0, '那份不在了該退回〔系統通知〕');
    // 系統通知：看全文、按看完了，退回清單寫得出剛才那則做完了。
    await a.page.locator('[data-report] button').first().click();
    // 全文打開才去抓，電腦忙時不只 400 毫秒。上限只防卡死，沒等到由下面那句報。
    await a.page.waitForFunction((t) => document.querySelector('.sb')?.innerText.includes(t), FULL_TEXT, { timeout: 10_000 }).catch(() => {});
    await a.page.waitForTimeout(400);
    ok((await a.text('.sb')).includes(FULL_TEXT), '〔看全文〕該看得到全文');
    await look(a.page, '通知');
    a.box.edit = (s) => { s.revisions = []; s.reports = s.reports.map((x) => (x.job === null ? { ...x, seen: true } : x)); };
    const seen = await a.press('.dfoot [data-button="B27"]');
    ok(seen?.action === 'notice_seen' && seen.check.report === 32, `看完了送的不對：${JSON.stringify(seen)}`);
    await changed(a.page, a.box);
    ok((await a.text('[data-told="report:32"]')).includes('完成') && (await a.text('.sb')).includes('沒有系統通知。'), '按完該退回清單、寫那則完成了、沒有系統通知');
    await a.page.keyboard.press('Escape');
    ok((await a.page.locator('.drawer').count()) === 0 && (await a.page.locator('[data-k="entry:notice"] .n').count()) === 0, 'Esc 該關掉；沒有要處理的，〔系統通知〕該沒有數字');
    ok((await a.page.evaluate(() => document.activeElement?.dataset.k)) === 'entry:notice', '關掉後焦點該回〔系統通知〕');
    await finish(a.p, r);

    // 〔收尾〕：排法那排右邊那顆，6＝3 件做完的結果加 3 件來源已經結束的剩事（603 身上那 3 件算在它的卡）。
    const w = await start('wrap-up');
    ok((await w.page.locator('[data-k="entry:notice"] .n').count()) === 0, '剩下的事算在〔收尾〕，〔系統通知〕不該有數字');
    ok((await w.text('[data-k="entry:wrap"]')).replace(/\s+/g, '') === '收尾6' && (await w.page.locator('[data-k="entry:wrap"].hot').count()) === 1, `〔收尾〕該寫 6、金色，現在寫「${await w.text('[data-k="entry:wrap"]')}」`);
    await look(w.page, '收尾入口');
    await w.page.click('[data-k="entry:wrap"]');
    await w.page.waitForTimeout(400);
    ok((await w.text('.dh')) === '收尾' && (await w.page.locator('.drawer [data-block]').count()) === 6 && (await w.page.locator('.drawer [data-done]').count()) === 3, '收尾該有 6 塊、列出 3 件做完的結果');
    ok((await w.page.locator('.drawer [data-block="1"] [data-done]').count()) === 1 && (await w.text('.drawer [data-block="1"] .wh')).includes('1 件結果、4 件剩下的事'), '結果該掛在它剩事所在的塊，標題寫幾件結果、幾件剩事');
    ok((await w.page.locator('.drawer [data-item="1"] [data-button="B98"]').count()) === 1 && (await w.page.locator('.drawer [data-item="2"] [data-button="B98"]').count()) === 0, '還沒變成工作的剩事該有〔做好了〕，變成工作的沒有');
    await w.page.locator('.auto summary').click();
    await look(w.page, '收尾');
    ok(!(await w.text('.auto')).includes('總表'), '這頁沒有總表，不該叫人去總表按');
    // 合併收不回來：第一下只問，第二下才送。
    await w.page.locator('.it [data-button="B24"]').click();
    await w.page.waitForTimeout(700);
    ok(w.sent.length === 0 && (await w.text('.it [data-button="B24"]')).includes('確定'), '合併第一下該只問');
    const merge = await w.press('.it [data-button="B24"]');
    ok(merge?.job === 611 && merge.button === 'B24', `合併送的不對：${JSON.stringify(merge)}`);
    const took = await w.press('.gl [data-button="B81"]');
    ok(took?.action === 'leftover_take_back' && took.check.leftover === 17, `拿回來送的不對：${JSON.stringify(took)}`);
    await w.page.locator('.auto button.crumb').first().click();
    await w.page.waitForTimeout(400);
    ok((await w.page.locator('.drawer[data-job]').count()) === 1, '點名字該打開那件的說明');
    await w.page.keyboard.press('Escape');
    await w.page.click('[data-k="entry:wrap"]');
    await w.page.locator('.drawer [data-item="7"][data-button="B99"]').waitFor();
    // 〔不用做〕：送出那件的件號，成功後那列不見、收尾最上面寫結果；那塊空了，它的結果改照專案放。
    w.box.edit = (s) => { for (const b of s.wrap_up.blocks) b.items = b.items.filter((x) => x.id !== 7); s.wrap_up.blocks = s.wrap_up.blocks.filter((b) => b.items.length); };
    const drop = await w.press('.drawer [data-item="7"][data-button="B99"]');
    ok(drop?.action === 'leftover_drop' && drop.check.leftover === 7, `不用做送的不對：${JSON.stringify(drop)}`);
    await changed(w.page, w.box);
    ok((await w.page.locator('.drawer li[data-item="7"]').count()) === 0 && (await w.text('.drawer .took')).endsWith('記成不用做'), `按完那列該不見、最上面寫記成不用做（602 早就結束了，不寫走完了），現在寫「${await w.text('.drawer .took')}」`);
    ok((await w.page.locator('.drawer [data-block="4"] [data-done="602"]').count()) === 1, '那塊空了，它的結果該改掛到剩事所在的下一塊');
    await w.page.evaluate(() => { document.querySelector('.drawer .cards').scrollTop = 0; });
    await look(w.page, '收尾按完');
    // 〔看完了〕：送那件工作的編號，成功後那件結果不再列、最上面寫看完了。
    w.box.edit = (s) => { s.wrap_up.done = s.wrap_up.done.filter((d) => d.job.id !== 601); };
    const looked = await w.press('.drawer [data-done="601"] [data-button="B100"]');
    ok(looked?.action === 'result_seen' && looked.check.job === 601 && looked.job === null, `看完了送的不對：${JSON.stringify(looked)}`);
    await changed(w.page, w.box);
    ok((await w.page.locator('.drawer [data-done="601"]').count()) === 0 && (await w.text('.drawer .took')).endsWith('看完了，收掉'), `按完那件結果該不見、最上面寫看完了，現在寫「${await w.text('.drawer .took')}」`);
    await w.page.click('[data-k="bar:big"]');
    ok(await w.page.locator('.drawer.wide').waitFor({ timeout: 5000 }).then(() => true, () => false), '〔展開〕該變整頁');
    await look(w.page, '收尾展開');
    await w.page.click('[data-k="bar:big"]');
    await w.page.click('[data-k="bar:close"]');
    ok((await w.page.evaluate(() => document.activeElement?.dataset.k)) === 'entry:wrap', '關掉後焦點該回〔收尾〕');
    await finish(w.p, r);
    // 沒配對：按不動、有地方輸入配對碼。
    const u = await start('unpaired');
    await u.page.click('[data-k="entry:notice"]');
    await u.page.waitForTimeout(300);
    ok((await u.page.locator('[data-report] [data-button="B27"]').isDisabled()) && (await u.page.locator('.drawer [data-k="to-pair"]').count()) === 1, '沒配對該按不動、有〔輸入配對碼〕');
    await finish(u.p, r);
    return r;
  }

  // 討論停在看 AI 的回覆（示意圖「交看法」那張）：一句結論、要你回的題。四種樣子各拍一張：有題還沒選、選了一部分、換了一版正在重抓、這次沒有題。
  // 選項不先點好；〔全部照建議〕只點起來、什麼都不送；〔談完了〕旁原本那句還在，有題時後面多一句。
  async function opining(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const at = `交看法 寬 ${width}`;
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`${at}：${what}`); };
    let empty = false;
    // 「正在重抓」那張：這件換一版、面板先不回，重抓期間選項與按鈕該按不動；拍完再放行。
    let stall = false;
    let held = null;
    const box = {};
    const sent = [];
    const p = await openWork(b, width, 'review', {
      before: async (page) => {
        await serve(box)(page);
        page.on('request', (q) => { if (q.url().includes('/api/press') && q.postDataJSON()?.action !== 'job_seen') sent.push(q.postDataJSON()); });
        // 「這次沒有題」那張：同一件的面板內容拿掉題目。
        await page.route('**/api/panel?*', async (q) => {
          if (new URL(q.request().url()).searchParams.get('job') !== '460') return q.fallback();
          if (stall) { held = q; return; }
          if (!empty) return q.fallback();
          const res = await refetch(q);
          if (!res) return;
          const json = await res.json();
          json.panel.summary.opinion.questions = [];
          await q.fulfill({ response: res, json });
        });
      },
    });
    const { page } = p;
    await ready(page);
    const text = (sel) => page.locator(sel).first().innerText().catch(() => '');
    const open = async () => {
      while (await page.locator('.fold-h[aria-expanded="false"]').count()) await page.locator('.fold-h[aria-expanded="false"]').first().click();
      await page.locator('#main [data-id="460"]').click();
      // 秒數只防卡死：等看法那塊畫出來；沒等到由下面的檢查報
      await page.locator('.drawer .opn').waitFor({ timeout: 8000 }).catch(() => {});
      // 秒數只防卡死：等抽屜滑進來的過場做完再量、再拍
      await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'), null, { timeout: 5000 }).catch(() => {});
    };
    const look = async (what) => {
      const { hscroll, csp, findings } = await measure(page, MIN_PX);
      if (hscroll) r.bad.push(`${at} ${what}：橫向捲動`);
      for (const c of csp) r.bad.push(`${at} ${what}：安全設定攔截 ${c}`);
      // 手機寬度的三顆排法只剩圖示、字收成 0（名字在 aria-label），不算字太小。
      for (const f of findings.filter((x) => !(width < 640 && x.detail === '0px')).slice(0, 5)) r.bad.push(`${at} ${what}：${f.type === 'small' ? '字太小' : '對比不夠'} ${f.label} ${f.detail}`);
      const wide = await page.evaluate(() => [...document.querySelectorAll('.drawer, .opn, .opn-q, .opn-f, .opn-o')].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.className));
      ok(!wide.length, `${what}：字超出框 ${wide}`);
      for (const f of await page.evaluate(layoutFaults)) ok(false, `${what}：${f}`);
      await page.locator('.drawer .opn').scrollIntoViewIfNeeded().catch(() => {});
      await snap(page, { path: join(out, `work-opinion-${what}-${width}.png`) });
    };

    await open();
    ok((await page.locator('.drawer .opn').count()) === 1, '停在看 AI 的回覆、有看法時該畫那一塊');
    ok((await text('.opn h4')) === '先不換搜尋引擎，在現在的搜尋上補錯字容錯', `一句結論寫的是「${await text('.opn h4')}」`);
    ok((await text('.opn header p')).includes('有 2 題要你回。沒回不算同意'), '該寫幾題要你回、沒回不算同意');
    ok((await page.locator('.opn-o[aria-checked="true"]').count()) === 0, '選項不該先點好');
    ok(await page.locator('[data-k="opn:send"]').isDisabled(), '一題都沒選、框也空時〔送出選的〕該按不動');
    const note = await text('.drawer');
    ok(note.includes('這一版的 2 題還沒從這裡送出') && note.includes('要算數先按〔送出選的〕'), '〔談完了〕旁該多一句幾題還沒送出');
    await look('有題');
    await page.locator('[data-k="opn:0:yes"]').click();
    // 秒數只防卡死：等底下那句改成選了 1 題；沒等到由下一句報
    await page.locator('.opn-f span', { hasText: '選了 1 題' }).waitFor({ timeout: 5000 }).catch(() => {});
    ok((await text('.opn-f span')) === '選了 1 題，共 2 題' && !(await page.locator('[data-k="opn:send"]').isDisabled()), '選了一題該寫選了 1 題、〔送出選的〕按得動');
    await look('選了一部分');
    await page.locator('[data-k="opn:all"]').click();
    // 秒數只防卡死：等兩題都點起來；沒等到由下一句報
    await page.waitForFunction(() => document.querySelectorAll('.opn-o[aria-checked="true"]').length === 2, null, { timeout: 5000 }).catch(() => {});
    // 秒數證明沒發生：〔全部照建議〕按完不會送出任何一筆。700 毫秒：真的送出時，本機假後端的 request 事件幾十毫秒內就到，留十倍以上餘裕
    await page.waitForTimeout(700);
    ok((await page.locator('.opn-o[aria-checked="true"]').count()) === 2 && sent.length === 0, `〔全部照建議〕該只點起來兩題、不送出（送了 ${sent.length} 筆）`);
    stall = true;
    box.edit = (s) => { const j = s.jobs.find((x) => x.id === 460); if (j) j.version += 1; };
    await changed(page, box);
    // 秒數只防卡死：等重抓開始、按鈕停用；沒等到由下一句報
    await page.waitForFunction(() => document.querySelector('[data-k="opn:send"]')?.disabled, null, { timeout: 5000 }).catch(() => {});
    const stuck = await page.evaluate(() => ['opn:send', 'opn:all', 'opn:0:yes'].filter((k) => !document.querySelector(`[data-k="${k}"]`)?.disabled));
    ok(!stuck.length, `重抓中該按不動：${stuck}`);
    // 滑到已選的選項上：外框照舊是選了的顏色，不變回沒選的
    await page.locator('[data-k="opn:0:yes"]').hover();
    const edge = await page.locator('[data-k="opn:0:yes"]').evaluate((e) => getComputedStyle(e).borderTopColor);
    ok(edge === 'rgb(141, 116, 68)', `重抓中滑到已選的選項，外框該維持選了的顏色（現在 ${edge}）`);
    await look('重抓中');
    await page.mouse.move(0, 0);
    stall = false;
    box.edit = null;
    if (held) { const res = await refetch(held); if (res) await held.fulfill({ response: res }); held = null; }
    await page.keyboard.press('Escape');
    if (await page.locator('.drawer').count()) await page.keyboard.press('Escape');
    empty = true;
    await open();
    ok((await text('.opn header p')) === '這次沒有要你決定的。', '沒有題時該寫這次沒有要你決定的');
    ok((await page.locator('[data-k="opn:send"], [data-k="opn:all"]').count()) === 0, '沒有題時兩顆按鈕不該出現');
    ok(!(await text('.drawer')).includes('還沒從這裡送出'), '沒有題時〔談完了〕旁不該多那句');
    await look('沒有題');
    await finish(p, r);
    return r;
  }

  // 底下超過 10 件的小條：窄畫面每段看得到、字跟旁邊一樣大，頁頂那排頁名的樣子不受影響。
  // 說明欄原地攤開的兩顆（看被擋了什麼、看每一條）：鍵盤按完焦點留在那顆。
  async function panelFix(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const at = `小條與攤開鈕 寬 ${width}`;
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`${at}：${what}`); };
    const box = { edit(s) { const j = s.jobs.find((x) => x.id === 435); if (j) j.children = { done: 96, cancelled: 1, total: 100 }; } };
    const p = await openWork(b, width, 'normal', {
      before: async (page) => {
        await serve(box)(page);
        // 〔看每一條〕只在完成條件全達到時出現：假資料的 416 改成全達到。
        await page.route('**/api/panel?*', async (q) => {
          if (new URL(q.request().url()).searchParams.get('job') !== '416') return q.fallback();
          const res = await refetch(q);
          if (!res) return;
          const json = await res.json();
          for (const item of json.panel.criteria.items) item.verdict = 'met';
          await q.fulfill({ response: res, json });
        });
      },
    });
    const { page } = p;
    await ready(page);
    const open = async (sel, want) => {
      await page.locator(sel).click();
      // 秒數只防卡死：等那塊畫出來、抽屜滑進來的過場做完；沒等到由下面的檢查報
      await page.locator(want).first().waitFor({ timeout: 8000 }).catch(() => {});
      await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'), null, { timeout: 5000 }).catch(() => {});
    };

    await open('#main .lead[data-id="435"]', '#drawer .kids .p5 i');
    const bar = await page.evaluate(() => {
      const kids = document.querySelector('#drawer .kids');
      if (!kids) return null;
      const value = kids.closest('.v');
      const name = document.querySelector('.names a.pg');
      return {
        cells: [...kids.querySelectorAll('.p5 i')].map((e) => e.getBoundingClientRect().width),
        gaps: [...kids.querySelectorAll('.p5 i + i')].map((e) => e.getBoundingClientRect().left - e.previousElementSibling.getBoundingClientRect().right),
        bar: kids.querySelector('.p5').getBoundingClientRect().width,
        over: kids.querySelector('.pn').getBoundingClientRect().right - value.getBoundingClientRect().right,
        words: getComputedStyle(kids.querySelector('.pn')).fontSize,
        around: getComputedStyle(value).fontSize,
        name: [getComputedStyle(name).fontSize, getComputedStyle(name).whiteSpace, name.getBoundingClientRect().height],
      };
    });
    ok(!!bar, '指揮線的說明欄該有底下工作的小條');
    if (bar) {
      const [done, ...rest] = bar.cells;
      ok(bar.cells.length === 3 && bar.cells.every((w) => w >= 6) && rest.every((w) => done > w * 5), `小條三段每段至少 6px、做完那段最長，現在 ${bar.cells.map((w) => w.toFixed(1))}`);
      // 放棄那格的 class 叫 no，跟欄頭編號的 .no 撞名，沒蓋掉會多 7px 空隙。
      ok(bar.gaps.every((g) => Math.abs(g - 3) <= 0.5), `小條各段之間都隔 3px，現在 ${bar.gaps.map((g) => g.toFixed(1))}`);
      ok(Math.abs(bar.bar - 120) <= 1, `小條總寬該是 120px，現在 ${bar.bar.toFixed(1)}`);
      ok(bar.over <= 1, `件數超出那一格 ${bar.over.toFixed(1)}px`);
      ok(bar.words === bar.around, `件數的字該跟旁邊一樣大（${bar.around}），現在 ${bar.words}`);
      const [size, wrap, height] = bar.name;
      ok(size === '18px' && wrap === 'nowrap' && height >= 36, `頁頂頁名該照舊 18px、不換行、至少 36px 高，現在 ${bar.name}`);
    }
    // 截圖前把要看的那塊捲到中間（按鈕貼著底邊時，攤開的清單在畫面外），滑鼠移開、不截到滑過去的樣子。
    const shot = async (loc, name) => {
      await page.mouse.move(0, 0);
      await loc.evaluate((e) => e.scrollIntoView({ block: 'center' })).catch(() => {});
      await snap(page, { path: join(out, `work-panel-fix-${name}-${width}.png`) });
    };
    await shot(page.locator('#drawer .kids'), 'kids');

    // 原地攤開的兩顆：鍵盤按 Enter 攤開、再按收起，焦點都還在那顆（重畫後找得回來）。
    const toggles = async (id, sel, name) => {
      await page.keyboard.press('Escape');
      if (await page.locator('.drawer').count()) await page.keyboard.press('Escape');
      await open(`#main [data-id="${id}"]`, sel);
      const btn = page.locator(sel);
      ok((await btn.count()) === 1, `#${id} 該有〔${name}〕`);
      if ((await btn.count()) !== 1) return;
      await btn.focus();
      for (const [state, word] of [['true', '攤開'], ['false', '收起']]) {
        await page.keyboard.press('Enter');
        // 秒數只防卡死：等重畫完；沒等到由下面兩句報
        await page.waitForFunction(([s, v]) => document.querySelector(s)?.getAttribute('aria-expanded') === v, [sel, state], { timeout: 5000 }).catch(() => {});
        ok((await btn.getAttribute('aria-expanded')) === state, `〔${name}〕按 Enter 該${word}`);
        ok(await btn.evaluate((e) => e === document.activeElement), `〔${name}〕${word}之後焦點該留在那顆`);
        if (state === 'true') await shot(btn, `${id}`);
      }
    };
    await toggles(418, '#drawer [data-denied="toggle"]', '看被擋了什麼');
    await toggles(416, '#drawer [data-crit="toggle"]', '看每一條');
    await finish(p, r);
    return r;
  }

  // 〔還沒開成工作的事〕：入口件數、按了滑出照專案分組，記一句、劃掉、三天內拿回來，清單跟著變；〔帶我討論〕複製那組那句；
  // 〔開成工作〕打開填好的〔新增工作〕表、送出帶 note、那條不見；展開、關掉焦點回入口；沒配對按不動。
  async function noting(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const at = `還沒開成工作的事 寬 ${width}`;
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`${at}：${what}`); };
    const look = async (page, what) => {
      await page.mouse.move(0, 0);
      // 秒數只防卡死：等滑進來、箭頭轉向這些過場做完再量
      await page.waitForFunction(() => !document.getAnimations().some((x) => x.playState === 'running'), null, { timeout: 5_000 }).catch(() => {});
      const { hscroll, csp, findings } = await measure(page, MIN_PX);
      if (hscroll) r.bad.push(`${at} ${what}：橫向捲動`);
      for (const c of csp) r.bad.push(`${at} ${what}：安全設定攔截 ${c}`);
      for (const f of findings.filter((x) => !(width < 640 && x.detail === '0px')).slice(0, 5)) r.bad.push(`${at} ${what}：${f.type === 'small' ? '字太小' : '對比不夠'} ${f.label} ${f.detail}`);
      const wide = await page.evaluate(() => [...document.querySelectorAll('.drawer, .cards, .sb, .nt-add, .nt-g, .nt-h, .nt-g li, .nt-g .btn')].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.className || e.tagName));
      ok(!wide.length, `${what}：字超出框 ${wide}`);
      const piled = await page.evaluate(() => [...document.querySelectorAll('.nt-in, .nt-h, .nt-g li')].filter((row) => {
        const rs = [...row.querySelectorAll('button, input, select')].filter((x) => x.getClientRects().length).map((x) => x.getBoundingClientRect());
        return rs.some((p, i) => rs.slice(i + 1).some((q) => p.left < q.right - 1 && q.left < p.right - 1 && p.top < q.bottom - 1 && q.top < p.bottom - 1));
      }).length);
      ok(!piled, `${what}：有 ${piled} 列的格子或按鈕疊在一起`);
      for (const f of await page.evaluate(layoutFaults)) ok(false, `${what}：${f}`);
      await snap(page, { path: join(out, `work-notes-${what}-${width}.png`) });
    };
    const box = {};
    const made = (await loadFx('normal')).snapshot.jobs.find((j) => j.project === 'findmybook');
    const p = await openWork(b, width, 'normal', { before: serve(box) });
    const { page } = p;
    const sent = [];
    // 後端那側照送出的改清單：記一句加在最前面、劃掉移到最近劃掉的、拿回來移回去。
    let cur = null;
    box.edit = (s) => { if (!cur) cur = { notes: s.notes, dropped: s.notes_dropped }; s.notes = cur.notes; s.notes_dropped = cur.dropped; };
    await page.route('**/api/press*', async (route) => {
      const body = route.request().postDataJSON();
      if (!['B01', 'B48', 'B92'].includes(body.button)) return route.continue();
      sent.push(body);
      const id = body.input?.note;
      // 〔開成工作〕送的 B92：那條離開清單，回一件假資料裡本來就有的工作，畫面照平常打開它。
      if (body.button === 'B92') { cur.notes = cur.notes.filter((n) => n.id !== id); return route.fulfill({ json: { format: 4, ok: true, job: made } }); }
      const one = (list) => list.find((n) => n.id === id);
      if (body.action === 'note_add') cur.notes = [{ id: 60 + sent.length, source: 'mine', text: body.input.text, title: null, project: body.input.project ?? null, at: Date.now(), stream: null, guess: null, buttons: { B48: { can: true } } }, ...cur.notes];
      if (body.action === 'note_delete') { const n = one(cur.notes); cur.notes = cur.notes.filter((x) => x !== n); cur.dropped = [{ id, text: n.text, title: n.title, project: n.project, at: n.at, dropped_at: Date.now(), buttons: { B48: { can: true } } }, ...cur.dropped]; }
      if (body.action === 'note_restore') { const n = one(cur.dropped); cur.dropped = cur.dropped.filter((x) => x !== n); cur.notes = [{ id, source: 'mine', text: n.text, title: n.title, project: n.project, at: n.at, stream: null, guess: null, buttons: { B48: { can: true } } }, ...cur.notes]; }
      await route.fulfill({ json: { format: 4, ok: true, job: null } });
    });
    await ready(page);
    const text = (sel) => page.locator(sel).first().innerText().catch(() => '');
    const count = (sel) => page.locator(sel).count();
    // 按一顆、等最上面那句換成這次的結果（整包重抓完才寫得出「完成」）；回送出的那筆。
    const press = async (sel) => {
      const n = sent.length;
      const was = await text('.nt-res');
      await page.locator(sel).first().click();
      // 秒數只防卡死：等結果句換成這一次的
      await page.waitForFunction((old) => { const t = document.querySelector('.nt-res')?.textContent ?? ''; return t !== old && /完成|沒成功|不收/.test(t); }, was, { timeout: 10_000 }).catch(() => {});
      return sent[n];
    };
    const group = (name) => `.nt-g[data-group="${name}"]`;
    const firstLine = (name) => text(`${group(name)} .nt-body > ul li .wt b`);
    const expanded = (name) => page.locator(`${group(name)} .nt-fold`).getAttribute('aria-expanded');

    ok((await text('[data-k="entry:notes"]')).replace(/\s+/g, '') === '還沒開成工作的事3' && (await count('[data-k="entry:notes"].hot')) === 0, `入口該寫 3、不是金色，現在寫「${await text('[data-k="entry:notes"]')}」`);
    await look(page, '入口');
    await page.click('[data-k="entry:notes"]');
    await page.locator('.drawer[data-other="notes"]').waitFor({ timeout: 5000 }).catch(() => {});
    ok((await text('.dh')) === '還沒開成工作的事', '按了該從右邊滑出〔還沒開成工作的事〕');
    ok(JSON.stringify(await page.$$eval('.nt-g:not(.nt-gone)', (els) => els.map((e) => [e.dataset.group, e.querySelector('.nt-fold').getAttribute('aria-expanded')]))) === JSON.stringify([['findmybook', 'false'], ['foreman', 'false'], ['vfa', 'false']]), '該照專案分三組、看全部時每組都收著');
    ok((await text(`${group('dropped')} .nt-fold`)).replace(/\s+/g, '') === '最近劃掉的1條', '最下面該有「最近劃掉的 1 條」');
    await look(page, '清單');
    // 〔帶我討論〕：收著也按得到，複製那組那一句，按鈕旁寫已複製；不送後端。
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
    await page.click('[data-k="note:talk:findmybook"]');
    // 秒數只防卡死：等按鈕旁那句寫出來
    await page.waitForFunction(() => document.querySelector('.res[data-copied="note:findmybook"]')?.textContent.includes('已複製'), null, { timeout: 5_000 }).catch(() => {});
    const talked = await page.evaluate(() => navigator.clipboard.readText()).catch(() => '');
    ok((await text('.res[data-copied="note:findmybook"]')) === '已複製，貼到新對話' && talked.includes("note discuss --project 'findmybook'") && sent.length === 0, `〔帶我討論〕該複製那組那一句、旁邊寫已複製，現在複製「${talked}」`);
    await page.click(`${group('findmybook')} .nt-fold`);
    ok((await expanded('findmybook')) === 'true', '按組頭該攤開那組');
    await look(page, '帶我討論');

    // 沒寫字不送。
    await page.click('[data-k="note:add"]');
    // 秒數只防卡死：等原因那句寫出來
    await page.waitForFunction(() => document.querySelector('.nt-res')?.textContent.includes('先寫一句'), null, { timeout: 5_000 }).catch(() => {});
    ok(sent.length === 0 && (await text('.nt-res')).includes('先寫一句'), '沒寫字按〔記下〕不該送、要寫原因');
    // 記一句放在 vfa：送 B01，那組攤開、最上面是剛記的。
    await page.fill('[data-draft="note:text"]', '入口的條碼貼紙磨損了');
    await page.selectOption('[data-draft="note:project"]', 'vfa');
    const add = await press('[data-k="note:add"]');
    ok(add?.action === 'note_add' && add.job === null && JSON.stringify(add.input) === JSON.stringify({ text: '入口的條碼貼紙磨損了', project: 'vfa' }), `記下送的不對：${JSON.stringify(add)}`);
    ok((await text('.nt-res')).includes('完成：記下了「入口的條碼貼紙磨損了」（vfa）'), `記下後最上面該寫結果，現在寫「${await text('.nt-res')}」`);
    // 秒數只防卡死：記下後那組攤開是整包重抓完、再畫一次才有
    await page.waitForFunction((sel) => document.querySelector(sel)?.getAttribute('aria-expanded') === 'true', `${group('vfa')} .nt-fold`, { timeout: 5_000 }).catch(() => {});
    ok((await expanded('vfa')) === 'true' && (await firstLine('vfa')) === '入口的條碼貼紙磨損了', '記下後 vfa 那組該攤開、最上面是剛記的');
    ok((await page.inputValue('[data-draft="note:text"]')) === '' && (await text('[data-k="entry:notes"] .n')) === '4', '記下後輸入格該清空、入口該寫 4');
    await look(page, '記下後');
    // 劃掉：那條從組裡不見，最近劃掉的多一條。
    const id = sent.length + 60;
    const drop = await press(`${group('vfa')} [data-button="B48"][data-note="${id}"]`);
    ok(drop?.action === 'note_delete' && drop.input.note === id, `劃掉送的不對：${JSON.stringify(drop)}`);
    ok((await count(`.nt-g:not(.nt-gone) li[data-note="${id}"]`)) === 0 && (await text(`${group('dropped')} .nt-fold`)).replace(/\s+/g, '') === '最近劃掉的2條' && (await text('.nt-res')).includes('劃掉了'), '劃掉後那條該不見、最近劃掉的變 2 條、最上面寫劃掉了');
    // 拿回來：回到 vfa 那組。
    await page.locator(`${group('dropped')} .nt-fold`).click();
    const back = await press(`${group('dropped')} [data-button="B48"][data-note="${id}"]`);
    ok(back?.action === 'note_restore' && back.input.note === id, `拿回來送的不對：${JSON.stringify(back)}`);
    ok((await count(`${group('vfa')} li[data-note="${id}"]`)) === 1 && (await text('.nt-res')).includes('拿回來了'), '拿回來後該回到 vfa 那組、最上面寫拿回來了');
    await look(page, '拿回來後');
    // 不分專案：不帶 project。
    await page.fill('[data-draft="note:text"]', '週報格式再想想');
    await page.selectOption('[data-draft="note:project"]', { label: '不分專案' });
    const none = await press('[data-k="note:add"]');
    ok(none?.action === 'note_add' && JSON.stringify(none.input) === JSON.stringify({ text: '週報格式再想想' }), `不分專案不該帶 project：${JSON.stringify(none)}`);
    ok((await page.locator('.nt-g:not(.nt-gone)').last().getAttribute('data-group')) === '不分專案', '不分專案那組該排最後');
    // 展開變整頁、關掉焦點回入口。
    await page.click('[data-k="bar:big"]');
    ok(await page.locator('.drawer.wide').waitFor({ timeout: 5000 }).then(() => true, () => false), '〔展開〕該變整頁');
    await look(page, '展開');
    await page.click('[data-k="bar:big"]');
    await page.click('[data-k="bar:close"]');
    ok((await count('.drawer')) === 0 && (await page.evaluate(() => document.activeElement?.dataset.k)) === 'entry:notes', '關掉後焦點該回〔還沒開成工作的事〕');
    // 〔開成工作〕：打開填好那條的〔新增工作〕表；送出帶 note，打開新的那件，那條從清單不見。
    await page.click('[data-k="entry:notes"]');
    await page.locator('.drawer[data-other="notes"]').waitFor({ timeout: 5000 }).catch(() => {});
    const nid = Number(await page.locator(`${group('findmybook')} li[data-note]`).first().getAttribute('data-note'));
    const nline = await firstLine('findmybook');
    // 先從 foreman 那條開、按〔不連這條〕：說明那行不見、字留著；關掉再從 findmybook 那條開，表裡有別的字不直接蓋掉。
    await page.click(`${group('foreman')} .nt-fold`);
    const xid = await page.locator(`${group('foreman')} li[data-note]`).first().getAttribute('data-note');
    const xline = await firstLine('foreman');
    await page.click(`[data-k="note:open:${xid}"]`);
    await page.locator('dialog.nw[open]').waitFor({ timeout: 5000 }).catch(() => {});
    const noteSaid = () => page.locator('.nw-note').evaluate((e) => (e.hidden ? '' : e.textContent)).catch(() => '');
    ok((await noteSaid()).includes('這張是從記下的事開的') && (await page.inputValue('#nw-title')) === xline, '從 foreman 那條開該填好、寫從記下的事開的');
    await page.click('[data-k="new:note:unlink"]');
    ok((await noteSaid()) === '' && (await page.inputValue('#nw-title')) === xline, '按〔不連這條〕說明那行該不見、字留著');
    await page.click('dialog.nw [aria-label="關閉"]');
    await page.click(`[data-k="note:open:${nid}"]`);
    await page.locator('dialog.nw[open]').waitFor({ timeout: 5000 }).catch(() => {});
    ok((await noteSaid()).includes('表裡還有沒送出的字') && (await page.inputValue('#nw-title')) === xline, '表裡有別的字時不該蓋掉、要問換不換');
    await page.click('[data-k="new:note:keep"]');
    ok((await noteSaid()) === '' && (await page.inputValue('#nw-title')) === xline, '按〔保留原本的〕該收掉那行、字留著');
    await page.click('dialog.nw [aria-label="關閉"]');
    await page.click(`[data-k="note:open:${nid}"]`);
    await page.locator('dialog.nw[open]').waitFor({ timeout: 5000 }).catch(() => {});
    await page.click('[data-k="new:note:swap"]');
    ok((await page.inputValue('#nw-title')) === nline && (await page.inputValue('#nw-project')) === 'findmybook' && (await text('.nw-note')).includes('這張是從記下的事開的'), `〔開成工作〕該打開填好那條的表，現在標題「${await page.inputValue('#nw-title').catch(() => '')}」`);
    await page.locator('.nw-type', { hasText: '功能開發' }).click();
    await lookNew(page, r, at, '開成工作', width);
    // 表開著時那條被別處處理掉（AI 劃掉、另一個分頁開成別件）：連結留著、寫明不在清單上了，不自己拿掉（拿掉了接著送出就多開一件）。
    const kept = cur.notes.find((n) => n.id === nid);
    cur.notes = cur.notes.filter((n) => n !== kept);
    await changed(page, box);
    ok((await noteSaid()).includes('已經不在清單上了') && (await count('[data-k="new:note:unlink"]')) === 1, `那條被別處處理掉時該寫不在清單上了、留〔不連這條〕，現在寫「${await noteSaid()}」`);
    await lookNew(page, r, at, '連的那條不在清單上', width);
    // 那條又回來（例如劃掉後拿回來）：照樣連著，送出帶 note。
    cur.notes = [kept, ...cur.notes];
    await changed(page, box);
    ok((await noteSaid()).includes('這張是從記下的事開的'), '那條回來後該照樣連著');
    await page.click('[data-k="new:hold"]');
    await page.waitForSelector(`.drawer[data-job="${made.id}"]`, { timeout: 5000 }).catch(() => {});
    const opened = sent.at(-1);
    ok(opened?.button === 'B92' && opened.input.note === nid && opened.input.start === false && (await count('dialog.nw')) === 0 && (await count(`.drawer[data-job="${made.id}"]`)) === 1, `送出該帶 note、關掉表、打開新的那件：${JSON.stringify(opened)}`);
    // 真的後端寫完會發整頁的通知（清單少一條），這裡的假回應沒有：照那樣通知一次，整包重抓。
    await changed(page, box);
    // 新那件的說明在手機寬度蓋滿整頁：先關掉再打開清單。
    await page.click('[data-k="bar:close"]');
    await page.click('[data-k="entry:notes"]');
    await page.locator('.drawer[data-other="notes"]').waitFor({ timeout: 5000 }).catch(() => {});
    ok((await count(`.nt-g:not(.nt-gone) li[data-note="${nid}"]`)) === 0, '開成工作的那條該從清單不見');
    await finish(p, r);

    // 沒配對：輸入格與按鈕都按不動。
    const u = await openWork(b, width, 'unpaired');
    await ready(u.page);
    await u.page.click('[data-k="entry:notes"]');
    await u.page.locator('.drawer[data-other="notes"]').waitFor({ timeout: 5000 }).catch(() => {});
    ok((await u.page.locator('[data-k="note:add"]').isDisabled()) && (await u.page.locator('[data-draft="note:text"]').isDisabled()) && (await u.page.locator('.drawer [data-k="to-pair"]').count()) === 1, '沒配對該按不動、有〔輸入配對碼〕');
    await finish(u, r);
    return r;
  }

  // 小事清單與「剩下的事要你決定」那張卡；期望值都從 wrap-up.json 讀得到。
  async function small(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`小事清單 寬 ${width}：${what}`); };
    const look = async (page, at) => {
      await page.mouse.move(0, 0);
      await page.waitForTimeout(400);
      const { hscroll, csp, findings } = await measure(page, MIN_PX);
      ok(await page.$$eval('#small:not([hidden]) :is(h3, p, li, b)', (els) => els.every((x) => parseFloat(getComputedStyle(x).fontSize) >= 14)), `${at}：清單的字小於 14px`);
      for (const f of [...(hscroll ? ['橫向捲動'] : []), ...csp, ...findings.filter((x) => x.detail !== '0px').slice(0, 5).map((x) => `${x.label} ${x.detail}`), ...await page.evaluate(layoutFaults)]) ok(false, `${at}：${f}`);
      await snap(page, { path: join(out, `work-small-${at}-${width}.png`) });
    };
    const box = {};
    const p = await openWork(b, width, 'wrap-up', { before: serve(box) });
    const { page } = p;
    await ready(page);
    const shown = (sel) => page.locator(sel).isVisible();
    const text = async (sel) => ((await page.locator(sel).count()) ? page.locator(sel).first().innerText() : '');

    const cross = await page.evaluate(() => {
      const range = document.createRange();
      range.selectNodeContents(document.querySelector('h1'));
      const [a, c] = [range.getBoundingClientRect(), document.querySelector('.search').getBoundingClientRect()];
      return a.right > c.left && c.right > a.left && a.bottom > c.top && c.bottom > a.top;
    });
    ok(!cross, '搜尋框蓋到標題');
    const [l, e] = [await page.locator('#small-btn').boundingBox(), await page.locator('#corner').boundingBox()];
    ok(l.x + l.width <= e.x, '〔小事清單〕疊到〔已結束〕');

    await page.click('#small-btn');
    const parts = await page.$$eval('#small section', (els) => els.map((s) => [s.querySelector('h3').textContent, s.querySelector('.way').textContent, [...s.querySelectorAll('li')].map((x) => x.textContent)]));
    const wait = '還差 1 件湊滿三件，或放滿三天（12/25（五））就開成一件工作';
    ok(JSON.stringify(parts) === JSON.stringify([
      ['findmybook', '在 #615 一起做', ['週報信裡的店名用簡稱#601 發現的', '平面圖說明的舊連結打不開#602 發現的']],
      ['findmybook', wait, ['收藏頁的空白說明少一句#603、#601 發現的', 'README 補一句怎麼匯出#602 發現的']],
      ['foreman', '等前一批合併：工作 #615', ['說明文件的步驟編號跳號#601 發現的']],
    ]), `清單寫的不對：${JSON.stringify(parts)}`);
    await look(page, '清單');
    // 開著時資料變了跟著更新，焦點留在同一顆。
    await page.focus('[data-k="small:7:602"]');
    box.edit = (s) => { s.chores = s.chores.filter((c) => c.id !== 3); s.chores[0].what = '換過的字'; };
    await changed(page, box);
    ok((await text('#small')).includes('換過的字') && !(await text('#small')).includes('週報信'), '清單變了，開著的框該跟著更新');
    ok((await page.evaluate(() => document.activeElement?.dataset?.k)) === 'small:7:602', '更新後焦點該留在同一顆編號');
    // 三種收法，與〔已結束〕只開一個。
    await page.keyboard.press('Escape');
    ok(!(await shown('#small')), 'Esc 該收起來');
    await page.click('#small-btn');
    await page.click('h1');
    ok(!(await shown('#small')), '點外面該收起來');
    await page.click('#corner');
    await page.click('#small-btn');
    ok((await shown('#small')) && !(await shown('#ended')), '開小事清單時，已結束該收起來');
    await page.click('#corner');
    ok(!(await shown('#small')) && (await shown('#ended')), '開已結束時，小事清單該收起來');
    await page.click('#small-btn');
    await page.click('#small .way .lk');
    ok(!(await shown('#small')) && (await page.getAttribute('.drawer', 'data-job')) === '615', '點一起做的編號該打開那件、收起清單');
    await page.waitForTimeout(400);
    await page.keyboard.press('Escape');
    await page.click('#small-btn');
    await page.click('[data-k="small:4:603"]');
    ok((await page.getAttribute('.drawer', 'data-job')) === '603', '點發現的編號該打開那件');

    // 603：剩 3 件要決定的算在它身上，〔收尾〕只算 3 件結果與來源已經結束的那 3 件；頁尾不算剩事。
    ok((await text('#main [data-id="603"]')).includes('剩 3 件事要你決定') && (await text('[data-k="entry:wrap"] .n')) === '6' && !(await page.locator('[data-k="entry:notice"] .n').count()), `卡片該寫剩 3 件、〔收尾〕6 件、〔系統通知〕沒有數字，現在〔收尾〕寫「${await text('[data-k="entry:wrap"]')}」`);
    ok((await text('.now-h')).includes('剩 3 件事要你決定') && (await text('[data-row="todo"]')).includes('決定剩下的 3 件事'), '點開也該寫需要你處理');
    ok((await text('.sb')).includes('還有 11 件剩下的事沒處理，其中 3 件要你決定'), '同一張說明的兩個數字該講得出關係');
    await look(page, '要你決定');
    await page.click('[data-k="left"]');
    ok((await text('.dh')) === '收尾' && (await page.locator('.drawer [data-block]').count()) === 6, '〔看剩下的事〕該打開〔收尾〕');
    await page.waitForTimeout(400);
    await page.keyboard.press('Escape');

    box.edit = (s) => { s.chores = []; };
    await changed(page, box);
    await page.click('#small-btn');
    ok((await text('#small')).includes('現在沒有。'), '沒有小事時該寫說明');
    await look(page, '空的');
    box.edit = (s) => { delete s.chores; };
    await changed(page, box);
    ok(!(await shown('#small-btn')) && !(await shown('#small')), '後端沒給這一欄，入口與框都不該在');
    await finish(p, r);
    return r;
  }

  // 注音選到一半收到新資料：那一格不能被換掉，選完字不多不少，之後照樣更新。
  async function picking(b) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`選字：${what}`); };
    const run = async (where, p, box, sel, title) => {
      const { page } = p;
      const el = page.locator(sel).first();
      await el.click();
      await page.keyboard.type('abc');
      const cdp = await page.context().newCDPSession(page);
      const compose = (t) => cdp.send('Input.imeSetComposition', { text: t, selectionStart: t.length, selectionEnd: t.length });
      await compose('ㄋㄧ');
      const mark = await el.elementHandle();
      box.edit = (s) => { for (const j of s.jobs) { j.version = (j.version ?? 0) + 1; j.title += '＋新'; if (j.card?.name) j.card.name += '＋新'; } };
      await changed(page, box);
      ok(await mark.evaluate((x) => x.isConnected && document.activeElement === x), `${where}：選到一半那一格被換掉了`);
      ok(!(await page.locator(title).first().innerText()).includes('＋新'), `${where}：選到一半不該重畫`);
      await compose('ㄋㄧˇ');
      await cdp.send('Input.insertText', { text: '你' });
      // 等到補上更新才比字，沒等到下面那句會報。上限要比 hold.js 的保險短，不然選完沒馬上補、由保險補的也會算過。
      await page.waitForFunction((t) => document.querySelector(t)?.innerText.includes('＋新'), title, { timeout: LONGEST_MS / 2 }).catch(() => {});
      const got = await page.locator(sel).first().inputValue();
      ok(got === 'abc你', `${where}：該是「abc你」，現在「${got}」`);
      ok((await page.locator(title).first().innerText()).includes('＋新'), `${where}：選完該補上更新`);
      await finish(p, r);
    };
    const box = {};
    const p = await openWork(b, 1200, 'normal', { before: serve(box) });
    await ready(p.page);
    await p.page.click('#main [data-id="412"]');
    await p.page.waitForSelector('[data-k="pop:revise"]');
    await p.page.click('[data-k="pop:revise"]');
    // 看沒打開過的那張卡：打開的那件會送「已看過」，假後端把那次回應整件疊回來，機器慢時標題一直是舊的。
    await run('新面板〔要求修改〕', p, box, '.p-revise textarea', '#main [data-id="418"]');
    // 原本的首頁走同一支 hold.js。
    const old = {};
    const q = await openPage(b, 1200, `${base.replace(/work\.html$/, '')}index.html?f=normal&job=418`, { before: serve(old) });
    await q.page.waitForSelector('#panel [data-tab="chat"]');
    await q.page.click('#panel [data-tab="chat"]');
    await run('原本的首頁〔對話〕', q, old, '#panel textarea[data-draft="chat:418"]', '#board [data-job="418"]');
    return r;
  }

  // 新的、看過還沒回、停了幾天：按著〔需要你處理〕點開一件連按〔下一件〕，走過每一件新的；開著時記成看過也不跳走，
  // 關掉才移到看過還沒回、件數才變；開好沒人動過的看過就回到等待中。三種排法都量切字、截圖 work-turns-*.png。
  // 後端記看過（B78）在這裡演：收到就記下那件，下一包帶著 seen_at。
  async function turns(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`新舊（寬 ${width}）：${what}`); };
    const { snapshot, now } = await loadFx('normal');
    const want = expected(snapshot, now);
    const DAY = 86_400_000;
    const stall = want.open.find((j) => j.state === 'working' && j.ai?.running === true && !j.ai?.retry && !j.ai?.blocked);
    const marked = new Map();
    const box = {
      edit: (s) => {
        for (const j of s.jobs) {
          if (marked.has(j.id)) j.seen_at = marked.get(j.id);
          if (j.id === stall?.id) Object.assign(j, { changed_at: now - 2 * DAY - 60_000, ai: { ...j.ai, last_output_at: now - 2 * DAY - 60_000, run_started_at: null } });
        }
      },
    };
    const sent = [];
    const p = await openWork(b, width, 'normal', {
      before: async (page) => {
        await serve(box)(page);
        await page.route('**/api/press*', async (route) => {
          const body = route.request().postDataJSON();
          if (body?.action !== 'job_seen') return route.fallback();
          sent.push(body.job);
          marked.set(body.job, now);
          await route.fulfill({ json: { format: 4, ok: true, job: null } });
        });
      },
    });
    const { page } = p;
    await ready(page);
    const count = (sel) => page.locator(sel).count();
    const text = async (sel) => ((await count(sel)) ? page.locator(sel).first().innerText() : null);
    const num = async (sel) => Number(await text(sel));
    const N = want.fresh.length + want.freshLeads.length;
    const S = want.seen.length + want.seenLeads.length;
    ok(N > 2 && S > 0 && want.untouched.length > 0 && !!stall, `假資料該有好幾件新的、看過的、開好沒人動過的、在跑的，現在 ${N}、${S}、${want.untouched.length}、${stall?.id}`);
    ok((await num('.needbtn .n')) === N && (await num('#only-seen .n')) === S, `兩顆按鈕該是 ${N}、${S}`);
    ok((await count('#main .card.is-new')) === want.fresh.length && (await count('#main .card.is-new .newb')) === want.fresh.length, '新的卡該亮金框、名稱前寫〔新〕');
    ok((await text(`#main [data-id="${want.seen[0]?.id}"] .seen`))?.includes('看過還沒回'), '看過的卡該寫看過還沒回');
    ok((await text(`#main [data-id="${stall?.id}"]`))?.includes('停了 2 天，沒有進展'), '滿 24 小時沒動靜該寫停了幾天');
    await measureAll(page, `新舊 寬 ${width}`, r, { shot: `turns-${width}`, narrow: width < 600 });
    await page.evaluate(() => scrollTo(0, 0));
    await snap(page, { path: join(out, `work-turns-${width}-top.png`) });

    // 按著〔需要你處理〕點開第一件，一路按〔下一件〕。
    await page.click('#only-need');
    const first = await page.locator('#main [data-id]').first().getAttribute('data-id');
    await page.locator('#main [data-id]').first().click();
    const went = [first];
    for (let i = 0; i < 40 && (await count('[data-k="bar:next"]:not([disabled])')); i++) {
      await page.click('[data-k="bar:next"]');
      went.push(await page.getAttribute('.drawer', 'data-job'));
    }
    const all = [...want.fresh, ...want.freshLeads].map((j) => String(j.id)).sort();
    ok([...went].sort().join() === all.join(), `連按〔下一件〕該走過每一件新的（${all.length} 件），走了 ${went}`);
    // 秒數只防卡死：等每一件新的都送出〔看過這件〕（B78）；沒等到就記一條錯。
    for (const end = Date.now() + 20_000; new Set(sent).size < all.length && Date.now() < end; ) await page.waitForTimeout(50);
    ok(all.every((id) => sent.includes(Number(id))), `每一件新的都該送出看過，送了 ${sent}`);
    await changed(page, box);
    ok((await num('.needbtn .n')) === N && (await count('#main .is-new')) === N, '詳細面板開著時，看過的件數與位置都不該變');
    // 離開那件有兩條路：關掉，或換到不是工作的面板（排法那排右邊的〔系統通知〕）；兩種寬度各走一條。
    if (width < 600) await page.click('[data-k="bar:close"]');
    else {
      // 說明開著時排法那排被遮罩蓋住，滑鼠點不到；用鍵盤 Tab 過去還按得到，這裡直接觸發那顆。
      await page.evaluate(() => document.querySelector('[data-k="entry:notice"]').click());
      ok((await count('.drawer[data-job]')) === 0 && (await count('.drawer[data-other="notice"]')) === 1, '按〔系統通知〕該換到那份清單');
    }
    const back = want.fresh.filter((j) => !want.untouched.includes(j)).length + want.freshLeads.length;
    ok((await num('.needbtn .n')) === 0 && (await num('#only-seen .n')) === S + back, `關掉後新的該是 0、看過還沒回該是 ${S + back}`);
    ok((await text('#main .empty')) === '現在沒有要你處理的工作。', '新的都看過了，該寫沒有要你處理的');
    if (width >= 600) await page.click('[data-k="bar:close"]');
    await page.click('#only-seen');
    ok((await count('#main .card.is-seen')) === S - want.seenLeads.length + want.fresh.filter((j) => !want.untouched.includes(j)).length, '看過還沒回該列出每張看過的卡');
    await page.click('#only-seen');
    while (await count('.fold-h[aria-expanded="false"]')) await page.locator('.fold-h[aria-expanded="false"]').first().click();
    for (const j of want.untouched) ok((await count(`#main .f-wait [data-id="${j.id}"]`)) === 1, `開好沒人動過的 #${j.id} 看過後該回到等待中`);
    await finish(p, r);
    return r;
  }

  // 搜尋清單的版面：開著時量字級、對比、切字，清單不碰標題、搜尋框、〔新增工作〕，也不超出畫面；截圖 work-find-*.png。
  async function finding(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`搜尋清單 寬 ${width}：${what}`); };
    // 其中一件改成等外部、原因很長：狀態字再長，名稱欄也不能被擠掉。
    const why = '等廠商回信確認第二批樣品的包裝尺寸與價格，之後再一起排進下個月的進貨計畫';
    const box = { edit: (s) => { for (const j of s.jobs) if (j.title.includes('書目') && j.place === 'this_week' && j.state === 'working') { j.card = { ...(j.card ?? {}), wait: { kind: 'outside', what: why } }; break; } } };
    const p = await openWork(b, width, 'normal', { before: serve(box) });
    const { page } = p;
    await ready(page);
    for (const [what, q] of [['list', '書目'], ['none', '對不到任何工作的字'], ['long', 'x'.repeat(120)]]) {
      await page.fill('#search', q);
      await page.mouse.move(0, 0);
      await page.waitForSelector('#find:not([hidden])');
      const { hscroll, csp, findings } = await measure(page, MIN_PX);
      for (const f of [...(hscroll ? ['橫向捲動'] : []), ...csp, ...findings.filter((x) => x.detail !== '0px').slice(0, 5).map((x) => `${x.label} ${x.detail}`), ...await page.evaluate(layoutFaults)]) ok(false, `${what}：${f}`);
      const hit = await page.evaluate(() => {
        const f = document.getElementById('find').getBoundingClientRect();
        const cross = (e) => { const c = e?.getBoundingClientRect(); return c && c.width && f.right > c.left && c.right > f.left && f.bottom > c.top && c.bottom > f.top; };
        const range = document.createRange();
        range.selectNodeContents(document.querySelector('h1'));
        return [...(f.left < 0 || f.right > innerWidth || f.bottom > innerHeight ? ['超出畫面'] : []),
          ...[['標題', range], ['搜尋框', document.querySelector('.search')], ['〔新增工作〕', document.getElementById('new-open')]].filter(([, e]) => cross(e)).map(([n]) => `碰到${n}`)];
      });
      for (const h of hit) ok(false, `${what}：${h}`);
      if (what === 'list') {
        ok(await page.$$eval('#find .fst', (els, w) => els.some((e) => e.textContent.includes(w)), why), 'list：該有那件原因很長的等待中');
        const narrow = await page.$$eval('#find .fnm', (els) => Math.min(...els.map((e) => e.getBoundingClientRect().width)));
        ok(narrow >= 160, `list：狀態字很長時名稱欄只剩 ${Math.round(narrow)}px`);
      }
      r.n++;
      await snap(page, { path: join(out, `work-find-${what}-${width}.png`) });
    }
    await finish(p, r);
    return r;
  }

  // 從原本首頁搬過來的：最上面的提醒寫全文、〔複製〕、頁尾額度、不重新整理也跟著變、重新整理後記得上次的排法與篩選。
  async function moved(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const at = `搬過來的 寬 ${width}`;
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`${at}：${what}`); };
    const trouble = (await loadFx('trouble')).snapshot;
    const partial = (await loadFx('partial')).snapshot;
    const box = { edit: (s) => { s.accounts = structuredClone(partial.accounts); } };
    const p = await openWork(b, width, 'trouble', { before: serve(box) });
    const { page } = p;
    const count = (sel) => page.locator(sel).count();
    const text = async (sel) => ((await count(sel)) ? page.locator(sel).first().innerText() : null);
    await ready(page);
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
    await changed(page, box);

    // 提醒：每則一塊，原文整段都在（不比整塊字數，只看原文在不在）；頁尾不再有提醒與件數。
    const shown = await page.$$eval('#alerts .alert[data-sys="health"] .at', (els) => els.map((e) => e.textContent));
    ok(shown.length === trouble.health.length && trouble.health.every((x, i) => shown[i]?.includes(x.raw)), `最上面每則提醒該寫全文，現在 ${shown.length} 則`);
    const foot = await text('#counts');
    ok(!/系統提醒|需要你處理|未結束/.test(foot), `頁尾不該再有提醒、需要你處理、未結束，現在「${foot}」`);
    // 〔複製〕複製整則。
    await page.locator('#alerts .alert[data-sys="health"] .go').first().click();
    const clip = await page.evaluate(() => navigator.clipboard.readText()).catch(() => '');
    ok(clip.includes(trouble.health[0].raw) && (await text('#alerts .alert[data-sys="health"] .go')) === '複製好了', `〔複製〕該複製整則、字換成複製好了，複製到「${clip.slice(0, 30)}」`);

    // 額度：每個帳號寫信箱（假資料寫的帳號名）、5 小時與 7 天各幾成；停了寫停到幾點。
    const quota = await text('#quota');
    ok(!!quota && partial.accounts.every((a) => quota.includes(a.account)) && quota.includes('5 小時用了 100%') && quota.includes('7 天用了 41%') && quota.includes('停到'), `頁尾該寫每個帳號的額度，現在「${quota}」`);
    ok(quota?.includes('重算') && !quota.includes('7 天用了 41%（'), '80% 以上才接重算時間');

    // 不重新整理也跟著變：一次只變一樣（提醒、額度各自守得住「跟上次一樣就不重畫」有沒有算進它）。
    // 假後端每次從原本那份假資料重套 box.edit，所以前一步的改動要一起帶著。
    const more = (s) => s.health.push({ raw: '新來的一則提醒', since: s.at });
    const alerts = () => count('#alerts .alert[data-sys="health"]');
    box.edit = (s) => { s.accounts = structuredClone(partial.accounts); more(s); };
    await changed(page, box);
    ok((await alerts()) === trouble.health.length + 1 && (await text('#quota'))?.includes('7 天用了 41%'), '後端只多一則提醒，不重新整理畫面也該多一塊');
    box.edit = (s) => { s.accounts = structuredClone(partial.accounts); s.accounts[0].usage[1].used = 42; more(s); };
    await changed(page, box);
    ok((await text('#quota'))?.includes('7 天用了 42%') && (await alerts()) === trouble.health.length + 1, '後端只改了額度，不重新整理頁尾也該跟著變');
    box.edit = (s) => { s.accounts = []; more(s); };
    await changed(page, box);
    ok((await count('#quota')) === 0, '沒有帳號資料時不畫額度');

    await measureAll(page, at, r, { shot: `moved-${width}`, narrow: width < 640 });

    // 記住：換排法、選專案、按〔需要你處理〕→ 重新整理 → 三樣都還在；清掉瀏覽器存的再重新整理回預設。
    await page.click('[data-go="3"]');
    const project = await page.locator('#scope .seg[data-k^="project:"]').nth(1).getAttribute('data-k');
    await page.click(`[data-k="${project}"]`);
    await page.reload();
    await ready(page);
    ok((await page.getAttribute('[data-go="3"]', 'aria-pressed')) === 'true' && (await page.getAttribute(`[data-k="${project}"]`, 'aria-pressed')) === 'true', '重新整理後該停在上次的排法與專案');
    await page.click('#only-need');
    await page.reload();
    await ready(page);
    ok((await page.getAttribute('#only-need', 'aria-pressed')) === 'true' && (await page.evaluate(() => document.body.dataset.l)) === '3', '重新整理後該還是只看需要你處理');
    await page.evaluate(() => localStorage.clear());
    await page.reload();
    await ready(page);
    ok((await page.getAttribute('[data-go="1"]', 'aria-pressed')) === 'true' && (await page.getAttribute('#only-need', 'aria-pressed')) === 'false' && (await page.getAttribute('[data-k="project:null"]', 'aria-pressed')) === 'true', '清掉瀏覽器存的再重新整理該回四欄堆疊、全部');
    // 存過的專案已經沒有工作：回到〔全部〕，不停在空的一頁。
    await page.evaluate(() => localStorage.setItem('foreman.work.view.v1:trouble', JSON.stringify({ layout: '2', pick: { project: '不存在的專案', turn: null, lead: null } })));
    await page.reload();
    await ready(page);
    ok((await page.getAttribute('[data-k="project:null"]', 'aria-pressed')) === 'true' && (await page.getAttribute('[data-go="2"]', 'aria-pressed')) === 'true', '存過的專案不在了該回到全部，排法照存的');
    await finish(p, r);
    return r;
  }

  // 右側說明（不是工作的那幾份）量版面再截圖：橫向捲動、字級、對比、切字；截圖 work-<name>-<寬>.png。
  const lookSide = async (page, r, at, width, name) => {
    await page.mouse.move(0, 0);
    // 等滑進來的過場做完再量。上限只防卡死，沒等到照量。
    await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'), null, { timeout: 5000 }).catch(() => {});
    const { hscroll, csp, findings } = await measure(page, MIN_PX);
    if (hscroll) r.bad.push(`${at}：橫向捲動`);
    for (const c of csp) r.bad.push(`${at}：安全設定攔截 ${c}`);
    // 手機寬度的三顆排法只剩圖示、字收成 0（名字在 aria-label），不算字太小。
    for (const f of findings.filter((x) => !(width < 640 && x.detail === '0px')).slice(0, 5)) r.bad.push(`${at}：${f.type === 'small' ? '字太小' : '對比不夠'} ${f.label} ${f.detail}`);
    for (const f of await page.evaluate(layoutFaults)) r.bad.push(`${at}：${f}`);
    r.n++;
    await snap(page, { path: join(out, `work-${name}-${width}.png`) });
  };
  // 假後端收到的按鈕送出（不含打開一件自動送的〔看過這件〕）；開頁後就記。
  const pressesOf = (page) => {
    const sent = [];
    page.on('request', (q) => {
      if (q.method() !== 'POST' || !new URL(q.url()).pathname.endsWith('/api/press')) return;
      const body = q.postDataJSON();
      if (body?.action !== 'job_seen') sent.push(body);
    });
    return sent;
  };

  // 〔每日整理〕：原本首頁左欄那份搬到排法那排右邊。內容與按鈕照原本首頁的 lists.js 畫，向 /api/panel?digest=<日期> 要，
  // 按鈕送出的回覆照假資料 normal.json 的 replies（反應鈕、看過）。
  async function digesting(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const at = `每日整理 寬 ${width}`;
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`${at}：${what}`); };
    const { snapshot } = await loadFx('normal');
    const panels = await loadFx('panels/normal');
    const date = snapshot.digest.date;
    const day = panels.digests[date];
    const prev = day.days.find((d) => d !== date);
    const item = day.items.find((x) => x.reaction === null && x.buttons?.B49?.can);
    ok(snapshot.digest.seen === false && !!prev && !!item, `假資料的每日整理該還沒看過、有前一天、有一則沒按過反應的，現在 seen=${snapshot.digest.seen}、前一天 ${prev}、${item?.id}`);
    // 假資料有幾件「幾秒後送出」，到點頁面會重抓整包、重畫：拿掉，不然按完反應鈕沒重畫也會被那次重畫蓋過去。
    const still = (s) => { for (const j of s.jobs) j.held = []; };
    const box = { edit: still };
    const p = await openWork(b, width, 'normal', { before: serve(box) });
    const { page } = p;
    const sent = pressesOf(page);
    const count = (sel) => page.locator(sel).count();
    const text = async (sel) => ((await count(sel)) ? page.locator(sel).first().innerText() : null);
    // 現在的樣子：不等那個元素出現（getAttribute 會等到出現，等的途中頁面自己重畫會把沒重畫的蓋過去）。
    const attr = (sel, name) => page.evaluate(([x, n]) => document.querySelector(x)?.getAttribute(n) ?? null, [sel, name]);
    const btn = '[data-k="entry:digest"]';
    await ready(page);

    ok((await text(`${btn} .n`)) === '新' && (await count(`${btn}.hot`)) === 1, `還沒看過，〔每日整理〕該帶「新」、金色，現在寫「${await text(btn)}」`);
    // 打開：停在最新那天、至少畫出一則，畫出來就自動送一次看過。
    const seenSent = page.waitForRequest((q) => q.url().includes('/api/press') && q.postDataJSON()?.action === 'digest_seen', { timeout: 10_000 }).catch(() => null);
    const dayOf = (d) => page.waitForResponse((res) => res.url().includes(`/api/panel?digest=${d}`), { timeout: 10_000 }).catch(() => null);
    // 秒數只防卡死：抓回來當下就畫，平常幾十毫秒；上限放寬到 10 秒（電腦忙也夠），仍短於頁面每 30 秒自己重畫一次，沒重畫不會被那次蓋過去。
    const drawn = (id) => page.waitForSelector(`.drawer [data-row="digest:${id}"]`, { timeout: 10_000 }).catch(() => {});
    const first = dayOf(date);
    await page.click(btn);
    ok(!!(await first), `打開該向後端要 ${date} 那天`);
    await drawn(day.items[0].id);
    ok((await text('.dh')) === '每日整理' && (await attr(`[data-k="tab:${date}"]`, 'aria-selected')) === 'true', `打開該停在最新那天 ${date}`);
    ok((await count('.drawer [data-row^="digest:"]')) === day.items.length && !(await text('.drawer .sb'))?.includes('讀取中…'), `最新那天抓回來該畫出 ${day.items.length} 則、不再寫讀取中，現在 ${await count('.drawer [data-row^="digest:"]')} 則`);
    const seen = await seenSent;
    ok(seen?.postDataJSON()?.input?.date === date, `畫出來該送一次看過那天（digest_seen ${date}），送了 ${JSON.stringify(seen?.postDataJSON() ?? null)}`);
    await lookSide(page, r, at, width, 'digest');

    // 按一個反應鈕：送出後重抓那天、重畫；那顆換成按著，「讀取中…」不能留著。
    // 手上已經有那天的內容時重抓不寫「讀取中…」（views.js 的 loadingNow），抓回來沒重畫看得出來的是那顆還沒按著。
    const react = `.drawer [data-item="${item.id}-now"]`;
    ok((await attr(react, 'aria-pressed')) === 'false', '還沒按的反應鈕該是沒按著');
    // 送出成功後頁面重抓那天（/api/panel?digest=）；抓回來當下就該重畫。
    const refetched = page.waitForResponse((res) => res.url().includes('/api/panel?digest='), { timeout: 10_000 }).catch(() => null);
    await page.click(react);
    ok(!!(await refetched), '按完反應鈕該重抓那天的內容');
    // 上限只防卡死，理由同上面的 drawn。
    await page.waitForFunction((sel) => !document.querySelector('.drawer .sb')?.innerText.includes('讀取中…') && document.querySelector(sel)?.getAttribute('aria-pressed') === 'true', react, { timeout: 10_000 }).catch(() => {});
    const reacted = sent.filter((x) => x.action === 'digest_react');
    ok(reacted.length === 1 && reacted[0].input.item === item.id && reacted[0].input.reaction === 'now' && reacted[0].input.on === true, `反應鈕該送一次 digest_react ${item.id} now，送了 ${JSON.stringify(reacted)}`);
    ok(!(await text('.drawer .sb'))?.includes('讀取中…'), '按完反應鈕重抓回來，「讀取中…」該消失');
    ok((await attr(react, 'aria-pressed')) === 'true', '按完反應鈕，那顆該是按著');

    // 換到前一天：抓得到那天的內容。
    const before = dayOf(prev);
    await page.click(`[data-k="tab:${prev}"]`);
    const other = panels.digests[prev].items[0].id;
    ok(!!(await before), `換到 ${prev} 該向後端要那天`);
    await drawn(other);
    ok((await attr(`[data-k="tab:${prev}"]`, 'aria-selected')) === 'true' && (await count(`.drawer [data-row="digest:${other}"]`)) === 1 && (await count(`.drawer [data-row="digest:${item.id}"]`)) === 0 && !(await text('.drawer .sb'))?.includes('讀取中…'), `換到 ${prev} 該畫那天的內容、不再寫讀取中`);
    // 看過是照日期送的：同一天只送一次，換到的那天另送一次（同原本首頁）。
    const days = sent.filter((x) => x.action === 'digest_seen').map((x) => x.input?.date);
    ok(days.filter((d) => d === date).length === 1 && days.length === new Set(days).size, `同一天的看過只該送一次，送了 ${days}`);

    // Esc 關掉，焦點回〔每日整理〕。
    await page.keyboard.press('Escape');
    ok((await count('.drawer')) === 0 && (await page.evaluate(() => document.activeElement?.dataset.k)) === 'entry:digest', 'Esc 該關掉，焦點回〔每日整理〕');
    // 送過看過，頁面每次抓整包都把那天疊成看過（source.js 的 applyLists），開著時就重抓、重畫過了：關掉時「新」已經不在。
    ok((await count(`${btn} .n`)) === 0 && (await count(`${btn}.hot`)) === 0, `送過看過之後「新」該不見，現在寫「${await text(btn)}」`);
    // 收著時來了沒看過的新一天（沒送過看過的日期，比假資料最新那天新）：每日整理只透過入口那顆算進「跟上次一樣就不重畫」，
    // 這一步守得住入口那顆有沒有算進去。
    const next = '2026-12-10';
    ok(next > date && !(next in panels.digests), `新的一天 ${next} 該比假資料最新那天 ${date} 新、假資料裡沒有`);
    box.edit = (s) => { still(s); s.digest = { ...s.digest, date: next, seen: false }; };
    await changed(page, box);
    ok((await text(`${btn} .n`)) === '新' && (await count(`${btn}.hot`)) === 1, `收著時來了沒看過的 ${next}，〔每日整理〕該重新帶「新」、金色，現在寫「${await text(btn)}」`);
    await finish(p, r);
    return r;
  }

  // 〔系統通知〕：件數是步驟表換新版加還沒看的系統通知；看過的那頁列回報裡看過的（新的在前）。
  async function notices(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const at = `系統通知 寬 ${width}`;
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`${at}：${what}`); };
    const { snapshot } = await loadFx('normal');
    const open = snapshot.reports.filter((x) => x.job === null && x.seen !== true);
    const n = snapshot.revisions.length + open.length;
    const seenIds = (reports) => reports.filter((x) => x.seen === true).sort((x, y) => y.at - x.at || x.id - y.id).map((x) => String(x.id));
    const [note] = open;
    ok(n > 0 && !!note && seenIds(snapshot.reports).length > 0, `假資料該有還沒看的系統通知與看過的回報，現在 ${n} 件、${seenIds(snapshot.reports)}`);
    // 假資料有幾件「幾秒後送出」，到點頁面會重抓整包：拿掉，不然電腦忙時那次重抓剛好落在改了 box.edit 之後、按〔看完了〕之前，那則先不見、按不到。
    const still = (s) => { for (const j of s.jobs) j.held = []; };
    const box = { edit: still };
    const p = await openWork(b, width, 'normal', { before: serve(box) });
    const { page } = p;
    const sent = pressesOf(page);
    const count = (sel) => page.locator(sel).count();
    const text = async (sel) => ((await count(sel)) ? page.locator(sel).first().innerText() : null);
    const rows = () => page.$$eval('.drawer [data-kind="seen"]', (els) => els.map((e) => e.dataset.report));
    const btn = '[data-k="entry:notice"]';
    await ready(page);

    ok((await text(`${btn} .n`)) === String(n) && (await count(`${btn}.hot`)) === 0, `〔系統通知〕該寫 ${n}（改版 ${snapshot.revisions.length} 加還沒看的通知 ${open.length}）、不金色，現在寫「${await text(btn)}」`);
    await page.click(btn);
    await page.waitForSelector('.drawer[data-other="notice"]');
    ok((await text('.dh')) === '系統通知' && (await text('[data-k="tab:sum"]')) === `還沒看 ${n}` && (await text('[data-k="tab:seen"]')) === '看過的', '標題該是系統通知，兩頁寫還沒看幾件、看過的');
    ok((await count(`.drawer [data-report="${note.id}"]`)) === 1 && (await count('.drawer [data-rev]')) === snapshot.revisions.length, '還沒看那頁該列出換新版與那則通知');
    await lookSide(page, r, at, width, 'notice');
    await page.click('[data-k="tab:seen"]');
    ok(JSON.stringify(await rows()) === JSON.stringify(seenIds(snapshot.reports)), `看過的那頁該照新到舊列 ${seenIds(snapshot.reports)}，現在 ${await rows()}`);

    // 〔看完了〕：後端記成看過，那則從還沒看移到看過的。
    await page.click('[data-k="tab:sum"]');
    box.edit = (s) => { still(s); s.reports = s.reports.map((x) => (x.id === note.id ? { ...x, seen: true } : x)); };
    const told = page.waitForRequest((q) => q.url().includes('/api/press') && q.postDataJSON()?.action === 'notice_seen', { timeout: 10_000 }).catch(() => null);
    const seenBtn = page.locator(`.drawer [data-report="${note.id}"] [data-button="B27"]`);
    // 按不到時寫出那顆的樣子（停用、字）與最上面的提醒（連不上時按鈕全停用），不在這裡卡死整段。
    await seenBtn.click({ timeout: 15_000 }).catch(async (e) => ok(false, `按不到〔看完了〕：${String(e?.message ?? e).split('\n')[0]}；那顆 ${await seenBtn.evaluate((el) => `停用=${el.disabled}、寫「${el.textContent}」`).catch(() => '不在')}；最上面「${await text('#alerts')}」`));
    await told;
    await changed(page, box);
    ok(sent.some((x) => x.action === 'notice_seen' && x.check?.report === note.id), `看完了該送 notice_seen ${note.id}，送了 ${JSON.stringify(sent)}`);
    ok((await count(`.drawer [data-report="${note.id}"]`)) === 0 && (await text(`${btn} .n`)) === String(n - 1), `看完了那則該離開還沒看，〔系統通知〕變 ${n - 1}`);
    await page.click('[data-k="tab:seen"]');
    const after = seenIds(snapshot.reports.map((x) => (x.id === note.id ? { ...x, seen: true } : x)));
    ok(JSON.stringify(await rows()) === JSON.stringify(after), `看完了那則該移到看過的，該是 ${after}，現在 ${await rows()}`);

    // 看過那則〔看全文〕，〔回清單〕回到看過的那頁。
    const [id] = after;
    await page.click(`.drawer [data-item="${id}-full"]`);
    await page.waitForSelector(`.drawer[data-other="seen:${id}"]`, { timeout: 10_000 }).catch(() => {});
    ok((await count(`.drawer[data-other="seen:${id}"]`)) === 1, `〔看全文〕該打開看過那則 ${id}`);
    await page.click('[data-k="bar:prev"]');
    ok((await count('.drawer[data-other="notice"]')) === 1 && (await page.getAttribute('[data-k="tab:seen"]', 'aria-selected')) === 'true', '〔回清單〕該回到系統通知的看過的那頁');

    // 開著看過那則時它從整包不見了（後端清掉舊回報）：退回系統通知、停在看過的那頁，不跳回還沒看。
    await page.click(`.drawer [data-item="${id}-full"]`);
    await page.waitForSelector(`.drawer[data-other="seen:${id}"]`, { timeout: 10_000 }).catch(() => {});
    box.edit = (s) => { still(s); s.reports = s.reports.filter((x) => String(x.id) !== id).map((x) => (x.id === note.id ? { ...x, seen: true } : x)); };
    await changed(page, box);
    ok((await count(`.drawer[data-other="seen:${id}"]`)) === 0 && (await count('.drawer[data-other="notice"]')) === 1 && (await page.getAttribute('[data-k="tab:seen"]', 'aria-selected')) === 'true', `開著的看過那則 ${id} 不見了，該退回系統通知的看過的那頁`);
    await page.keyboard.press('Escape');
    ok((await count('.drawer')) === 0 && (await page.evaluate(() => document.activeElement?.dataset.k)) === 'entry:notice', 'Esc 該關掉，焦點回〔系統通知〕');
    await finish(p, r);
    return r;
  }

  // 停下後另一個 AI 還在查原因（checking）：卡在執行中那區、轉圈、寫最晚幾點有結果，不算需要你處理；
  // 點開照樣有失敗卡（「另一個 AI」那列）與〔重試〕（B21）。卡與點開各量一次字級、對比、切字，各截一張 work-checking-*.png。
  async function checking(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const at = `另一個 AI 在查 寬 ${width}`;
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`${at}：${what}`); };
    const id = (await loadFx('trouble')).snapshot.jobs.find((j) => j.state === 'checking')?.id;
    if (!id) return { ...r, bad: [`${at}：trouble 找不到另一個 AI 在查的那件，重產情境了嗎`] };
    const p = await openWork(b, width, 'trouble');
    const { page } = p;
    await ready(page);
    while (await page.locator('.fold-h[aria-expanded="false"]').count()) await page.locator('.fold-h[aria-expanded="false"]').first().click();
    const look = async (what) => {
      await page.mouse.move(0, 0);
      // 秒數只防卡死：等顏色與位置的過場做完（頁面上沒有還在跑的動畫）再量；沒等到照量，由量到的報。
      await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'), null, { timeout: 5000 }).catch(() => {});
      const { hscroll, csp, findings } = await measure(page, MIN_PX);
      if (hscroll) r.bad.push(`${at} ${what}：橫向捲動`);
      for (const c of csp) r.bad.push(`${at} ${what}：安全設定攔截 ${c}`);
      for (const f of findings.filter((x) => !(width < 640 && x.detail === '0px')).slice(0, 5)) r.bad.push(`${at} ${what}：${f.type === 'small' ? '字太小' : '對比不夠'} ${f.label} ${f.detail}`);
      for (const f of await page.evaluate(layoutFaults)) ok(false, `${what}：${f}`);
      await snap(page, { path: join(out, `work-checking-${what}-${width}.png`) });
    };
    const card = page.locator(`#main [data-id="${id}"]`);
    const text = (await card.innerText().catch(() => '')).replace(/\s+/g, ' ');
    ok(text.includes('另一個 AI 在查停下的原因') && /最晚 \S+ 有結果/.test(text), `#${id} 的卡該寫在查與最晚幾點有結果，現在「${text.slice(0, 80)}」`);
    ok((await card.locator('.runl .spin').count()) === 1 && (await card.locator('.need').count()) === 0, `#${id} 的卡該在轉圈、不寫需要你處理`);
    const cut = await card.evaluate((el) => [...el.querySelectorAll('*')].filter((e) => e.getClientRects().length && e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflow !== 'visible').map((e) => e.className));
    ok(!cut.length, `#${id} 的卡有字被切到 ${cut}`);
    await card.scrollIntoViewIfNeeded();
    await look('card');
    await card.click();
    // 秒數只防卡死：等點開的內容畫出失敗卡「另一個 AI」那列；沒等到由下一句報。
    await page.waitForFunction(() => document.querySelector('.sb')?.innerText.includes('正在查原因'), null, { timeout: 10_000 }).catch(() => {});
    ok((await page.locator('.sb').innerText().catch(() => '')).includes('正在查原因'), '點開該有失敗卡「另一個 AI」那列（正在查原因）');
    ok((await page.locator('#drawer [data-button="B21"]').count()) > 0, '點開該有〔重試〕');
    await look('open');
    await finish(p, r);
    return r;
  }

  // 內文裡的產出檔名：點看法裡的檔名，切到〔產出〕顯示那個檔，〔回到清單〕照樣能用（假資料怎麼換見 web-check.mjs 的 fileRefRoutes）。
  async function fileRefs(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`內文點檔名 寬 ${width}：${what}`); };
    const p = await openWork(b, width, 'review', { before: (page) => fileRefRoutes(page) });
    const { page } = p;
    await ready(page);
    while (await page.locator('.fold-h[aria-expanded="false"]').count()) await page.locator('.fold-h[aria-expanded="false"]').first().click();
    await page.locator('#main [data-id="460"]').click();
    const ref = '.sb .fref[data-file="搜尋秒數.csv"]';
    // 秒數只防卡死：等點開的內容畫出來；沒等到由下一句報。
    const there = (sel) => page.waitForSelector(sel, { timeout: 10_000 }).then(() => true, () => false);
    ok(await there(ref), '看法裡沒有點得動的檔名');
    const look = async (what) => {
      await page.mouse.move(0, 0);
      await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'), null, { timeout: 5000 }).catch(() => {});
      const { hscroll, findings } = await measure(page, MIN_PX);
      ok(!hscroll, `${what}：橫向捲動`);
      for (const f of findings.filter((x) => !(width < 640 && x.detail === '0px')).slice(0, 5)) ok(false, `${what}：${f.type === 'small' ? '字太小' : '對比不夠'} ${f.label} ${f.detail}`);
      await snap(page, { path: join(out, `work-file-ref-${what}-${width}.png`) });
    };
    if (r.bad.length === 0) {
      await look('card');
      await page.click(ref);
      ok(await there('#wtab-outputs[aria-selected="true"]'), '點了沒切到〔產出〕');
      ok(await there('.sb button:has-text("回到清單")') && (await page.locator('.sb').innerText()).includes('首頁,1.9'), '沒顯示那個檔的內容');
      await look('open');
      await page.click('.sb button:has-text("回到清單")');
      ok(await there('.sb button[data-button="B65"]'), '按〔回到清單〕沒回到產出清單');
    }
    await finish(p, r);
    return r;
  }

  // 按兩下才送出的按鈕，按第一下之後不移位（用真的滑鼠座標按，量按鈕離頁頂與左邊的位置）。
  //   〔更多〕裡的〔放棄〕：視窗 845×900、845×480（浮框要自己捲）、390×640；底部先留著別顆「沒成功」那行字時再走一次。
  //   〔做到好〕：第一下前後每顆位置一樣、確認句四角點得到；做到好開著時〔停〕不蓋在〔開始〕〔做到好〕原本的位置上。
  //   〔更多〕裡的勾選框：勾上、取消勾第一下之後勾選框不動，理由很長時那塊捲得動；〔複製原文〕按了當下就寫「已複製原文」。
  // 按兩下之間：離第一下不到 CONFIRM_GAP_MS 的第二下算手滑不送，多撥 0.1 秒；要小於 ARM_MS，不然紅色那顆先自己收回。用假時鐘往前撥，不真的等。
  const GAP = CONFIRM_GAP_MS + 100;
  if (GAP >= ARM_MS) throw new Error(`按兩下的間隔 ${GAP} 要小於 ARM_MS ${ARM_MS}`);
  // 頁面時鐘停住，p.pass(ms) 往前撥：按兩下之間的間隔靠撥時鐘，不靠睡。
  const openAt = async (b, f, width, height, before = async () => {}) => {
    const p = await openWork(b, width, f, { before, clock: true });
    await p.page.setViewportSize({ width, height });
    await ready(p.page);
    let ms = await p.page.evaluate(() => Date.now());
    await setClock(p.page, ms);
    p.pass = (n = GAP) => setClock(p.page, (ms += n));
    while (await p.page.locator('.fold-h[aria-expanded="false"]').count()) await p.page.locator('.fold-h[aria-expanded="false"]').first().click();
    return p;
  };
  // 等畫面畫完兩格：按下去的重畫在這之前就做完了。
  const painted = (page) => page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
  // 秒數只防卡死：等 fn() 成立（確認框出現或收掉、按鈕字換掉、假後端收到）；沒等到照樣往下，由後面的檢查報。
  const until = async (page, fn, ms = 5000) => { for (const end = Date.now() + ms; !(await fn()) && Date.now() < end; ) await page.waitForTimeout(50); };
  const seeJob = async (page, id) => {
    await page.locator(`#main [data-id="${id}"]`).click();
    await page.waitForSelector('#drawer .drawer');
    // 秒數只防卡死：等滑進來的過場做完再量。
    await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'), null, { timeout: 5000 }).catch(() => {});
  };
  const spot = async (loc) => { const q = await loc.boundingBox(); return q ? [q.x, q.y, q.width, q.height].map(Math.round) : null; };
  const overlap = (a, c) => c[0] < a[0] + a[2] && c[0] + c[2] > a[0] && c[1] < a[1] + a[3] && c[1] + c[3] > a[1];

  async function stillDrop(b, width, height) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const drop = '#drawer [data-button="B23"]';
    for (const left of [false, true]) {
      const at = `〔放棄〕${width}×${height}${left ? '（上面留著別顆沒成功的字）' : ''}`;
      const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`按第一下不移位 ${at}：${what}`); return yes; };
      const p = await openAt(b, 'normal', width, height, (pg) => pg.route('**/api/press*', (q) => (left && q.request().postDataJSON()?.button === 'B57' ? q.fulfill({ json: { format: 4, ok: false, error: 'server', raw: '先前那顆沒成功' } }) : q.fallback())));
      const { page } = p;
      try {
        await seeJob(page, 470);
        if (left) {
          await page.click('#drawer [data-button="B57"]');
          ok(await page.waitForSelector('#drawer .res[data-result="bad"]', { timeout: 5000 }).then(() => true, () => false), '〔開始〕沒成功那行沒出現，這條等於沒驗');
        }
        const sent0 = p.presses.n;
        await page.click('[data-k="pop:more"]');
        await painted(page);
        await page.locator(drop).scrollIntoViewIfNeeded();
        const was = await spot(page.locator(drop));
        const mid = [was[0] + was[2] / 2, was[1] + was[3] / 2];
        const tops = [was[1]];
        const tap = async (go) => { await p.pass(); await go(); await page.waitForSelector(drop); await painted(page); tops.push((await spot(page.locator(drop)))[1]); };
        await tap(() => page.mouse.click(...mid));
        ok((await page.locator('#drawer .reason').count()) > 0, '按第一下沒跳出原因框');
        await tap(() => page.mouse.click(...mid));
        ok((await page.textContent('#drawer .dfoot')).includes('先寫一句原因再送'), '沒寫原因按第二下，沒看到「先寫一句原因再送」');
        await tap(() => page.click('#drawer .reason button:has-text("取消")'));
        await tap(() => page.mouse.click(...mid));
        ok(new Set(tops).size === 1, `按、空白再按、取消、再按，離頂端 ${tops.join('、')}，該都一樣`);
        ok(!(await page.textContent('#drawer .dfoot')).includes('先寫一句原因再送'), '取消後再按，還看得到上次的「先寫一句原因再送」');
        const under = await page.evaluate(([x, y]) => document.elementFromPoint(x, y)?.closest('[data-button]')?.textContent ?? document.elementFromPoint(x, y)?.className, mid);
        ok(under === '確定放棄？', `原地第二下按到的是「${under}」，該是〔確定放棄？〕`);
        ok(p.presses.n === sent0, `沒寫原因，假後端卻收到 ${p.presses.n - sent0} 次`);
        if (!left) await snap(page, { path: join(out, `work-still-drop-${width}x${height}.png`) });
      } catch (e) {
        ok(false, `走到一半停下：${String(e?.message ?? e).split('\n').slice(0, 3).join(' ')}`);
      }
      await finish(p, r);
    }
    return r;
  }

  async function stillThrough(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const at = `〔做到好〕寬 ${width}`;
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`按第一下不移位 ${at}：${what}`); return yes; };
    const all = (page) => page.$$eval('#drawer .acts :is([data-button],[data-k])', (els) => els.map((e) => { const q = e.getBoundingClientRect(); return [e.dataset.button ?? e.dataset.k, Math.round(q.left), Math.round(q.top), Math.round(q.width)]; }));
    for (const id of [470, 421, 414]) {
      const box = {};
      const p = await openAt(b, 'normal', width, 900, serve(box));
      const { page } = p;
      try {
        await seeJob(page, id);
        const b83 = page.locator('#drawer [data-button="B83"]');
        const before = await all(page);
        const sent0 = p.presses.n;
        const q = await spot(b83);
        await p.pass();
        await page.mouse.click(q[0] + q[2] / 2, q[1] + q[3] / 2);
        await until(page, async () => (await b83.textContent()) === '確定做到好？');
        await painted(page);
        ok((await b83.textContent()) === '確定做到好？', `${id} 按第一下沒變成〔確定做到好？〕`);
        const after = await all(page);
        ok(before.length > 1, `${id} 〔做到好〕前面一顆按鈕都沒量到，這條等於沒驗`);
        ok(JSON.stringify(after) === JSON.stringify(before), `${id} 按第一下前後位置不一樣：${JSON.stringify(before)} → ${JSON.stringify(after)}`);
        ok(p.presses.n === sent0, `${id} 按一下就送了`);
        // 確認句：四個角往內 2px 點下去都點到它，沒被切掉也沒被蓋住。
        const corners = await page.evaluate(() => {
          const due = document.querySelector('#drawer .fa .due.pop');
          if (!due) return null;
          const q = due.getBoundingClientRect();
          return [[q.left + 2, q.top + 2], [q.right - 2, q.top + 2], [q.left + 2, q.bottom - 2], [q.right - 2, q.bottom - 2]].filter(([x, y]) => !due.contains(document.elementFromPoint(x, y))).length;
        });
        ok(corners === 0, `${id} 確認句${corners === null ? '沒出現' : `有 ${corners} 個角點不到`}`);
        if (id === 421) {
          await snap(page, { path: join(out, `work-still-through-sure-${width}.png`) });
          // 做到好開著、子工作一起開始（〔開始〕不見）：〔停〕不能落在剛才〔開始〕〔做到好〕的位置。
          await page.keyboard.press('Escape');
          await seeJob(page, 421);
          const was = [await spot(page.locator('#drawer [data-button="B33"]')), await spot(b83)];
          box.edit = (s) => { const j = s.jobs.find((x) => x.id === 421); j.through = { at: s.at, stopped: null }; delete j.buttons.B33; j.version += 1; };
          await changed(page, box);
          ok((await page.locator('#drawer .acts .thru').count()) === 1, '做到好開著時沒寫「做到好中」，這條等於沒驗');
          const stop = await spot(b83);
          ok(stop && was.every((w) => w && !overlap(w, stop)), `做到好開著時〔停〕${JSON.stringify(stop)} 蓋到剛才〔開始〕〔做到好〕的位置 ${JSON.stringify(was)}`);
          await snap(page, { path: join(out, `work-still-through-on-${width}.png`) });
        }
      } catch (e) {
        ok(false, `${id} 走到一半停下：${String(e?.message ?? e).split('\n').slice(0, 3).join(' ')}`);
      }
      await finish(p, r);
    }
    return r;
  }

  async function stillChecks(b) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const long = '會改到結帳頁的金額，算錯顧客會付錯錢。'.repeat(40);
    const lengthen = (page) => page.route('**/api/panel*', async (q) => {
      const res = await refetch(q);
      if (!res) return;
      const body = await res.json();
      if (body.panel?.risk) body.panel.risk.why = long;
      await q.fulfill({ response: res, json: body });
    });
    // [名字, trouble 哪一件, 勾哪一格, 再點一下勾選框送幾次]：勾上那種再點一下就送；取消勾那種再點一下是收起。
    for (const [name, id, code, twice] of [['勾上〔檢查過了就自己合〕', 458, 'B25', 1], ['取消勾〔計畫寫好先停下〕理由很長', 470, 'B76', 0]]) {
      const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`按第一下不移位 ${name}：${what}`); return yes; };
      const p = await openAt(b, 'trouble', 845, 900, code === 'B76' ? lengthen : async () => {});
      const { page } = p;
      try {
        await seeJob(page, id);
        const box = page.locator(`#drawer input[data-button="${code}"]`);
        if (!(await box.isVisible().catch(() => false))) await page.click('[data-k="pop:more"]');
        // 改成低要等面板的風險讀到才按得動。
        await page.waitForFunction((s) => document.querySelector(s)?.disabled === false, `#drawer input[data-button="${code}"]`, { timeout: 10_000 }).catch(() => {});
        await box.scrollIntoViewIfNeeded();
        const was = await spot(box);
        const mid = [was[0] + was[2] / 2, was[1] + was[3] / 2];
        const sent0 = p.presses.n;
        const sure = '#drawer .r.over > .pop';
        await p.pass();
        await page.mouse.click(...mid);
        await until(page, async () => (await page.locator(sure).count()) === 1);
        await painted(page);
        ok((await page.locator(sure).count()) === 1, '按第一下沒跳出確認框');
        ok(JSON.stringify(await spot(box)) === JSON.stringify(was), `按第一下勾選框從 ${was} 移到 ${await spot(box)}`);
        // 確認框整個在浮框看得到的範圍裡、紅色那顆點得到。
        const seen = await page.evaluate((s) => {
          const e = document.querySelector(s);
          const o = e.closest('.dfoot>.pop').getBoundingClientRect();
          const q = e.getBoundingClientRect();
          const yes = e.querySelector('.confirm');
          const y = yes.getBoundingClientRect();
          return { inside: q.top >= o.top - 1 && q.bottom <= o.bottom + 1, hit: yes.contains(document.elementFromPoint(y.x + y.width / 2, y.y + y.height / 2)) };
        }, sure);
        ok(seen.inside, '確認框被〔更多〕框切掉');
        ok(seen.hit, '確認框裡紅色那顆點不到');
        if (code === 'B76') ok(await page.$eval(`${sure} .sure`, (e) => e.scrollHeight > e.clientHeight + 1 && getComputedStyle(e).overflowY === 'auto'), '理由很長，那塊字卻不能捲');
        await snap(page, { path: join(out, `work-still-${code}-845.png`) });
        await p.pass();
        await page.mouse.click(...mid);
        // 送出或收起之後確認框都會收掉；送出的那次再等假後端收到。
        await until(page, async () => (await page.locator(sure).count()) === 0 && p.presses.n - sent0 >= twice);
        ok(p.presses.n - sent0 === twice, `原地再點一下，假後端收到 ${p.presses.n - sent0} 次，該是 ${twice} 次`);
      } catch (e) {
        ok(false, `走到一半停下：${String(e?.message ?? e).split('\n').slice(0, 3).join(' ')}`);
      }
      await finish(p, r);
    }
    return r;
  }

  async function copyNow(b) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`按第一下不移位 複製原文：${what}`); return yes; };
    // 剪貼簿寫好時立一個旗子：等到它，再等畫完兩格就讀，不拿秒數判過不過（新面板每 30 秒自己重畫一次，等久了拿掉修法也會寫上字）。
    const p = await openAt(b, 'trouble', 845, 900, (pg) => pg.addInitScript(() => {
      const real = navigator.clipboard.writeText.bind(navigator.clipboard);
      navigator.clipboard.writeText = async (t) => { await real(t); window.__copied = true; };
    }));
    const { page } = p;
    try {
      await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
      await seeJob(page, 450);
      // 收在〔更多〕裡時先打開。
      if (!(await page.locator('#drawer [data-button="B75"]').isVisible().catch(() => false))) await page.click('[data-k="pop:more"]');
      await page.click('#drawer [data-button="B75"]');
      await until(page, () => page.evaluate(() => window.__copied === true), 20_000);
      ok(await page.evaluate(() => window.__copied === true), '剪貼簿一直沒寫好，這條等於沒驗');
      await painted(page);
      ok((await page.textContent('#drawer .dfoot')).includes('已複製原文'), '剪貼簿寫好、畫完之後還沒寫「已複製原文」');
    } catch (e) {
      ok(false, `走到一半停下：${String(e?.message ?? e).split('\n').slice(0, 3).join(' ')}`);
    }
    await finish(p, r);
    return r;
  }

  // 原本首頁 12-30 還在用的六樣，新面板各找得到一次。額度用有帳號的 normal；系統提醒另外塞一則。
  async function parity(b) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`原本首頁的六樣：${what}`); };
    const { snapshot } = await loadFx('normal');
    const raw = '備份沒做成，跑 `foreman backup --now` 再試一次';
    const box = { edit: (s) => { s.health = [{ raw, since: s.at }]; } };
    const p = await openWork(b, 1200, 'normal', { before: serve(box) });
    const { page } = p;
    const count = (sel) => page.locator(sel).count();
    const text = async (sel) => ((await count(sel)) ? page.locator(sel).first().innerText() : null);
    await ready(page);
    await changed(page, box);
    ok((await count('[data-k="entry:digest"]')) === 1, '每日整理：排法那排右邊該有〔每日整理〕');
    ok((await count('[data-k="entry:wrap"]')) === 1, '收尾與剛做完：排法那排右邊該有〔收尾〕');
    ok((await count('[data-k="entry:notice"]')) === 1, '系統通知：排法那排右邊該有〔系統通知〕');
    ok((await text('#alerts [data-sys="health"] .at'))?.includes(raw.replaceAll('`', '')), '系統提醒全文：最上面該寫整則提醒');
    const quota = await text('#quota');
    ok(snapshot.accounts.length > 0 && !!quota?.startsWith('額度') && snapshot.accounts.every((a) => quota.includes(a.account)), `帳號額度：頁尾該寫每個帳號的額度，現在「${quota}」`);
    await page.click('[data-k="entry:notice"]');
    await page.waitForSelector('.drawer[data-other="notice"]');
    ok((await count('.drawer [data-rev]')) === snapshot.revisions.length && snapshot.revisions.length > 0, '步驟表換新版：〔系統通知〕裡該列出改版報告');
    ok((await count('.drawer [data-report]')) > 0, '系統通知：〔系統通知〕裡該列出通知');
    await finish(p, r);
    return r;
  }

  // ---- 從原本首頁搬來的按鈕行為 ----

  // 〔系統通知〕裡的改版報告逐份打開：分頁是摘要與新舊對照、底部〔照這樣換〕照那份的按鈕、每件那張卡照它那件的按鈕，兩邊分開比。回比了幾份。
  async function revisions(page, fx, panels, r) {
    const revs = fx.snapshot.revisions ?? [];
    if (!revs.length) return 0;
    await page.click('[data-k="entry:notice"]');
    await page.waitForSelector('.drawer[data-other="notice"]');
    let n = 0;
    for (const rev of revs) {
      const at = `改版報告 ${rev.id}`;
      const own = panels?.revisions && Object.hasOwn(panels.revisions, String(rev.id)) ? panels.revisions[String(rev.id)] : null;
      await page.click(`.drawer [data-rev="${rev.id}"] [data-button="B10"]`);
      await page.waitForFunction((k) => { const d = document.querySelector(`.drawer[data-other="${k}"]`); return d && !d.textContent.includes('讀取中'); }, `rev:${rev.id}`).catch(() => r.bad.push(`${at}：打開後一直在讀取`));
      const got = await page.evaluate(readDrawer);
      r.n++;
      n++;
      if (!own) r.bad.push(`${at}：面板假資料沒有這份`);
      if (got.miss) r.bad.push(`${at}：說明寫「${got.miss}」`);
      if (!sameTabs(got.tabs, own ? ['sum', 'cells'] : ['sum'])) r.bad.push(`${at}：分頁是 [${got.tabs}]，該是 [sum,cells]`);
      if (!got.title.includes(`步驟表「${rev.title ?? rev.table}」換新版`)) r.bad.push(`${at}：標題是「${got.title}」`);
      r.bad.push(...buttonFaults(got.btns, own?.buttons ?? {}, fx, `${at} 底部`, (x) => x.code === 'B62').bad);
      for (const c of got.cards) r.bad.push(...buttonFaults(c.btns, (own?.items ?? []).find((it) => it.job === c.job)?.buttons ?? {}, fx, `${at} #${c.job} 那張`).bad);
      await page.click('[data-k="bar:prev"]');
      await page.waitForSelector('.drawer[data-other="notice"]');
    }
    await page.keyboard.press('Escape');
    return n;
  }

  // 沒有面板假資料的情境：點開第一張卡，連得上寫「拿不到這件的內容」、連不上寫「連不上」，都有〔再試一次〕。
  async function missing(b, name) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const fx = await loadFx(name);
    const p = await openWork(b, 1200, name, { expectNet: true });
    const { page } = p;
    page.setDefaultTimeout(8000);
    await ready(page);
    while (await page.locator('.fold-h[aria-expanded="false"]').count()) await page.locator('.fold-h[aria-expanded="false"]').first().click();
    const want = fx.transport === 'up' ? '拿不到這件的內容' : '連不上';
    await page.locator('#main [data-id]').first().click();
    await page.waitForFunction((w) => document.querySelector('#drawer .miss')?.textContent.includes(w), want, { timeout: 5000 }).catch(() => {});
    const got = await page.evaluate(readDrawer);
    r.n++;
    if (!(got?.miss ?? '').includes(want)) r.bad.push(`${name}：打開第一件，說明寫「${got?.miss}」，該有「${want}」`);
    if (!got?.retry) r.bad.push(`${name}：拿不到內容那行沒有〔再試一次〕`);
    await finish(p, r);
    return r;
  }

  // 送出結果那行：說明底部的 .res 出現成功或沒成功才讀。等不到回 null，由後面比的那句報。
  const resultOf = async (page) => {
    const sel = '#drawer .res[data-result="ok"], #drawer .res[data-result="bad"]';
    const got = await page.waitForSelector(sel, { timeout: 5000 }).then(() => true, () => false);
    return got ? page.locator(sel).first().textContent() : null;
  };
  // 打開一件、等內容讀完。開著別件的說明時先關掉：說明蓋住看板，點不到卡。
  const openJob = async (page, id) => {
    for (let i = 0; i < 4 && (await page.locator('#drawer .drawer').count()); i++) await page.keyboard.press('Escape');
    while (await page.locator('.fold-h[aria-expanded="false"]').count()) await page.locator('.fold-h[aria-expanded="false"]').first().click();
    await page.locator(`#main [data-id="${id}"]`).click();
    await page.waitForFunction(() => document.querySelector('#drawer .drawer') && !document.querySelector('#sheet-body')?.textContent.includes('讀取中')).catch(() => {});
  };

  // act-replies 的每一筆回應：每筆重新開頁，讓 api/press 直接回那筆原文，打開 421 按〔開始〕看說明底部的字。
  // 打開一件會自動送〔看過這件〕（job_seen），那筆不回假的回應。
  async function replies(b) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const fx = await loadFx('act-replies');
    const doc = await replyTextsFromDoc();
    for (const [i, x] of (fx.replies ?? []).entries()) {
      const kind = x.reply.ok === true ? 'ok' : x.reply.error === 'refused' ? `refused:${x.reply.reason}` : x.reply.error;
      const at = `每種回應第 ${i + 1} 筆（${kind}）`;
      const want = expectedReplyText(x.reply, doc);
      const p = await openWork(b, 1200, 'act-replies', { expectNet: true, before: (page) => page.route('**/api/press*', (q) => (q.request().postDataJSON()?.action === 'job_seen' ? q.fallback() : q.fulfill({ json: x.reply }))) });
      const { page } = p;
      page.setDefaultTimeout(8000);
      try {
        await ready(page);
        await openJob(page, 421);
        await page.click('#drawer [data-button="B33"]');
        const said = await resultOf(page);
        r.n++;
        if (said !== want) r.bad.push(`${at}：421 說明底部寫「${said}」，該是「${want}」`);
        if (x.reply.error === 'not_paired') {
          // 沒配對：頁頂配對列展開輸入格、說明裡會改東西的按鈕全停用。
          if (!(await page.waitForSelector('#pairbar [data-pair="code"]', { timeout: 3000 }).then(() => true, () => false))) r.bad.push(`${at}：頁頂配對那條沒展開輸入格`);
          const btns = await page.evaluate((local) => [...document.querySelectorAll('#drawer button[data-button], #drawer input[data-button]')].filter((e) => !local.includes(e.dataset.button)).map((e) => ({ code: e.dataset.button, disabled: e.disabled })), [...LOCAL_ONLY]);
          if (!btns.length) r.bad.push(`${at}：說明裡一顆會改東西的按鈕都沒找到`);
          for (const btn of btns) if (!btn.disabled) r.bad.push(`${at}：沒配對後 ${btn.code} 還能按`);
        }
      } catch (e) {
        r.bad.push(`${at}：走到一半停下：${String(e?.message ?? e).split('\n')[0]}`);
      }
      await finish(p, r);
    }
    if (!r.n) r.bad.push('act-replies 一筆回應都沒比到');
    return r;
  }

  // 斷線：api/press 中斷，按 421〔開始〕寫格式說明的斷線那句；放行後重按換成成功那句。
  async function down(b) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const doc = await replyTextsFromDoc();
    const box = { down: true };
    const p = await openWork(b, 1200, 'normal', { expectNet: true, before: (page) => page.route('**/api/press*', (q) => (box.down && q.request().postDataJSON()?.action !== 'job_seen' ? q.abort() : q.fallback())) });
    const { page } = p;
    page.setDefaultTimeout(8000);
    try {
      await ready(page);
      await openJob(page, 421);
      await page.click('#drawer [data-button="B33"]');
      const cut = await resultOf(page);
      r.n++;
      if (cut !== doc.down) r.bad.push(`斷線：api/press 中斷後 421 寫「${cut}」，該是「${doc.down}」`);
      box.down = false;
      await page.click('#drawer [data-button="B33"]');
      await page.waitForFunction(() => document.querySelector('#drawer .res[data-result="ok"]'), null, { timeout: 5000 }).catch(() => {});
      const back = await resultOf(page);
      r.n++;
      if (back !== doc.ok) r.bad.push(`斷線：放行後重按 421，寫「${back}」，該是「${doc.ok}」`);
    } catch (e) {
      r.bad.push(`斷線：走到一半停下：${String(e?.message ?? e).split('\n')[0]}`);
    }
    await finish(p, r);
    return r;
  }

  // 配對（unpaired）：配對列預設收起、展開送錯碼字與焦點留著、收起；四組碼各送一次字照格式說明（寬 845、1920 各截一張）；
  // 打到一半收到新資料字與焦點還在；輸入對的碼後配對列不見、會改東西的按鈕按得動，重新整理後也是。
  async function pairing(b) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`配對：${what}`); };
    const fails = await pairFailsFromDoc();
    const code = '#pairbar [data-pair="code"]';
    const b03 = '#pairbar [data-button="B03"]';
    const msg = (page) => page.evaluate(() => document.querySelector('#pairbar [data-pair="msg"]')?.textContent ?? null);
    const open = async (width, go) => {
      const box = {};
      const p = await openWork(b, width, 'unpaired', { before: serve(box) });
      p.page.setDefaultTimeout(8000);
      try {
        await ready(p.page);
        await go(p.page, box);
      } catch (e) {
        r.bad.push(`配對（寬 ${width}）：走到一半停下：${String(e?.message ?? e).split('\n')[0]}`);
      }
      await finish(p, r);
    };
    const failed = (page) => page.waitForFunction(() => document.querySelector('#pairbar [data-pair="msg"]')?.textContent.startsWith('沒成功：'), null, { timeout: 3000 }).then(() => true, () => false);

    // 預設收起、展開送錯碼、收起。原本還查右上角只寫「沒配對」：新面板沒有右上那塊。
    await open(1200, async (page) => {
      ok(await page.waitForSelector('#pairbar [data-pair="strip"]', { timeout: 5000 }).then(() => true, () => false), '沒配對時頁頂下面該有配對那條');
      ok((await page.locator(code).count()) === 0, '配對那條一打開就展開了輸入格，該預設收起');
      ok((await page.locator(b03).textContent()) === '輸入配對碼', '配對那條收起時 B03 該寫〔輸入配對碼〕');
      await page.click(b03);
      await page.waitForSelector(code);
      ok((await page.locator(b03).textContent()) === '收起配對碼', '展開時 B03 該寫〔收起配對碼〕');
      await page.click(code);
      await page.keyboard.type('12345678');
      await page.keyboard.press('Enter');
      ok(await failed(page), '送錯碼後列上該寫「沒成功：」開頭的一句');
      const got = await page.evaluate((s) => ({ value: document.querySelector(s)?.value, focused: document.activeElement === document.querySelector(s) }), code);
      ok(got.value === '12345678' && got.focused, `送錯碼後輸入框的字是「${got.value}」、焦點${got.focused ? '還在' : '不在'}，字與焦點都該留著`);
      await page.click(b03);
      const closed = await page.evaluate(() => ({ strip: !!document.querySelector('#pairbar [data-pair="strip"]'), box: !!document.querySelector('#pairbar [data-pair="code"]'), text: document.querySelector('#pairbar [data-button="B03"]')?.textContent, focus: document.activeElement?.closest('#pairbar') ? document.activeElement?.dataset?.button ?? null : null }));
      ok(closed.strip && !closed.box && closed.text === '輸入配對碼' && closed.focus === 'B03', `按 B03 收起後：那條${closed.strip ? '還在' : '不見了'}、輸入格${closed.box ? '還在' : '收了'}、字是「${closed.text}」、焦點在 ${closed.focus}`);
    });
    // 四種沒成功的字，跟格式說明「### 配對」表一樣。
    for (const width of [845, 1920]) {
      await open(width, async (page) => {
        await page.click(b03);
        for (const [c, error] of [['12345678', 'bad_code'], ...Object.entries(PAIR_BAD)]) {
          await page.fill(code, c);
          await page.evaluate(() => { const m = document.querySelector('#pairbar [data-pair="msg"]'); if (m) m.textContent = ''; });
          await page.click('#pairbar [data-pair="go"]');
          await failed(page);
          const said = await msg(page);
          ok(!!fails[error] && said === fails[error], `寬 ${width} ${error}：寫「${said}」，格式說明是「${fails[error]}」`);
          const { hscroll } = await measure(page, MIN_PX);
          ok(!hscroll, `寬 ${width} ${error}：有橫向捲動`);
          await snap(page, { path: join(out, `work-pair-${error}-${width}.png`) });
        }
      });
    }
    // 打到一半收到新資料：字與焦點都還在。
    await open(1200, async (page, box) => {
      await page.click(b03);
      await page.click(code);
      await page.keyboard.type('0000');
      box.edit = (s) => { s.jobs[0].title += '改'; s.jobs[0].version++; };
      await changed(page, box);
      const got = await page.evaluate((s) => ({ value: document.querySelector(s)?.value, focused: document.activeElement === document.querySelector(s) }), code);
      ok(got.value === '0000' && got.focused, `收到新資料後輸入框的字是「${got.value}」、焦點${got.focused ? '還在' : '不在'}`);
    });
    // 輸入對的碼：配對列不見、記一句與說明裡的按鈕按得動；重新整理後也是。
    await open(1200, async (page) => {
      const fx = await loadFx('unpaired');
      const canNote = async () => {
        await page.click('[data-k="entry:notes"]');
        await page.waitForSelector('[data-draft="note:text"]');
        const yes = await page.isEnabled('[data-draft="note:text"]');
        await page.keyboard.press('Escape');
        return yes;
      };
      const live = async () => {
        const id = await page.locator('#main [data-id]').first().getAttribute('data-id');
        await openJob(page, id);
        const got = await page.evaluate(readDrawer);
        const job = fx.snapshot.jobs.find((j) => j.id === Number(id));
        const f = buttonFaults(got?.btns ?? [], job.buttons, { ...fx, snapshot: { ...fx.snapshot, paired: true } }, `#${id}`, (x) => x.first);
        await page.keyboard.press('Escape');
        return f.n && !f.bad.length ? [] : f.n ? f.bad : [`#${id} 說明裡一顆會改東西的按鈕都沒有`];
      };
      ok(!(await canNote()), '配對前記一句就能打字');
      await page.click(b03);
      await page.fill(code, PAIR_CODE);
      await page.click('#pairbar [data-pair="go"]');
      ok(await page.waitForFunction(() => !document.querySelector('#pairbar [data-pair="strip"]'), null, { timeout: 5000 }).then(() => true, () => false), '配對成功後配對列還在');
      ok(await canNote(), '配對成功後記一句還是停用');
      for (const x of await live()) ok(false, `配對成功後 ${x}`);
      await page.reload({ waitUntil: 'load' });
      await ready(page);
      ok((await page.locator('#pairbar [data-pair="strip"]').count()) === 0, '重新整理後配對列又出現');
      for (const x of await live()) ok(false, `重新整理後 ${x}`);
    });
    return r;
  }

  // 要按兩下的那幾頁共用：開頁都停時鐘，數假後端收到幾次「那顆」送的（打開一件自動送的〔看過這件〕不算）。
  // 停住的時刻先撥過 CONFIRM_GAP_MS：內容剛換上的 0.6 秒內按同意類的鈕不算（act.js），不撥的話第二下會被當成剛換過。
  // edit：整包先改過再給頁面（例：把一件掛到別件底下）。
  const twice = async (b, f, code, pick, r, { before = async () => {}, width = 1200, edit = null } = {}) => {
    const fx = await loadFx(f);
    const job = fx.snapshot.jobs.find(pick);
    const box = { edit };
    const p = await openWork(b, width, f, { clock: true, expectNet: true, before: async (page) => { await serve(box)(page); await before(page); } });
    const { page } = p;
    const sent = { n: 0 };
    page.on('request', (q) => { if (q.method() === 'POST' && new URL(q.url()).pathname.endsWith('/api/press') && q.postDataJSON()?.button === code) sent.n++; });
    page.setDefaultTimeout(8000);
    await ready(page);
    if (!job) throw new Error(`${f} 沒有帶 ${code} 的那件`);
    await openJob(page, job.id);
    const at = (await page.evaluate(() => Date.now())) + CONFIRM_GAP_MS + 100;
    await setClock(page, at);
    // 數到 n 次才往下；到了再多看約 0.3 秒，多送的也數得到：按下去當下就送（act.js 不延後送），請求幾毫秒內就發出，
    // 0.3 秒是讓已經發出、還沒被數到的那筆趕上；原本首頁按完隔 0.7 秒（gap）才數，這裡改成數到了就往下、只多看這一小段。
    const count = async (n) => {
      for (let i = 0; i < 100 && sent.n < n; i++) await page.waitForTimeout(30);
      for (let i = 0; i < 10 && sent.n === n; i++) await page.waitForTimeout(30);
      return sent.n;
    };
    const pass = (ms) => setClock(page, (p.at += ms));
    Object.assign(p, { sent, at, box, job, count, pass, fx });
    r.pages.push(p);
    return p;
  };
  // 〔放棄〕〔檢查過了就自己合〕多半收在〔更多〕裡：畫面上沒有就先打開〔更多〕。
  const reveal = async (page, code) => {
    if (!(await page.locator(`#drawer [data-button="${code}"]`).count()) && (await page.locator('[data-k="pop:more"]').count())) await page.click('[data-k="pop:more"]');
    return page.locator(`#drawer [data-button="${code}"]`).first();
  };
  const showDrop = (page) => reveal(page, 'B23');

  // 收不回的鈕手滑按不出去（寬 1200）：連點兩下、按住 Enter 都收到 0 次，停一下再按才收到 1 次。
  //   按的是 normal 停在合併那件的〔合併〕、trouble 失敗那件的〔放棄〕與在做那件的〔檢查過了就自己合〕（勾上兩下、取消勾一下）。
  //   按住 Enter 一律停時鐘：頭一下算在第一下那刻，重送的才往前撥（電腦忙時拖過 3 秒，紅色那顆自己收回，後面就對不上）。
  async function slipping(b) {
    const r = { bad: [], consoleErrors: [], n: 0, pages: [] };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`手滑：${what}`); return yes; };
    const want = async (p, n, what) => { const got = await p.count(n); return ok(got === n, `${what}，假後端收到 ${got} 次，該是 ${n} 次`); };
    const hold = async (p) => {
      await p.page.keyboard.down('Enter');
      for (let i = 0; i < 10; i++) {
        await p.pass(i ? 30 : CONFIRM_GAP_MS + 100);
        await p.page.keyboard.down('Enter');
      }
      await p.page.keyboard.up('Enter');
    };
    const merge = '#drawer [data-button="B24"]';
    const canMerge = (j) => j.buttons?.B24?.can && j.you?.kind === 'merge';
    const failed = (j) => j.state === 'failed' && j.you?.kind === 'failed' && j.buttons?.B23?.can;
    const going = (j) => j.buttons?.B25?.can && j.state === 'working';
    const grant = '#drawer input[data-button="B25"]';
    const sure = '#drawer button.confirm[data-button="B25"]';
    try {
      const a = await twice(b, 'normal', 'B24', canMerge, r);
      await a.page.dblclick(merge);
      if (await want(a, 0, '〔合併〕連點兩下')) {
        await a.pass(CONFIRM_GAP_MS + 100);
        await a.page.click(merge);
        await want(a, 1, '〔合併〕連點之後停一下再按');
      }

      const c = await twice(b, 'normal', 'B24', canMerge, r);
      await c.page.focus(merge);
      await hold(c);
      if (await want(c, 0, '〔合併〕按住 Enter')) {
        ok((await c.page.textContent(merge)) === '確定合併？', '〔合併〕按住 Enter 之後，按鈕該停在「確定合併？」');
        await c.pass(CONFIRM_GAP_MS + 100);
        await c.page.keyboard.press('Enter');
        await want(c, 1, '〔合併〕按住放開後再按一次 Enter');
      }

      // 寫原因的格子：第一下之後馬上寫好、按住 Enter，頭一下太快不算，重送的也不算。
      const d = await twice(b, 'trouble', 'B23', failed, r);
      await (await showDrop(d.page)).click();
      const why = '#drawer .reason input[data-draft], #drawer .reason textarea[data-draft]';
      await d.page.fill(why, '先不做');
      await d.page.focus(why);
      await hold(d);
      await want(d, 0, '〔放棄〕寫原因的格子按住 Enter');

      const e = await twice(b, 'trouble', 'B25', going, r);
      await reveal(e.page, 'B25');
      await e.page.dblclick(grant);
      if (await want(e, 0, '〔檢查過了就自己合〕連點兩下')) {
        await e.pass(CONFIRM_GAP_MS + 100);
        await e.page.click(sure);
        await want(e, 1, '〔檢查過了就自己合〕停一下按〔確定勾上？〕');
        // 送成功後〔更多〕自己收起，再打開看勾了沒。
        await e.page.waitForSelector('#drawer .res[data-result="ok"]', { timeout: 5000 }).catch(() => {});
        await reveal(e.page, 'B25');
        ok(await e.page.isChecked(grant), '〔檢查過了就自己合〕按了〔確定勾上？〕沒變成勾著');
        await e.pass(CONFIRM_GAP_MS + 100);
        await e.page.click(grant);
        await want(e, 2, '取消勾〔檢查過了就自己合〕按一下');
      }
      // 第一下之後馬上在紅色那顆上按住 Enter：頭一下太快不算，重送的也不算。
      const g = await twice(b, 'trouble', 'B25', going, r);
      await reveal(g.page, 'B25');
      await g.page.click(grant);
      await g.page.focus(sure);
      await hold(g);
      await want(g, 0, '〔確定勾上？〕按住 Enter');
      // 焦點在紅色那顆時剛好收到新資料：焦點要留在它上面，不然接著按 Enter 沒反應。
      const h = await twice(b, 'trouble', 'B25', going, r);
      await reveal(h.page, 'B25');
      await h.page.click(grant);
      await h.page.focus(sure);
      h.box.edit = (s) => { const j = s.jobs.find((x) => x.id !== h.job.id); j.title += '改'; j.version++; };
      await changed(h.page, h.box);
      ok(await h.page.evaluate(() => document.activeElement?.matches('#drawer button.confirm[data-button="B25"]')), '〔確定勾上？〕收到新資料後焦點不在它上面');

      // 在做、有 PR、後面還有合併關卡的那件：一開始沒勾、按得動、字對；按一下還沒勾、出紅色〔確定勾上？〕，按那顆才勾著。各截一張。
      const m = await twice(b, 'trouble', 'B25', going, r);
      await reveal(m.page, 'B25');
      const before = await m.page.evaluate((s) => { const x = document.querySelector(s); return x && { checked: x.checked, disabled: x.disabled, label: x.closest('label')?.textContent ?? '' }; }, grant);
      ok(before && !before.checked && !before.disabled && before.label === '檢查過了就自己合', `〔檢查過了就自己合〕該沒勾、按得動、寫「檢查過了就自己合」，現在 ${JSON.stringify(before)}`);
      const drawer = m.page.locator('#drawer .drawer');
      await snap(drawer, { path: join(out, 'work-merge-grant.png') });
      await m.page.click(grant);
      ok((await m.page.locator(sure).count()) === 1 && !(await m.page.isChecked(grant)), '〔檢查過了就自己合〕按一下該出紅色的確認鈕、還沒勾上');
      await snap(drawer, { path: join(out, 'work-merge-grant-sure.png') });
      await m.pass(CONFIRM_GAP_MS + 100);
      await m.page.click(sure);
      await m.page.waitForSelector('#drawer .res[data-result="ok"]', { timeout: 5000 }).catch(() => {});
      await reveal(m.page, 'B25');
      if (ok(await m.page.isChecked(grant), '〔檢查過了就自己合〕勾了 5 秒內沒變成勾著')) await snap(drawer, { path: join(out, 'work-merge-grant-on.png') });
    } catch (e) {
      r.bad.push(`手滑：走到一半停下：${String(e?.message ?? e).split('\n').slice(0, 3).join(' ')}`);
    }
    for (const p of r.pages) await finish(p, r);
    delete r.pages;
    return r;
  }

  // 寫原因的框（寬 1200）：trouble 失敗那件〔放棄〕第一下出框、〔取消〕收回、沒寫字第二下不送且按鈕不移、寫字後〔確定放棄？〕送一次。
  // normal 470〔放棄〕按、空白再按、取消、再按由「按第一下不移位 放棄」查（三種視窗，含底部先留著別顆沒成功那行字）。
  // 原因框開著時收到新的一件，按鈕與框都不動。
  async function reasonBox(b) {
    const r = { bad: [], consoleErrors: [], n: 0, pages: [] };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`原因框：${what}`); return yes; };
    const box = '#drawer .reason';
    const why = '#drawer .reason input[data-draft], #drawer .reason textarea[data-draft]';
    const drop = '#drawer [data-button="B23"]';
    const top = async (page) => Math.round((await page.locator(drop).boundingBox()).y);
    try {
      const a = await twice(b, 'trouble', 'B23', (j) => j.state === 'failed' && j.you?.kind === 'failed' && j.buttons?.B23?.can, r);
      const { page } = a;
      await (await showDrop(page)).click();
      await page.click(`${box} button:has-text("取消")`);
      ok((await page.locator(why).count()) === 0, '按〔取消〕沒收起來');
      await a.pass(CONFIRM_GAP_MS + 100);
      await (await showDrop(page)).click();
      const was = await top(page);
      await a.pass(CONFIRM_GAP_MS + 100);
      await page.click(drop);
      ok(await page.waitForFunction(() => document.querySelector('#drawer .dfoot')?.textContent.includes('先寫一句原因再送'), null, { timeout: 3000 }).then(() => true, () => false), '沒寫字就按第二下，沒看到「先寫一句原因再送」');
      ok((await top(page)) === was, `沒寫字就按第二下，按鈕從 ${was} 移到 ${await top(page)}`);
      ok((await a.count(0)) === 0, `沒寫字就按第二下，假後端收到 ${a.sent.n} 次，該是 0 次`);
      await page.fill(why, '來源網站改版了，先不做');
      ok((await page.textContent(drop)) === '確定放棄？', `寫了原因後按鈕是「${await page.textContent(drop)}」，該是「確定放棄？」`);
      await a.pass(CONFIRM_GAP_MS + 100);
      await page.click(drop);
      ok(await page.waitForSelector('#drawer .res[data-result="ok"]', { timeout: 5000 }).then(() => true, () => false), '寫了原因按〔確定放棄？〕後沒出現成功的結果字');
      ok((await a.count(1)) === 1, `寫了原因按〔確定放棄？〕，假後端共收到 ${a.sent.n} 次，該是 1 次`);

      // 開著原因框時收到新的一件：按鈕與框都不動。原本分框在按鈕上面、下面兩種；新面板〔更多〕裡的原因框只排在按鈕上面一種。
      // 按、空白再按、取消、再按，按鈕從頭到尾不動，由「按第一下不移位 放棄」查。
      const n = await twice(b, 'normal', 'B23', (j) => j.id === 471, r);
      await (await showDrop(n.page)).click();
      const spot = async () => [(await n.page.locator(drop).boundingBox()).y, (await n.page.locator(box).boundingBox()).y].map(Math.round);
      const was2 = await spot();
      ok(was2[1] < was2[0], `原因框一開始不在按鈕上面（按鈕 ${was2[0]}、框 ${was2[1]}），這條要照新的排法改`);
      n.box.edit = (s) => { s.jobs.push({ ...structuredClone(s.jobs.find((j) => j.id === 472)), id: 9999 }); };
      await changed(n.page, n.box);
      ok((await n.page.locator('#main [data-id="9999"]').count()) > 0, '開著原因框：新的那件沒畫出來，這條等於沒驗');
      const now = await spot();
      ok(now.every((y, i) => Math.abs(y - was2[i]) <= 1), `開著原因框時別件進到「等你」：按鈕與框從 ${was2} 移到 ${now}`);
    } catch (e) {
      r.bad.push(`原因框：走到一半停下：${String(e?.message ?? e).split('\n').slice(0, 3).join(' ')}`);
    }
    for (const p of r.pages) await finish(p, r);
    delete r.pages;
    return r;
  }

  // 〔做到好〕（寬 845、1920）：normal 三件（還沒開始、停在示意圖、小修）第一下寫會發生什麼（照規格原句另寫一份，不 import）、正常字色，
  //   沒有橫向捲動（前面的按鈕不移位由「按第一下不移位 做到好」查）；連點兩下不送、停一下再按送一次；送出後在原位置再點一下按不到〔停〕；〔停〕一下就送。
  //   trouble 461 開著、465 停在合併：原因在按鈕上面、正常字色；from-store「登入頁多一顆記住我」按〔退回去修〕的回覆說做到好停了。
  //   子工作：421 掛到 430 底下、465 掛到 461 底下，打開那張卡照樣按得到、寫得出停下的原因。
  async function through(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0, pages: [] };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`做到好 寬 ${width}：${what}`); return yes; };
    const b83 = '#drawer [data-button="B83"]';
    const thru = '#drawer .acts .thru';
    // 〔做到好〕的字、確認句寫什麼、什麼字色。
    const look = (page) => page.evaluate(() => {
      const me = document.querySelector('#drawer [data-button="B83"]');
      const due = document.querySelector('#drawer .fa .due.pop');
      const ink = getComputedStyle(document.querySelector('#drawer .drawer')).color;
      return {
        text: me?.textContent, red: !!me?.classList.contains('confirm'),
        due: due?.textContent ?? null, plain: due ? getComputedStyle(due).color === ink : null,
        wide: document.documentElement.scrollWidth > document.documentElement.clientWidth,
      };
    });
    const held = (page) => page.evaluate(() => {
      const why = document.querySelector('#drawer .fa .due .thru');
      const acts = document.querySelector('#drawer .acts');
      return {
        why: why?.textContent ?? null, above: !!why && why.getBoundingClientRect().bottom <= acts.getBoundingClientRect().top,
        plain: !!why && getComputedStyle(why).color === getComputedStyle(document.querySelector('#drawer .drawer')).color,
        stop: document.querySelector('#drawer [data-button="B83"]')?.textContent ?? null, going: !!document.querySelector('#drawer .acts .thru'),
      };
    });
    const STOPPED = '做到好，停下來了：審過之後你改了完成條件';
    const overlap = (a, c) => c.x < a.x + a.width && c.x + c.width > a.x && c.y < a.y + a.height && c.y + c.height > a.y;
    // 做到好開著之後的〔停〕在哪：送出後整個說明重畫，等它換成〔停〕、畫出寬度再量；秒數只防卡死，沒等到回 null 由呼叫的報。
    const stopBox = async (page) => {
      const drawn = await page.waitForFunction(() => { const e = document.querySelector('#drawer [data-button="B83"]'); return e?.textContent === '停' && e.getBoundingClientRect().width > 0; }, null, { timeout: 5000 }).then(() => true, () => false);
      return drawn ? page.locator(b83).boundingBox() : null;
    };
    try {
      const { snapshot: normal } = await loadFx('normal');
      for (const [id, want] of Object.entries(THROUGH_SURE)) {
        const p = await twice(b, 'normal', 'B83', (j) => j.id === Number(id), r, { width });
        const was = await look(p.page);
        ok(was.text === '做到好' && !was.red && !was.due, `${id} 還沒按時是「${was.text}」、上面寫「${was.due}」`);
        await p.page.click(b83);
        const got = await look(p.page);
        ok(got.text === '確定做到好？' && got.red, `${id} 按第一下變成「${got.text}」${got.red ? '' : '、沒變紅'}`);
        ok(got.due === want, `${id} 的確認句是「${got.due}」，該是「${want}」`);
        ok(got.plain, `${id} 的確認句不是正常字色`);
        ok(!got.wide, `${id} 按第一下之後有橫向捲動`);
        ok((await p.count(0)) === 0, `${id} 按一下就送了 ${p.sent.n} 次`);
        await snap(p.page.locator('#drawer .drawer'), { path: join(out, `work-through-${id}-sure-${width}.png`) });
      }

      // 470：連點兩下不送、停一下再按送一次、原位置再點按不到〔停〕、〔停〕一下就送。
      const sent = [];
      const p = await twice(b, 'normal', 'B83', (j) => j.id === 470, r, { width, before: (page) => page.route('**/api/press*', (q) => {
        const body = q.request().postDataJSON();
        if (body?.button !== 'B83' || body.job !== 470) return q.fallback();
        sent.push(body.input);
        const old = normal.jobs.find((j) => j.id === 470);
        const on = body.input?.on === true;
        return q.fulfill({ json: { format: 4, ok: true, job: { ...old, version: body.version + 1, through: on ? { at: old.changed_at, stopped: null } : null, buttons: { ...old.buttons, B83: on ? { can: true } : old.buttons.B83 } } } });
      }) });
      const { page } = p;
      await page.dblclick(b83);
      ok((await p.count(0)) === 0, `470 連點兩下就送了 ${p.sent.n} 次`);
      await p.pass(CONFIRM_GAP_MS + 100);
      const box = await page.locator(b83).boundingBox();
      await page.click(b83);
      if (ok(await page.waitForSelector(thru, { timeout: 5000 }).then(() => true, () => false), '470 停一下再按之後沒出現「做到好中」')) {
        const mid = [box.x + box.width / 2, box.y + box.height / 2];
        // 比整顆的範圍，不只正中央：〔停〕比原本那顆窄，只點中間會剛好閃過。
        const stop = await stopBox(page);
        if (ok(!!stop, '470 做到好開著之後沒畫出〔停〕')) ok(!overlap(box, stop), '470〔停〕跟剛才那顆〔確定做到好？〕的位置重疊，手滑會按到');
        await page.mouse.click(...mid);
        await p.count(1);
        ok(sent.length === 1 && sent[0]?.on === true, `470 停一下再按、原位置再點一下，共送了 ${JSON.stringify(sent)}，該是一次 {on: true}`);
        const on = await page.textContent(thru);
        ok(/^做到好中（\d+\/\d+ \d\d:\d\d 起）$/.test(on), `470 按了之後寫「${on}」`);
        await snap(page.locator('#drawer .drawer'), { path: join(out, `work-through-470-on-${width}.png`) });
        await p.pass(CONFIRM_GAP_MS + 100);
        await page.click(b83);
        await p.count(2);
        ok(await page.waitForFunction(() => document.querySelector('#drawer .res[data-result="ok"]')?.textContent === '停了：工作照做，之後每一關照舊問你', null, { timeout: 5000 }).then(() => true, () => false), `470 按〔停〕之後寫「${await page.locator('#drawer .res').first().textContent().catch(() => null)}」`);
        ok(sent.length === 2 && sent[1]?.on === false, `470〔停〕按一下，共送了 ${JSON.stringify(sent)}，第二次該是 {on: false}`);
        ok((await look(page)).text === '做到好', '470 按〔停〕之後沒變回〔做到好〕');
      }

      // trouble：461 開著、465 停在合併；摘要前幾格從做到好開始。
      const t = await twice(b, 'trouble', 'B83', (j) => j.id === 461, r, { width });
      ok((await t.page.textContent(thru).catch(() => null))?.startsWith('做到好中（') && (await t.page.textContent(b83)) === '停', `461 開著時寫「${await t.page.textContent(thru).catch(() => null)}」〔${await t.page.textContent(b83)}〕`);
      // 原本首頁還查「開著做到好不畫〔已同意合併〕」：新面板的說明不畫授權小標，不搬。
      for (const [id, want] of [[465, ['做到好', '發生什麼']], [461, ['做到好']]]) {
        if (id === 465) {
          await openJob(t.page, 465);
          const h465 = await held(t.page);
          ok(h465.why === STOPPED && h465.above && h465.plain, `465 停在合併的原因是「${h465.why}」、在按鈕上面 ${h465.above}、正常字色 ${h465.plain}`);
          ok(h465.stop === '停' && !h465.going, `465 停在合併時按鈕是〔${h465.stop}〕${h465.going ? '、還寫著做到好中' : ''}`);
        } else await openJob(t.page, id);
        const keys = await t.page.$$eval('#sheet-body .kv .k', (els) => els.map((e) => e.textContent));
        ok(JSON.stringify(keys.slice(0, want.length)) === JSON.stringify(want), `${id} 的摘要前幾格是 ${keys.slice(0, 3).join('、')}，該從 ${want.join('、')} 開始`);
        ok(!(await look(t.page)).wide, `trouble ${id} 有橫向捲動`);
        await snap(t.page.locator('#drawer .drawer'), { path: join(out, `work-through-${id}-${width}.png`) });
      }

      // 開著、停在合併的那件按〔退回去修〕：回覆要說做到好停了。
      const { snapshot: stored } = await loadFx('from-store');
      const going = stored.jobs.find((j) => j.title === '登入頁多一顆記住我');
      if (ok(!!going, 'from-store 找不到「登入頁多一顆記住我」，重產情境了嗎')) {
        const f = await twice(b, 'from-store', 'B26', (j) => j.id === going.id, r, { width, before: (pg) => pg.route('**/api/press*', (q) => {
          const body = q.request().postDataJSON();
          return body?.button === 'B26' && body.job === going.id ? q.fulfill({ json: { format: 4, ok: true, job: { ...going, version: body.version + 1, through: null } } }) : q.fallback();
        }) });
        const back = '#drawer [data-button="B26"]';
        if (!(await f.page.locator(back).count())) await f.page.click('[data-k="pop:revise"]');
        await f.page.click(back);
        const why = '#drawer .reason input[data-draft], #drawer .reason textarea[data-draft]';
        if (ok(await f.page.waitForSelector(why, { timeout: 5000 }).then(() => true, () => false), '〔退回去修〕第一下沒出原因框')) {
          await f.page.fill(why, '字改短');
          await f.pass(CONFIRM_GAP_MS + 100);
          await f.page.click(back);
          const said = await f.page.waitForFunction(() => [...document.querySelectorAll('#drawer .res')].some((e) => e.textContent === '完成：做到好停了，改完會停下給你看'), null, { timeout: 5000 }).then(() => true, () => false);
          ok(said, `按〔退回去修〕之後寫「${await f.page.$$eval('#drawer .res', (els) => els.map((e) => e.textContent).join('、'))}」`);
        }
      }

      // 子工作：421 掛到 430 底下（照真的後端回：還沒開始的一起開始，〔開始〕就不列了）。
      const kid = { sent: [], cur: null, first: null };
      const c = await twice(b, 'normal', 'B83', (j) => j.id === 421, r, { width, edit: (s) => { s.jobs = s.jobs.map((j) => (j.id !== 421 ? j : (kid.cur ??= { ...j, parent: { id: 430, title: '新首頁分七件做完' } }))); }, before: (pg) => pg.route('**/api/press*', (q) => {
        const body = q.request().postDataJSON();
        if (body?.button !== 'B83') return q.fallback();
        kid.sent.push(body.input);
        const on = body.input?.on === true;
        kid.first ??= kid.cur.buttons.B83;
        const { B33: _, B15: __, ...rest } = kid.cur.buttons;
        kid.cur = { ...kid.cur, state: 'working', version: body.version + 1, through: on ? { at: kid.cur.changed_at, stopped: null } : null, buttons: { ...rest, B83: on ? { can: true } : kid.first } };
        return q.fulfill({ json: { format: 4, ok: true, job: kid.cur } });
      }) });
      await c.page.click(b83);
      const sure = await c.page.evaluate(() => {
        const due = document.querySelector('#drawer .fa .due.pop');
        const q = due?.getBoundingClientRect();
        // 四個角都點得到它，才算沒被切掉、沒被別的蓋住。
        const whole = !!q && [[q.left + 2, q.top + 2], [q.right - 2, q.top + 2], [q.left + 2, q.bottom - 2], [q.right - 2, q.bottom - 2]].every(([x, y]) => due.contains(document.elementFromPoint(x, y)));
        return { text: document.querySelector('#drawer [data-button="B83"]')?.textContent, due: due?.textContent ?? null, whole };
      });
      ok(sure.text === '確定做到好？' && sure.due === THROUGH_SURE[421] && sure.whole, `子工作按第一下變成「${sure.text}」，確認句「${sure.due}」${sure.whole ? '' : '沒有整句看得到'}`);
      ok(!kid.sent.length, '子工作按第一下就送了');
      await snap(c.page.locator('#drawer .drawer'), { path: join(out, `work-through-child-sure-${width}.png`) });
      await c.pass(CONFIRM_GAP_MS + 100);
      const cbox = await c.page.locator(b83).boundingBox();
      await c.page.click(b83);
      if (ok(await c.page.waitForSelector(thru, { timeout: 5000 }).then(() => true, () => false), '子工作再按之後沒出現「做到好中」')) {
        const cstop = await stopBox(c.page);
        if (ok(!!cstop, '子工作做到好開著之後沒畫出〔停〕')) ok(!overlap(cbox, cstop), '子工作的〔停〕跟剛才那顆的位置重疊，手滑會按到');
        ok((await c.page.textContent(b83)) === '停', `子工作開著時按鈕是〔${await c.page.textContent(b83)}〕`);
        await snap(c.page.locator('#drawer .drawer'), { path: join(out, `work-through-child-on-${width}.png`) });
        await c.pass(CONFIRM_GAP_MS + 100);
        await c.page.click(b83);
        ok(await c.page.waitForFunction(() => document.querySelector('#drawer [data-button="B83"]')?.textContent === '做到好', null, { timeout: 5000 }).then(() => true, () => false), '子工作按〔停〕之後沒變回〔做到好〕');
        ok(JSON.stringify(kid.sent) === '[{"on":true},{"on":false}]', `子工作按〔做到好〕再按〔停〕，共送了 ${JSON.stringify(kid.sent)}`);
      }
      // 過了合併那關才停下、暫停又拉回本週、還沒按開始的（借 trouble 465 的 PR）：說明寫得出原因，按鈕是〔開始〕〔停〕。
      // 另開一頁：同一頁按過的回應會疊在之後每包上（source.js 的 overlay），改整包蓋不掉；原本首頁那段也是重新載入。
      const { snapshot: tr } = await loadFx('trouble');
      const stopped = { ...kid.cur, version: kid.cur.version + 1, state: 'not_started', you: null, pr: tr.jobs.find((j) => j.id === 465).pr, through: { at: kid.cur.changed_at, stopped: { why: 'criteria_changed', raw: null } }, buttons: { B10: { can: true }, B33: { can: true }, B83: { can: true } } };
      const sc = await twice(b, 'normal', 'B83', (j) => j.id === 421, r, { width, edit: (s) => { s.jobs = s.jobs.map((j) => (j.id !== 421 ? j : stopped)); } });
      const hc = await held(sc.page);
      ok(hc.why === STOPPED && hc.above && hc.plain && hc.stop === '停' && (await sc.page.locator('#drawer [data-button="B33"]').count()) === 1, `停下的子工作寫「${hc.why}」、在按鈕上面 ${hc.above}、正常字色 ${hc.plain}、〔${hc.stop}〕`);
      ok(!(await look(sc.page)).wide, '停下的子工作有橫向捲動');
      await snap(sc.page.locator('#drawer .drawer'), { path: join(out, `work-through-child-stopped-${width}.png`) });
      // trouble 的 465 掛到 461 底下：照樣寫得出停下的原因。
      const u = await twice(b, 'trouble', 'B83', (j) => j.id === 465, r, { width, edit: (s) => { const j = s.jobs.find((x) => x.id === 465); j.parent = { id: 461, title: '書目頁加上出版社連結' }; } });
      const hu = await held(u.page);
      ok(hu.why === STOPPED && hu.stop === '停', `底下停在合併的 465 寫「${hu.why}」〔${hu.stop}〕`);
    } catch (e) {
      r.bad.push(`做到好 寬 ${width}：走到一半停下：${String(e?.message ?? e).split('\n').slice(0, 3).join(' ')}`);
    }
    for (const p of r.pages) await finish(p, r);
    delete r.pages;
    return r;
  }

  // 複製那幾段共用：開頁（可以換掉剪貼簿）、打開一件、收到新資料（改另一件的標題與版本，跟真的收到新資料一樣）。
  const copying = async (b, width, f, r, { clip = false, edit = null, clock = false } = {}) => {
    const box = { edit };
    const p = await openWork(b, width, f, { expectNet: true, clock, before: serve(box) });
    const { page } = p;
    page.setDefaultTimeout(8000);
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
    await ready(page);
    // 剪貼簿什麼時候回由這裡決定：settle('done'|'fail') 才回。
    if (clip) await page.evaluate(() => { window.__copying = []; navigator.clipboard.writeText = () => new Promise((done, fail) => window.__copying.push({ done, fail })); });
    const settle = (how) => page.evaluate((h) => window.__copying.splice(0).forEach((c) => c[h]()), how);
    const redraw = async () => {
      const keep = box.edit;
      box.edit = (s) => { keep?.(s); const j = s.jobs.find((x) => x.kind !== 'umbrella' && x.place === 'this_week' && !['needs_you', 'failed'].includes(x.state)) ?? s.jobs.at(-1); j.title += '改'; j.version++; };
      await changed(page, box);
    };
    r.pages.push(p);
    return Object.assign(p, { box, settle, redraw });
  };

  // 〔複製路徑〕（B64）〔複製原文〕（B75）：剪貼簿還沒回來、回來之後各收到一次新資料，結果字都在；
  // 換到別件、關掉重開不帶著走；紅字之後再複製寫一般字色的「已複製原文」。
  async function copies(b) {
    const r = { bad: [], consoleErrors: [], n: 0, pages: [] };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`面板的複製：${what}`); return yes; };
    const DONE = '已複製';
    const FAIL = '複製不了：自己選起來複製';
    try {
      // 405 做完了、不出卡：改成還在做，才點得開。
      const p = await copying(b, 1200, 'normal', r, { clip: true, edit: (s) => { const j = s.jobs.find((x) => x.id === 405); j.state = 'working'; j.you = null; } });
      const { page } = p;
      await changed(page, p.box);
      const open = async (id) => { await openJob(page, id); await page.click('[data-k="tab:outputs"]'); await page.waitForSelector('#drawer [data-button="B64"]'); };
      const said = () => page.evaluate(() => document.querySelector('#drawer [data-button="B64"]').nextElementSibling.textContent);
      const want = async (text, when) => { const got = await said(); ok(got === text, `複製路徑 ${when}：旁邊寫「${got}」，該是「${text}」`); };
      const copy = async (how) => { await page.click('#drawer [data-button="B64"]'); await p.redraw(); await p.settle(how); };
      await open(405);
      await copy('done');
      await want(DONE, '按下後先收到新資料、剪貼簿才回來');
      await p.redraw();
      await want(DONE, '寫出來之後再收到新資料');
      await open(416);
      await want('', '換到另一件');
      await copy('fail');
      await want(FAIL, '複製不了、剪貼簿回來前收到新資料');
      await p.redraw();
      await want(FAIL, '複製不了寫出來之後再收到新資料');
      await page.click('#drawer [data-button="B64"]');
      await open(405);
      await p.settle('done');
      await want('', '按完馬上換到另一件，剪貼簿才回來');
      await copy('done');
      await page.keyboard.press('Escape');
      await open(405);
      await want('', '關掉重開同一件');

      const q = await copying(b, 1200, 'trouble', r, { clip: true, clock: true });
      const pg = q.page;
      const foot = () => pg.locator('#drawer .dfoot span.res').allTextContents().then((x) => x.join(''));
      const want2 = async (text, when) => { const got = await foot(); ok(got === text, `複製原文 ${when}：底部寫「${got}」，該是「${text}」`); };
      const copy2 = async (how) => { await (await reveal(pg, 'B75')).click(); await q.redraw(); await q.settle(how); };
      await openJob(pg, 450);
      await copy2('done');
      await want2('已複製原文', '按下後先收到新資料、剪貼簿才回來');
      await q.redraw();
      await want2('已複製原文', '寫出來之後再收到新資料');
      await copy2('fail');
      await want2('複製不了：在上面「原文」那格自己選起來複製', '複製不了、剪貼簿回來前收到新資料');
      // 〔放棄〕按一下開原因框，空著再按一下：不送，寫一句為什麼。之後再複製：按鈕下面那格寫一般字色的「已複製原文」。
      await (await showDrop(pg)).click();
      await (await showDrop(pg)).click();
      await q.redraw();
      ok((await foot()).includes('先寫一句原因再送'), `複製之後又有新的結果：底部寫「${await foot()}」`);
      await copy2('done');
      const own = pg.locator('#drawer .dfoot span.res:not(.reason .res)').filter({ hasText: '已複製' });
      ok((await own.count()) === 1 && (await own.first().textContent()) === '已複製原文', `紅字之後再複製：按鈕下面寫「${(await own.allTextContents()).join('')}」，該是「已複製原文」`);
      ok((await own.count()) === 1 && (await own.first().getAttribute('class')) === 'res', `紅字之後再複製：那句的樣式是「${await own.first().getAttribute('class').catch(() => null)}」，該是一般字色`);
      // 放棄成功（假資料沒備這顆的回應，這裡代回）之後在頁面層再按一顆：「完成」被清掉，舊的「已複製原文」不跑回來。
      let dropped = 0;
      await pg.route('**/api/press*', (x) => (x.request().postDataJSON()?.button === 'B23' ? (dropped++, x.fulfill({ json: { format: 4, ok: true } })) : x.fallback()));
      await pg.fill('#drawer .reason input[data-draft], #drawer .reason textarea[data-draft]', '不做了');
      // 離上一下不到 CONFIRM_GAP_MS 的算手滑不送：時鐘往前撥過，不真的等。
      await setClock(pg, (await pg.evaluate(() => Date.now())) + CONFIRM_GAP_MS + 100);
      await (await showDrop(pg)).click();
      await until(pg, async () => dropped > 0);
      // 送成功的那句要蓋掉舊的「已複製原文」。
      if (ok(dropped === 1, `寫了原因按〔確定放棄？〕，假後端收到 ${dropped} 次，該是 1 次，後面等於沒驗`)
        && ok(await pg.waitForSelector('#drawer .dfoot span.res.ok', { timeout: 5000 }).then(() => true, () => false), `放棄成功之後底部沒寫成功那句，寫的是「${await foot()}」`)) {
        await pg.evaluate(() => import(new URL('js/act.js', location.href).href).then((m) => m.press({ code: 'B01', job: null, input: { text: '記一句' } })));
        await q.redraw();
        ok(!(await foot()).includes('已複製'), `新結果被清掉之後：底部又寫「${await foot()}」`);
      }
    } catch (e) {
      r.bad.push(`面板的複製：走到一半停下：${String(e?.message ?? e).split('\n').slice(0, 3).join(' ')}`);
    }
    for (const p of r.pages) await finish(p, r);
    delete r.pages;
    return r;
  }

  // 暫停的卡（normal 443「訂單匯出 CSV」，寬 845、1920）：假後端的內容改成小修、看不出來、沒開過分支各看一次。
  // 「原本想做」上面那幾列對、不撐寬，〔複製給編輯器的 AI〕複製到整段。
  async function pausedCard(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0, pages: [] };
    const SCOPE = { gate: '改超過 150 行', why: '這次共改了 214 行', at: '原本寫的位置', fetch: '原本寫的指令' };
    const WAYS = [
      ['大工作', () => {}, [['做到哪', '停在「實作」'], ['程式在哪', '分支 foreman/1205-443'], ['抓回來', 'refs/foreman/paused-work:foreman/1205-443'], ['沒推的', '3 個提交還沒推上 GitHub'], ['接手', '複製給編輯器的 AI']], true],
      ['小修交回', (x) => { x.summary.scope = SCOPE; }, [['為什麼停', '214 行'], ['做到哪', '實作'], ['程式在哪', 'foreman/1205-443'], ['抓回來', 'paused-work'], ['沒推的', '3 個'], ['接手', '複製']], true],
      ['小修看不出來', (x) => { x.summary.scope = SCOPE; Object.assign(x.paused_work, { state: 'unknown', branch: null, fetch: null, why: '超過 10 秒還沒讀完' }); }, [['為什麼停', '214 行'], ['程式在哪', '原本寫的位置'], ['抓回來', '原本寫的指令'], ['做到哪', '實作'], ['改到一半的', '超過 10 秒還沒讀完']], false],
      ['沒開過分支', (x) => { x.paused_work = null; }, [], false],
    ];
    for (const [name, change, wants, copy] of WAYS) {
      const say = (t) => { r.bad.push(`暫停的卡 ${name} 寬 ${width}：${t}`); };
      try {
        const p = await copying(b, width, 'normal', r);
        const { page } = p;
        await page.route('**/api/panel?*job=443*', async (q) => {
          const got = await refetch(q);
          if (!got) return;
          const body = await got.json();
          change(body.panel);
          await q.fulfill({ response: got, json: body });
        });
        await openJob(page, 443);
        const rows = await page.$$eval('#sheet-body .kv', (els) => els.map((e) => [e.querySelector('.k')?.textContent ?? '', e.querySelector('.v')?.textContent ?? '']));
        const end = rows.findIndex(([k]) => k === '原本想做');
        const mine = rows.slice(0, end < 0 ? 0 : end);
        r.n++;
        if (end < 0) say(`沒有「原本想做」那列：${JSON.stringify(rows)}`);
        if (mine.length !== wants.length || wants.some(([k, t], i) => mine[i][0] !== k || !mine[i][1].includes(t))) say(`「原本想做」上面的列是 ${JSON.stringify(mine)}`);
        const wide = await page.$eval('#sheet-body', (e) => e.scrollWidth - e.clientWidth);
        const m = await measure(page, MIN_PX);
        if (wide > 0 || m.hscroll) say(`內容撐寬了 ${wide} 像素`);
        for (const f of m.findings.slice(0, 3)) say(`字級或對比：${JSON.stringify(f)}`);
        const b84 = '#sheet-body [data-button="B84"]';
        r.n++;
        if ((await page.locator(b84).count() > 0) !== copy) say(`〔複製給編輯器的 AI〕該${copy ? '有' : '沒有'}`);
        else if (copy) {
          await page.click(b84);
          const said = await page.waitForFunction((x) => document.querySelector(x).nextElementSibling?.textContent, b84, { timeout: 5000 }).then((h) => h.jsonValue(), () => '');
          if (said !== '已複製，貼到新對話') say(`按了複製寫「${said}」`);
          const clip = await page.evaluate(() => navigator.clipboard.readText());
          for (const w of ['接著做這件工作：「訂單匯出 CSV」', 'git -C /home/me/findmybook fetch /home/me/.local/share/foreman/foreman.db-repos/j443 refs/foreman/paused-work:foreman/1205-443\n', '怎樣算做完：\n1. 訂單頁按〔匯出〕會下載一份 CSV\n2. ', '計畫全文：\n# 訂單匯出 CSV']) if (!clip.includes(w)) say(`複製的那段沒有「${w}」：${clip}`);
        }
        if (name === '大工作' || name === '小修看不出來') await snap(page, { path: join(out, `work-paused-${copy ? 'ready' : 'unknown'}-${width}.png`) });
      } catch (e) {
        say(`走到一半停下：${String(e?.message ?? e).split('\n')[0]}`);
      }
    }
    for (const p of r.pages) await finish(p, r);
    delete r.pages;
    return r;
  }

  // 〔收尾〕（wrap-up，寬 1200）：〔帶我討論〕〔討論結果〕複製到的那句跟原文組的一樣、旁邊寫「已複製，貼到新對話」、焦點不動、
  // 換按別顆前一塊的字收掉、收到新資料後字還在；瀏覽器不讓複製時先換寫法、還是不行那句看得到、點一下整句選起來、不撐寬；
  // 「現在不用你的」攤開後收到新資料不收起；〔拿回來〕寫結果、送一次；〔放棄〕寫得出剩事會去哪（含還沒決定去處那排）。
  // 量版面的那幾處跑寬 845 與 1920。〔合併〕按兩下才送在「新面板其他要處理的事」查。
  async function wrapCopies(b) {
    const r = { bad: [], consoleErrors: [], n: 0, pages: [] };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`收尾的複製：${what}`); return yes; };
    const fx = await loadFx('wrap-up');
    const s = fx.snapshot;
    const sent = { n: 0 };
    const wide = async (page, name) => {
      for (const width of [845, 1920]) {
        await page.setViewportSize({ width, height: 900 });
        const m = await measure(page, MIN_PX);
        ok(!m.hscroll && !m.findings.length, `${name} 寬 ${width} ${m.hscroll ? '有橫向捲動' : m.findings[0]?.detail}`);
        await snap(page, { path: join(out, `work-wrap-${name}-${width}.png`) });
      }
      await page.setViewportSize({ width: 1200, height: 900 });
    };
    try {
      // 假資料做完的三件都掛在塊裡，沒有自己一組的：把 601 從塊裡拿出來，它才有〔討論結果〕（原本首頁每件做完的都有）。
      const p = await copying(b, 1200, 'wrap-up', r, { edit: (x) => { x.wrap_up.done.find((d) => d.job.id === 601).blocks = []; } });
      const { page } = p;
      page.on('request', (q) => { if (q.method() === 'POST' && new URL(q.url()).pathname.endsWith('/api/press') && q.postDataJSON()?.button === 'B81') sent.n++; });
      await page.click('[data-k="entry:wrap"]');
      await page.waitForSelector('.drawer[data-other="wrap"]');
      const clip = () => page.evaluate(() => navigator.clipboard.readText());
      const said = (row) => page.locator(`#drawer ${row} .talk [data-copied]`).first().textContent();
      const [one, two] = s.wrap_up.blocks.map((x) => ({ row: `[data-block="${x.id}"]`, text: `跑 '${s.discuss.exe}' job discuss ${x.id}，照它印的帶我把「${x.name}」談完` }));
      // 做完的那件：掛在一塊裡的用整塊的〔帶我討論〕談，自己一組的才有〔討論結果〕，從畫面上挑有那顆的。
      const id = Number(await page.locator('#drawer [data-done] .talk button').first().evaluate((e) => e.closest('[data-done]').dataset.done));
      const job = s.wrap_up.done.find((d) => d.job.id === id)?.job ?? {};
      const done = { row: `[data-done="${id}"]`, text: `跑 '${s.discuss.exe}' job discuss --job ${id}，照它印的跟我談「${job.title}」做得怎麼樣` };
      const press = async (x) => {
        const btn = `#drawer ${x.row} .talk button`;
        await page.click(btn);
        await page.waitForFunction((q) => document.querySelector(q)?.textContent, `#drawer ${x.row} .talk [data-copied]`, { timeout: 3000 }).catch(() => {});
        ok(await page.evaluate((q) => document.activeElement === document.querySelector(q), btn), `${x.row} 按完複製，鍵盤焦點不在那顆上`);
      };
      for (const x of [one, two, done]) {
        await press(x);
        ok((await said(x.row)) === '已複製，貼到新對話', `${x.row} 按完旁邊寫「${await said(x.row)}」`);
        ok((await clip()) === x.text, `${x.row} 複製到「${await clip()}」，該是「${x.text}」`);
      }
      ok(!(await said(one.row)), '剪貼簿已經換成別句，第一塊旁邊還寫著已複製');
      await p.redraw();
      ok((await said(done.row)) === '已複製，貼到新對話', '收到新資料後「已複製」不見了');

      // 第一種寫法被拒：改用另一種，照樣複製得到。兩種都不行：那句出現在下面，點一下整句選起來。
      await page.evaluate(() => { navigator.clipboard.writeText = () => Promise.reject(new Error('不准')); });
      await press(one);
      ok((await clip()) === one.text && (await said(one.row)) === '已複製，貼到新對話', `第一種寫法被拒後，剪貼簿是「${await clip()}」、旁邊寫「${await said(one.row)}」`);
      await page.evaluate(() => { document.execCommand = () => false; });
      for (const x of [two, done]) {
        await press(x);
        ok((await said(x.row)) === '瀏覽器不讓複製，自己選起來', `${x.row} 複製不了時寫「${await said(x.row)}」`);
        if (ok(await page.isVisible(`#drawer ${x.row} .raw`), `${x.row} 複製不了時沒把那句顯示出來`)) {
          await page.click(`#drawer ${x.row} .raw`);
          const got = await page.evaluate(() => String(getSelection()));
          ok(got === x.text, `${x.row} 點那句選到「${got}」，該是整句`);
        }
        await wide(page, `nocopy-${x === two ? 'block' : 'done'}`);
      }
      ok(!(await page.isVisible(`#drawer ${two.row} .raw`)), '換按別顆之後，前一塊的那句還留著');

      const fold = '#drawer [data-fold="wrap-idle"]';
      await page.click(`${fold} summary`);
      await p.redraw();
      ok(await page.evaluate((q) => document.querySelector(q)?.open, fold), '「現在不用你的」攤開後收到新資料就收起來了');

      // 〔拿回來〕：按一下就送、只送一次，結果寫在「收尾」標題下面；兩種寬度那顆都留在自己那件裡。
      const back = `${fold} [data-item="${s.wrap_up.dropped[0].id}"]`;
      const b81 = `${back} button[data-button="B81"]`;
      await page.click(b81);
      if (ok(await page.waitForSelector('#drawer .took .res[data-result="ok"]', { timeout: 5000 }).then(() => true, () => false), '按了〔拿回來〕，「收尾」標題下面沒寫結果')) ok((await page.textContent('#drawer .took')) === '完成：放回「收尾」了', `〔拿回來〕之後寫「${await page.textContent('#drawer .took')}」`);
      for (let i = 0; i < 20 && sent.n < 1; i++) await page.waitForTimeout(30);
      ok(sent.n === 1, `〔拿回來〕按一下送了 ${sent.n} 次，該是 1 次`);
      for (const width of [845, 1920]) {
        await page.setViewportSize({ width, height: 900 });
        const outside = await page.evaluate(([li, x]) => {
          const [a, c] = [li, x].map((q) => document.querySelector(q)?.getBoundingClientRect());
          return !a || !c || c.top < a.top || c.bottom > a.bottom || c.right > a.right + 1;
        }, [back, b81]);
        ok(!outside, `寬 ${width}〔拿回來〕跑到那件外面`);
      }
      await wide(page, 'take-back');
    } catch (e) {
      r.bad.push(`收尾的複製：走到一半停下：${String(e?.message ?? e).split('\n').slice(0, 3).join(' ')}`);
    }
    // 停在〔開始〕〔合併〕那兩件、還沒決定去處那排：〔放棄〕寫得出剩事會去哪。
    const at = (kind) => s.jobs.find((j) => j.you?.kind === kind).id;
    const undecided = s.jobs.find((j) => j.place === 'undecided' && j.buttons?.B31)?.id;
    for (const [name, id] of [['drop-start', at('confirm_start')], ['drop-merge', at('merge')], ['drop-undecided', undecided]]) {
      try {
        const p = await copying(b, 1200, 'wrap-up', r);
        const { page } = p;
        await openJob(page, id);
        if (name === 'drop-undecided') {
          const note = await page.locator('#drawer .dropnote').first().textContent().catch(() => null);
          ok(!!note?.includes('那件剩事一起記成不用做'), `還沒決定去處那排的〔放棄〕旁邊寫「${note}」`);
        } else {
          await showDrop(page);
          ok((await page.locator('#drawer [data-button="B23"]').count()) > 0, `工作 ${id} 的說明沒有〔放棄〕`);
          const foot = await page.textContent('#drawer .dfoot');
          ok(foot.includes('「收尾」裡那件剩事一起記成不用做'), `工作 ${id} 的〔放棄〕沒寫剩事會去哪：${foot}`);
        }
        await wide(page, name);
      } catch (e) {
        r.bad.push(`收尾的複製 ${name}：走到一半停下：${String(e?.message ?? e).split('\n')[0]}`);
      }
    }
    for (const p of r.pages) await finish(p, r);
    delete r.pages;
    return r;
  }

  // ---- 修過的錯誤：原本首頁試用時找到、修好的面板錯誤，改在新面板的說明欄查（每條開一頁） ----
  // 從這裡到〈新面板試用後的修正〉結束，等待上限（2～10 秒）都只防卡死，不拿秒數判過不過：假後端當場回，等不到就往下、由後面的比對寫紅字。
  // 要放寬只有一種情況：網頁本身的過場或重畫變慢，而且確定不是錯。
  const POPS = ['revise', 'wait', 'more'];
  // 過場（說明滑進來、滑鼠指著變色）做完：等條件，不等固定時間。一直轉的圖示（AI 執行中）不算，不然每次都等滿。
  // 3 秒只防卡死：過場都在 0.5 秒內，等滿了照樣往下（後面的比對自己會紅）；過場改長時才要放寬。
  const settle = (page) => page.waitForFunction(() => !document.getAnimations().some((a) => a.playState === 'running' && Number.isFinite(a.effect?.getComputedTiming().endTime)), null, { timeout: 3000 }).catch(() => {});
  // 點開一件：收著的區塊先展開、開著的說明先關；等說明換成那件、內容不是讀取中。
  // 10 秒只防卡死：假後端回面板內容在 1 秒內，GitHub 慢的機器也不到 5 秒；等不到回 false 由呼叫的條目寫紅字。
  async function openCard(page, id) {
    for (let i = 0; i < 4 && (await page.locator('.drawer').count()); i++) await page.keyboard.press('Escape');
    while (await page.locator('.fold-h[aria-expanded="false"]').count()) await page.locator('.fold-h[aria-expanded="false"]').first().click();
    const card = page.locator(`#main [data-id="${id}"]`);
    if (!(await card.count())) return false;
    await card.click();
    const ok = await page.waitForFunction((i) => !!document.querySelector(`#drawer .drawer[data-job="${i}"]`) && !document.querySelector('#sheet-body')?.textContent.includes('讀取中'), id, { timeout: 10_000 }).then(() => true, () => false);
    await settle(page);
    return ok;
  }
  const closePops = async (page) => { for (const k of POPS) if ((await page.locator(`#drawer [data-k="pop:${k}"][aria-expanded="true"]`).count())) await page.click(`#drawer [data-k="pop:${k}"]`); };
  // 找一顆按鈕在底部哪一堆：main 主要那顆、acts 按鈕列其他顆、above 按鈕列上面、revise／wait／more 三個選單（找到就讓那個選單開著）。
  async function findButton(page, code) {
    const one = `[data-button="${code}"]`;
    const count = (sel) => page.locator(sel).count();
    if (await count(`#drawer .dfoot .acts ${one}`)) return { sel: `#drawer .dfoot .acts ${one}`, where: (await count(`#drawer .dfoot .acts ${one}.pri`)) ? 'main' : 'acts' };
    if (await count(`#drawer .dfoot .fa ${one}`)) return { sel: `#drawer .dfoot .fa ${one}`, where: 'above' };
    for (const k of POPS) {
      const toggle = page.locator(`#drawer [data-k="pop:${k}"]`);
      if (!(await toggle.count())) continue;
      if ((await toggle.getAttribute('aria-expanded')) !== 'true') await toggle.click();
      if (await count(`#drawer .dfoot > .pop ${one}`)) return { sel: `#drawer .dfoot > .pop ${one}`, where: k };
    }
    await closePops(page);
    return null;
  }
  // 改整包裡的一件、改那件的面板內容：home(整包, 那件)、panel(面板內容)；沒設就原樣回。
  const tweak = (c) => async (page) => {
    await page.route('**/api/home?*', async (route) => {
      const res = await refetch(route);
      if (!res) return;
      const body = await res.json();
      const s = body.snapshot ?? body;
      const job = s.jobs.find((j) => j.id === c.id);
      if (job && c.home) c.home(job, s);
      await route.fulfill({ response: res, json: body });
    });
    await page.route('**/api/panel?*', async (route) => {
      if (!c.panel) return route.fallback();
      const res = await refetch(route);
      if (!res) return;
      const body = await res.json();
      c.panel(body.panel ?? body);
      await route.fulfill({ response: res, json: body });
    });
  };

  // 一條開一頁：開頁、等畫完、跑、收主控台錯誤、關頁。route(c, sent) 是開網址之前要裝的攔截。
  // tag：對不上的字前面寫哪一段（預設「修過的錯誤 寬 W」）。
  async function fixPage(b, width, r, f, name, fn, { route = null, clock = false, tag: at = `修過的錯誤 寬 ${width}` } = {}) {
    const c = { id: null, home: null, panel: null };
    const sent = [];
    const p = await openWork(b, width, f, { clock, before: route ? route(c, sent) : tweak(c) });
    const { page } = p;
    page.setDefaultTimeout(8000);
    const tag = `${at} ${name}`;
    try {
      await ready(page);
      r.bad.push(...(await fn(page, width, c, sent)).map((x) => `${tag}：${x}`));
    } catch (e) {
      r.bad.push(`${tag}：走到一半停下：${String(e?.message ?? e).split('\n')[0]}`);
    }
    r.ran.push(name);
    r.n++;
    await finish(p, r);
  }

  // ---- 要你本人看、另一個 AI、統籌工作：原本首頁這五段，改在新面板點開那件、在說明欄查（每條開一頁） ----
  // 原本都量兩種寬，這裡在 390 與 1200 各跑一次；「不該畫那列」那幾條原本只量一種寬，只在 1200 跑。
  const LEAD_DONE_PILES = '結束這件@main、放棄@more、晚點提醒@more';
  const ASKED_BOTH = ['要你本人看 direction', '要你本人看 plan', '要你本人看 late', '另一個 AI 查到的 checking', '另一個 AI 查到的 found', '另一個 AI 查到的 not_found',
    '看卡住 looking', '看卡住 seen', '看卡住 not_seen', '統籌工作的勾 panel', '統籌工作的勾 direction', '統籌工作的勾 off',
    '統籌工作全部結束 done', '統籌工作全部結束 doing', '統籌工作全部結束 ten', '統籌工作全部結束 many'];
  const ASKED_WIDE = ['另一個 AI 查到的 沒那一筆', '看卡住 沒看過', '看卡住 不在做'];
  // 打開說明自動送的「看過這件」不收：假後端回的那件沒有換掉的內容，會把改過的蓋掉。其他照常送到假後端。
  const noSeen = (page) => page.route('**/api/press*', (x) => (x.request().postDataJSON()?.action === 'job_seen' ? x.fulfill({ json: { format: 4, ok: false, error: 'refused', reason: 'not_now' } }) : x.fallback()));
  // 整包裡好幾件一起改：edit(整包)。
  const homeEdit = (edit) => (page) => page.route('**/api/home?*', async (route) => {
    const res = await refetch(route);
    if (!res) return;
    const body = await res.json();
    edit(body.snapshot ?? body);
    await route.fulfill({ response: res, json: body });
  });
  // 說明欄看得到的全部字與輸入框提示：三個選單一個一個打開來讀，讀完都收起來。
  async function drawerText(page) {
    const read = () => page.evaluate(() => [document.querySelector('#drawer')?.textContent ?? '', ...[...document.querySelectorAll('#drawer textarea')].map((e) => e.placeholder)].join(' '));
    await closePops(page);
    let all = await read();
    for (const k of POPS) {
      if (!(await page.locator(`#drawer [data-k="pop:${k}"]`).count())) continue;
      await page.click(`#drawer [data-k="pop:${k}"]`);
      all += ` ${await read()}`;
      await page.click(`#drawer [data-k="pop:${k}"]`);
    }
    return all;
  }
  // 勾選框勾著沒：先用 findButton 找到它在哪一堆（在選單裡會讓選單開著），null 是哪裡都沒有。
  const boxOn = async (page, code) => ((await findButton(page, code)) ? page.isChecked(`#drawer input[data-button="${code}"]`) : null);
  // 把頁面時鐘撥過「剛打開 0.6 秒內按不算」與兩下之間的間隔。
  const pastGap = async (page) => setClock(page, (await page.evaluate(() => Date.now())) + CONFIRM_GAP_MS + 100);
  // 等這一下送出的回應回來：重複送出的第二筆若有，這時也已經送出、數得到。
  // 5 秒只防卡死：假後端當場回；等不到回 null，後面數送出幾次照樣會紅。
  const pressed = (page, code) => page.waitForResponse((x) => x.url().includes('/api/press') && x.request().postDataJSON()?.button === code, { timeout: 5000 }).catch(() => null);
  const shotAsked = (page, name) => snap(page, { path: join(out, `work-${name}.png`) });
  const sideWide = (page) => page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
  // 「另一個 AI」那格：查的 AI 寫的字當純文字放，格子裡只有一塊照原樣換行的 .doc、裡面沒有別的標籤。
  const otherRow = (page) => page.evaluate(() => {
    const v = [...document.querySelectorAll('#drawer .sb .kv')].find((r) => r.querySelector('.k')?.textContent === '另一個 AI')?.querySelector('.v');
    return v ? { text: v.textContent, plain: v.children.length === 1 && v.firstElementChild.matches('.doc') && v.firstElementChild.children.length === 0 } : null;
  });
  // 那格捲進說明欄看得到的地方再截：系統提醒黏在最上面，不捲會被蓋住。
  const showOther = (page, block) => page.evaluate((at) => [...document.querySelectorAll('#drawer .sb .kv .k')].find((k) => k.textContent === '另一個 AI')?.scrollIntoView({ block: at }), block);

  // 計畫標了要你本人看：方向頁、核准卡、過了才標三種都寫得出誰標的、為什麼，框勾著、旁邊沒有勾了也沒用的那顆；
  // 核准卡取消勾先寫會怎樣，按紅色那顆才送一次。
  const LOOKS = [
    ['direction', 'trouble', 470, '你標的。', '一定會停下給你看'],
    ['plan', 'normal', 412, '審計畫的 AI 標的：會刪掉 4 間停用門市的庫存紀錄，刪了救不回來。', '寫好會再停在這裡給你看'],
    ['late', 'trouble', 461, '編輯器裡的 AI 標的：會用到門市系統的正式帳號。', '這份計畫已經過了，退回重寫時才會停下給你看。'],
  ];
  const lookHome = homeEdit((s) => {
    const plan = s.jobs.find((j) => j.id === 412);
    if (!plan) return;
    plan.look = { who: 'review', why: '會刪掉 4 間停用門市的庫存紀錄，刪了救不回來。', review_why: null, late: false, off: 'go', by: 'plan' };
    plan.grants = { ...plan.grants, plan: true };
    delete plan.buttons.B15;
    plan.buttons.B76 = { can: true, check: { risk: 'high', off: 'go' } };
  });
  const lookAt = ([name, , id, who, more]) => async (page, width) => {
    const bad = [];
    const sent = [];
    page.on('request', (x) => { if (x.method() === 'POST' && x.postDataJSON()?.button === 'B76') sent.push(x.postDataJSON().input.on); });
    if (!(await openCard(page, id))) return [`${id} 的說明沒打開`];
    const said = await drawerText(page);
    for (const want of [who, more]) if (!said.includes(want)) bad.push(`沒寫「${want}」`);
    if (await findButton(page, 'B15')) bad.push('還列〔計畫審過就直接做〕');
    const on = await boxOn(page, 'B76');
    if (on === null) return [...bad, 'B76 的框不在底部也不在選單裡'];
    if (!on) bad.push('框沒勾著');
    // 方向全文長，那列要捲下去才看得到：截圖截得到它。
    await page.evaluate(() => [...document.querySelectorAll('#drawer .risk')].at(-1)?.scrollIntoView({ block: 'nearest' }));
    await shotAsked(page, `look-${name}-${width}`);
    if (name !== 'plan') return bad;
    await pastGap(page); // 剛打開的 0.6 秒內按不算
    await page.click('#drawer input[data-button="B76"]');
    const pop = (await page.textContent('#drawer .over .pop', { timeout: 3000 }).catch(() => '')) ?? '';
    if (!pop.startsWith('確定拿掉？') || !pop.includes('這份計畫就算你核准了，會直接開始做')) bad.push(`取消勾跳出的是「${pop}」`);
    if (sent.length) bad.push('還沒按紅色那顆就送了');
    await shotAsked(page, `look-off-${width}`);
    await pastGap(page);
    const back = pressed(page, 'B76');
    await page.click('#drawer .over .pop .confirm');
    await back;
    if (sent.join() !== 'false') bad.push(`按紅色那顆送出 ${JSON.stringify(sent)}，該是一次取消勾`);
    return bad;
  };

  // 失敗卡「另一個 AI」那格（另一個 AI 查這次停下的原因）：正在查、查完、沒查出來三種。
  const CHECKUPS = [
    ['checking', 454, '正在查原因，最晚'],
    ['found', 463, '它的看法：再跑一次多半會過（原本的原因照舊在上下兩列）\n查到：紅的是 search::two_tabs 的分頁數'],
    ['not_found', 453, '沒查出來：查超過 20 分鐘。'],
  ];
  // 正在做的工作「另一個 AI」那格（另一個 AI 看做事的 AI 有沒有卡住）：正在看、看完、沒看成三種。
  const STALLS = [
    ['looking', 'normal', 418, '派它去看有沒有卡住，正在看，最晚'],
    ['seen', 'trouble', 458, '看完：卡住了。這是它的看法。\n查到：最後一個動作是 Bash「flock'],
    // 461 是一直重複同一動作那種：開頭寫存下的細節，不寫「一直做同一個動作」那句。
    ['not_seen', 'trouble', 461, '最近一次在 09:24:40。動作：Bash git push origin HEAD。回來的開頭：「Connection timed out」，09:25 派它去看有沒有卡住，沒看成：看超過 20 分鐘。\n看到一半寫下的：它在等 <b>git push</b> 的回應\n這次執行已經看過 1 次。'],
  ];
  const otherAt = (shot, id, want, block) => async (page, width) => {
    if (!(await openCard(page, id))) return [`${id} 的說明沒打開`];
    const bad = [];
    const row = await otherRow(page);
    if (row === null) bad.push('說明欄沒有「另一個 AI」那格');
    else {
      if (!row.text.includes(want)) bad.push(`那格寫的是「${row.text}」，該有「${want}」`);
      if (!row.plain) bad.push('那格不是一塊純文字');
    }
    if (await sideWide(page)) bad.push('有橫向捲動');
    await showOther(page, block);
    await shotAsked(page, `${shot}-${width}`);
    return bad;
  };
  const noOther = (id, why) => async (page) => {
    if (!(await openCard(page, id))) return [`${id} 的說明沒打開`];
    return (await otherRow(page)) === null ? [] : [`${why}也畫了那格`];
  };

  // 統籌工作的〔子線計畫審過就直接做〕：框勾著、按一下就送；底下那件的「風險」與拿掉標記前那句，寫得出是哪一件勾的。
  const LEAD_SAYS = '勾了〔子線計畫審過就直接做〕：';
  const LEADS = [
    ['panel', 'normal', 430, 'B16', ''],
    ['direction', 'trouble', 470, null, `「門市庫存上線」${LEAD_SAYS}計畫審過就往下做，不會停下給你看，除非審計畫的 AI 說要先給你看。`],
    ['off', 'normal', 412, 'B76', `「門市庫存上線」${LEAD_SAYS}拿掉之後，這份計畫就算你核准了，會直接開始做。`],
  ];
  const leadHome = homeEdit((s) => {
    for (const kid of s.jobs.filter((j) => j.id === 470 || j.id === 412)) Object.assign(kid, { parent: { id: 20, title: '門市庫存上線' }, lead_plan: true, look: null });
    const plan = s.jobs.find((j) => j.id === 412);
    if (plan) {
      plan.look = { who: 'review', why: '會刪掉 4 間停用門市的庫存紀錄，刪了救不回來。', review_why: null, late: false, off: 'go', by: 'children_plan' };
      delete plan.buttons.B15;
      plan.buttons.B76 = { can: true, check: { risk: 'high', off: 'go' } };
    }
    // 〔子線審過就自己合〕還沒做，後端不給：截圖照現在真的會看到的樣子。
    for (const j of s.jobs) delete j.buttons.B55;
  });
  const leadAt = ([name, , id, code, want]) => async (page, width) => {
    const bad = [];
    const sent = [];
    page.on('request', (x) => { if (code && x.method() === 'POST' && x.postDataJSON()?.button === code) sent.push(x.postDataJSON().input.on); });
    if (!(await openCard(page, id))) return [`${id} 的說明沒打開`];
    const box = `#drawer input[data-button="${code}"]`;
    if (code && !(await boxOn(page, code))) bad.push('框沒列出來，或沒勾著');
    await pastGap(page); // 剛打開的 0.6 秒內按不算
    if (name === 'off') await page.click(box, { timeout: 2000 }).catch(() => bad.push('框按不動'));
    const said = name === 'off' ? ((await page.textContent('#drawer .over .pop', { timeout: 2000 }).catch(() => '')) ?? '') : await drawerText(page);
    if (!said.includes(want)) bad.push(`沒寫「${want}」，寫的是「${said.slice(0, 200)}」`);
    if (name === 'direction') await page.evaluate(() => [...document.querySelectorAll('#drawer .risk')].at(-1)?.scrollIntoView({ block: 'nearest' }));
    if (name === 'panel') await findButton(page, code);
    await shotAsked(page, `lead-${name}-${width}`);
    if (name === 'panel') {
      const back = pressed(page, code);
      await page.click(box, { timeout: 2000 }).catch(() => bad.push('框按不動'));
      await back;
      if (sent.join() !== 'false') bad.push(`按一下送出 ${JSON.stringify(sent)}，該是一次取消勾`);
    }
    return bad;
  };

  // 統籌工作底下的小條、AI 的判斷與〔結束這件〕：normal 的 435 全部結束、430 還在做；10 件與 30 件的改整包。
  // 原本總表列上的小條改查指揮線那排的卡寫的件數；列上那句改查說明欄「你要做的」那列。
  const LEAD_DONE = [
    ['done', 435, null, ['全部結束', '做完 3・放棄 1', '目標達到', '12/9 08:02 看的'], 4],
    ['doing', 430, null, ['1／3 件結束', '先看那一件', '12/9 09:24 看的，12/10 09:00 再看一次'], 3],
    ['ten', 435, { done: 8, cancelled: 2, total: 10 }, ['做完 8・放棄 2'], 10],
    ['many', 435, { done: 27, cancelled: 3, total: 30 }, ['做完 27・放棄 3'], 2],
  ];
  const leadDoneHome = (id, children) => homeEdit((s) => {
    if (children) s.jobs.find((j) => j.id === id).children = children;
    for (const j of s.jobs) delete j.buttons.B55;
  });
  const leadDoneAt = ([name, id, children, wants, cells]) => async (page, width) => {
    const bad = [];
    const sent = [];
    page.on('request', (x) => { if (x.method() === 'POST' && x.postDataJSON()?.button === 'B85') sent.push(x.postDataJSON()); });
    const kids = children ?? (await loadFx('normal')).snapshot.jobs.find((j) => j.id === id).children;
    const card = `#main .lead[data-id="${id}"]`;
    const count = `底下 ${kids.total} 件，做完 ${kids.done} 件${kids.cancelled ? `，放棄 ${kids.cancelled} 件` : ''}`;
    const k = (await page.textContent(`${card} .ld-k`, { timeout: 3000 }).catch(() => null)) ?? '';
    if (k !== count) bad.push(`指揮線那排的卡寫「${k}」，該是「${count}」`);
    await page.locator(card).scrollIntoViewIfNeeded().catch(() => {});
    await shotAsked(page, `lead-${name}-list-${width}`);
    if (!(await openCard(page, id))) return [...bad, `${id} 的說明沒打開`];
    const todo = (await page.textContent('#drawer [data-row="todo"]').catch(() => '')) ?? '';
    if (id === 435 && !todo.includes(`底下 ${kids.total} 件都結束了，要結束「門市庫存上線」嗎？`)) bad.push(`「你要做的」那列寫「${todo}」`);
    const said = await drawerText(page);
    for (const w of wants) if (!said.includes(w)) bad.push(`說明欄沒寫「${w}」：${said.slice(0, 300)}`);
    const bar = await page.$$eval('#drawer .kids .p5 i', (els) => els.map((e) => [e.className, Math.round(e.getBoundingClientRect().width)]));
    if (bar.length !== cells) bad.push(`說明欄的小條是 ${JSON.stringify(bar)}，該是 ${cells} 格`);
    if (name === 'many' && !(bar[0]?.[1] > bar[1]?.[1] * 5 && bar[1]?.[1] >= 6)) bad.push(`長條沒照比例：${JSON.stringify(bar)}`);
    // 被切掉的字 textContent 照樣讀得到，要量位置。
    const cut = await page.$eval('#drawer .kids', (e) => Math.round(e.lastElementChild.getBoundingClientRect().right - e.closest('.v').getBoundingClientRect().right)).catch(() => null);
    if (cut === null) bad.push('說明欄沒有小條');
    else if (cut > 0) bad.push(`小條旁的件數超出那格 ${cut}px，被切掉`);
    const m = await measure(page, MIN_PX);
    if (m.hscroll) bad.push('有橫向捲動');
    // 手機寬度的三顆排法只剩圖示、字收成 0（名字在 aria-label），不算字太小。
    for (const f of m.findings.filter((x) => !(width < 640 && x.detail === '0px'))) bad.push(`字級或對比：${f.detail}：${f.label}`);
    await page.evaluate(() => document.querySelector('#drawer .kids')?.scrollIntoView({ block: 'nearest' }));
    await shotAsked(page, `lead-${name}-panel-${width}`);
    const end = await findButton(page, 'B85');
    if (!!end !== (id === 435)) bad.push(end ? '還在做的也有〔結束這件〕' : '全部結束了卻沒有〔結束這件〕');
    if (name !== 'done') return bad;
    // 原本底部整串是〔結束這件〕〔放棄〕〔晚點提醒〕：主要那顆是〔結束這件〕，另外兩顆照先後在〔更多〕；整串比，多一顆少一顆都紅。
    const piles = (await wayLook(page)).piles;
    if (piles !== LEAD_DONE_PILES) bad.push(`底部按鈕是「${piles}」，該是「${LEAD_DONE_PILES}」`);
    await pastGap(page); // 剛打開的 0.6 秒內按不算
    const back = pressed(page, 'B85');
    await page.click('#drawer [data-button="B85"]');
    await back;
    // 結束之後：指揮線那排沒有這件、說明欄寫已結束、主要那顆換成〔重新開啟〕。
    const moved = await page.waitForFunction(() => !document.querySelector('#main .lead[data-id="435"]') && document.querySelector('#drawer .drawer[data-job="435"]')?.textContent.includes('已結束') && !!document.querySelector('#drawer .dfoot .acts .pri[data-button="B90"]'), null, { timeout: 3000 }).then(() => true, () => false);
    if (!moved) bad.push(`按了〔結束這件〕，沒移到已結束：${(await page.textContent('#drawer .drawer').catch(() => '')).slice(0, 200)}`);
    if (sent.length !== 1 || sent[0].action !== 'lead_finish') bad.push(`送出 ${JSON.stringify(sent)}，該是一次 lead_finish`);
    return bad;
  };

  async function askedYou(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0, ran: [] };
    const tag = `新面板要你本人看與另一個 AI 寬 ${width}`;
    const due = width === 1200 ? [...ASKED_BOTH, ...ASKED_WIDE] : ASKED_BOTH;
    const run = (f, name, fn, opts = {}) => (due.includes(name) ? fixPage(b, width, r, f, name, fn, { ...opts, tag }) : null);
    for (const v of LOOKS) await run(v[1], `要你本人看 ${v[0]}`, lookAt(v), { route: () => async (page) => { await lookHome(page); await noSeen(page); }, clock: v[0] === 'plan' });
    for (const [name, id, want] of CHECKUPS) await run('trouble', `另一個 AI 查到的 ${name}`, otherAt(`checkup-${name}`, id, want, 'start'));
    await run('trouble', '另一個 AI 查到的 沒那一筆', noOther(465, '沒有那一筆的 465 '));
    for (const [name, f, id, want] of STALLS) await run(f, `看卡住 ${name}`, otherAt(`stall-${name}`, id, want, 'center'));
    await run('normal', '看卡住 沒看過', noOther(460, '沒看過的 460 '));
    // 不在做的（422 在等）：面板資料就算帶了看卡住也不畫，只有正在做的才畫。
    let fed = false;
    const feed = (o) => {
      if (!o || typeof o !== 'object') return;
      if ('stall' in o && 'denied' in o) {
        o.stall = { state: 'seen', ring: 'quiet', mark: 1, look: 'stuck', found: '塞進來的', advice: null, why: null, at: 2, ended_at: 3, due_at: null, looked: 1, capped: false };
        fed = true;
      }
      Object.values(o).forEach(feed);
    };
    await run('normal', '看卡住 不在做', async (page, w, c) => {
      const bad = await noOther(422, '不在做的 422 ')(page);
      return fed ? bad : ['422 的面板資料沒塞進看卡住（找不到 stall 欄）'];
    }, { route: (c) => { c.panel = feed; return tweak(c); } });
    for (const v of LEADS) await run(v[1], `統籌工作的勾 ${v[0]}`, leadAt(v), { route: () => async (page) => { await leadHome(page); await noSeen(page); }, clock: true });
    for (const v of LEAD_DONE) await run('normal', `統籌工作全部結束 ${v[0]}`, leadDoneAt(v), { route: () => leadDoneHome(v[1], v[2]), clock: v[0] === 'done' });
    for (const name of due) if (!r.ran.includes(name)) r.bad.push(`${tag}：「${name}」沒跑到`);
    delete r.ran;
    return r;
  }

  // ---- 停下的路：原本首頁「停下的都有路走」，改在新面板的說明欄查（每條開一頁） ----
  // 每件：發生什麼、底部每顆按鈕在哪一堆、哪顆是主要的、說明句都對，送得出去。說明要是正常字色（跟說明欄內文同一個），不是較淡的灰。
  // 原本量兩種寬，這裡在 390 與 1200 各跑一次。
  const WAYS = ['看不出來', '只差你按合併', '這次沒判', '跳過交接', '先不清', '正在做按暫停'];
  const WAY_DROP = '放棄要寫一句原因，按兩下才送出。';
  // 底部每顆按鈕在哪一堆（三個選單一個一個打開讀）、藍的是哪幾顆、每句說明與字色；說明欄的每一格與完成條件逐條的判定。
  // 藍的：主要那顆，或按鈕列上面那塊裡不是淡色樣式的（改完成條件時的〔送出新的完成條件〕）。
  async function wayLook(page) {
    const read = (sel, w) => page.$$eval(sel, (els, at) => els.map((e) => ({
      label: (e.querySelector(':scope > b') ?? e).textContent,
      where: at === 'acts' && e.classList.contains('pri') ? 'main' : at,
      blue: e.classList.contains('pri') || (at === 'above' && !/\b(line|ghost|confirm)\b/.test(e.className)),
    })), w);
    const notes = (sel) => page.$$eval(sel, (els) => els.map((e) => ({ text: e.textContent, pale: getComputedStyle(e).color !== getComputedStyle(document.querySelector('#drawer .sb')).color })));
    await closePops(page);
    const btns = [...(await read('#drawer .dfoot .acts button[data-button]', 'acts')), ...(await read('#drawer .dfoot .fa button[data-button]', 'above'))];
    const says = await notes('#drawer .dfoot .fa .foot-note');
    for (const k of POPS) {
      if (!(await page.locator(`#drawer [data-k="pop:${k}"]`).count())) continue;
      await page.click(`#drawer [data-k="pop:${k}"]`);
      btns.push(...(await read('#drawer .dfoot > .pop button[data-button]', k)));
      says.push(...(await notes('#drawer .dfoot > .pop .foot-note')));
      await page.click(`#drawer [data-k="pop:${k}"]`);
    }
    return {
      kv: await page.evaluate(() => Object.fromEntries([...document.querySelectorAll('#drawer .sb .kv')].map((e) => [e.querySelector('.k')?.textContent, e.querySelector('.v')?.textContent ?? '']))),
      piles: btns.map((x) => `${x.label}@${x.where}`).join('、'),
      blue: btns.filter((x) => x.blue).map((x) => x.label).join('、'),
      notes: says.map((x) => x.text),
      pale: says.filter((x) => x.pale).length,
      crit: await page.$$eval('#drawer .crit .vd', (els) => els.map((e) => e.textContent)),
    };
  }
  // piles 照這個順序寫：按鈕列、按鈕列上面、要求修改、暫不處理、更多；同一堆照原本首頁底部由左到右的先後。
  const waySee = async (page, id, { what, piles, blue, notes }) => {
    const bad = [];
    if (!(await openCard(page, id))) return { bad: [`${id} 的說明沒打開`], got: null };
    const got = await wayLook(page);
    if (what !== undefined && got.kv['發生什麼'] !== what) bad.push(`「發生什麼」寫「${got.kv['發生什麼']}」`);
    if (got.piles !== piles) bad.push(`底部按鈕是「${got.piles}」，該是「${piles}」`);
    if (got.blue !== blue) bad.push(`藍的是「${got.blue}」，該是「${blue}」`);
    // 說明句分在各堆，照堆的順序（按鈕列上面、要求修改、暫不處理、更多）比；每句都要在、不多、先後不亂。
    if (JSON.stringify(got.notes) !== JSON.stringify(notes)) bad.push(`說明是 ${JSON.stringify(got.notes)}，該是 ${JSON.stringify(notes)}`);
    if (got.pale) bad.push(`${got.pale} 句說明不是正常字色`);
    return { bad, got };
  };
  const wayShot = async (page, width, name) => {
    const m = await measure(page, MIN_PX);
    const found = m.findings.filter((x) => !(width < 640 && x.detail === '0px'));
    await snap(page, { path: join(out, `work-way-out-${name}-${width}.png`) });
    return m.hscroll || found.length ? [`（${name}）橫向捲動 ${m.hscroll}、字級或對比 ${found.map((f) => `${f.detail}：${f.label}`).join('；')}`] : [];
  };
  const wayOk = async (page, said) => ((await page.waitForSelector('#drawer .res[data-result="ok"]', { timeout: 5000 }).then(() => true, () => false)) ? [] : [`${said}沒出現成功的字`]);

  // 看不出來：有問題的條件排前面、原文不重複放；編輯框打開時只有送出那顆是藍的，填的照原本的順序。
  async function wayCantTell(page, width, c) {
    const { bad, got } = await waySee(page, 469, {
      what: '「審程式」有 1 條完成條件看不出來有沒有達到，所以停下等你。這次沒有退回重做。',
      piles: '重試@main、暫停@wait、放棄@more、晚點提醒@more', blue: '重試',
      notes: ['條件寫得不清楚，先按〔改完成條件〕再按〔重試〕；條件沒問題，直接按〔重試〕。', '〔重試〕：退回「實作」，從那一步起重做一輪。', WAY_DROP],
    });
    if (!got) return bad;
    if (got.crit.join('、') !== '看不出來、達到') bad.push(`條件的順序是「${got.crit.join('、')}」`);
    if (got.kv['原文'] !== undefined) bad.push('完成條件那格寫過的又放一次原文');
    bad.push(...(await wayShot(page, width, '1-cant-tell')));
    await page.click('#drawer .crit-act button[data-button="B71"]');
    const box = '#drawer textarea[data-draft="crit:469"]';
    if (!(await page.waitForSelector(box, { timeout: 5000 }).then(() => true, () => false))) return [...bad, '〔改完成條件〕沒攤開編輯框'];
    const filled = await page.inputValue(box);
    if (filled !== '書單頁桌機寬度排成兩欄\n手機上看起來不擠') bad.push(`編輯框填的是「${filled}」`);
    const open = await wayLook(page);
    if (open.blue !== '送出新的完成條件') bad.push(`編輯框打開時藍的是「${open.blue}」`);
    await page.fill(box, '書單頁桌機寬度排成兩欄\n寬 500 時書單排成一欄，書名不被截斷');
    await page.fill('#drawer textarea[data-draft="critwhy:469"]', '寫清楚多寬算不擠');
    bad.push(...(await wayShot(page, width, '2-edit')));
    // 送出後說明重抓：這時是改過的第 3 版，逐條還沒判；為什麼看不出來要還看得到。
    c.panel = (p) => {
      if (p.criteria) Object.assign(p.criteria, { version: 3, judged_version: 2, items: [{ text: '書單頁桌機寬度排成兩欄', verdict: null, evidence: null }, { text: '寬 500 時書單排成一欄，書名不被截斷', verdict: null, evidence: null }] });
    };
    await page.click('#drawer .crit-edit button[data-button="B71"]');
    bad.push(...(await wayOk(page, '送出新的完成條件')));
    const done = await page.waitForFunction(() => document.querySelector('#drawer')?.textContent.includes('條件已經改好，按〔重試〕照新的判。'), null, { timeout: 5000 }).then(() => true, () => false);
    const after = await wayLook(page);
    if (!done) bad.push(`改完條件後「發生什麼」寫「${after.kv['發生什麼']}」`);
    if (!after.kv['原文']?.includes('也沒有寫多寬算不擠')) bad.push('改完條件後看不到上次為什麼看不出來');
    if (after.notes.some((t) => t.includes('先按〔改完成條件〕'))) bad.push('條件改好了還叫人先改條件');
    if (after.blue !== '重試') bad.push(`改完條件後藍的是「${after.blue}」`);
    bad.push(...(await wayShot(page, width, '3-edited')));
    return bad;
  }
  // 只差你按〔合併〕的：不寫成沒做完。
  async function wayOnlyMerge(page) {
    if (!(await openCard(page, 465))) return ['465 的說明沒打開'];
    const what = (await wayLook(page)).kv['發生什麼'];
    return what === '在等你按〔合併〕，原因在下面。' ? [] : [`「發生什麼」寫「${what}」`];
  }
  // 上一輪看不出來、這次是 AI 自己說不過停的：只列條件，不把上一輪的判定寫成這次的。
  async function wayNotJudged(page, width) {
    if (!(await openCard(page, 469))) return ['469 的說明沒打開'];
    const got = await wayLook(page);
    const says = got.kv['完成條件'] ?? '';
    const bad = got.crit.join('、') !== '還沒判、還沒判' || says.includes('憑：') || !says.includes('這次停下前沒有逐條判。') ? [`這次沒判，「完成條件」卻寫「${says}」`] : [];
    return [...bad, ...(await wayShot(page, width, '7-not-judged'))];
  }
  // 程式合併之後停下的：有〔跳過〕、沒有〔放棄〕，按兩下才送。
  const waySkip = (id, name, step, label, note) => async (page, width) => {
    const { bad, got } = await waySee(page, id, {
      what: `程式已經合併進主分支，只剩「${step}」沒做完，原因在下面。`,
      piles: `重試@main、暫停@wait、${label}@more、晚點提醒@more`, blue: '重試',
      notes: [`〔重試〕：只重做「${step}」這一步。`, note],
    });
    if (!got) return bad;
    bad.push(...(await wayShot(page, width, name)));
    const skip = await findButton(page, 'B82');
    if (!skip) return [...bad, `找不到〔${label}〕`];
    await pastGap(page); // 剛打開的 0.6 秒內按不算
    await page.click(skip.sel);
    const armed = await page.textContent(skip.sel).catch(() => '');
    if (armed !== `確定${label}？`) bad.push(`按第一下後寫「${armed}」`);
    await pastGap(page);
    await page.click(skip.sel);
    return [...bad, ...(await wayOk(page, label))];
  };
  // 正在做的：〔暫停〕〔放棄〕都有，按〔暫停〕就移走。
  async function wayWorking(page, width) {
    const { bad, got } = await waySee(page, 458, {
      piles: '暫停@wait、放棄@more', blue: '',
      notes: ['〔暫停〕：AI 停下來，做到一半的留著，移到左欄「暫停」；之後按〔繼續〕再按〔開始〕，從這一步重新做。', '放棄會關掉 PR，資料夾留一天才刪。沒做完的程式碼會先推到 GitHub 的分支。', WAY_DROP],
    });
    if (!got) return bad;
    bad.push(...(await wayShot(page, width, '6-working')));
    const pause = await findButton(page, 'B22');
    if (!pause) return [...bad, '找不到〔暫停〕'];
    await page.click(pause.sel);
    return [...bad, ...(await wayOk(page, '〔暫停〕'))];
  }

  async function waysOut(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0, ran: [] };
    const tag = `新面板停下的路 寬 ${width}`;
    const run = (name, fn, opts = {}) => fixPage(b, width, r, 'trouble', name, fn, { ...opts, tag });
    await run('看不出來', wayCantTell);
    await run('只差你按合併', wayOnlyMerge);
    await run('這次沒判', wayNotJudged, { route: (c) => { c.id = 469; c.home = (j) => Object.assign(j.you.detail, { why_stopped: 'used_up', count: 1, judged: false }); return tweak(c); } });
    await run('跳過交接', waySkip(467, '4-skip-handoff', '交接', '跳過交接，記成剩下的事', '〔跳過交接〕：工作往下走到「收尾」，那裡多一件「交接沒寫成」等你決定；處理完，這件工作才算結束。'), { clock: true });
    await run('先不清', waySkip(468, '5-skip-cleanup', '清資料夾', '先不清，記成剩下的事', '〔先不清〕：資料夾與 GitHub 上的分支都留著，工作往下走到「收尾」，那裡多一件「資料夾與分支沒清」等你決定；處理完，這件工作才算結束。'), { clock: true });
    await run('正在做按暫停', wayWorking);
    for (const name of WAYS) if (!r.ran.includes(name)) r.bad.push(`${tag}：「${name}」沒跑到`);
    delete r.ran;
    return r;
  }

  // ---- 試用後的修正：原本首頁「試用後的修正」裡查說明內容的幾條，改在新面板的說明欄查（每條開一頁） ----
  // 原本量兩種寬的在 390 與 1200 各跑一次；原本只量一種寬的只在 1200 跑。
  const TRY_BOTH = ['缺你按合併的卡', '核准計畫先看做完有什麼', '合併卡看得到改完的畫面', '看示意圖時改完成條件', '盯著的檔被改了', '看得到被擋了什麼'];
  const TRY_WIDE = ['長文排版', '真資料的關卡句', '真資料照原字', '示意圖照原尺寸', '白話句'];
  const tryShot = (page, name, width) => snap(page, { path: join(out, `work-tryout-${name}-${width}.png`) });
  const tryFaults = async (page, width) => {
    const m = await measure(page, MIN_PX);
    const found = m.findings.filter((x) => !(width < 640 && x.detail === '0px'));
    return m.hscroll || found.length ? `橫向捲動 ${m.hscroll}、字級或對比 ${found.map((f) => `${f.detail}：${f.label}`).join('；')}` : null;
  };
  const tab = async (page, key) => {
    await page.click(`#drawer [data-k="tab:${key}"]`);
    await settle(page);
  };
  const shown = (page, sel, timeout = SLOW_MS) => page.waitForSelector(sel, { timeout, state: 'attached' }).then(() => true, () => false);
  // 底部輸入框的提示：三個選單一個一個打開來讀，讀完都收起來。
  async function footHolds(page) {
    const read = (sel) => page.$$eval(`${sel} textarea`, (els) => els.map((e) => e.getAttribute('placeholder')));
    await closePops(page);
    const got = await read('#drawer .dfoot .fa');
    for (const k of POPS) {
      if (!(await page.locator(`#drawer [data-k="pop:${k}"]`).count())) continue;
      await page.click(`#drawer [data-k="pop:${k}"]`);
      got.push(...(await read('#drawer .dfoot > .pop')));
      await page.click(`#drawer [data-k="pop:${k}"]`);
    }
    return got;
  }

  // 計畫全文排版：標題、條列、表格、程式碼；三欄表格塞得進說明欄；連結、圖片、<script> 照原字，說明欄裡沒有 a、img、script。
  async function tryMarkdown(page, width) {
    if (!(await openCard(page, 412))) return ['412 的說明沒打開'];
    await tab(page, 'how'); // 表格、程式碼、連結都在計畫的做法那一半
    if (!(await shown(page, '#drawer .sb .md'))) return ['計畫全文沒有排版容器 .md'];
    const got = await page.evaluate(() => {
      const md = document.querySelector('#drawer .sb .md');
      const sb = document.querySelector('#drawer .sb');
      const cs = getComputedStyle(sb);
      const right = sb.getBoundingClientRect().right - parseFloat(cs.borderRightWidth) - parseFloat(cs.paddingRight) - (sb.offsetWidth - sb.clientWidth - parseFloat(cs.borderLeftWidth) - parseFloat(cs.borderRightWidth));
      const table = md.querySelector('.mdt > table');
      const ths = table ? [...table.querySelectorAll('tr:first-child th')] : [];
      return {
        head: !!md.querySelector('h1, h2, h3, h4, h5, h6'), list: !!md.querySelector('ul, ol'), table: !!table, pre: !!md.querySelector('pre'),
        cols: ths.length, lastRight: ths.length ? ths.at(-1).getBoundingClientRect().right : null, sbRight: right,
        a: document.querySelectorAll('#drawer a').length, img: document.querySelectorAll('#drawer img').length, script: document.querySelectorAll('#drawer script').length,
        text: md.textContent, doc: !!document.querySelector('#drawer .sb .doc'),
      };
    });
    await tryShot(page, 'plan-markdown', width);
    const bad = [];
    for (const [k, name] of [['head', '標題'], ['list', '條列'], ['table', '表格'], ['pre', '程式碼區塊']]) if (!got[k]) bad.push(`計畫全文沒有排出${name}`);
    if (got.doc) bad.push('計畫全文還是照原樣不排版的 .doc');
    if (got.cols !== 3) bad.push(`表格第一列 ${got.cols} 欄，假資料是三欄`);
    else if (got.lastRight > got.sbRight + 0.5) bad.push(`三欄表格最右欄右緣 ${Math.round(got.lastRight)} 超出說明欄內容右緣 ${Math.round(got.sbRight)}`);
    if (got.a || got.img || got.script) bad.push(`說明欄裡有 a ${got.a} 個、img ${got.img} 個、script ${got.script} 個，都該是 0`);
    for (const raw of ['[庫存 API](https://example.com/stock-api)', 'https://example.com/stock-api?v=2', '![草圖](https://example.com/sketch.png)', '<script>alert(1)</script>']) {
      if (!got.text.includes(raw)) bad.push(`計畫全文沒照原字出現「${raw}」`);
    }
    return bad;
  }

  // 真的資料（from-store）：停在關卡、AI 沒寫那句的（第 42 件，方向確認）寫那關的固定句，不寫「沒寫原因」；
  // 沒有方向全文的舊工作照舊看得到四句短句那幾格。原本總表列上的〔⋯〕新面板不畫（後端照送，由後端測試守）。
  async function tryGate(page) {
    const fx = (await loadFx('from-store')).snapshot;
    const gate = fx.jobs.find((j) => j.id === 42);
    if (gate?.you?.kind !== 'confirm_direction' || gate.you.asks !== null) return [`from-store 第 42 件不是沒寫那句的方向確認：${JSON.stringify(gate?.you ?? null)}，重產情境了嗎`];
    if (!(await openCard(page, 42))) return ['42 的說明沒打開'];
    const bad = [];
    const todo = (await page.textContent('#drawer [data-row="todo"] dd').catch(() => null)) ?? '';
    if (todo !== GATE_SAY.confirm_direction) bad.push(`#42「你要做的」寫「${todo}」，該是「${GATE_SAY.confirm_direction}」`);
    const old = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'panels', 'from-store.json'), 'utf8')).jobs?.['42'];
    if (!old || old.direction !== null) bad.push('from-store 面板第 42 件該是沒有方向全文的，重產情境了嗎');
    const keys = await page.$$eval('#drawer .sb .kv .k', (els) => els.map((e) => e.textContent));
    const gone = ['你要的', '做完看到', '不做', '打算怎麼做'].filter((k) => !keys.includes(k));
    if (gone.length || keys.includes('方向全文')) bad.push(`#42 沒有方向全文，該照舊畫四句短句；現在的格子是 ${keys.join('、')}`);
    if (!(await page.textContent('#drawer .sb')).includes(`在問什麼${GATE_SAY.confirm_direction}`)) bad.push(`#42 說明欄「在問什麼」沒寫「${GATE_SAY.confirm_direction}」`);
    return bad;
  }

  // 停在合併那格、缺的只是你按〔合併〕（從真的資料檔組出來的）：有〔合併〕〔送回去修〕、沒有〔放行重跑〕，
  // 按一下變〔確定合併？〕，說明講清楚送回去修之後要在哪裡按；停在合併但原因是別的那件照舊沒有〔合併〕。
  async function tryUnpressed(page, width) {
    const fx = (await loadFx('from-store')).snapshot;
    const stuck = fx.jobs.find((j) => j.state === 'failed' && j.buttons?.B24);
    const other = fx.jobs.find((j) => j.state === 'failed' && /被關掉/.test(j.you?.detail?.raw ?? ''));
    if (!stuck || !other) return ['from-store 找不到缺你按合併、或 PR 被關掉的那件，重產情境了嗎'];
    const bad = [];
    if (!(await openCard(page, stuck.id))) return [`#${stuck.id} 的說明沒打開`];
    const merge = '#drawer .dfoot .acts button[data-button="B24"]';
    if (!(await shown(page, `${merge}:not([disabled])`, 2000))) return [`#${stuck.id} 按鈕列上沒有按得動的〔合併〕`];
    // 原本底部依序是合併、送回去修、暫停、放棄、晚點提醒；新面板〔更多〕另外放〔改類型〕〔開指揮線〕。
    const got = await wayLook(page);
    const piles = '合併@main、送回去修@revise、暫停@wait、改類型@more、放棄@more、晚點提醒@more、開指揮線@more';
    if (got.piles !== piles) bad.push(`底部按鈕是「${got.piles}」，該是「${piles}」`);
    const said = await drawerText(page);
    if (said.includes('放行重跑')) bad.push('說明欄上還有「放行重跑」');
    for (const s of ['再按一次才送出；合併後收不回來', `先退回「${stuck.you.detail.send_back_to}」`, '按〔退回去修〕才交給 AI']) if (!said.includes(s)) bad.push(`說明少了「${s}」`);
    const holds = await footHolds(page);
    if (holds[0] !== '先記一句要改什麼，下一張卡才交給 AI') bad.push(`輸入框提示寫「${holds.join('、')}」`);
    const f = await tryFaults(page, width);
    if (f) bad.push(f);
    await tryShot(page, 'merge-unpressed', width);
    await pastGap(page); // 剛打開的 0.6 秒內按不算
    await page.click(merge);
    if (!(await page.waitForFunction((q) => document.querySelector(q)?.textContent === '確定合併？', merge, { timeout: 2000 }).then(() => true, () => false))) bad.push(`按一下〔合併〕變成「${await page.textContent(merge)}」`);
    if (!(await openCard(page, other.id))) return [...bad, `#${other.id} 的說明沒打開`];
    if (await findButton(page, 'B24')) bad.push('PR 被關掉的那件不該有〔合併〕');
    if (!(await findButton(page, 'B21'))) bad.push('PR 被關掉的那件少了〔放行重跑〕');
    await closePops(page);
    return bad;
  }

  // 核准計畫的卡片：做完看到什麼排前面、做法只剩一句；計畫分兩頁。沒有分隔行的照舊一頁，不說「你不用看」；
  // 核准過、條件又變了的每條標新的、沒變、拿掉。
  async function tryPlanCard(page, width) {
    const bad = [];
    const card = () => page.evaluate(() => ({
      tabs: [...document.querySelectorAll('#drawer [data-k^="tab:"]')].map((e) => e.textContent),
      keys: [...document.querySelectorAll('#drawer .sb .kv > .k')].map((e) => e.textContent),
      text: document.querySelector('#drawer .sb').textContent,
      marks: [...document.querySelectorAll('#drawer .crit .vd')].map((e) => `${e.textContent} ${e.nextElementSibling.textContent}`),
    }));
    const fits = async (where) => {
      const f = await tryFaults(page, width);
      const over = await page.$eval('#drawer .sb', (e) => e.scrollWidth - e.clientWidth);
      if (f || over > 0) bad.push(`${where}：${f ?? ''} 說明欄多 ${over}px`);
    };
    const plans = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'panels', 'normal.json'), 'utf8')).jobs;
    if (!(await openCard(page, 412))) return ['412 的說明沒打開'];
    if (!(await shown(page, '#drawer [data-k="tab:how"]'))) return ['412 沒有〔做法〕那頁'];
    const got = await card();
    const want = ['在問什麼', '做完看到', '完成條件', '不做', '替你決定的', '做法', '審查'];
    if (got.keys.filter((k) => want.includes(k)).join() !== want.join() || got.keys.includes('怎麼做')) bad.push(`卡片的順序是 ${got.keys.join('、')}`);
    if (got.tabs.slice(0, 3).join() !== '摘要,做完看到,做法') bad.push(`分頁是 ${got.tabs.join('、')}`);
    await fits('摘要');
    await tryShot(page, 'plan-card', width);
    await tab(page, 'plan');
    if ((await page.textContent('#drawer .sb')).includes('改哪些檔')) bad.push('〔做完看到〕那頁混進做法');
    await tryShot(page, 'plan-what', width);
    await tab(page, 'how');
    const gap = await page.evaluate(() => {
      const top = document.querySelector('#drawer .how-top');
      const next = document.querySelector('#drawer .sb .md > :first-child');
      return top && next ? next.getBoundingClientRect().top - top.getBoundingClientRect().bottom : null;
    });
    if (!(gap >= 12)) bad.push(`〔做法〕那頁開頭那句跟下面標題只隔 ${gap}px`);
    await fits('〔做法〕');
    await tryShot(page, 'plan-how', width);

    if (!(await openCard(page, 431))) return [...bad, '431 的說明沒打開'];
    if (!(await shown(page, '#drawer .crit'))) return [...bad, '431 沒有完成條件'];
    const old = await card();
    if (!old.tabs.includes('計畫全文') || old.tabs.includes('做法') || !old.keys.includes('怎麼做') || old.text.includes('你不用看')) bad.push(`沒有分隔行的計畫不是照舊一頁：${old.tabs.join('、')}｜${old.keys.join('、')}`);
    if (!old.text.includes('按〔核准〕會換掉原本的第 1 版')) bad.push('條件變了沒寫會換掉第幾版');
    const { items, replaces } = plans[431].criteria;
    const marks = [...items.map((it, i) => `${replaces.added.includes(i) ? '新的' : '沒變'} ${it.text}`), ...replaces.gone.map((t) => `拿掉 ${t}`)];
    if (old.marks.join() !== marks.join()) bad.push(`每條的標示是 ${old.marks.join('、')}`);
    await fits('條件變了');
    await tryShot(page, 'plan-changed', width);
    await tab(page, 'plan');
    const flat = (t) => t.replace(/[#\s]/g, '');
    if (flat(await page.textContent('#drawer .sb')) !== flat(plans[431].plan.text)) bad.push('〔計畫全文〕少了字');
    return bad;
  }

  // 真的資料（from-store，控制程式從資料檔組出來的）：標題、計畫全文裡的 <script> 照原字出現在卡片與說明欄，畫面裡沒有 script。
  async function tryRawStore(page, width) {
    const raw = '<script>alert(1)</script>';
    const fx = (await loadFx('from-store')).snapshot;
    const titled = fx.jobs.find((j) => typeof j.title === 'string' && j.title.includes(raw));
    const planned = fx.jobs.find((j) => j.title === '待辦清單加匯出指令');
    if (!titled || !planned) return ['from-store 找不到標題帶 <script> 的工作或「待辦清單加匯出指令」，重產情境了嗎'];
    const bad = [];
    while (await page.locator('.fold-h[aria-expanded="false"]').count()) await page.locator('.fold-h[aria-expanded="false"]').first().click();
    const row = await page.evaluate((id) => document.querySelector(`#main [data-id="${id}"]`)?.textContent ?? null, titled.id);
    if (row === null) bad.push(`面板找不到工作 ${titled.id} 的卡`);
    else if (!row.includes(raw)) bad.push(`工作 ${titled.id} 的卡沒照原字寫「${raw}」：${row.trim().slice(0, 80)}`);
    if (!(await openCard(page, planned.id))) return [...bad, `${planned.id} 的說明沒打開`];
    await tab(page, 'plan');
    if (!(await shown(page, '#drawer .sb .md'))) return [...bad, '計畫全文沒有排版容器 .md'];
    const got = await page.evaluate(() => ({
      text: document.querySelector('#drawer .sb .md').textContent,
      script: document.querySelectorAll('#main script, #drawer script').length,
    }));
    await tryShot(page, 'from-store-raw', width);
    if (!got.text.includes(raw)) bad.push(`計畫全文沒照原字出現「${raw}」`);
    if (got.script) bad.push(`卡片與說明欄裡有 ${got.script} 個 script，該是 0`);
    return bad;
  }

  // 示意圖點縮圖：蓋滿視窗照原尺寸看（寬版那張能左右捲）、〔上一張〕換圖、點圖外面關掉、焦點回縮圖。
  async function tryZoom(page, width) {
    if (!(await openCard(page, 414))) return ['414 的說明沒打開'];
    await tab(page, 'mockup');
    const thumb = '#drawer .thumb[data-zoom="2"]';
    if (!(await shown(page, thumb))) return ['414 示意圖分頁沒有第 3 張縮圖'];
    await page.click(thumb);
    if (!(await shown(page, 'dialog.zoom[open] img.full'))) return ['點第 3 張縮圖沒打開放大的 dialog'];
    await page.waitForFunction(() => document.querySelector('dialog.zoom img.full')?.complete, null, { timeout: 3000 }).catch(() => {});
    const got = await page.evaluate(() => {
      const img = document.querySelector('dialog.zoom img.full');
      const zs = document.querySelector('dialog.zoom .zs');
      return { w: Math.round(img.getBoundingClientRect().width), nat: img.naturalWidth, sw: zs.scrollWidth, cw: zs.clientWidth, name: document.querySelector('dialog.zoom .zb .zt')?.textContent ?? '', count: document.querySelector('dialog.zoom .zb .n')?.textContent ?? '', modal: document.querySelector('dialog.zoom').matches(':modal') };
    });
    await tryShot(page, 'mockup-zoom', width);
    const bad = [];
    if (!got.modal) bad.push('放大圖不是蓋住整頁的 dialog（:modal）');
    if (!got.nat || got.w !== got.nat) bad.push(`放大圖寬 ${got.w}，原圖寬 ${got.nat}，該照原尺寸`);
    if (!(got.sw > got.cw)) bad.push(`寬 1400 的圖放大後捲動區 scrollWidth ${got.sw} 不大於 clientWidth ${got.cw}，左右捲不動`);
    if (got.count !== '3／3') bad.push(`放大圖頂端寫「${got.count}」，該是「3／3」`);
    await page.click('dialog.zoom [data-zoom-go="prev"]');
    const name2 = await page.textContent('dialog.zoom .zb .zt');
    if (name2 === got.name) bad.push(`按〔上一張〕圖名沒變（還是「${name2}」）`);
    const box = await page.locator('dialog.zoom .zs').boundingBox();
    await page.mouse.click(box.x + 4, box.y + 4);
    // dialog 的 close 事件是排進下一輪才發，等它拿掉（逾時就照下面寫還在）。
    await page.waitForFunction(() => !document.querySelector('dialog.zoom'), null, { timeout: SLOW_MS }).catch(() => {});
    const after = await page.evaluate(() => ({ dialog: !!document.querySelector('dialog.zoom'), focus: document.activeElement?.matches('#drawer .thumb[data-zoom="2"]') ?? false }));
    if (after.dialog) bad.push('點放大圖外面的空白後 dialog 還在');
    if (!after.focus) bad.push('放大圖關掉後焦點沒回到第 3 張縮圖');
    return bad;
  }

  // 合併卡「改完的畫面」：手機在左、桌機在右、兩張都載得出來，點了照原尺寸放大；沒改到畫面的合併卡沒有這格。
  async function tryShots(page, width) {
    const bad = [];
    if (!(await openCard(page, 416))) return ['416 的說明沒打開'];
    if (!(await shown(page, '#drawer .shots .thumb'))) return ['合併卡沒有「改完的畫面」'];
    await page.locator('#drawer .shots').scrollIntoViewIfNeeded();
    await page.waitForFunction(() => [...document.querySelectorAll('#drawer .shots img')].every((i) => i.complete), null, { timeout: 3000 }).catch(() => {});
    const got = await page.evaluate(() => ({
      rows: [...document.querySelectorAll('#drawer .sb .kv .k')].map((e) => e.textContent),
      cols: getComputedStyle(document.querySelector('#drawer .shots')).gridTemplateColumns.split(' ').length,
      pics: [...document.querySelectorAll('#drawer .shots .thumb')].map((e) => ({ label: e.textContent, x: Math.round(e.getBoundingClientRect().left), y: Math.round(e.getBoundingClientRect().top), nat: e.querySelector('img')?.naturalWidth ?? 0 })),
    }));
    const [phone, desktop] = got.pics;
    // 寬 1200 一定要兩欄、手機在左桌機在右（原本守的就是這個）；只有手機寬度（說明欄放不下兩張 180px）准一欄放，手機在上、桌機在下。
    const side = width >= 640 ? got.cols >= 2 && phone?.x < desktop?.x && phone?.y === desktop?.y
      : got.cols >= 2 ? phone?.x < desktop?.x && phone?.y === desktop?.y : phone?.x === desktop?.x && phone?.y < desktop?.y;
    if (got.pics.length !== 2 || phone.label !== '手機' || desktop.label !== '桌機' || !side || !phone.nat || !desktop.nat) bad.push(`兩張圖是 ${JSON.stringify(got.pics)}（說明欄排 ${got.cols} 欄）`);
    const where = got.rows.indexOf('改完的畫面（點圖看原本大小）');
    if (where < 0 || got.rows.slice(where + 1, where + 3).join() !== '講解,完成條件') bad.push(`摘要各格的順序是 ${got.rows.join('、')}`);
    const f = await tryFaults(page, width);
    if (f) bad.push(f);
    await tryShot(page, 'merge-shots', width);
    await page.click('#drawer .shots .thumb[data-shot="1"]');
    if (!(await shown(page, 'dialog.zoom[open] img.full'))) return [...bad, '點桌機那張沒打開放大的圖'];
    await page.waitForFunction(() => document.querySelector('dialog.zoom img.full')?.complete, null, { timeout: 3000 }).catch(() => {});
    const zoom = await page.evaluate(() => { const i = document.querySelector('dialog.zoom img.full'); return { title: document.querySelector('dialog.zoom .zt').textContent, w: Math.round(i.getBoundingClientRect().width), nat: i.naturalWidth }; });
    if (zoom.title !== '改完的畫面：photo-desktop.png' || !zoom.nat || zoom.w !== zoom.nat) bad.push(`放大的是 ${JSON.stringify(zoom)}`);
    await tryShot(page, 'merge-shots-zoom', width);
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => !document.querySelector('dialog.zoom'), null, { timeout: SLOW_MS }).catch(() => {});
    if (!(await openCard(page, 433))) return [...bad, '433 的說明沒打開'];
    if (await page.$('#drawer .shots')) bad.push('沒改到畫面的 433 也有「改完的畫面」');
    // 別的卡也能答應合併：停在合併那格只差你按〔合併〕的失敗卡（465）、勾得到〔檢查過了就自己合〕的（458），答應之前一樣看得到圖。
    const { shots } = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'panels', 'normal.json'), 'utf8')).jobs[416];
    await page.route('**/api/panel?*', async (x) => {
      const res = await refetch(x);
      if (!res) return;
      const body = await res.json();
      (body.panel ?? body).shots = shots;
      await x.fulfill({ response: res, json: body });
    });
    await page.goto(`${base}?f=trouble`);
    await ready(page);
    for (const id of [465, 458]) {
      if (!(await openCard(page, id))) bad.push(`trouble ${id} 的說明沒打開`);
      else if (!(await shown(page, '#drawer .shots .thumb'))) bad.push(`trouble ${id}：答應合併之前看不到「改完的畫面」`);
    }
    return bad;
  }

  // 小修停在看示意圖：完成條件在〔開始〕就鎖了，看圖改了主意，在這張卡就改得了。
  const MOCK_SAYS = '完成條件第 1 條要改：分享按鈕放右上比較好按。';
  const mockRoutes = (c, sent) => async (page) => {
    c.locked = true; // 這一頁自己的開關：寬 390 與 1200 兩段可能同時跑，不能共用
    await page.route('**/api/home?*', async (x) => {
      const res = await refetch(x);
      if (!res) return;
      const body = await res.json();
      if (c.locked) (body.snapshot ?? body).jobs.find((j) => j.id === 414).buttons.B71 = { can: true, check: { criteria: 1 } };
      await x.fulfill({ response: res, json: body });
    });
    await page.route('**/api/panel?*', async (x) => {
      const res = await refetch(x);
      if (!res) return;
      const body = await res.json();
      const p = body.panel ?? body;
      p.criteria = { version: 1, judged_version: null, items: [{ text: '分享按鈕在標題下面', verdict: null, evidence: null }] };
      p.summary.did = MOCK_SAYS;
      await x.fulfill({ response: res, json: body });
    });
    await page.route('**/api/press*', async (x) => {
      const body = x.request().postDataJSON();
      if (body?.action !== 'job_seen') sent.push(body);
      await x.fulfill({ json: { format: 4, ok: true } });
    });
  };
  async function tryMockCriteria(page, width, c, sent) {
    const bad = [];
    if (!(await openCard(page, 414))) return ['414 的說明沒打開'];
    if (!(await page.textContent('#drawer .sb')).includes(MOCK_SAYS)) bad.push('看不到畫圖的 AI 說哪條要改');
    const blue = async () => (await wayLook(page)).blue;
    if ((await blue()) !== '示意圖可以，往下做') bad.push(`藍的是「${await blue()}」`);
    await tryShot(page, 'mockup-criteria', width);
    // 說明欄版的改完成條件（原本首頁那支 editCriteria 真控制程式走流程還在用，不動它）。
    const open = '#drawer .crit-act button[data-button="B71"]';
    if (!(await shown(page, `${open}:not([disabled])`))) return [...bad, '〔改完成條件〕按不到'];
    await page.click(open);
    await page.fill('#drawer textarea[data-draft="crit:414"]', '分享按鈕在右上');
    await page.fill('#drawer textarea[data-draft="critwhy:414"]', '看圖改了主意');
    if ((await blue()) !== '送出新的完成條件') bad.push(`編輯框打開時藍的是「${await blue()}」`);
    const f = await tryFaults(page, width);
    if (f) bad.push(f);
    await tryShot(page, 'mockup-criteria-edit', width);
    await page.click('#drawer .crit-edit button[data-button="B71"]');
    // 10 秒只防卡死（跟 openCard 同理）：假後端當場回，編輯框收起要等整包重畫。
    if (!(await page.waitForSelector('#drawer .crit-edit', { state: 'detached', timeout: 10_000 }).then(() => true, () => false))) bad.push(`〔送出新的完成條件〕10 秒內沒收起編輯框（${await page.textContent('#drawer .res').catch(() => '沒有回覆')}）`);
    const s = sent.at(-1);
    if (sent.length !== 1 || s?.action !== 'criteria_edit' || s.job !== 414 || s.input?.items?.join() !== '分享按鈕在右上' || s.input.reason !== '看圖改了主意') bad.push(`送出的是 ${JSON.stringify(sent)}`);
    // 一般工作這關還沒鎖條件（沒有 B71）：那句是 AI 寫給程式的，不放。
    c.locked = false;
    await page.reload();
    await ready(page);
    if (!(await openCard(page, 414))) return [...bad, '沒有〔改完成條件〕時 414 的說明沒打開'];
    if ((await page.textContent('#drawer .sb')).includes(MOCK_SAYS)) bad.push('一般工作看示意圖那張卡也放了 AI 說的那句');
    return bad;
  }

  // 盯著的檔被改了：說明欄裡的原因放得下最長的內容（三處、每處 200 字），不能橫向捲動。
  // 原本同一條也量頁頂那行：新面板沒有頁頂那排，那一半照原本首頁一起收掉。
  async function tryGuard(page, width) {
    const bad = [];
    const wide = () => page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    if (!(await openCard(page, 466))) return ['466 的說明沒打開'];
    const text = await drawerText(page);
    for (const w of ['不該動的檔變了 5 處', '現在找 git 會先找到這支', 'settings.local.json（多出來的）', '另有 2 處', '按〔重試〕（有的格子叫〔放行重跑〕）就是接受現在的樣子']) if (!text.includes(w)) bad.push(`說明欄少了「${w}」`);
    if ((await wide()) > 0) bad.push(`說明欄撐出 ${await wide()} 像素`);
    await tryShot(page, 'guard-changed', width);
    return bad;
  }

  // 等你沒寫原因、停在不知道什麼關卡、要等的被取消：打開那件，「你要做的」那列寫白話句。
  // 原本還查在做的列寫「剛開始，AI 還沒回報在做什麼」：那句只在原本首頁總表的第二行，新面板的卡不寫。
  async function tryPlain(page, width) {
    const T = (await loadFx('trouble')).snapshot;
    const lost = (j) => j.state === 'failed' && j.you?.kind === 'unreadable';
    const want = [];
    for (const j of T.jobs.filter((x) => x.place === 'this_week' || lost(x))) {
      const y = j.you;
      if (!['needs_you', 'snoozed', 'failed'].includes(j.state) || !y || typeof y.kind !== 'string') continue;
      if (y.kind === 'other' && Object.hasOwn(OTHER_SAY, y.other)) want.push([j.id, OTHER_SAY[y.other]]);
      else if (y.asks === null && stoppedBecause(j)) want.push([j.id, stoppedBecause(j)]);
      else if (y.asks === null && Object.hasOwn(GATE_SAY, y.kind)) want.push([j.id, GATE_SAY[y.kind]]);
      else if (y.asks === null && !['missing_fact', 'child_cancelled', 'unreadable', 'other'].includes(y.kind) && !(y.kind === 'by_hand' && y.detail?.local_update) && !lost(j)) want.push([j.id, NO_ASKS_SAY]);
    }
    const bad = [];
    // 「AI 停下來了，沒寫原因」只剩 AI 停下又沒寫 asks 的；trouble 裡失敗卡都有原文，那句由 web/tests/text.test.mjs 守。
    for (const say of Object.values(OTHER_SAY)) if (!want.some((w) => w[1] === say)) bad.push(`trouble 假資料沒有會寫「${say}」的工作，這句沒驗到`);
    if (!want.some((w) => w[1].startsWith('停下了：'))) bad.push('trouble 假資料沒有控制程式自己停下的失敗卡（寫「停下了：」），這句沒驗到');
    for (const [id, say] of want) {
      const t = (await openCard(page, id)) ? await page.textContent('#drawer [data-row="todo"] dd').catch(() => null) : null;
      if (t === null || !t.includes(say)) bad.push(`#${id}「你要做的」該寫「${say}」，畫面是「${t}」`);
    }
    await tryShot(page, 'plain-words', width);
    return bad;
  }

  // 看得到被擋了什麼：7 次的只列最近 5 次、2 次的不寫「最近」、沒被擋的沒這行；AI 寫的字帶 <img onerror> 也只是字；
  // 只用鍵盤攤得開、收得起；攤開後不橫捲、字夠大夠清楚。
  async function tryDenied(page, width) {
    const jobs = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'panels', 'normal.json'), 'utf8')).jobs;
    const bad = [];
    let dialogs = 0;
    page.on('dialog', (d) => { dialogs++; d.dismiss(); });
    const btn = '#drawer [data-denied="toggle"]';
    const look = () => page.evaluate((sel) => {
      const box = document.querySelector('#drawer .denied');
      return {
        open: document.querySelector(sel)?.getAttribute('aria-expanded') ?? null, focused: !!document.activeElement?.matches(sel),
        line: document.querySelector(sel)?.closest('.kv')?.textContent ?? null, says: box?.querySelector('p')?.textContent ?? null,
        items: [...(box?.querySelectorAll('li') ?? [])].map((li) => ({ at: li.querySelector('.at')?.textContent, raw: li.querySelector('code.raw')?.textContent ?? '', text: li.textContent })),
        img: box?.querySelectorAll('img, script, a').length ?? 0,
      };
    }, btn);
    if (!(await openCard(page, 418))) return ['418 的說明沒打開'];
    const shut = await look();
    if (shut.open !== 'false' || shut.says !== null) bad.push(`還沒按就攤開了：${JSON.stringify(shut)}`);
    if (!shut.line?.startsWith('被擋7 次')) bad.push(`那行寫「${shut.line}」，該是「被擋 7 次」`);
    await page.focus(btn);
    await page.keyboard.press('Enter');
    const got = await look();
    const want = jobs['418'].denied.recent;
    if (got.open !== 'true' || !got.focused) bad.push(`按 Enter 後 aria-expanded 是 ${got.open}、焦點${got.focused ? '還在' : '不在'}那顆`);
    if (got.says !== '這些動作都沒有做成。下面是最近 5 次，新的在上。') bad.push(`7 次的說明寫「${got.says}」`);
    if (got.items.map((x) => x.raw).join('|') !== want.map((x) => x.what).join('|')) bad.push(`指令跟假資料原文不一樣：${JSON.stringify(got.items.map((x) => x.raw))}`);
    want.forEach((w, i) => { if (w.why && !got.items[i]?.text.endsWith(`：${w.why}`)) bad.push(`第 ${i + 1} 筆的原因跟假資料原文不一樣：「${got.items[i]?.text}」`); });
    if (got.items[0]?.at !== '09:54' || got.items.at(-1)?.at !== '12/8（二）18:20') bad.push(`時間寫「${got.items[0]?.at}」「${got.items.at(-1)?.at}」，該是今天只寫幾點、昨天帶日期`);
    if (got.img) bad.push(`清單裡多出 ${got.img} 個 img／script／a，AI 寫的字被當成網頁程式了`);
    const m = await measure(page, MIN_PX);
    if (m.hscroll) bad.push('攤開後橫向捲得動');
    for (const f of m.findings.filter((x) => !(width < 640 && x.detail === '0px'))) bad.push(`${f.label} ${f.detail}`);
    await page.locator('#drawer .denied').scrollIntoViewIfNeeded();
    await tryShot(page, 'denied', width);
    await page.focus(btn);
    await page.keyboard.press('Enter');
    const again = await look();
    if (again.open !== 'false' || again.says !== null || !again.focused) bad.push(`再按 Enter 沒收起或焦點跑掉：${JSON.stringify(again)}`);
    if (!(await openCard(page, 412))) return [...bad, '412 的說明沒打開'];
    await page.click(btn);
    const two = await look();
    if (two.says !== '這些動作都沒有做成。新的在上。' || two.items.length !== 2) bad.push(`2 次的寫「${two.says}」、列 ${two.items.length} 筆`);
    if (!(await openCard(page, 421))) return [...bad, '421 的說明沒打開'];
    if (jobs['421'].denied !== null || (await page.$('#drawer [data-denied]'))) bad.push('421 沒被擋過，不該有「被擋」那行');
    if (dialogs) bad.push(`跳了 ${dialogs} 次視窗，AI 寫的字被當成網頁程式執行了`);
    return bad;
  }

  async function tryout(b, width) {
    const r = { bad: [], consoleErrors: [], n: 0, ran: [] };
    const tag = `新面板試用後的修正 寬 ${width}`;
    const due = width === 1200 ? [...TRY_WIDE, ...TRY_BOTH] : TRY_BOTH;
    const run = (f, name, fn, opts = {}) => (due.includes(name) ? fixPage(b, width, r, f, name, fn, { ...opts, tag }) : null);
    await run('normal', '長文排版', tryMarkdown);
    await run('from-store', '真資料的關卡句', tryGate);
    await run('from-store', '缺你按合併的卡', tryUnpressed, { clock: true });
    await run('normal', '核准計畫先看做完有什麼', tryPlanCard);
    await run('from-store', '真資料照原字', tryRawStore);
    await run('normal', '示意圖照原尺寸', tryZoom);
    await run('normal', '合併卡看得到改完的畫面', tryShots);
    await run('normal', '看示意圖時改完成條件', tryMockCriteria, { route: mockRoutes });
    await run('trouble', '盯著的檔被改了', tryGuard);
    await run('trouble', '白話句', tryPlain);
    await run('normal', '看得到被擋了什麼', tryDenied);
    for (const name of due) if (!r.ran.includes(name)) r.bad.push(`${tag}：「${name}」沒跑到`);
    delete r.ran;
    return r;
  }

  return [
    { name: '新面板的操作', go: walk },
    ...[390, 1200].map((w) => ({ name: `新面板要你本人看與另一個 AI 寬 ${w}`, go: (b) => askedYou(b, w) })),
    ...[390, 1200].map((w) => ({ name: `新面板停下的路 寬 ${w}`, go: (b) => waysOut(b, w) })),
    ...[390, 1200].map((w) => ({ name: `新面板試用後的修正 寬 ${w}`, go: (b) => tryout(b, w) })),
    ...[390, 1200].map((w) => ({ name: `新面板搬過來的 寬 ${w}`, go: (b) => moved(b, w) })),
    ...[390, 1200].map((w) => ({ name: `新面板每日整理 寬 ${w}`, go: (b) => digesting(b, w) })),
    ...[390, 1200].map((w) => ({ name: `新面板系統通知 寬 ${w}`, go: (b) => notices(b, w) })),
    { name: '新面板找得到原本首頁的六樣', go: parity },
    ...[390, 1200].map((w) => ({ name: `新面板內文點檔名 寬 ${w}`, go: (b) => fileRefs(b, w) })),
    ...[390, 1200].map((w) => ({ name: `新面板另一個 AI 在查 寬 ${w}`, go: (b) => checking(b, w) })),
    ...[390, 1200].map((w) => ({ name: `新面板截止日 寬 ${w}`, go: (b) => dues(b, w) })),
    ...[390, 845, 1920].map((w) => ({ name: `新面板搜尋清單 寬 ${w}`, go: (b) => finding(b, w) })),
    ...[390, 1200].map((w) => ({ name: `新面板新的與看過的 寬 ${w}`, go: (b) => turns(b, w) })),
    ...[390, 845, 1200, 1920].map((w) => ({ name: `新面板小事清單 寬 ${w}`, go: (b) => small(b, w) })),
    { name: '選字選到一半收到新資料', go: picking },
    { name: '新面板的按鈕', go: presses },
    ...[[845, 900], [845, 480], [390, 640]].map(([w, hh]) => ({ name: `新面板按第一下不移位 放棄 ${w}×${hh}`, go: (b) => stillDrop(b, w, hh) })),
    ...[845, 1920].map((w) => ({ name: `新面板按第一下不移位 做到好 寬 ${w}`, go: (b) => stillThrough(b, w) })),
    { name: '新面板按第一下不移位 勾選框', go: stillChecks },
    { name: '新面板按第一下不移位 複製原文', go: copyNow },
    ...[390, 1200].map((w) => ({ name: `新面板看得到原因 寬 ${w}`, go: (b) => reasons(b, w) })),
    ...[390, 1200].map((w) => ({ name: `新面板新增工作有主線 寬 ${w}`, go: (b) => mainlines(b, w) })),
    ...WIDTHS.flatMap((w) => ['normal', 'trouble', 'wrap-up', 'unpaired'].map((f) => ({ name: `新面板 ${f} 每件點開 寬 ${w}`, go: (b) => every(b, f, w, { compare: w === 1200 }) }))),
    ...['act-replies', 'from-store', 'partial', 'planning', 'review'].map((f) => ({ name: `新面板每件的分頁與按鈕 ${f}`, go: (b) => every(b, f, 1200, { compare: true, looks: false }) })),
    ...['many', 'offline', 'stalled', 'planning-ready'].map((f) => ({ name: `新面板拿不到這件的內容 ${f}`, go: (b) => missing(b, f) })),
    { name: '新面板每種回應', go: replies },
    { name: '新面板斷線', go: down },
    { name: '新面板配對', go: pairing },
    { name: '新面板手滑', go: slipping },
    { name: '新面板原因框', go: reasonBox },
    ...[845, 1920].map((w) => ({ name: `新面板做到好 寬 ${w}`, go: (b) => through(b, w) })),
    { name: '新面板面板的複製', go: copies },
    ...[845, 1920].map((w) => ({ name: `新面板暫停的卡 寬 ${w}`, go: (b) => pausedCard(b, w) })),
    { name: '新面板收尾的複製', go: wrapCopies },
    ...[390, ...WIDTHS].map((w) => ({ name: `新面板其他要處理的事 寬 ${w}`, go: (b) => others(b, w) })),
    ...[390, 1280].map((w) => ({ name: `新面板還沒開成工作的事 寬 ${w}`, go: (b) => noting(b, w) })),
    ...[390, 1280].map((w) => ({ name: `新面板交看法 寬 ${w}`, go: (b) => opining(b, w) })),
    ...[390, 1200].map((w) => ({ name: `新面板小條與攤開鈕 寬 ${w}`, go: (b) => panelFix(b, w) })),
    ...WIDTHS.flatMap((w) => [...['normal', 'trouble', 'many', 'offline'].map((f) => ({ name: `新面板 ${f} 寬 ${w}`, go: (b) => fixture(b, f, w) })), { name: `新面板長字 寬 ${w}`, go: (b) => long(b, w) }, { name: `新面板新增工作 寬 ${w}`, go: (b) => adding(b, w) }]),
  ];
}
