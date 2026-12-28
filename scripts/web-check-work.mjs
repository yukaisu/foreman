// 新面板（web/work.html）的真瀏覽器檢查。由 web-check.mjs 的 runFixtures 叫，開頁與量字級、對比的工具由它交進來。
//   每份假資料 × 寬 845（VSCode 側邊瀏覽器）、1200、1920 × 三種排法：每件剛好一張卡、件數、橫向捲動、切到的字、字級、對比、主控台錯誤；截圖 work-*.png
//   塞長字：60 字標題、很長的英文字、12 個子專案、最長的頁尾，同樣的寬度與排法都量
//   新增工作：沒填、填好、沒成功各截一張，填到一半關掉再開、送出成功打開那件；說明裡的升級成子專案
//   操作：點開、上下一件、展開、Esc、篩選、搜尋、已結束、連回原本的首頁、重抓後都還在、按住時不重畫、連不上
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { WEB_ROOT } from './web-dev.mjs';

const WIDTHS = [845, 1200, 1920];
const LAYOUTS = ['1', '2', '3'];
// 測試介面最小的字是 12px。
const MIN_PX = 12;
// 一千多件的那份重畫一次最多多久（毫秒）：超過這個數，打字搜尋就跟不上。
const DRAW_MS = 200;

const ready = (page) => page.waitForSelector('body[data-ready="yes"]', { timeout: 20_000 });
const loadFx = async (name) => JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', `${name}.json`), 'utf8'));

// 期望值從假資料原文算，不經過 work-data.js。
function expected(s) {
  const unreadable = (j) => j.state === 'failed' && j.you?.kind === 'unreadable';
  const need = (j) => unreadable(j) || (['needs_you', 'failed'].includes(j.state) && !!j.you);
  const over = (j) => !unreadable(j) && (['done', 'dropped'].includes(j.place) || j.state === 'finished');
  const open = s.jobs.filter((j) => !over(j) && (j.kind !== 'umbrella' || need(j)));
  return { open, need: open.filter(need), ended: s.jobs.filter(over) };
}

// 切到的字、疊到〔已結束〕的頁尾、被頁尾蓋住的最後一張卡、壓到頁尾的已結束清單。
function layoutFaults() {
  const bad = [];
  const box = (sel) => document.querySelector(sel)?.getBoundingClientRect();
  for (const el of document.querySelectorAll('.ttl, .lc-n, .lc-m, .g-n, .need, .why, .age, .tag, .step, .pill, .id, .seg, .needbtn, .fold-h, .cnt, .dh h3, .sts span, dd, #counts, .en')) {
    if (!el.getClientRects().length) continue;
    const r = el.getBoundingClientRect();
    const holder = el.closest('.card, .mini, .lrow, .lchip, .tray, .band, .grp, .drawer, .foot, #ended, .scope') ?? document.body;
    const h = holder.getBoundingClientRect();
    if (el.scrollWidth > el.clientWidth + 1 && getComputedStyle(el).display !== 'inline') bad.push(`字超出自己的框：${el.className}「${el.textContent.slice(0, 16)}」`);
    if (r.right > h.right + 1 || r.left < h.left - 1) bad.push(`字超出外面的框：${el.className}「${el.textContent.slice(0, 16)}」`);
  }
  const text = document.createRange();
  text.selectNodeContents(document.getElementById('counts'));
  const corner = box('#corner');
  for (const r of text.getClientRects()) if (r.right > corner.left && r.bottom > corner.top) bad.push('頁尾的字疊到〔已結束〕');
  if (box('#counts').bottom > box('#foot').bottom + 1) bad.push('頁尾的字超出頁尾');
  if (!document.getElementById('ended').hidden && box('#ended').bottom > box('#foot').top + 1) bad.push('已結束清單壓到頁尾');
  const y = scrollY;
  scrollTo(0, document.documentElement.scrollHeight);
  if (Math.max(0, ...[...document.querySelectorAll('.tray, .band, .grp')].map((e) => e.getBoundingClientRect().bottom)) > box('#foot').top + 1) bad.push('最下面的卡被頁尾蓋住');
  scrollTo(0, y);
  return [...new Set(bad)].slice(0, 6);
}

export function workCheck({ openPage, measure, snap, base, out }) {
  const openWork = (b, width, f, opts = {}) => openPage(b, width, `${base}work.html?f=${f}`, opts);
  // 攔下整包換成 tweak 過的；之後改 box.edit 再叫 catchUp 就是「資料更新了」。
  const serve = (box) => async (page) => {
    await page.addInitScript(() => {
      const Real = window.EventSource;
      window.EventSource = class extends Real { constructor(...a) { super(...a); window.__line = this; } };
    });
    await page.route('**/api/home?*', async (route) => {
      if (box.down) return route.abort();
      const res = await route.fetch();
      const s = await res.json();
      box.edit?.(s);
      box.sent = (box.sent ?? 0) + 1;
      await route.fulfill({ response: res, json: s });
    });
  };
  const changed = async (page, box) => {
    const n = box.sent;
    await page.evaluate(() => window.__line.dispatchEvent(new Event('changed')));
    for (let i = 0; i < 100 && box.sent === n && !box.down; i++) await page.waitForTimeout(50);
    await page.waitForTimeout(150);
  };
  const finish = async ({ page, consoleErrors }, r) => {
    r.consoleErrors.push(...consoleErrors);
    await page.close();
  };

  // 一頁三種排法各量一次；each(排法) 是那種排法另外要對的。
  async function measureAll(page, where, r, { shot = null, each = async () => {} } = {}) {
    for (const l of LAYOUTS) {
      await page.click(`[data-go="${l}"]`);
      while (await page.locator('.fold-h[aria-expanded="false"]').count()) await page.locator('.fold-h[aria-expanded="false"]').first().click();
      await page.mouse.move(0, 0);
      await page.waitForTimeout(200); // 顏色與位置的過場做完再量
      const at = `${where} 排法 ${l}`;
      const { hscroll, csp, findings } = await measure(page, MIN_PX);
      if (hscroll) r.bad.push(`${at}：橫向捲動`);
      for (const c of csp) r.bad.push(`${at}：安全設定攔截 ${c}`);
      for (const f of findings.slice(0, 5)) r.bad.push(`${at}：${f.type === 'small' ? '字太小' : '對比不夠'} ${f.label} ${f.detail}`);
      for (const f of await page.evaluate(layoutFaults)) r.bad.push(`${at}：${f}`);
      await each(l, at);
      r.n++;
      if (shot) await snap(page, { path: join(out, `work-${shot}-${l}.png`) });
    }
    await page.click('[data-go="1"]');
  }

  async function fixture(b, name, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const { snapshot } = await loadFx(name);
    const want = expected(snapshot);
    const p = await openWork(b, width, name);
    const { page } = p;
    await ready(page);
    const where = `${name} 寬 ${width}`;
    const ids = want.open.map((j) => j.id).sort((x, y) => x - y).join();
    await measureAll(page, where, r, {
      shot: name === 'many' ? null : `${name}-${width}`,
      each: async (l, at) => {
        const got = await page.$$eval('#main [data-id]', (els) => els.map((e) => [Number(e.dataset.id), e.querySelector('.id')?.textContent]));
        if (got.map((g) => g[0]).sort((x, y) => x - y).join() !== ids) r.bad.push(`${at}：該有 ${want.open.length} 張卡、每件剛好一張，現在 ${got.length} 張`);
        if (got.some(([id, text]) => text !== `#${id}`)) r.bad.push(`${at}：有卡沒寫編號`);
      },
    });
    const counts = await page.evaluate(() => [document.querySelector('.needbtn .n').textContent, document.querySelector('.seg .n').textContent, document.querySelector('#corner .n').textContent].map(Number));
    if (counts.join() !== [want.need.length, want.open.length, want.ended.length].join()) r.bad.push(`${where}：需要處理、未結束、已結束該是 ${[want.need.length, want.open.length, want.ended.length]}，現在 ${counts}`);
    if (name === 'many' && width === 1200) {
      const ms = await page.evaluate(() => { const t = performance.now(); document.querySelector('[data-go="1"]').click(); void document.body.offsetHeight; return performance.now() - t; });
      if (ms > DRAW_MS) r.bad.push(`${where}：重畫一次 ${Math.round(ms)} 毫秒，超過 ${DRAW_MS}`);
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
        for (const j of s.jobs) j.card = null;
        const [first] = s.jobs;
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
    if (!(await page.locator('#other').count()) || !(await page.locator('#sys').count()) || !(await page.locator('#fresh').count())) r.bad.push(`長字 寬 ${width}：頁尾該同時有另有幾件、系統狀況、換新版`);
    await measureAll(page, `長字 寬 ${width}`, r, { shot: `long-${width}` });
    await page.click('#corner');
    for (const f of await page.evaluate(layoutFaults)) r.bad.push(`長字 寬 ${width} 開著已結束：${f}`);
    await page.keyboard.press('Escape');
    await page.locator('#main [data-id]').first().click();
    await page.waitForTimeout(400);
    for (const f of await page.evaluate(layoutFaults)) r.bad.push(`長字 寬 ${width} 開著說明：${f}`);
    await finish(p, r);
    return r;
  }

  async function walk(b) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const ok = (yes, what) => { r.n++; if (!yes) r.bad.push(`操作：${what}`); };
    const card = { type: 'document', column: 'goal', name: '補好的短名', change: '改完會更快', origin: '起因那句', progress: '進度那句', stuck: '卡住那句', todo: '要做那句\n'.repeat(60), after: '之後那句', note: '備註那句', incomplete: true };
    const { snapshot } = await loadFx('normal');
    const want = expected(snapshot);
    const merge = want.need.find((j) => j.you.kind === 'merge');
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
    ok((await page.getAttribute('.go', 'href')) === `./?job=${merge.id}&f=normal` && (await text('.go')).includes('到原本的首頁處理'), '〔到原本的首頁處理〕該連到那一件');
    ok((await page.getAttribute('.go', 'target')) === null, '回原本的首頁不該另開分頁');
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
    const shown = async () => { await unfold(); return count('#main [data-id]'); };
    await page.click('#only-need');
    ok((await shown()) === want.need.length, '只看需要你處理的件數');
    await page.click('#only-need');
    ok((await shown()) === want.open.length, '再按一次該回到全部');
    await page.click('[data-k="project:findmybook"]');
    ok((await shown()) === want.open.filter((j) => j.project === 'findmybook').length, '點專案後的件數');
    await page.click('[data-k="project:null"]');
    await page.click(`.lchip[data-lane="${lead.id}"]`);
    ok((await shown()) === want.open.filter((j) => j.id === lead.id || j.parent?.id === lead.id).length, '點子專案後的件數');
    await page.click('#only-need');
    ok((await shown()) === want.need.length && (await count('.lchip.on')) === 0, '按需要你處理時該蓋過子專案的選擇');
    await page.click('[data-k="project:null"]');

    // 選著的專案、子專案不見了：退回看得到卡的樣子，不停在空的一頁。
    const gone = async (what, k, edit) => {
      await page.click(k);
      ok((await shown()) > 0, `${what}：一開始該有卡`);
      box.edit = edit;
      await changed(page, box);
      ok((await shown()) > 0 && (await count('.lchip.on')) === 0, `${what}不見了，該退回看得到卡的樣子`);
      box.edit = null;
      await changed(page, box);
      await page.click('[data-k="project:null"]');
    };
    await gone('選著的專案', '[data-k="project:findmybook"]', (s) => { s.jobs = s.jobs.filter((j) => j.project !== 'findmybook'); });
    await gone('選著的子專案', `.lchip[data-lane="${lead.id}"]`, (s) => { s.jobs = s.jobs.filter((j) => j.id !== lead.id); });
    await gone('未歸屬子專案', '.lchip[data-lane="none"]', (s) => { for (const j of s.jobs) if (j.kind !== 'umbrella') j.parent = { id: lead.id, title: '' }; });

    // 搜尋：符合的留亮，其餘變淡；收著的自動打開；重抓後字還在。
    const later = want.open.find((j) => j.place === 'later' || j.place === 'undecided');
    while (await count('.fold-h[aria-expanded="true"]')) await page.locator('.fold-h[aria-expanded="true"]').first().click();
    await page.keyboard.press('/');
    await page.keyboard.type(`#${later.id}`);
    ok((await count('.keep')) === 1 && (await cardOf(later.id).isVisible()), '搜尋編號該只亮那一件，收著的也打開');
    await page.waitForTimeout(300);
    ok(Number(await cardOf(merge.id).evaluate((e) => getComputedStyle(e).opacity)) < 0.5, '不符合的該變淡');
    box.edit = null;
    await changed(page, box);
    ok((await page.inputValue('#search')) === `#${later.id}` && (await page.evaluate(() => document.activeElement.id)) === 'search', '重抓後搜尋的字與游標該還在');
    await page.keyboard.press('Escape');
    ok((await page.inputValue('#search')) === '' && (await count('.keep')) === 0, 'Esc 該清掉搜尋');

    // 搜尋後去原本的首頁再按上一頁：搜尋框的字跟畫面要一致。
    await page.fill('#search', `#${merge.id}`);
    await cardOf(merge.id).click();
    await page.click('.go');
    await page.waitForURL(/job=/);
    await page.goBack();
    await ready(page);
    await page.waitForTimeout(300);
    ok(((await page.inputValue('#search')) === '') === ((await count('.keep')) === 0), '按上一頁回來，搜尋框有字就該有變淡的，沒字就都亮著');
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
    // 窄的時候說明幾乎蓋滿：第二下會落在說明的按鈕或連結上，不能變成別件、也不能離開這頁。
    await page.setViewportSize({ width: 845, height: 900 });
    for (const [k, what] of [['bar:next', '〔下一件〕'], ['go', '〔到原本的首頁處理〕']]) {
      // 先開一次問那顆在哪，再把一張卡捲到同一個位置。
      await cardOf(merge.id).click();
      await page.waitForTimeout(400);
      const over = await page.locator(k === 'go' ? '.go' : `[data-k="${k}"]`).boundingBox();
      await page.keyboard.press('Escape');
      // 卡片點得到的最下面是頁尾上緣：連結比頁尾高一點，就點露出來的那幾像素。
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
      ok(!page.url().includes('job=') && (await page.locator(`.drawer[data-job="${id}"]`).count()) === 1, `寬 845 連點兩下，第二下落在${what}上，該還是打開那一件`);
      if (page.url().includes('job=')) {
        await page.goBack();
        await ready(page);
      } else await page.keyboard.press('Escape');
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
    await page.waitForTimeout(300);
    ok((await text('#sys'))?.includes('連不上') && (await shown()) === want.open.length, '連不上時卡片該還在、頁尾寫連不上');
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
    const h = await openPage(b, 1200, `${base}?f=normal&job=${merge.id}`);
    await ready(h.page);
    ok((await h.page.locator('#to-work').getAttribute('href')) === 'work.html', '原本的首頁該有〔新面板〕');
    ok((await h.page.waitForSelector('#panel:not([hidden])', { timeout: 5000 }).then(() => true, () => false)) && (await h.page.locator('#panel').innerText()).includes(merge.title), '帶編號打開原本的首頁該直接打開那件');
    await finish(h, r);
    for (const job of ['999999', 'abc', '']) {
      const x = await openPage(b, 1200, `${base}?f=normal&job=${job}`);
      await ready(x.page);
      ok(await x.page.locator('#panel').isHidden(), `編號是「${job}」時不該打開面板`);
      await finish(x, r);
    }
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
    let reply = { format: 4, ok: false, error: 'refused', reason: 'told', raw: '子專案「門市庫存上線」已經結束了，加不進去，換一個或不選' };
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

    const look = async (what) => {
      await page.waitForTimeout(300); // 滑進來的過場做完再量
      const { hscroll, csp, findings } = await measure(page, MIN_PX);
      if (hscroll) r.bad.push(`${at} ${what}：橫向捲動`);
      for (const c of csp) r.bad.push(`${at} ${what}：安全設定攔截 ${c}`);
      for (const f of findings.slice(0, 5)) r.bad.push(`${at} ${what}：${f.type === 'small' ? '字太小' : '對比不夠'} ${f.label} ${f.detail}`);
      const over = await page.$$eval('.nw *', (els) => els.filter((e) => e.getClientRects().length && e.getBoundingClientRect().right > innerWidth + 1).map((e) => e.className));
      if (over.length) r.bad.push(`${at} ${what}：超出畫面 ${over}`);
      r.n++;
      await snap(page, { path: join(out, `work-new-${what}-${width}.png`) });
    };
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
    ok((await page.inputValue('#nw-project')) === 'findmybook', '選了子專案，專案該帶成它的');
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
    const want = { title: '搜尋結果加上庫存', purpose: '顧客搜到書，還要再點進去才知道這家店有沒有。', project: 'findmybook', type: 'feature', parent: lead.id };
    ok(JSON.stringify(sent.map((x) => [x.action, x.job, x.input])) === JSON.stringify([['job_new', null, { ...want, start: false }], ['job_new', null, { ...want, start: true }]]), `送出的內容不對：${JSON.stringify(sent)}`);
    await page.keyboard.press('Escape');
    await page.click('#new-open');
    ok((await page.inputValue('#nw-title')) === '' && (await count('.nw-said')) === 0, '成功後再打開該是空的');
    await page.keyboard.press('Escape');

    // 升級成子專案：在右側說明的〔更多〕裡。名字沒寫不送；資料更新後字還在；送出的是那件與名字。
    const one = snapshot.jobs.find((j) => j.kind !== 'umbrella' && !j.parent && j.you?.kind === 'merge');
    const more = (s) => { for (const j of s.jobs) if (j.id === one.id) j.buttons = { ...j.buttons, B91: { can: true } }; };
    box.edit = more;
    await changed(page, box);
    sent.length = 0;
    await page.locator(`#main [data-id="${one.id}"]`).click();
    await page.click('[data-k="pop:more"]');
    await page.click('[data-button="B91"]');
    ok(sent.length === 0 && (await page.locator('#drawer').innerText()).includes('先寫子專案的名字'), '沒寫名字就按，不該送出、要寫原因');
    await page.fill(`#wrap-${one.id}`, '結帳改版');
    box.edit = (s) => { more(s); for (const j of s.jobs) if (j.id === one.id) j.title += '改'; };
    await changed(page, box);
    ok((await page.inputValue(`#wrap-${one.id}`)) === '結帳改版', '資料更新後子專案的名字該還在');
    await look('升級');
    reply = { format: 4, ok: true, job: { ...one, version: one.version + 1 } };
    await page.click('[data-button="B91"]');
    await page.waitForFunction(() => document.querySelector('#drawer')?.innerText.includes('「結帳改版」了'), null, { timeout: 5000 }).catch(() => {});
    ok((await page.locator('#drawer').innerText()).includes('完成：這件放進子專案「結帳改版」了') && JSON.stringify(sent.map((x) => [x.action, x.job, x.input])) === JSON.stringify([['lane_wrap', one.id, { title: '結帳改版' }]]), `升級該送出那件與名字、寫完成：${JSON.stringify(sent)}`);
    await finish(p, r);
    return r;
  }

  return [
    { name: '新面板的操作', go: walk },
    ...WIDTHS.flatMap((w) => [...['normal', 'trouble', 'many', 'offline'].map((f) => ({ name: `新面板 ${f} 寬 ${w}`, go: (b) => fixture(b, f, w) })), { name: `新面板長字 寬 ${w}`, go: (b) => long(b, w) }, { name: `新面板新增工作 寬 ${w}`, go: (b) => adding(b, w) }]),
  ];
}
