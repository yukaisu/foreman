// 新面板（web/work.html）的真瀏覽器檢查。由 web-check.mjs 的 runFixtures 叫，開頁與量字級、對比的工具由它交進來。
//   每份假資料 × 寬 845（VSCode 側邊瀏覽器）、1200、1920 × 三種排法：每件剛好一張卡（指揮線在自己那排剛好一格）、件數、橫向捲動、切到的字、字級、對比、主控台錯誤；截圖 work-*.png
//   〔做到好〕：開著、停下來的卡有圖示加字，沒按過的沒有；寬 1920 四欄的底框一樣長
//   塞長字：60 字標題、很長的英文字、12 條長名字的指揮線、最長的頁尾，同樣的寬度與排法都量
//   每件點開：每個分頁與浮框都量一次，後端給的每顆按鈕都要有地方按；截圖 work-in-*.png
//   按鈕：選一個、暫不處理五種、核准與合併按兩下、要求修改、重新開啟、開關、沒配對，查送出的內容與按完的樣子；截圖 work-act-*.png
//   新增工作：沒填、填好、沒成功各截一張，填到一半關掉再開、送出成功打開那件；說明裡的〔開指揮線〕
//   看得到原因：送出途中關掉表、到編輯器處理、答題時暫停、按住時結果回來、另開的說明、改條件時的主要那顆、自動開始擋著哪幾件，寬 390 與 1200 各走一遍；截圖 work-why-*.png
//   小事清單：四種寬度各打開量一次，點編號、收起來、資料變了跟著更新、空的、後端沒給；有事要決定的來源那張卡；寬 390 的標題與搜尋；截圖 work-small-*.png
//   按住時不重畫：按住時收到新資料（滑鼠、手指、空白鍵），放開後那一下照算、再補畫；同意類的只送看到的那一版，剛換過寫一句；〔核准〕那句三種寬度各截一張 work-held-changed-*.png
//   原地按兩下：每份假資料裡要按兩下的，寬 845、1200、1920 用真的滑鼠座標按第一下，位置大小不變、原地第二下同一顆、跳出來的框沒被切掉；TWICE 除了刻意不畫的每項都要按到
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
//   按第一下不移位：〔放棄〕三種視窗、〔做到好〕兩種寬度、勾選框、〔複製原文〕，用真的滑鼠座標按，量第一下前後按鈕位置；截圖 work-still-*.png
//   原本首頁還在用的六樣：每日整理、步驟表換新版、系統通知、收尾、系統提醒全文、帳號額度，在新面板各找得到
//   操作：點開、上下一件、展開、Esc、篩選（含從指揮線的說明只看它底下）、搜尋清單（已結束的、鍵盤、照清單走上下一件、找不到）、已結束、去別頁再按上一頁、頁尾不再連回原本的首頁、重抓後都還在、按住時不重畫、連不上
import { ARM_MS, CHANGED_TEXT, CONFIRM_GAP_MS, NEXT_QUESTION_MS, TWICE } from '../web/js/act.js';
import { LONGEST_MS } from '../web/js/hold.js';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { NOT_DRAWN, WAITS } from '../web/js/work-act.js';
import { fixtureNames, WEB_ROOT } from './web-dev.mjs';

const WIDTHS = [845, 1200, 1920];
const LAYOUTS = ['1', '2', '3'];
const FULL_TEXT = '兩條都已改用新的分支名重推'; // 假資料那則系統通知，只在全文裡有的那句
// 測試介面最小的字是 12px。
const MIN_PX = 12;
// 平常 1 秒內就到、只有機器很忙才慢的回應，最多等這麼久（同 web-check.mjs 的 SLOW_MS）。
const SLOW_MS = 10_000;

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

export function workCheck({ openPage, setClock, measure, snap, refetch, fileRefRoutes, base, quick = base, out }) {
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
  async function every(b, name, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const { snapshot } = await loadFx(name);
    const p = await openWork(b, width, name, { expectNet: true }); // normal 的 419 故意沒有面板內容，瀏覽器會自己印一行 404
    const { page } = p;
    page.setDefaultTimeout(8000);
    await ready(page);
    while (await page.locator('.fold-h[aria-expanded="false"]').count()) await page.locator('.fold-h[aria-expanded="false"]').first().click();
    const seen = new Set(); // 同一種停下、同一個分頁只截一張
    for (const id of await page.$$eval('#main [data-id]', (e) => e.map((x) => Number(x.dataset.id)))) {
      const job = snapshot.jobs.find((j) => j.id === id);
      const kind = job.you?.kind ?? job.state ?? job.place;
      await page.locator(`#main [data-id="${id}"]`).click();
      await page.waitForFunction(() => !document.querySelector('#sheet-body')?.textContent.includes('讀取中')).catch(() => r.bad.push(`${name} #${id}：內容一直在讀取`));
      await page.waitForTimeout(320);
      const drawn = new Set();
      const look = async (what) => {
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
          return { bad, codes: [...[...document.querySelectorAll('#drawer [data-button]')].map((e) => e.dataset.button), ...(document.querySelector('.ops') ? ['B12'] : [])] };
        });
        for (const x of got.bad) r.bad.push(`${at}：${x}`);
        for (const c of got.codes) drawn.add(c);
      };
      const keep = async (what) => { const k = `${kind}-${what}`; if (width === 1920 || seen.has(k)) return; seen.add(k); if (width === 845) await snap(page, { path: join(out, `work-in-${name}-${k}.png`) }); };
      await look('');
      await keep('sum');
      for (const k of ['revise', 'wait', 'more']) {
        if (!(await page.locator(`[data-k="pop:${k}"]`).count())) continue;
        await page.click(`[data-k="pop:${k}"]`);
        if (k === 'wait' && (await page.locator('[data-k="way:outside"]:enabled').count())) await page.click('[data-k="way:outside"]');
        await look(`的浮框 ${k}`);
        await keep(k);
        await page.click(`[data-k="pop:${k}"]`);
      }
      const tabs = await page.$$eval('[data-k^="tab:"]', (e) => e.map((x) => x.dataset.k));
      for (const t of tabs.slice(1)) {
        await page.click(`[data-k="${t}"]`);
        await look(`分頁 ${t.slice(4)}`);
        await keep(t.slice(4));
      }
      const miss = Object.keys(job.buttons ?? {}).filter((c) => !drawn.has(c) && !NOT_DRAWN.has(c) && !(c === 'B31' && (job.held ?? []).length));
      if (miss.length) r.bad.push(`${name} #${id}（${kind}）：沒地方按 ${miss}`);
      await page.keyboard.press('Escape');
      if (await page.locator('.drawer').count()) await page.keyboard.press('Escape');
    }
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
        await tap(() => page.click('#drawer .reason button:has-text("取消")'));
        await tap(() => page.mouse.click(...mid));
        ok(new Set(tops).size === 1, `按、空白再按、取消、再按，離頂端 ${tops.join('、')}，該都一樣`);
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

  // ---- 按住時不重畫 ----
  // 按住時剛好收到新資料（滑鼠、手指、空白鍵）：按住時不重畫、放開後那一下照算；同意類的按鈕只送看到的那一版，剛換過就不送、寫 CHANGED_TEXT。
  // 「有變了」的通知、說明內容什麼時候回都由這裡決定；要算 0.6 秒的先把頁面的時鐘停住再往前撥，不受電腦快慢影響。
  // 判重畫了沒：整包的系統提醒換成「第 N 包」，新面板畫在最上面的提醒裡（#alerts）。
  // 一個瀏覽器裡同時開幾頁：同時 6 頁一輪約 4 秒。電腦換了、開始有頁等到逾時才調小。
  const HELD_AT_ONCE = 6;
  const foot = (code) => `#drawer .dfoot [data-button="${code}"]`;
  const cardSel = (id) => `#main [data-id="${id}"]`;
  const KEEP = '[data-k="copy:health:一直都在"]'; // 最上面那則一直都在的系統提醒的〔複製〕：每一包都在，按住它不會被換掉
  const has = (page, where, text) => page.evaluate(([w, s]) => !!document.querySelector(w)?.textContent.includes(s), [where, text]);
  const shows = (page, where, text, timeout = 3000) => page.waitForFunction(([w, s]) => !!document.querySelector(w)?.textContent.includes(s), [where, text], { timeout }).then(() => true, () => false);

  async function holdPage(b, { f = 'normal', width = 1200, touch = false, expectNet = false, tweak = () => {} } = {}) {
    const st = { n: 0, jobs: [], down: false, sent: [], panelBad: false, panelGate: null, homeGate: null };
    const got = await openWork(b, width, f, {
      touch, expectNet, clock: true,
      before: async (page) => {
        page.setDefaultTimeout(SLOW_MS);
        page.on('request', (r) => {
          if (r.method() !== 'POST' || !new URL(r.url()).pathname.endsWith('/api/press')) return;
          const sent = r.postDataJSON();
          if (sent.action !== 'job_seen') st.sent.push(`${sent.action} v${sent.version}`);
        });
        await page.addInitScript(() => {
          const Real = window.EventSource;
          window.EventSource = class extends Real { constructor(...a) { super(...a); window.__line = this; } };
          // 每 30 秒重畫的那個，留著自己叫。
          const every = window.setInterval;
          window.setInterval = (fn, ms, ...a) => { if (ms === 30_000) window.__tick = fn; return every(fn, ms, ...a); };
          // 頁面真的收下第幾包（home）、收下過幾包（homes）、幾份說明內容：讀完那刻起，該重畫的都排在這個計時器前面做完了。
          window.__got = { home: -1, homes: 0, panels: 0, late: false };
          for (const how of ['json', 'text']) {
            const read = Response.prototype[how];
            Response.prototype[how] = async function got() {
              const v = await read.call(this);
              setTimeout(() => {
                if (v?.jobs) { window.__got.home = Number(v.health.at(-1).raw.match(/\d+/)[0]); window.__got.homes++; }
                if (new URL(this.url).pathname.endsWith('/api/panel')) window.__got.panels++;
                if (typeof v === 'string' && v.includes('"late":true')) window.__got.late = true;
              }, 0);
              return v;
            };
          }
        });
        await page.route('**/api/home*', async (r) => {
          await st.homeGate;
          if (st.down) return r.abort();
          const res = await refetch(r);
          if (!res) return;
          const s = await res.json();
          for (const j of s.jobs) j.version += st.n;
          tweak(s);
          st.jobs = s.jobs;
          s.health = [{ raw: '一直都在', since: s.at }, { raw: `第 ${st.n} 包`, since: s.at }];
          // 不說自己是假後端：畫面才不會把按過的結果疊回去，換版看得到。
          const headers = { ...res.headers() };
          delete headers['x-fake-backend'];
          await r.fulfill({ response: res, headers, json: s });
        });
        // 打開說明自動送的「看過這件」不收：不多重畫、也不跟這裡要看的那筆疊在一起。
        await page.route('**/api/press*', (r) => (r.request().postDataJSON().action === 'job_seen' ? r.fulfill({ json: { format: 4, ok: false, error: 'refused', reason: 'not_now' } }) : r.fallback()));
        await page.route('**/api/panel?*', async (r) => {
          await st.panelGate;
          if (st.panelBad) return r.fulfill({ json: { format: 4, ok: false, error: 'server', raw: '壞了' } });
          await r.continue();
        });
      },
    });
    const { page } = got;
    const at = { ms: 0 };
    const t = {
      page, st,
      // 換一版，等頁面收下。
      turn: async () => {
        const n = ++st.n;
        await page.evaluate(() => window.__line.dispatchEvent(new Event('changed')));
        await page.waitForFunction((x) => window.__got.home >= x, n);
      },
      drawn: () => has(page, '#alerts', `第 ${st.n} 包`),
      // 壓住某個動作的回應，回放行的那一下：等到頁面讀完、照著做完才回來。
      late: async (action) => {
        let free;
        const wait = new Promise((ok) => { free = ok; });
        await page.route('**/api/press*', async (r) => {
          const sent = r.request().postDataJSON();
          if (sent.action !== action) return r.fallback();
          await wait;
          // 帶著那件回來：畫面不用再抓一次整包，讀完就接著做成功之後的事。
          await r.fulfill({ json: { format: 4, ok: true, job: st.jobs.find((j) => j.id === sent.job), late: true } });
        });
        return async () => {
          free();
          await page.waitForFunction(() => window.__got.late);
        };
      },
      // 停住頁面的時鐘；之後 pass 往前撥。
      freeze: async () => {
        at.ms = await page.evaluate(() => Date.now());
        await setClock(page, at.ms);
      },
      pass: async (ms) => setClock(page, (at.ms += ms)),
      // 過了第二下要隔的時間（act.js 的 CONFIRM_GAP_MS），也過了剛換版的 0.6 秒。
      gap: () => t.pass(CONFIRM_GAP_MS + 100),
      // 壓住一種回應，回放行的那一下。
      gate: (key) => {
        let free;
        const mine = new Promise((ok) => { free = ok; });
        st[key] = mine;
        // 只放行自己壓住的：後來又壓了一道的不動它。
        return () => { if (st[key] === mine) st[key] = null; free(); };
      },
      panels: () => page.evaluate(() => window.__got.panels),
      panelsTo: (n) => page.waitForFunction((x) => window.__got.panels >= x, n),
      // 點開那件；按鈕收在〔要求修改〕〔暫不處理〕〔更多〕框裡的，再打開那個框（pop）。
      open: async (id, code, pop = null) => {
        await page.click(cardSel(id));
        if (pop) await page.click(`[data-k="pop:${pop}"]`);
        await page.waitForSelector(`${foot(code)}:not([disabled])`);
        await page.waitForFunction(() => !document.getElementById('drawer').textContent.includes('讀取中…'));
      },
      // 關掉再點開同一件；框要再打開一次（換一件、關掉時框會收起）。
      reopen: async (id, pop = null) => {
        await page.click('[data-k="bar:close"]');
        await page.click(cardSel(id));
        if (pop) await page.click(`[data-k="pop:${pop}"]`);
      },
      label: (sel) => page.textContent(sel),
      told: (where = '#drawer .dfoot') => has(page, where, CHANGED_TEXT),
      hold: async (sel) => {
        await page.locator(sel).first().hover();
        await page.mouse.down();
      },
      // 手指按住，回「放開」與「被取消」。
      finger: async (sel) => {
        const box = await page.locator(sel).first().boundingBox();
        const c = await page.context().newCDPSession(page);
        await c.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: box.x + 8, y: box.y + 8 }] });
        return (type = 'touchEnd') => c.send('Input.dispatchTouchEvent', { type, touchPoints: [] });
      },
      // 數那顆收到幾次 click；按住之前叫。
      count: (sel) => page.evaluate((s) => {
        window.__hits = 0;
        document.addEventListener('click', (e) => e.target.closest?.(s) && window.__hits++, true);
      }, sel),
      hits: () => page.evaluate(() => window.__hits),
      // 等假後端收到第 n 筆送出；等不到就照讀，由後面比的那句報。
      sentTo: async (n) => { for (let i = 0; i < 100 && st.sent.length < n; i++) await page.waitForTimeout(30); },
      // 放開後該補畫的都畫了：等到畫出最新那包。
      settled: () => page.waitForFunction((n) => document.getElementById('alerts').textContent.includes(`第 ${n} 包`), st.n),
    };
    return { ...got, t };
  }

  async function held(b) {
    const bad = [];
    const consoleErrors = [];
    const list = [];
    const add = (name, go, opts) => list.push({ name, go, opts });
    const same = (no, got, want, what) => JSON.stringify(got) === JSON.stringify(want) || no(`${what}是 ${JSON.stringify(got)}，該是 ${JSON.stringify(want)}`);

    // 〔系統通知〕裡 32 的〔看全文〕、說明底下的〔看完了〕按住時全文到了：滑鼠、手指、空白鍵放開後各送一次；手指滑走的不送、畫面照樣補上。
    for (const [how, n] of [['滑鼠', 1], ['手指', 1], ['空白鍵', 1], ['手指滑走', 0]]) {
      add(`按住〔看完了〕時全文到了（${how}）`, async ({ page, t, st }, no) => {
        await page.click('[data-k="entry:notice"]');
        await page.waitForSelector('#drawer [data-item="32-full"]');
        const before = await t.panels();
        const free = t.gate('panelGate');
        await page.click('#drawer [data-item="32-full"]');
        const sel = foot('B27');
        await page.waitForSelector(sel);
        let up;
        if (how === '滑鼠') {
          await t.hold(sel);
          up = () => page.mouse.up();
        } else if (how === '空白鍵') {
          await page.focus(sel);
          await page.keyboard.down('Space');
          up = () => page.keyboard.up('Space');
        } else {
          const end = await t.finger(sel);
          up = () => end(how === '手指' ? 'touchEnd' : 'touchCancel');
        }
        free();
        await t.panelsTo(before + 1);
        if (await has(page, '#drawer .cards', FULL_TEXT)) no('按著時就把全文畫上去了');
        await up();
        if (!(await shows(page, '#drawer .cards', FULL_TEXT))) no('放開後沒補上全文');
        await t.sentTo(n);
        same(no, st.sent.length, n, '送出次數');
      }, { touch: how.startsWith('手指') });
    }

    // 每一塊各挑一顆：按住、換一版、放開，按得到；按著時沒換、放開後換了。
    // 卡片不在這裡：〔新面板的操作〕「按住卡片時剛好更新」查過放開那一下有算、之後有補畫。
    const places = [
      ['最上面提醒的〔複製〕', KEEP],
      ['排法那排右邊的〔系統通知〕', '[data-k="entry:notice"]'],
      ['看板上的〔需要你處理〕', '[data-k="need"]'],
      ['〔系統通知〕裡的〔看全文〕', '#drawer [data-item="32-full"]', '[data-k="entry:notice"]'],
      ['說明的分頁', '[data-k="tab:plan"]', cardSel(412)],
      ['勾選框', '#drawer label.chk', cardSel(412), 'more'],
      ['〔收尾〕的摺疊標題', '#drawer details[data-fold] > summary', '[data-k="entry:wrap"]', null, 'wrap-up'],
    ];
    for (const [what, sel, first, pop, f] of places) {
      add(`按住${what}時換了一版`, async ({ page, t }, no) => {
        if (first) await page.click(first);
        if (pop) await page.click(`[data-k="pop:${pop}"]`);
        await page.waitForSelector(sel);
        // 內容到了會把底下的往下推：等它到了再按，不然會按到旁邊。
        await page.waitForFunction(() => !document.getElementById('drawer').textContent.includes('讀取中…'));
        const isOpen = () => page.evaluate((s) => document.querySelector(s)?.closest('details')?.open ?? null, sel);
        const was = await isOpen();
        await t.count(sel);
        await t.hold(sel);
        await t.turn();
        if (await t.drawn()) no('按著時就重畫了');
        await page.mouse.up();
        await t.settled().catch(() => no('放開後沒補畫'));
        if (!(await t.hits())) no('放開後那一下沒算');
        if (was !== null && (await isOpen()) === was) no('補畫之後又變回按之前的樣子');
      }, { f });
    }

    // 內文裡的產出檔名（<code role="button">）：按住時不重畫，放開後那一下切到〔產出〕，只算一次。
    for (const how of ['滑鼠', '空白鍵']) {
      add(`按住內文的產出檔名時換了一版（${how}）`, async ({ page, t }, no) => {
        await fileRefRoutes(page);
        await page.click(cardSel(460));
        const sel = '#drawer .fref[data-file="搜尋秒數.csv"]';
        await page.waitForSelector(sel);
        await t.count(sel);
        if (how === '滑鼠') await t.hold(sel);
        else {
          await page.focus(sel);
          await page.keyboard.down('Space');
        }
        await t.turn();
        if (await t.drawn()) no('按著時就重畫了');
        await (how === '滑鼠' ? page.mouse.up() : page.keyboard.up('Space'));
        if (!(await page.waitForSelector('#wtab-outputs[aria-selected="true"]', { timeout: 3000 }).then(() => true, () => false))) no('放開後沒切到〔產出〕');
        same(no, await t.hits(), 1, '那個檔名收到的 click 次數');
      }, { f: 'review' });
    }

    // 每 30 秒那次重畫也要先問：按著時不畫。
    add('按住〔複製〕時那次 30 秒的重畫', async ({ page, t }, no) => {
      await t.count(KEEP);
      await t.hold(KEEP);
      await t.turn();
      await page.evaluate(() => window.__tick());
      if (await t.drawn()) no('按著時 30 秒那次把整頁重畫了');
      await page.mouse.up();
      await t.settled().catch(() => no('放開後沒補畫'));
      if (!(await t.hits())) no('放開後那一下沒算');
    });
    // 連不上那則的〔重新整理〕這次重抓成功：按著別顆時那則還在，放開才拿掉。
    add('按住〔複製〕時〔重新整理〕有了結果', async ({ page, t, st }, no) => {
      st.down = true;
      await page.evaluate(() => window.__line.dispatchEvent(new Event('changed')));
      await page.waitForSelector('#alerts [data-k="refresh:stale"]');
      st.down = false;
      const free = t.gate('homeGate');
      await page.click('#alerts [data-k="refresh:stale"]');
      const homes = await page.evaluate(() => window.__got.homes);
      await t.count(KEEP);
      await t.hold(KEEP);
      free();
      await page.waitForFunction((n) => window.__got.homes > n, homes);
      if (!(await page.$('#alerts [data-sys="stale"]'))) no('按著時就把「連不上」那則拿掉了');
      await page.mouse.up();
      if (!(await page.waitForFunction(() => !document.querySelector('#alerts [data-sys="stale"]'), null, { timeout: 3000 }).then(() => true, () => false))) no('放開後「連不上」那則還在');
      if (!(await t.hits())) no('放開後那一下沒算');
    }, { expectNet: true });
    // 送意見成功後畫面自己切到「對話」：按〔關閉〕的照樣關；按了又拖開的，放開後從對話的最上面開始。
    for (const [what, sel, drag] of [['按住〔關閉〕', '[data-k="bar:close"]', false], ['按住〔展開〕又拖開', '[data-k="bar:big"]', true]]) {
      add(`${what}時意見送出去了`, async ({ page, t }, no) => {
        await t.open(414, 'B18', 'revise');
        const free = await t.late('mockup_comment');
        await page.fill('#drawer .pop textarea', '改一下');
        await page.click(foot('B18'));
        if (drag) {
          // 內容框壓矮，兩個分頁都捲得動。
          await page.evaluate(() => {
            const css = new CSSStyleSheet();
            css.replaceSync('#drawer .cards{height:60px!important;flex:none!important;overflow:auto!important}');
            document.adoptedStyleSheets = [css];
            document.querySelector('#drawer .cards').scrollTop = 50;
          });
        }
        await t.hold(sel);
        await free();
        const tab = () => page.textContent('#drawer [role="tab"][aria-selected="true"]');
        if ((await tab()) !== '摘要') no(`按著時就切到「${await tab()}」`);
        if (drag) await page.mouse.move(5, 5);
        await page.mouse.up();
        if (drag) {
          await page.waitForFunction(() => document.querySelector('#drawer [role="tab"][aria-selected="true"]')?.textContent === '對話', null, { timeout: 3000 }).catch(() => no('放開後沒切到「對話」'));
          // 找到與讀出在同一刻做完：分開做，中間重畫就會讀到換下來的那塊。
          const top = () => page.evaluate(() => document.querySelector('#drawer .cards').scrollTop);
          same(no, await top(), 0, '捲動位置');
          await page.evaluate(() => { document.querySelector('#drawer .cards').scrollTop = 30; });
          await t.turn();
          await t.settled();
          same(no, await top(), 30, '自己捲過、又收到新資料之後，捲動位置');
        } else if (!(await page.waitForFunction(() => !document.querySelector('#drawer .drawer'), null, { timeout: 3000 }).then(() => true, () => false))) no('放開後說明沒關');
      });
    }

    // 要按兩下的〔核准〕。
    const B14 = foot('B14');
    const refused = async (t, no, what, sel = B14, where) => {
      same(no, t.st.sent, [], `${what}送出`);
      if (!(await t.told(where))) no(`${what}沒寫「${CHANGED_TEXT}」`);
      const label = await t.label(sel);
      if (label.startsWith('確定')) no(`${what}按鈕還停在「${label}」`);
    };
    add('〔核准〕沒換版', async ({ page, t, st }, no) => {
      await t.open(412, 'B14');
      await t.freeze();
      await page.click(B14);
      await t.gap();
      await page.click(B14);
      await page.waitForSelector('#drawer .dfoot .res.ok').catch(() => no('沒寫完成'));
      same(no, st.sent, ['plan_approve v7'], '送出');
    });
    for (const nth of ['第一下', '第二下']) {
      add(`〔核准〕${nth}按住時換版`, async ({ page, t }, no) => {
        await t.open(412, 'B14');
        await t.freeze();
        if (nth === '第二下') {
          await page.click(B14);
          await t.gap();
        }
        await t.hold(B14);
        await t.turn();
        await page.mouse.up();
        await t.settled();
        await refused(t, no, '放開後');
      });
    }
    for (const width of WIDTHS) {
      add(`〔核准〕兩下之間換版（寬 ${width}）`, async ({ page, t, st }, no) => {
        await t.open(412, 'B14');
        await t.freeze();
        await page.click(B14);
        await page.waitForFunction((s) => document.querySelector(s)?.textContent === '確定核准？', B14);
        await t.turn();
        await refused(t, no, '什麼都不按，');
        await page.waitForSelector(`${B14}:not([disabled])`);
        if ((await measure(page)).hscroll) no('有橫向捲動');
        await snap(page, { path: join(out, `work-held-changed-${width}.png`) });
        if (width !== WIDTHS[0]) return;
        await page.click(B14);
        await refused(t, no, '剛換上來就按');
        await t.gap();
        await page.click(B14);
        if (await t.told()) no('看過再按第一下，那句還在');
        await t.gap();
        await page.click(B14);
        await page.waitForSelector('#drawer .dfoot :is(.res.ok, .res.bad)').catch(() => {});
        same(no, st.sent, ['plan_approve v8'], '看過再按兩下，送出');
      }, { width });
    }

    // 按一下就送的兩顆。
    for (const [code, id, action, v, pop] of [['B57', 470, 'direction_ok', 3], ['B17', 414, 'mockup_accept', 5]]) {
      const sel = foot(code);
      const name = code === 'B57' ? '〔方向對〕' : '〔示意圖可以〕';
      add(`${name}平常按`, async ({ page, t, st }, no) => {
        await t.open(id, code, pop);
        await t.freeze();
        await page.click(sel);
        await page.waitForSelector('#drawer .dfoot :is(.res.ok, .res.bad)').catch(() => {});
        same(no, st.sent, [`${action} v${v}`], '送出');
      });
      add(`${name}手指按住時換版`, async ({ t }, no) => {
        await t.open(id, code, pop);
        const end = await t.finger(sel);
        await t.turn();
        await end();
        await t.settled();
        await refused(t, no, '放開後', sel);
      }, { touch: true });
      add(`${name}剛換上來就按、滿 0.6 秒再按`, async ({ page, t, st }, no) => {
        await t.open(id, code, pop);
        await t.freeze();
        await t.turn();
        await page.click(sel);
        await refused(t, no, '剛換上來就按', sel);
        await t.pass(CONFIRM_GAP_MS - 1);
        await page.click(sel);
        same(no, st.sent, [], '差 1 毫秒滿 0.6 秒，送出');
        await t.pass(1);
        await page.click(sel);
        await t.sentTo(1);
        same(no, st.sent, [`${action} v${v + 1}`], '滿 0.6 秒，送出');
      });
      add(`${name}關掉再打開、內容晚到時馬上按`, async ({ page, t }, no) => {
        await t.open(id, code, pop);
        await t.freeze();
        await page.click('[data-k="bar:close"]');
        const free = t.gate('panelGate');
        await t.turn();
        await page.click(cardSel(id));
        await page.waitForSelector(`${sel}[disabled]`);
        await t.pass(5000); // 換版已經過很久，只剩「內容剛畫上來」擋得住
        free();
        await page.waitForSelector(`${sel}:not([disabled])`);
        await page.click(sel);
        await refused(t, no, '內容一到就按', sel);
      });
    }
    // 第一次打開、內容還在路上就換版：先畫上來的是舊的那版，新的到了一樣是剛換上來。
    for (const [code, id] of [['B57', 470], ['B17', 414]]) {
      const sel = foot(code);
      add(`${code === 'B57' ? '〔方向對〕' : '〔示意圖可以〕'}第一次打開途中換版、新內容一到就按`, async ({ page, t }, no) => {
        await t.freeze();
        const n = await t.panels();
        const free1 = t.gate('panelGate');
        await page.click(cardSel(id));
        await t.turn();
        const free2 = t.gate('panelGate');
        free1();
        await t.panelsTo(n + 1);
        await t.pass(5000);
        free2();
        await page.click(sel);
        await refused(t, no, '新內容一到就按', sel);
      });
    }
    // 同時欠整頁與說明兩筆、新內容又晚到：補畫會連著畫兩次，舊內容不能當成新版。
    add('按住〔關閉〕時兩種重畫都欠著，內容晚到馬上按〔方向對〕', async ({ page, t }, no) => {
      const sel = foot('B57');
      await t.open(470, 'B57');
      await t.freeze();
      const first = await t.panels();
      const free1 = t.gate('panelGate');
      await t.turn();
      await t.hold('[data-k="bar:close"]');
      free1();
      await t.panelsTo(first + 1);
      const free2 = t.gate('panelGate');
      await t.turn();
      await page.mouse.move(5, 400);
      await page.mouse.up();
      await t.settled();
      await t.pass(5000);
      free2();
      await t.panelsTo(first + 2);
      await page.click(sel);
      await refused(t, no, '內容一到就按', sel);
    });

    // 要按兩下的其他幾顆：剛換上來就按第一下也不算。[名字, 假資料, 先點開哪件, 哪個框, 那顆, 那句寫在哪, 變成等第二下的那顆]
    const others = [
      ['〔核准〕', 'normal', 412, null, B14],
      ['〔收尾〕裡的〔合併〕', 'wrap-up', null, null, '#drawer [data-job="611"] [data-button="B24"]', '#drawer [data-job="611"]'],
      ['說明裡的〔做到好〕', 'normal', 414, null, foot('B83')],
      ['〔檢查過了就自己合〕', 'trouble', 458, 'more', `${foot('B25')}[type="checkbox"]`, '#drawer .dfoot', '#drawer button.confirm[data-button="B25"]'],
    ];
    for (const [what, f, id, pop, sel, where, red = sel] of others) {
      add(`${what}剛換上來就按第一下`, async ({ page, t, st }, no) => {
        if (id) await t.open(id, sel.match(/"(B\d+)"/)[1], pop);
        else {
          await page.click('[data-k="entry:wrap"]');
          await page.waitForSelector(`${sel}:not([disabled])`);
        }
        await t.freeze();
        await t.turn();
        await page.click(sel);
        same(no, st.sent, [], '送出');
        if (!(await t.told(where))) no(`沒寫「${CHANGED_TEXT}」`);
        const armed = () => page.evaluate((s) => document.querySelector(s)?.textContent.startsWith('確定') ?? false, red);
        if (await armed()) no('變成在等第二下');
        await t.gap();
        await page.click(sel);
        if (!(await armed())) no(`隔 ${CONFIRM_GAP_MS + 100} 毫秒再按，沒變成等第二下`);
        same(no, st.sent, [], '隔開按第一下，送出');
      }, { f });
    }
    // 同一版關掉再打開不是換版：馬上按就算。
    add('〔方向對〕沒換版、關掉再打開馬上按', async ({ page, t, st }, no) => {
      await t.open(470, 'B57');
      await t.freeze();
      await t.reopen(470);
      await page.click(foot('B57'));
      await t.sentTo(1);
      same(no, st.sent, ['direction_ok v3'], '送出');
    });
    // 取消勾是往安全的方向：說明上還是上一版也照樣按得動。
    add('說明上還是上一版時取消勾〔檢查過了就自己合〕', async ({ page, t, st }, no) => {
      const sel = `${foot('B25')}[type="checkbox"]`;
      await t.open(458, 'B25', 'more');
      const free = t.gate('panelGate');
      await t.turn();
      if (await page.evaluate((x) => document.querySelector(x).disabled, sel)) no('按不動');
      else {
        await page.click(sel);
        await t.sentTo(1);
        same(no, st.sent, ['pr_merge_agree v14'], '送出');
      }
      free();
    }, { f: 'trouble', tweak: (s) => { s.jobs.find((j) => j.id === 458).grants.merge = true; } });
    // 換版後新內容晚到、抓不到：說明上還是上一版的字，要看過才同意的都按不動；內容一到就按也不算。
    // 併回 main、讓它往下走兩顆在新面板內容沒讀到就按不動（work-act.js 的 WAITS），沒換版只是重抓失敗也一樣。
    const olds = [
      ['〔併回 main〕', 'normal', 433, null, foot('B51')],
      ['〔檢查過了就自己合〕', 'trouble', 458, 'more', `${foot('B25')}[type="checkbox"]`, '#drawer button.confirm[data-button="B25"]'],
      ['〔讓它往下走〕', 'trouble', 452, null, foot('B73')],
      ['〔照樣開始〕', 'trouble', 460, null, foot('B72')],
      ['〔跳過〕', 'trouble', 467, 'more', foot('B82')],
    ];
    for (const [what, f, id, pop, sel, red = sel] of olds) {
      const code = sel.match(/"(B\d+)"/)[1];
      add(`${what}說明上還是上一版`, async ({ page, t, st }, no) => {
        await t.open(id, code, pop);
        await t.freeze();
        const can = () => page.evaluate((s) => document.querySelector(s)?.disabled === false, sel);
        // 沒換版、只是重開時這次抓不到：字已經看過了，照樣按得動（WAITS 那兩顆按不動）。
        let n = await t.panels();
        st.panelBad = true;
        await t.reopen(id, pop);
        await t.panelsTo(++n);
        const waits = WAITS.has(code);
        if ((await can()) === waits) no(waits ? '沒換版、只是重抓失敗，照樣按得動（這顆內容沒讀到該按不動）' : '沒換版、只是重抓失敗，就按不動了');
        st.panelBad = false;
        await t.reopen(id, pop);
        await t.panelsTo(++n);
        const free = t.gate('panelGate');
        await t.turn();
        await t.pass(5000); // 換版已經過很久
        if (await can()) no('新內容還沒到就按得動');
        free();
        await t.panelsTo(n + 1);
        await page.waitForSelector(`${sel}:not([disabled])`).catch(() => {});
        await page.click(sel);
        if (!(await t.told())) no(`內容一到就按，沒寫「${CHANGED_TEXT}」`);
        if (await page.evaluate((s) => document.querySelector(s)?.textContent.startsWith('確定') ?? false, red)) no('內容一到就按，變成在等第二下');
        st.panelBad = true;
        await t.turn();
        await t.panelsTo(n + 2);
        if (await can()) no('抓不到新內容，照樣按得動');
        if (!(await page.textContent('#drawer .dfoot')).includes('拿不到這件的內容')) no('抓不到時沒寫為什麼按不動');
        same(no, st.sent, [], '送出');
      }, { f });
    }
    // 退回不是同意：寫到一半換了一版照樣送得出去。
    add('〔退回重寫〕兩下之間換版', async ({ page, t, st }, no) => {
      const sel = foot('B70');
      await t.open(412, 'B70', 'revise');
      await t.freeze();
      await page.locator('#drawer .pop textarea').first().fill('太長');
      await page.click(sel);
      await t.turn();
      if ((await page.locator('#drawer .pop textarea').first().inputValue()) !== '太長') no('寫到一半的字不見了');
      await t.gap();
      await page.click(sel);
      await page.waitForSelector('#drawer .dfoot :is(.res.ok, .res.bad)').catch(() => {});
      same(no, st.sent, ['plan_return v8'], '送出');
    });

    const left = [...list];
    let ran = 0;
    await Promise.all(Array.from({ length: HELD_AT_ONCE }, async () => {
      while (left.length) {
        const { name, go, opts } = left.shift();
        const no = (s) => bad.push(`按住時不重畫，${name}：${s}`);
        const h = await holdPage(b, opts);
        try {
          await ready(h.page);
          while (await h.page.locator('.fold-h[aria-expanded="false"]').count()) await h.page.locator('.fold-h[aria-expanded="false"]').first().click();
          await go({ page: h.page, t: h.t, st: h.t.st }, no);
          ran++;
        } catch (e) {
          no(String(e?.message ?? e).split('\n')[0]);
        }
        consoleErrors.push(...h.consoleErrors.map((e) => `${name}：${e}`));
        await h.page.close();
      }
    }));
    // 一項都沒走完就算錯：清單空了、或每一項都半路停下，這段不能顯示綠。
    if (ran !== list.length) bad.push(`按住時不重畫：${list.length} 種情況只走完 ${ran} 種`);
    return { bad, consoleErrors, n: ran };
  }

  // 要按兩下的按鈕，按完第一下手不用動，原地再按就是同一顆。
  // 用真的滑鼠座標按，不用 locator.click：它會自己找到移走的按鈕，位移就看不出來。頁面的時鐘停住再往前撥，不等真的 0.7 秒。
  // 按鈕畫在說明底下（#drawer .dfoot），收在〔要求修改〕〔暫不處理〕〔更多〕框裡的先打開那個框；〔收尾〕的列另算一區。
  const PLACE_WIDTHS = WIDTHS;
  // 一個瀏覽器裡同時開幾頁。電腦換了、開始有頁等到逾時才調小。
  const PLACE_AT_ONCE = 8;
  const POPS = ['revise', 'wait', 'more'];
  const HINT_SAY = '先寫一句再送';
  const LONG_BAD = '控制程式說這件剛剛被另一個動作改過，請先重新整理再看一次，還是不行就到終端機看紀錄再決定';
  // 沒寫字就送不出去的；〔退回去修〕看原因框是不是已經先填好。其他的原地按兩下剛好送一次。
  const NEEDS_WORDS = new Set(['B23', 'B44 放棄', 'B70']);
  // 原地第二下是收起、不送的：取消勾跳出確認後，再點勾選框等於不改了。真的送出由「改成低」那條按紅色那顆守。
  const FOLDS = new Set(['B76 改成低', 'B76 拿掉']);
  // 新面板刻意不畫的（work-act.js 的 NOT_DRAWN）不用按到；其他的每種寬度都要按到。
  const SKIPPED = [...TWICE].filter((x) => NOT_DRAWN.has(x.split(' ')[0]));
  const MUST = [...TWICE].filter((x) => !SKIPPED.includes(x));
  const FOOT = '#drawer .dfoot';
  // 按完第一下、第二下之間撥過的時間：過了連點不算的 CONFIRM_GAP_MS，還在等第二下的 3 秒內。
  const SECOND = CONFIRM_GAP_MS + 100;

  async function placePage(b, f, width, tweak = null) {
    const p = await openPage(b, width, `${quick}?f=${f}`, {
      expectNet: true, // 有幾份假資料沒有說明內容，打開會是 404
      clock: true,
      before: async (page) => {
        page.setDefaultTimeout(SLOW_MS);
        // 送出在頁面裡就攔下：按下去的那一刻就數得到，不必等網路。給了 __answer 照它回，沒給當成斷線。
        await page.addInitScript(() => {
          const real = window.fetch;
          window.__sent = [];
          window.__reading = 0; // 還有幾份說明內容沒讀完
          window.__answer = null;
          window.fetch = async (url, init) => {
            const path = new URL(url, location.href).pathname;
            if (path.endsWith('/api/home')) {
              const res = await real(url, init);
              window.__jobs = (await res.clone().json()).jobs;
              return res;
            }
            if (path.endsWith('/api/panel')) {
              window.__reading++;
              try {
                const res = await real(url, init);
                return new Response(await res.text(), res);
              } finally {
                window.__reading--;
              }
            }
            if (!path.endsWith('/api/press')) return real(url, init);
            const body = JSON.parse(init.body);
            if (body.action !== 'job_seen') window.__sent.push(body.button);
            const reply = body.action === 'job_seen' ? { format: 4, ok: false, error: 'refused', reason: 'not_now' } : window.__answer?.(body);
            if (!reply) throw new TypeError('斷線');
            return new Response(JSON.stringify(reply), { headers: { 'content-type': 'application/json' } });
          };
        });
        if (tweak) {
          await page.route('**/api/home*', async (r) => {
            const res = await refetch(r);
            if (!res) return;
            const s = await res.json();
            tweak(s);
            await r.fulfill({ response: res, json: s });
          });
        }
      },
    });
    const { page } = p;
    await ready(page);
    while (await page.locator('.fold-h[aria-expanded="false"]').count()) await page.locator('.fold-h[aria-expanded="false"]').first().click();
    let ms = await page.evaluate(() => Date.now());
    const pass = (n) => setClock(page, (ms += n));
    await pass(0);
    await page.evaluate(async ([twice, long, hintSay]) => {
      const act = await import('/js/act.js');
      const tick = () => new Promise((ok) => { setTimeout(ok, 0); });
      const seenEl = (e) => !!e && e.getClientRects().length > 0;
      const frame = (e) => e.closest('.dfoot > .pop')?.className.match(/\bp-(\w+)/)?.[1] ?? null;
      window.__long = long;
      window.__hint = hintSay;
      const p = (window.__place = {
        act, tick,
        // 整頁重畫：點目前排法那顆，work.js 直接 draw()，不經「跟上次一樣就跳過」。點在按鈕區外，開著的框會收起來。
        redraw: async () => {
          document.querySelector(`[data-go="${document.body.dataset.l}"]`).click();
          await tick();
        },
        close: async () => {
          const x = document.querySelector('[data-k="bar:close"]');
          if (seenEl(x)) x.click();
          await tick();
        },
        // 等說明內容讀完、畫上去：內容晚到時按鈕本來就會跟著動。
        read: async () => {
          // 只防卡死：一圈約 4 毫秒，2000 圈約 8 秒，平常幾圈就讀完。電腦忙到常常等滿才放寬。
          for (let i = 0; window.__reading || document.getElementById('drawer').textContent.includes('讀取中…'); i++) {
            if (i === 2000) throw new Error('說明一直沒讀完');
            await tick();
          }
          for (let i = 0; i < 5; i++) await tick();
        },
        // 點開那件的說明；已經開著別件的先關掉。
        open: async (id) => {
          p.at = id;
          await p.close();
          const card = document.querySelector(`#main [data-id="${id}"]`);
          if (!card) return false;
          card.click();
          await p.read();
          await Promise.all([...document.querySelectorAll('#drawer img')].map((e) => e.decode().catch(() => {})));
          return true;
        },
        // 打開〔收尾〕。
        wrap: async () => {
          await p.close();
          const e = document.querySelector('[data-k="entry:wrap"]');
          if (!seenEl(e)) return false;
          e.click();
          await p.read();
          return true;
        },
        // 打開按鈕區的〔要求修改〕〔暫不處理〕〔更多〕其中一個；null 是全收起。沒有那個框回 false。
        pop: async (key) => {
          const now = document.querySelector('.dfoot [data-k^="pop:"][aria-expanded="true"]');
          if (key === null) {
            now?.click();
            await tick();
            return true;
          }
          if (now?.dataset.k === `pop:${key}`) return true;
          const e = document.querySelector(`.dfoot [data-k="pop:${key}"]`);
          if (!e) return false;
          e.click();
          await tick();
          return true;
        },
        // 這顆要打開哪個框才看得到：直接看得到的回 ''，哪裡都沒有回 null。
        where: async (code) => {
          await p.pop(null);
          const sel = `.dfoot [data-button="${code}"]`;
          if (seenEl(document.querySelector(sel))) return '';
          for (const key of ['revise', 'wait', 'more']) if ((await p.pop(key)) && seenEl(document.querySelector(sel))) return key;
          await p.pop(null);
          return null;
        },
        // 這顆是 TWICE 的哪一項；不用按兩下、按不動、看不到的回 null。
        item: (e) => {
          if (e.disabled || !seenEl(e) || e.dataset.option) return null;
          const c = e.dataset.button;
          const v = e.type === 'checkbox' ? `${c} ${!e.checked ? '勾上' : window.__jobs.find((j) => j.id === p.at)?.look?.off === 'low' ? '改成低' : '拿掉'}` : `${c} ${e.textContent.trim()}`;
          return [c, v].find((x) => twice.includes(x)) ?? null;
        },
        // 這一區（說明底下 foot、〔收尾〕wrap）現在看得到的要按兩下的。sig 一樣的是同一種排法：同一區、同一顆、在哪個框、那排按鈕也相同。
        list: (zone) => {
          const root = zone === 'foot' ? '#drawer .dfoot' : '#drawer';
          return [...document.querySelectorAll(`${root} [data-button]`)].filter((e) => p.item(e) && (zone === 'foot' || (!e.closest('.dfoot') && e.closest('[data-job]')))).map((e) => {
            const pop = zone === 'foot' ? frame(e) : null;
            const id = zone === 'foot' ? p.at : Number(e.closest('[data-job]').dataset.job);
            const around = zone === 'foot' ? [...document.querySelectorAll('#drawer .dfoot :is([data-button], textarea, [data-k^="pop:"])')] : [...e.closest('[data-job]').querySelectorAll('[data-button]')];
            const sel = `${zone === 'foot' ? '#drawer .dfoot' : `#drawer [data-job="${id}"]`} [data-button="${e.dataset.button}"]${e.dataset.to ? `[data-to="${e.dataset.to}"]` : ''}${e.type === 'checkbox' ? '[type="checkbox"]' : ':not([data-option])'}`;
            return { zone, id, pop, item: p.item(e), sel, sig: JSON.stringify([zone, p.item(e), pop, around.map((x) => x.dataset.button ?? x.dataset.k ?? x.tagName)]) };
          });
        },
        // 說明底下每個框都打開一次，收齊要按兩下的。
        all: async () => {
          await p.pop(null);
          const out = p.list('foot');
          for (const key of ['revise', 'wait', 'more']) if (await p.pop(key)) out.push(...p.list('foot').filter((x) => x.pop === key));
          await p.pop(null);
          return out;
        },
        box: (sel) => { const r = document.querySelector(sel)?.getBoundingClientRect(); return r?.width ? [r.x, r.y, r.width, r.height].map((n) => Math.round(n * 10) / 10) : null; },
        // 先做出上一次的結果，走真的那條路。job 是手上那包裡的那件。
        before: async (kind, id) => {
          act.resetAct();
          const job = window.__jobs.find((j) => j.id === id);
          if (kind === '完成' || kind === '沒成功') {
            window.__answer = () => (kind === '完成' ? { format: 4, ok: true, job } : { format: 4, ok: false, error: 'server', raw: window.__long });
            await act.press({ code: 'B56', key: 'place', job, input: {} });
            window.__answer = null;
          } else if (kind === '剛更新') await act.press({ code: 'B57', job: { ...job, version: job.version - 1 } });
          else if (kind === '提醒') act.hint(job, window.__hint);
          await p.redraw();
        },
        // 跳出來的框（原因框、勾選框旁的確認）有沒有被外面那幾層切掉、四個角點不點得到。
        cut: () => {
          const box = document.querySelector('#drawer :is(.reason, .r.over > .pop)');
          if (!box) return null;
          const r = box.getBoundingClientRect();
          for (let n = box.parentElement; n && n !== document.body; n = n.parentElement) {
            if (getComputedStyle(n).overflowY === 'visible') continue;
            const o = n.getBoundingClientRect();
            if (r.top < o.top - 1 || r.bottom > o.bottom + 1) return `被 .${n.className} 切掉`;
          }
          if (r.left < 0 || r.right > document.documentElement.clientWidth) return '超出畫面左右';
          if (r.top < -1 || r.bottom > innerHeight + 1) return '超出畫面上下，看不到';
          for (const [x, y] of [[r.left + 4, r.top + 4], [r.right - 4, r.top + 4], [r.left + 4, r.bottom - 4], [r.right - 4, r.bottom - 4]]) {
            const top = document.elementFromPoint(x, y);
            if (!top) continue; // 那一點在畫面外（差不到 1 像素也算）：沒有東西蓋住它
            if (!box.contains(top)) return `被 .${top.className} 蓋住`;
          }
          return null;
        },
      });
    }, [[...TWICE], LONG_BAD, HINT_SAY]);
    return { ...p, pass };
  }

  // 對 sel 那顆原地按兩下，對不上的寫進 no。gone：按第一下就該看不到的字；stays：還沒看過、不能收的字。
  async function pressInPlace({ page, pass }, { sel, item }, no, { gone = null, stays = null, wait = 5000 } = {}) {
    await pass(wait); // 離上一顆夠久：不會被當成連點，剛換版的 0.6 秒也過了
    const at = await page.evaluate((s) => {
      const e = document.querySelector(s);
      if (!e) return null;
      e.scrollIntoView({ block: 'nearest' });
      window.__sent.length = 0;
      return window.__place.box(s);
    }, sel);
    if (!at) return no('量不到位置');
    const mid = [at[0] + at[2] / 2, at[1] + at[3] / 2];
    await page.mouse.click(...mid);
    await pass(SECOND);
    const got = await page.evaluate(async ([s, x, y, gone]) => {
      await window.__place.tick();
      const e = document.querySelector(s);
      const hit = document.elementFromPoint(x, y);
      const res = [...document.querySelectorAll('.res[data-room]')];
      return {
        box: window.__place.box(s), same: !!hit && !!e && (e.contains(hit) || e.closest('label')?.contains(hit) === true), on: hit?.textContent.slice(0, 20),
        armed: e?.type === 'checkbox' ? !!document.querySelector('#drawer .r.over > .pop .confirm') : !!e?.classList.contains('confirm'),
        empty: document.querySelector('#drawer .reason input')?.value === '' || (e?.dataset.button === 'B70' && !document.querySelector('#drawer .dfoot textarea:not(.crit-edit *)')?.value.trim()),
        cut: window.__place.cut(), sent: window.__sent.length, text: [...document.querySelectorAll('.res')].map((r) => r.textContent),
        // 收掉的字留在 data-room 佔位（看不見）；新面板沒有那條佔位樣式時 ::after 沒有內容，也是看不見。
        shown: !!gone && res.some((r) => { const a = getComputedStyle(r, '::after'); return a.visibility !== 'hidden' && !['none', 'normal'].includes(a.content); }),
      };
    }, [sel, ...mid, gone]);
    if (JSON.stringify(got.box) !== JSON.stringify(at)) no(`按第一下後位置與大小從 ${at} 變成 ${got.box}`);
    if (!got.armed) no('按第一下後沒變成〔確定…？〕');
    if (!got.same) no(`原地是「${got.on}」，不是同一顆`);
    if (got.sent) no(`按第一下就送了 ${got.sent} 次`);
    if (got.cut) no(`跳出來的框${got.cut}`);
    if (gone && (got.shown || got.text.some((t) => t.includes(gone)))) no(`按第一下後還看得到「${gone}」`);
    if (stays && !got.text.some((t) => t.includes(stays))) no(`按第一下後「${stays}」不見了，還沒看過`);
    await page.mouse.click(...mid);
    const sent = await page.evaluate(async () => {
      for (let i = 0; i < 5; i++) await window.__place.tick(); // 等這次的回應寫完，才不會寫到下一顆上
      return window.__sent.length;
    });
    if (NEEDS_WORDS.has(item) && !got.empty) no('沒有要寫字的格子，或裡面已經有字');
    const want = got.empty || FOLDS.has(item) ? 0 : 1;
    if (sent !== want) no(`原地按兩下送了 ${sent} 次，該是 ${want} 次`);
  }

  async function inPlace(b) {
    const bad = [];
    const consoleErrors = [];
    const hit = new Map(PLACE_WIDTHS.map((w) => [w, new Set()])); // 每種寬度真的按到了 TWICE 的哪幾項
    let pressed = 0;
    const run = async (tasks) => {
      const left = [...tasks];
      await Promise.all(Array.from({ length: PLACE_AT_ONCE }, async () => {
        while (left.length) {
          const { name, f, width, tweak, go } = left.shift();
          const no = (s) => bad.push(`新面板原地按兩下，寬 ${width}，${name}：${s}`);
          let at = null;
          try {
            at = await placePage(b, f, width, tweak);
            await go(at, no);
          } catch (e) {
            no(String(e?.message ?? e).split('\n')[0]);
          }
          if (!at) continue;
          consoleErrors.push(...at.consoleErrors.map((e) => `${name}：${e}`));
          await at.page.close();
        }
      }));
    };
    const call = (page, fn, ...a) => page.evaluate(([n, xs]) => window.__place[n](...xs), [fn, a]);
    // 按一顆、記下按過哪一項。
    const press = async (at, width, one, no, opts) => {
      await pressInPlace(at, one, no, opts);
      hit.get(width).add(one.item);
      pressed++;
    };
    // 打開那顆所在的地方：那件的說明（與它在的框）或〔收尾〕。
    const show = async (page, one) => {
      if (one.zone === 'wrap') return call(page, 'wrap');
      if (!(await call(page, 'open', one.id))) return false;
      return one.pop ? call(page, 'pop', one.pop) : true;
    };
    // 找到那顆、打開它在的框，回它的位置；找不到回 null。
    const find = async (page, code) => {
      const pop = await call(page, 'where', code);
      return pop === null ? null : `${FOOT} [data-button="${code}"]:not([data-option])`;
    };
    // 一顆按五輪：旁邊沒有字，與旁邊已經有上一次的各種字。1920 跟 1200 差不多，後三種字只在 845 與 1200 按。
    const rounds = async (at, width, one, no) => {
      const { page } = at;
      const label = `${one.id} 的 ${one.item}（${one.zone === 'foot' ? `說明${one.pop ? `〔${{ revise: '要求修改', wait: '暫不處理', more: '更多' }[one.pop]}〕裡` : ''}` : '〔收尾〕'}）`;
      for (const [before, want, how] of [
        [null], ['完成', '完成', 'gone'],
        ...(width === 845 || width === 1200 ? [['沒成功', LONG_BAD, 'stays'], ['剛更新', CHANGED_TEXT, 'gone'], ...(one.zone === 'foot' ? [['提醒', HINT_SAY, 'gone']] : [])] : []),
      ]) {
        const say = (s) => no(`${label}${before ? `，旁邊已經有「${before}」` : ''}：${s}`);
        await call(page, 'before', before, one.id);
        if (one.pop) await call(page, 'pop', one.pop); // 重畫時框收起來了
        if (before) {
          const where = await page.evaluate(([t, id]) => Object.fromEntries(Object.entries({ foot: '#drawer .dfoot', wrap: `#drawer [data-job="${id}"]`, card: `#main [data-id="${id}"]` }).map(([k, z]) => [k, [...document.querySelectorAll(`${z} .res`)].some((r) => r.textContent.includes(t))])), [want, one.id]);
          if (!where[one.zone]) say('沒做出那句字，這輪等於沒驗');
          if (before === '提醒' && where.card) say('卡片上也寫了，那裡沒有格子可寫');
        }
        await press(at, width, one, say, how ? { [how]: want } : {});
      }
    };

    // 先在寬 1200 把每份假資料裡帶著要按兩下的那幾件點開，找出所有要按兩下的；排法相同的只留一顆，由它代表。
    // 後端沒給的那顆新面板本來就不畫，只點開 buttons 帶有 TWICE 代碼的；真漏了，最後「每項都要按到」會紅。
    const codes = new Set([...TWICE].map((x) => x.split(' ')[0]));
    const found = [];
    const size = new Map();
    const want = new Map();
    for (const f of await fixtureNames()) {
      const jobs = (await loadFx(f)).snapshot?.jobs ?? [];
      size.set(f, jobs.length);
      want.set(f, jobs.filter((j) => Object.keys(j?.buttons ?? {}).some((c) => codes.has(c))).map((j) => j.id));
    }
    // 從工作少的假資料挑起：同一種排法在兩份都有時按少的那份，重畫快得多（最大的那份有一千多件）。
    const names = [...size.keys()].sort((x, y) => size.get(x) - size.get(y));
    // 件數多的那份分幾頁找，不然全部等它一份。
    await run(names.flatMap((f) => {
      const parts = Math.max(1, Math.ceil(want.get(f).length / 40));
      return Array.from({ length: parts }, (_, part) => ({
        name: `找 ${f} 裡要按兩下的`, f, width: 1200,
        go: async ({ page }) => {
          const got = await page.evaluate(async ([ids, n, k]) => {
            const p = window.__place;
            const all = [];
            if (k === 0 && (await p.wrap())) all.push(...p.list('wrap'));
            for (const id of ids.filter((_, i) => i % n === k)) if (await p.open(id)) all.push(...(await p.all()));
            return all;
          }, [want.get(f), parts, part]);
          found.push(...got.map((x) => ({ f, ...x })));
        },
      }));
    }));
    found.sort((x, y) => names.indexOf(x.f) - names.indexOf(y.f) || x.id - y.id); // 哪頁先讀完不影響留下哪一顆
    const picked = [...new Map(found.toReversed().map((x) => [x.sig, x])).values()].reverse();

    const tasks = [];
    const add = (name, f, go, { tweak, widths = PLACE_WIDTHS } = {}) => {
      for (const width of widths) tasks.push({ name, f, width, tweak, go: (at, no) => go(at, no, width) });
    };
    for (const f of names) {
      const mine = picked.filter((x) => x.f === f);
      for (let i = 0; i < mine.length; i += 6) {
        add(f, f, async (at, no, width) => {
          for (const one of mine.slice(i, i + 6)) {
            if (!(await show(at.page, one))) { no(`${one.id} 的 ${one.item} 打不開`); continue; }
            await rounds(at, width, one, no);
          }
        });
      }
    }

    // 字最長的：步驟名 9 個字、〔這幾句不用了，合併〕、停用原因折成兩行。
    const words = (id) => (s) => {
      const job = s.jobs.find((j) => j.id === id);
      job.words = ['先別合，還要加匯出', '欄位也要'].map((text, i) => ({ at: job.changed_at + i, text }));
      job.buttons.B24.check = { ...(job.buttons.B24.check ?? {}), said: 77 };
    };
    const longest = [
      ['步驟名很長', 'trouble', 467, (s) => Object.assign(s.jobs.find((j) => j.id === 467).you.detail, { step: '拍改完的畫面給你看', skip: 'step' }), '拍改完的畫面給你看'],
      ['還有話沒照做的合併卡', 'normal', 416, words(416), '這幾句不用了，合併'],
      ['還有話沒照做、有別人推的合併卡', 'trouble', 465, words(465), '這幾句不用了，合併'],
      ['停用原因很長', 'trouble', 465, (s) => { s.jobs.find((j) => j.id === 465).buttons.B22 = { can: false, why: '這裡放一個很長很長、一行一定放不下、會折成兩行的停用原因，看按鈕會不會跟著動' }; }, '會折成兩行'],
    ];
    for (const [name, f, id, tweak, must] of longest) {
      add(name, f, async (at, no, width) => {
        if (!(await call(at.page, 'open', id))) return no(`${id} 打不開`);
        const mine = await call(at.page, 'all');
        const all = await at.page.evaluate(async () => {
          const p = window.__place;
          let text = document.querySelector('#drawer .dfoot').textContent;
          for (const key of ['revise', 'wait', 'more']) if (await p.pop(key)) text += document.querySelector('#drawer .dfoot').textContent;
          await p.pop(null);
          return text;
        });
        if (!all.includes(must)) return no(`說明底下沒有「${must}」，這輪等於沒驗`);
        for (const one of mine) {
          if (one.pop) await call(at.page, 'pop', one.pop);
          await rounds(at, width, one, no);
        }
      }, { tweak });
    }
    // 按鈕排在說明最底下：原因框整個看得到、點得到、打得了字。
    add('說明最底下那排的原因框', 'normal', async ({ page }, no) => {
      if (!(await call(page, 'open', 416))) return no('416 打不開');
      const sel = await find(page, 'B26');
      if (!sel) return no('找不到〔B26〕');
      await page.click(sel);
      const box = page.locator('#drawer .reason').first();
      const r = await box.boundingBox();
      const { width, height } = page.viewportSize();
      if (!r || r.x < 0 || r.y < 0 || r.x + r.width > width || r.y + r.height > height) return no(`原因框超出畫面：${JSON.stringify(r)}`);
      const input = await page.locator('#drawer .reason input').boundingBox();
      await page.mouse.click(input.x + input.width / 2, input.y + input.height / 2);
      await page.keyboard.press('End');
      await page.keyboard.type('改短');
      if (!(await page.inputValue('#drawer .reason input')).endsWith('改短')) no('點原因框打不了字');
    }, { tweak: words(416), widths: [845] });

    // 真的先按別顆：沒寫字按〔送回去修〕這類、完成條件沒填好就送，旁邊留著一句提醒；再對同一件要按兩下的原地按。
    const tap = (page, sel) => page.evaluate(async (s) => {
      const all = document.querySelectorAll(s);
      all[all.length - 1].click();
      await window.__place.tick();
    }, sel);
    const CRIT = ['至少要寫一條完成條件', '先寫一句為什麼要改再送'];
    for (const [f, id, first, then, hints] of [
      ['trouble', 464, 'B77', 'B23', [HINT_SAY]], ['trouble', 463, 'B77', 'B23', [HINT_SAY]], ['trouble', 465, 'B77', 'B23', [HINT_SAY]],
      ['normal', 412, 'B70', 'B14', [HINT_SAY]], ['normal', 412, 'B71', 'B14', CRIT], ['trouble', 469, 'B71', 'B23', CRIT],
    ]) {
      add(`${id} 先按 ${first} 再按 ${then}`, f, async (at, no, width) => {
        const { page } = at;
        if (!(await call(page, 'open', id))) return no(`${id} 打不開`);
        // 〔改完成條件〕在內容裡完成條件旁邊，攤開的編輯框與〔送出新的完成條件〕（data-option）在按鈕區上面。
        const firstSel = async () => (first === 'B71' ? '#drawer .crit-edit [data-button="B71"][data-option]' : find(page, first));
        if (first === 'B71') await tap(page, '#drawer [data-button="B71"]');
        for (const hint of hints) {
          if (first === 'B71') {
            await page.fill(`#drawer [data-draft="crit:${id}"]`, hint === CRIT[0] ? '' : '看得到庫存');
            await page.fill(`#drawer [data-draft="critwhy:${id}"]`, '');
          }
          await at.pass(5000);
          await page.evaluate(() => window.__place.act.disarm()); // 上一輪的原因框收起來，這輪才是第一下
          const sel = await firstSel();
          if (!sel) return no(`找不到 ${first}`);
          await tap(page, sel);
          if (first === 'B70') {
            // 〔退回重寫〕自己要按兩下，第二下才發現沒寫字。
            await at.pass(SECOND);
            await tap(page, sel);
          }
          if (!(await page.textContent(FOOT)).includes(hint)) no(`按了 ${first} 沒寫「${hint}」`);
          await call(page, 'redraw');
          if (!(await page.textContent(FOOT)).includes(hint)) no(`重畫後「${hint}」不見了，按鈕會跟著掉`);
          if (hint === CRIT[0]) {
            await page.fill(`#drawer [data-draft="critwhy:${id}"]`, '改得更清楚');
            await page.focus('#drawer .crit-edit [data-button="B71"]');
            await page.keyboard.press('Enter');
            if (!(await page.textContent(FOOT)).includes(hint)) no(`只寫了為什麼要改，「${hint}」就不見了`);
            if (!(await page.evaluate(() => !!document.activeElement?.closest('.crit-edit')))) no('用鍵盤按〔送出新的完成條件〕後，焦點跑到別顆');
          }
          if ((await page.textContent('#main')).includes(hint)) no(`卡片上也寫了「${hint}」，那裡沒有格子可寫`);
          if (await page.$('[data-k="tab:chat"]')) {
            const now = await page.getAttribute('#drawer [data-k^="tab:"][aria-selected="true"]', 'data-k');
            await tap(page, '[data-k="tab:chat"]');
            if ((await page.textContent('#drawer')).includes(hint)) no(`對話分頁也寫了「${hint}」`);
            await tap(page, `[data-k="${now}"]`);
          }
          const thenSel = await find(page, then);
          if (!thenSel) return no(`找不到 ${then}`);
          await press(at, width, { sel: thenSel, item: then }, no, { gone: hint });
        }
        if (first === 'B71') {
          await page.evaluate(() => window.__place.act.disarm());
          await tap(page, await firstSel());
          await tap(page, '#drawer [data-button="B71"]:not([data-option])');
          if (await page.$('#drawer .crit-edit')) no('編輯框沒收起來');
          const left = await page.textContent(FOOT);
          if (CRIT.some((t) => left.includes(t))) no('編輯框收起來了，還在叫人寫那幾格');
        }
      });
    }
    // 旁邊有還沒看過的「沒成功」時空白按〔送回去修〕：兩句都在，不互相蓋掉；開始寫字、重開說明，提醒就不再出現。卡片上沒有結果字，只看說明底下。
    add('「沒成功」旁邊再加一句提醒', 'trouble', async (at, no, width) => {
      const { page } = at;
      if (!(await call(page, 'open', 464))) return no('464 打不開');
      await call(page, 'before', '沒成功', 464);
      await at.pass(5000);
      const has = (text) => page.evaluate((t) => [...document.querySelectorAll('#drawer .dfoot .res')].some((r) => r.textContent.includes(t)), text);
      const again = async () => {
        const sel = await find(page, 'B77');
        if (!sel) return no('找不到〔送回去修〕');
        await tap(page, sel);
        await call(page, 'redraw');
        if (!(await has(HINT_SAY))) no(`按了〔送回去修〕沒寫「${HINT_SAY}」`);
      };
      await again();
      if (!(await has(LONG_BAD))) no('「沒成功」被提醒蓋掉了');
      const sel = await find(page, 'B23');
      if (!sel) return no('找不到 B23');
      await press(at, width, { sel, item: 'B23' }, no, { gone: HINT_SAY, stays: LONG_BAD });
      await again();
      await find(page, 'B77');
      await page.fill('#drawer .dfoot textarea', '補上了');
      await call(page, 'redraw');
      if (await has(HINT_SAY)) no('已經寫了字，還在叫人先寫一句');
      await find(page, 'B77');
      await page.fill('#drawer .dfoot textarea', '');
      await again();
      if (!(await call(page, 'open', 464))) return no('464 重開打不開');
      if (await has(HINT_SAY)) no('重開說明後，上次的提醒還在');
    });
    // 真的走一次：核准那件勾〔計畫審過就直接做〕等到「完成」，再按〔核准〕兩下。
    add('勾了〔計畫審過就直接做〕再按〔核准〕', 'normal', async (at, no, width) => {
      const { page } = at;
      if (!(await call(page, 'open', 412))) return no('412 打不開');
      await page.evaluate(() => {
        window.__answer = (b) => {
          const job = window.__jobs.find((j) => j.id === b.job);
          return b.button === 'B15' ? { format: 4, ok: true, job: { ...job, version: job.version + 1, grants: { ...job.grants, plan: true } } } : null;
        };
      });
      if ((await call(page, 'where', 'B15')) === null) return no('找不到〔計畫審過就直接做〕');
      await page.click(`${FOOT} input[data-button="B15"]`);
      if (!(await page.waitForSelector(`${FOOT} .res[data-result="ok"]`, { timeout: SLOW_MS }).then(() => true, () => false))) return no('勾了沒寫「完成」');
      await call(page, 'read');
      const sel = await find(page, 'B14');
      if (!sel) return no('找不到〔核准〕');
      await press(at, width, { sel, item: 'B14' }, no, { gone: '完成' });
    });
    // 改成低：理由平常長短、長到要捲兩種。再點勾選框、按〔取消〕都只收起；紅色那顆看得到、按得到，按了送一次。
    for (const [name, why] of [['理由一句', null], ['理由很長', '會改到結帳頁的金額，算錯顧客會付錯錢。'.repeat(40)]]) {
      add(`改成低，${name}`, 'trouble', async (at, no) => {
        const { page } = at;
        if (why) {
          await page.route('**/api/panel*', async (r) => {
            const res = await refetch(r);
            if (!res) return;
            const body = await res.json();
            if (body.panel?.risk) body.panel.risk.why = why;
            // 順便當成核准過完成條件的：要多一句有變會先停下。
            body.panel.criteria = { ...body.panel.criteria, version: 1 };
            await r.fulfill({ response: res, json: body });
          });
        }
        if (!(await call(page, 'open', 470))) return no('470 打不開');
        if ((await call(page, 'where', 'B76')) === null) return no('找不到〔計畫寫好先停下給我看〕');
        const box = `${FOOT} input[data-button="B76"]`;
        const sure = `${FOOT} .r.over > .pop`;
        const yes = `${sure} .confirm`;
        const sent = () => page.evaluate(() => window.__sent.join());
        const open = async () => {
          await at.pass(5000);
          await page.click(box);
          await call(page, 'tick');
          if (!(await page.$(yes))) no('取消勾沒跳出〔確定改成低？〕');
          if (!(await page.isChecked(box))) no('還沒確認，勾就不見了');
        };
        await open();
        const cut = await call(page, 'cut');
        if (cut) no(`確認框${cut}`);
        const said = (await page.textContent(sure)) ?? '';
        for (const w of ['計畫寫好不會停下給你看', '除非審計畫的 AI 說要先給你看', '不會回到開工作時標的高', '叫 AI 寫完整', '開工作時標高的理由：會改到結帳頁的金額']) if (!said.includes(w)) no(`確認框沒寫「${w}」：${said.slice(0, 200)}`);
        if (said.includes('核准過的完成條件有變會先停下') !== !!why) no('完成條件核准過的才寫有變會先停下');
        const scrolls = await page.$eval(`${sure} .sure`, (e) => e.scrollHeight > e.clientHeight + 1);
        if (scrolls !== !!why) no(why ? '理由很長，那塊字卻不能捲' : '理由只有一句就要捲才看得完');
        await at.pass(SECOND);
        await page.click(box);
        if (await page.$(yes)) no('再點一次勾選框沒收起');
        await open();
        await page.click(`${sure} .ghost`);
        if (await page.$(yes)) no('按〔取消〕沒收起');
        if (!(await page.evaluate((s) => document.activeElement === document.querySelector(s), box))) no('按〔取消〕後焦點沒回到勾選框');
        await open();
        if (await sent()) no(`還沒按紅色那顆就送了 ${await sent()}`);
        await at.pass(20000); // 看理由看了 20 秒
        const seen = await page.evaluate((q) => {
          const e = document.querySelector(q);
          const r = e.getBoundingClientRect();
          return r.top >= 0 && r.bottom <= innerHeight && e.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2));
        }, yes);
        if (!seen) no('紅色那顆不用捲就要看得到、按得到');
        await page.click(yes);
        await call(page, 'tick');
        if ((await sent()) !== 'B76') no(`按了紅色那顆送出「${await sent()}」，該是一次 B76`);
      }, { widths: [1200, 845] });
    }
    // 後果與理由拿不到就不准改低：勾選框按不動，寫為什麼。
    for (const [name, said, answer] of [
      ['說明內容拿不到', '拿不到這件的內容', () => null],
      ['風險讀不回來', '風險的紀錄讀不回來', (body) => ({ ...body, panel: { ...body.panel, risk: null } })],
    ]) {
      add(`改成低，${name}`, 'trouble', async ({ page }, no) => {
        await page.route('**/api/panel*', async (r) => {
          const res = await refetch(r);
          if (!res) return;
          const body = answer(await res.json());
          await (body ? r.fulfill({ response: res, json: body }) : r.abort());
        });
        if (!(await call(page, 'open', 470))) return no('470 打不開');
        if ((await call(page, 'where', 'B76')) === null) return no('找不到〔計畫寫好先停下給我看〕');
        if (!(await page.isDisabled(`${FOOT} input[data-button="B76"]`))) no('還按得動');
        if (!(await page.textContent(FOOT)).includes(said)) no(`沒寫「${said}」`);
      }, { widths: [1200] });
    }
    // 沒成功的紅字：說明底下、頁頂配對列，亮底上都看得清楚。卡片上沒有結果字。
    const red = async (page, where, no) => {
      const text = await page.evaluate((s) => [...document.querySelectorAll(s)].filter((e) => e.getClientRects().length).map((e) => e.textContent).join(''), where);
      if (!text) no(`${where} 沒有紅字，這條等於沒驗`);
      for (const x of (await measure(page, MIN_PX)).findings) if (x.type === 'contrast') no(`${where}：對比不夠 ${x.detail}：${x.label}`);
    };
    add('紅字看得清楚', 'normal', async ({ page }, no) => {
      if (!(await call(page, 'open', 412))) return no('412 打不開');
      await call(page, 'before', '沒成功', 412);
      await red(page, `${FOOT} .res.bad`, no);
    }, { widths: [1200] });
    add('配對列的紅字看得清楚', 'unpaired', async ({ page }, no) => {
      await page.click('#pairbar [data-button="B03"]');
      await page.fill('#pairbar [data-pair="code"]', '12345678');
      await page.click('#pairbar [data-pair="go"]');
      await page.waitForSelector('#pairbar .res.bad:not(:empty)');
      await red(page, '#pairbar .res.bad', no);
    }, { widths: [1200] });

    await run(tasks);
    for (const [width, got] of hit) {
      const missed = MUST.filter((x) => !got.has(x));
      if (missed.length) bad.push(`新面板原地按兩下，寬 ${width}：${missed.join('、')} 一次都沒按到。假資料裡要有一件按得到它的`);
    }
    console.log(`新面板原地按兩下：找到 ${found.length} 顆、排法不同的 ${picked.length} 顆都按過，共按 ${pressed} 次；新面板刻意不畫、不查的：${SKIPPED.map((x) => `${x}（${NOT_DRAWN.get(x.split(' ')[0])}）`).join('、') || '無'}`);
    return { bad, consoleErrors, n: pressed };
  }

  return [
    { name: '新面板的操作', go: walk },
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
    { name: '新面板按住時不重畫', go: held },
    { name: '新面板原地按兩下', go: inPlace },
    ...[[845, 900], [845, 480], [390, 640]].map(([w, hh]) => ({ name: `新面板按第一下不移位 放棄 ${w}×${hh}`, go: (b) => stillDrop(b, w, hh) })),
    ...[845, 1920].map((w) => ({ name: `新面板按第一下不移位 做到好 寬 ${w}`, go: (b) => stillThrough(b, w) })),
    { name: '新面板按第一下不移位 勾選框', go: stillChecks },
    { name: '新面板按第一下不移位 複製原文', go: copyNow },
    ...[390, 1200].map((w) => ({ name: `新面板看得到原因 寬 ${w}`, go: (b) => reasons(b, w) })),
    ...[390, 1200].map((w) => ({ name: `新面板新增工作有主線 寬 ${w}`, go: (b) => mainlines(b, w) })),
    ...WIDTHS.flatMap((w) => ['normal', 'trouble', 'wrap-up', 'unpaired'].map((f) => ({ name: `新面板 ${f} 每件點開 寬 ${w}`, go: (b) => every(b, f, w) }))),
    ...[390, ...WIDTHS].map((w) => ({ name: `新面板其他要處理的事 寬 ${w}`, go: (b) => others(b, w) })),
    ...[390, 1280].map((w) => ({ name: `新面板還沒開成工作的事 寬 ${w}`, go: (b) => noting(b, w) })),
    ...[390, 1280].map((w) => ({ name: `新面板交看法 寬 ${w}`, go: (b) => opining(b, w) })),
    ...[390, 1200].map((w) => ({ name: `新面板小條與攤開鈕 寬 ${w}`, go: (b) => panelFix(b, w) })),
    ...WIDTHS.flatMap((w) => [...['normal', 'trouble', 'many', 'offline'].map((f) => ({ name: `新面板 ${f} 寬 ${w}`, go: (b) => fixture(b, f, w) })), { name: `新面板長字 寬 ${w}`, go: (b) => long(b, w) }, { name: `新面板新增工作 寬 ${w}`, go: (b) => adding(b, w) }]),
  ];
}
