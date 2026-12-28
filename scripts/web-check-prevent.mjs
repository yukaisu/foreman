// 「避免再犯」那一頁（web/prevent.html）的真瀏覽器檢查。由 web-check.mjs 的 runFixtures 叫，開頁與量字級、對比的工具由它交進來。
//   桌機 1280、手機 390 各走一遍：等你決定（件數、排序、三段內容、每一次）、專案篩選、搜尋（按 / 跳過去、打字只留對得上的）、
//   三顆按下去（做成檢查、寫成規則打換行時按不動與那句、不要沒寫理由按不動）、已決定、沒有東西時、當證據的檔打得開、
//   首頁的入口與頁尾那句提醒連得過去。每一種樣子都量橫向捲動、字級、對比、切到的字。
//   截圖 prevent-desktop.png、prevent-phone.png，其他幾張在後面加 -rule、-check、-no、-decided、-empty、-home。
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { WEB_ROOT } from './web-dev.mjs';

const SIZES = [['desktop', 1280], ['phone', 390]];
const MIN_PX = 12; // 同 web-check-work.mjs
const ready = (page) => page.waitForSelector('body[data-ready="yes"]', { timeout: 20_000 });

// 字超出自己的框、超出外面的框。
function cutText() {
  const bad = [];
  for (const el of document.querySelectorAll('.pg, .seg, .lchip, .ttl, .mk, .badge, .go, .detail p, .detail h2, .seen li > *, .owed p, .groups p, .ask p, .ask label')) {
    if (!el.getClientRects().length) continue;
    const r = el.getBoundingClientRect();
    const holder = el.closest('.panel, .top, .ask, .seen') ?? document.body;
    const h = holder.getBoundingClientRect();
    if (el.scrollWidth > el.clientWidth + 1 && getComputedStyle(el).display !== 'inline') bad.push(`字超出自己的框：「${el.textContent.slice(0, 16)}」`);
    if (r.right > h.right + 1 || r.left < h.left - 1) bad.push(`字超出外面的框：「${el.textContent.slice(0, 16)}」`);
  }
  return [...new Set(bad)].slice(0, 6);
}

export function preventCheck({ openPage, measure, snap, base, out }) {
  async function walk(b, name, width) {
    const r = { bad: [], consoleErrors: [], n: 0 };
    const home = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'prevent.json'), 'utf8'));
    const { prevents } = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'panels', 'prevent.json'), 'utf8'));
    const items = prevents['1'].items;
    const open = items.filter((i) => i.state === 'open');
    const p = await openPage(b, width, `${base}prevent.html?f=prevent`);
    const { page } = p;
    const eq = (what, got, want) => { if (JSON.stringify(got) !== JSON.stringify(want)) r.bad.push(`${name} ${what}：該是 ${JSON.stringify(want)}，現在 ${JSON.stringify(got)}`); };
    const texts = (sel) => page.$$eval(sel, (els) => els.map((e) => e.textContent));
    const look = async (what, shot = null) => {
      await page.mouse.move(0, 0);
      await page.waitForTimeout(200); // 顏色的過場做完再量
      const { hscroll, csp, findings } = await measure(page, MIN_PX);
      if (hscroll) r.bad.push(`${name} ${what}：橫向捲動`);
      for (const c of csp) r.bad.push(`${name} ${what}：安全設定攔截 ${c}`);
      for (const f of findings.slice(0, 5)) r.bad.push(`${name} ${what}：${f.type === 'small' ? '字太小' : '對比不夠'} ${f.label} ${f.detail}`);
      for (const f of await page.evaluate(cutText)) r.bad.push(`${name} ${what}：${f}`);
      r.n++;
      if (shot !== null) await snap(page, { path: join(out, `prevent-${name}${shot}.png`), fullPage: true });
    };
    await ready(page);

    // 等你決定：件數、次數多的在前、第一筆的內容。
    eq('入口的件數', await texts('#count'), [String(open.length)]);
    eq('清單的次數', await texts('.list .times b'), ['4', '3', '2', '2', '1', '1']);
    eq('分頁', await texts('.tabs2 .lchip'), ['等你決定6', '已決定5']);
    eq('專案', await texts('#scope .seg'), ['全部6', 'foreman4', 'findmybook1', 'vfa1', '跨專案1']);
    eq('三段與每一次', await texts('.detail h3'), ['這次發生了什麼', '以後哪裡會再犯', '建議：做成檢查', '每一次在哪裡發生（4 次）']);
    eq('三顆', await texts('.three .go'), ['做成檢查', '寫成規則', '不要']);
    eq('討論那顆', await texts('#talk'), [`帶我討論這 ${open.length} 筆`]);
    await look('等你決定', '');
    await page.click('.seen li:nth-child(2) summary');
    if (!(await page.locator('.seen li:nth-child(2) details p').isVisible())) r.bad.push(`${name}：展開一次發生，看不到那次的說明`);
    await page.click('.seen li:nth-child(2) summary');

    // 當證據的檔打得開，關掉後焦點還在原地。
    await page.click('.detail .link');
    await page.waitForSelector('dialog.reader[open]');
    if (!(await page.locator('dialog.reader pre').textContent()).includes('重畫花了')) r.bad.push(`${name}：證據檔打開沒有內容`);
    await page.keyboard.press('Escape');
    await page.waitForSelector('dialog.reader', { state: 'detached' });

    // 專案篩選。
    await page.click('[data-k="project:vfa"]');
    eq('只看 vfa', await texts('.list .ttl'), ['量測沒記下當時電腦忙不忙，兩次數字比不起來']);
    await page.click('[data-k="project:null"]');

    // 搜尋：按 / 跳過去，打字就只留對得上的；清掉就都回來。
    await page.locator('body').press('/');
    eq('按 / 跳到搜尋', await page.evaluate(() => document.activeElement.id), 'search');
    await page.keyboard.type('c1001');
    eq('搜工作編號', await texts('.list .times b'), ['4']);
    await page.fill('#search', '完全沒有這個字');
    eq('搜不到', await texts('.nothing h2'), ['沒有對得上的']);
    await page.fill('#search', '');
    eq('清掉搜尋', (await texts('.list .ttl')).length, open.length);

    // 三顆按下去。
    await page.click('.list .pick');
    if (!(await page.locator('.three').count())) await page.click('.list .pick'); // 手機上再點一次是收起來
    await page.click('[data-k="how:check"]');
    await look('做成檢查', '-check');
    if (await page.locator('[data-button="B95"]').isDisabled()) r.bad.push(`${name}：只在一個專案發生的，〔確定，開這件工作〕按不動`);
    await page.click('[data-k="how:rule"]');
    const line = page.locator('[data-draft="rule:1"]');
    eq('規則先填好建議', await line.inputValue(), open[0].proposal);
    await line.fill('第一行\n第二行');
    eq('有換行時寫的', await texts('.ask .bad'), ['規則有換行，只收一行']);
    if (!(await page.locator('[data-button="B96"]').isDisabled())) r.bad.push(`${name}：規則有換行，〔寫進去〕還按得動`);
    await look('規則有換行', '-rule-bad');
    await line.fill('字'.repeat(201));
    eq('太長時寫的', await texts('.ask .bad'), ['規則有 201 個字，最多 200 字']);
    await line.fill(open[0].proposal);
    await look('寫成規則', '-rule');
    // 後端不收：原因寫在按鈕旁邊，打的字還在。
    await page.click('[data-button="B96"]');
    await page.waitForSelector('.res.bad');
    if (!(await page.locator('.res.bad').textContent()).includes('還沒發布')) r.bad.push(`${name}：沒收的原因沒寫出來`);
    eq('沒收之後字還在', await line.inputValue(), open[0].proposal);
    await page.click('[data-k="how:no"]');
    if (!(await page.locator('[data-button="B97"]').isDisabled())) r.bad.push(`${name}：沒寫理由，〔不要，留下理由〕還按得動`);
    const why = page.locator('[data-draft="no:1"]');
    await why.click();
    await page.keyboard.type('這幾支之後會整批換掉，不值得另外做檢查。');
    eq('打字時游標不掉', await why.inputValue(), '這幾支之後會整批換掉，不值得另外做檢查。');
    await look('不要', '-no');
    await page.click('[data-button="B97"]');
    await page.waitForSelector('.said');

    // 牽涉兩個專案的，做成檢查要選做在哪個。
    await page.locator('.list .pick').nth(1).click();
    await page.click('[data-k="how:check"]');
    if (!(await page.locator('[data-button="B95"]').isDisabled())) r.bad.push(`${name}：沒選專案就能開工作`);
    await page.selectOption('#at-2', 'foreman');
    if (await page.locator('[data-button="B95"]').isDisabled()) r.bad.push(`${name}：選了專案還按不動`);

    // 已決定：分三段，連到那件工作，拿得回來的才有那顆。
    await page.click('[data-k="tab:decided"]');
    eq('三段', await texts('.groups h2'), ['做成檢查 2', '寫成規則 2', '不要 1']);
    eq('牌子', await texts('.badge'), ['還在做', '擋得住，已結案', '寫好了', '寫好了', '不要']);
    eq('拿回來', await page.locator('[data-button="B98"]').count(), items.filter((i) => i.back).length);
    eq('連到工作', await page.locator('.groups a').first().getAttribute('href'), './?job=1006&f=prevent');
    await look('已決定', '-decided');
    const { consoleErrors } = p;
    r.consoleErrors.push(...consoleErrors);
    await page.close();

    // 沒有東西時。
    const bare = await openPage(b, width, `${base}prevent.html?f=prevent`, { before: async (pg) => {
      await pg.route('**/api/home?*', async (route) => {
        const res = await route.fetch();
        await route.fulfill({ response: res, json: { ...(await res.json()), prevent: { open: 0 }, health: [] } });
      });
      await pg.route('**/api/panel?*', async (route) => route.fulfill({ json: { format: 4, ok: true, prevent: { items: [], owed: [], projects: [], rule_max: 200 } } }));
    } });
    await ready(bare.page);
    const shown = await bare.page.$$eval('.nothing', (els) => els.map((e) => e.textContent));
    eq('沒有東西時', shown, ['現在沒有等你決定的下一件工作結束時，有值得防的事會出現在這裡。決定過的在「已決定」。']);
    if (await bare.page.locator('#count').isVisible()) r.bad.push(`${name}：0 筆時入口還寫數字`);
    await snap(bare.page, { path: join(out, `prevent-${name}-empty.png`) });
    r.consoleErrors.push(...bare.consoleErrors);
    await bare.page.close();

    // 首頁：入口的件數、頁尾那句，兩個都連得過來。
    const front = await openPage(b, width, `${base}?f=prevent`);
    await ready(front.page);
    eq('首頁入口', await front.page.locator('#to-prevent').textContent(), `避免再犯${open.length}`);
    eq('頁尾那句', await front.page.locator('#late').textContent(), `系統提醒：${home.snapshot.health[0].raw}`);
    await snap(front.page, { path: join(out, `prevent-${name}-home.png`) });
    await front.page.click('#late');
    await ready(front.page);
    eq('點頁尾到這一區', new URL(front.page.url()).pathname, '/prevent.html');
    r.consoleErrors.push(...front.consoleErrors);
    await front.page.close();
    return r;
  }
  return SIZES.map(([name, width]) => ({ name: `避免再犯（${name === 'phone' ? '手機' : '桌機'}）`, go: (b) => walk(b, name, width) }));
}
