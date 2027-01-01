// 新面板（web/work.html）配真的控制程式走一遍。由 web-check.mjs 的 runForeman 叫，起控制程式、開頁、量字的工具由它交進來。
// 自己另起一支控制程式與暫存資料檔，AI 是假的（題目裡 `fake:` 那幾行，見 crates/foreman/src/worker/fake_ai.rs），7 天用量由一支假 cswap 固定回「超過每天進度」。
//   選項：選延後 → 10 秒內復原 → 再選 → 收進等待中 → 不再等待 → AI 接著做；選不做 → 已結束
//   要求修改；暫不處理的五種各設一次、各回來一次
//   新增工作：先放等待中、新增並開始；開指揮線；最後登記一條主線，選「不分專案（那條）」開一件
//   重新開啟：從清單（開始過的，另開一件）、從說明（沒開始過的，接回原本那件）
//   自動開始：等的那件做完 → 開關關著不動 → 打開後卡在額度 → 打開「不管每天額度」才自己開始
//   頁尾額度：整包有帳號就每個都寫出來，沒有就不畫
// 每按一下查三件：說明還留著而且換成新狀態、卡片在對的那一堆、重新整理後一樣。寬 845 走全部；1200、1920 只截圖與查橫向捲動。截圖 work-real-*.png。
// 規則本身在 crates/foreman/tests/panel_together.rs；各種畫面的樣子在 web-check-work.mjs（假資料）。
import { execFile } from 'node:child_process';
import { mkdir, writeFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { promisify } from 'node:util';
import { openedJob } from './job-id.mjs';

const MIN_PX = 12; // 同 web-check-work.mjs
const HELD_MS = 40_000; // 選了之後等 10 秒才送出，再加 AI 起來一次；機器忙時多留一點

const QUESTION = {
  text: '現在測，還是等新的定位器？', context: '新的定位器月底到', due_hours: 24, undoable: true, needs_you: false, default: 'go',
  options: [
    { key: 'go', text: '開始', outcome: '先用舊的測', recommended: true },
    { key: 'later', text: '延後', outcome: '到貨再測', recommended: false, goes: { to: 'outside', what: '定位器到貨' } },
    { key: 'no', text: '不做', outcome: '這件就結束', recommended: false, goes: { to: 'end' } },
  ],
};
// 新增工作、重新開啟都照這個名字找發布的步驟表，所以用正式的名字。
const TOPIC = `format = 12
name = "topic"
title = "新面板走一遍"

[[step]]
id = "ask"
kind = "ai"
prompt = "ask.md"

[[step]]
id = "ok"
kind = "gate"
title = "方向確認"
ask = "confirm_direction"
reject_to = "ask"
`;
const LEAD = `format = 12
name = "lead"
title = "統籌"

[[step]]
id = "run"
kind = "children"
open = true
`;

export async function walkWork(browser, { bin, out, startForeman, openButtons, openPage, measure, snap, key }) {
  const bad = [];
  const ok = (yes, what) => { if (!yes) bad.push(`新面板：${what}`); return yes; };
  // 用了 60%、照天數該用 50%：超過每天進度。讀的時間每次都是現在，不會被當成舊的。
  const f = await startForeman(bin, async (dir) => {
    const cswap = join(dir, 'cswap');
    const body = '{"schemaVersion":1,"accounts":[{"email":"a@example.com","active":true,"usageStatus":"ok","usage":{"sevenDay":{"pct":60,"expectedPct":50,"resetsAt":"2099-01-01T00:00:00Z"}},"usageFetchedAt":"%s"}]}';
    await writeFile(cswap, `#!/bin/sh\nprintf '${body}' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"\n`, { mode: 0o755 });
    return ['--cswap', cswap];
  });
  let page = null;
  try {
    await openButtons(f.db);
    const dir = join(dirname(f.db), 'work');
    await mkdir(dir, { recursive: true });
    await writeFile(join(dir, 'topic.toml'), TOPIC);
    await writeFile(join(dir, 'lead.toml'), LEAD);
    await writeFile(join(dir, 'ask.md'), `問一題。\nfake: result asking\nfake: form ${JSON.stringify({ questions: [QUESTION] })}\n`);
    const run = promisify(execFile);
    const cli = async (...a) => (await run(f.exe, [...a, '--db', f.db])).stdout;
    for (const t of ['topic', 'lead']) await cli('table', 'publish', join(dir, `${t}.toml`), '--why', '走一遍要用');
    const fresh = async (title) => openedJob(await cli('job', 'new', join(dir, 'topic.toml'), '--project', 'shop', '--title', title, '--now'), f.db);

    // 頁面讀完〔看過這件〕（B78）的回應、接著重畫完之後，把那件的編號記進 window.__seenDrawn：
    // 讀回來之後 markSeen 同一輪就換掉手上那件、叫重畫（沒按著東西時當場畫），所以下一個 setTimeout 時已經畫好。
    const seenDrawn = (page) => page.addInitScript(() => {
      const real = window.fetch;
      window.__seenDrawn = [];
      window.fetch = async (url, init, ...more) => {
        const res = await real.call(window, url, init, ...more);
        let sent = null;
        try { sent = String(url).includes('api/press') ? JSON.parse(init?.body ?? 'null') : null; } catch {}
        if (sent?.action !== 'job_seen') return res;
        // source.js 的 call 用 text() 讀。
        const text = res.text.bind(res);
        res.text = () => text().then((v) => { setTimeout(() => window.__seenDrawn.push(sent.job), 0); return v; });
        return res;
      };
    });
    const opened = await openPage(browser, 845, `${f.url}work.html`, { before: seenDrawn });
    page = opened.page;
    page.setDefaultTimeout(10_000);
    const ready = () => page.waitForSelector('body[data-ready="yes"]', { timeout: 20_000 });
    await page.evaluate((k) => localStorage.setItem('foreman.key.v1', k), key);
    await page.reload({ waitUntil: 'load' });
    await ready();

    const count = (sel) => page.locator(sel).count();
    const text = async (sel) => ((await count(sel)) ? page.locator(sel).first().innerText() : '');
    const jobOf = (id) => page.evaluate(async (i) => (await (await fetch('api/home', { cache: 'no-store' })).json()).jobs.find((j) => j.id === i), id);
    const until = async (what, yes, ms = 10_000) => {
      for (const end = Date.now() + ms; ;) {
        if (await yes()) return true;
        if (Date.now() > end) return ok(false, `${what}（等了 ${ms / 1000} 秒；說明寫「${(await text('.now-h')).replaceAll('\n', ' ')}」，按鈕區「${(await text('.dfoot')).replaceAll('\n', ' ').slice(0, 160)}」）`);
        await page.waitForTimeout(100);
      }
    };
    const btn = (code) => page.locator(`#drawer [data-button="${code}"]`).first();
    // 剛換到這一關 0.6 秒內按不算（防連點）；有些要按兩下。
    const tap = async (el, twice = false) => {
      await page.waitForTimeout(700);
      await el.click();
      if (!twice) return;
      await page.waitForTimeout(700);
      await el.click();
    };
    const pop = async (k) => { if (!(await count(`.pop.p-${k}`))) await page.click(`[data-k="pop:${k}"]`); };
    const close = async () => { for (let i = 0; i < 4 && (await count('.drawer')); i++) await page.keyboard.press('Escape'); };
    const see = async (id) => {
      if ((await count('.drawer')) && (await page.getAttribute('.drawer', 'data-job')) === String(id)) return;
      await close();
      await unfold();
      await page.locator(`#main [data-id="${id}"]`).click();
    };
    // 說明開著時看板蓋著點不到，這裡只是要看卡片在哪，直接叫它的點擊。
    const unfold = () => page.evaluate(() => { for (let el; (el = document.querySelector('.fold-h[aria-expanded="false"]')); ) el.click(); });
    const shot = async (name) => {
      const m = await measure(page, MIN_PX);
      ok(!m.hscroll, `${name}：有橫向捲動`);
      for (const x of m.findings.slice(0, 5)) ok(false, `${name}：${x.type === 'small' ? '字太小' : '對比不夠'} ${x.detail}：${x.label}`);
      for (const c of m.csp) ok(false, `${name}：安全設定攔截：${c}`);
      await snap(page, { path: join(out, `work-real-${name}.png`) });
    };
    // 這件現在在哪一堆：need（新的 is-new、已讀未回覆 is-seen 都算）、run、wait、paused，或 ended。
    const pile = (id) => page.evaluate((i) => {
      const el = document.querySelector(`#main [data-id="${i}"]`);
      const is = el ? [...el.classList].find((c) => c.startsWith('is-'))?.slice(3) : 'ended';
      return ['new', 'seen'].includes(is) ? 'need' : is;
    }, id);
    // 真的控制程式回了哪幾件的〔看過這件〕（B78）。
    const seenBack = [];
    page.on('response', async (res) => {
      const q = res.request();
      if (q.method() !== 'POST' || !new URL(res.url()).pathname.endsWith('/api/press') || q.postDataJSON()?.action !== 'job_seen') return;
      seenBack.push({ job: q.postDataJSON().job, ok: (await res.json().catch(() => null))?.ok === true });
    });
    // 按完之後：說明留著、狀態那句換了、卡片在對的那一堆；重新整理再看一次。
    // says 是字串或 RegExp（停下等你的，沒看過寫需要處理、這一輪看過了寫已讀未回覆）。
    const settled = async (what, id, where, says, ms) => {
      const has = (t) => (typeof says === 'string' ? t.includes(says) : says.test(t));
      if (!(await until(`${what}：說明該寫「${says}」`, async () => (await page.getAttribute('.drawer', 'data-job').catch(() => null)) === String(id) && has(await text('.now-h')), ms))) throw new Error(`${what}之後走不下去`);
      for (const after of ['', '，重新整理後']) {
        if (after) { await page.reload({ waitUntil: 'load' }); await ready(); }
        await unfold();
        ok((await pile(id)) === where, `${what}${after}：卡片該在 ${where}，現在在 ${await pile(id)}`);
      }
      if (where === 'ended') {
        await page.click('#corner');
        ok(await count(`#ended [data-ended="${id}"]`), `${what}，重新整理後：已結束清單裡該有 #${id}`);
        await page.keyboard.press('Escape');
        return;
      }
      await see(id);
      ok(has(await text('.now-h')), `${what}，重新整理後：說明該寫「${says}」，寫的是「${await text('.now-h')}」`);
    };
    // 同一輪 AI 再問一次（答題時設了等待、之後不再等待）不會變回新的，說明寫已讀未回覆。
    const asked = (id, what) => settled(what, id, 'need', /需要處理|已讀未回覆/, HELD_MS);
    const pick = async (id, label) => {
      await see(id);
      await page.locator('.op', { hasText: label }).click();
      await tap(page.locator('.dfoot .go.pri').first());
    };

    // ---- 選項 ----
    const [main, ways, first] = [await fresh('室內定位'), await fresh('換地圖'), await fresh('先做的那件')];
    await until('三件都該停下來問', async () => (await Promise.all([main, ways, first].map(jobOf))).every((j) => j?.you?.kind === 'choose'), HELD_MS);
    await see(main);
    // 後端先知道它停下來問，網頁晚一點才收到：等畫面換好再量。
    await until('題目該有三個選項，預選「開始」', async () => (await count('.op')) === 3 && (await text('.dfoot .go.pri')) === '確定，交回 AI');
    await shot('845-題目');
    await pick(main, '延後');
    await until('選延後：該有倒數與〔復原〕', async () => (await btn('B74').count()) === 1);
    await tap(btn('B74'));
    await until('按〔復原〕：題目該回來', async () => (await count('.op')) === 3 && (await jobOf(main)).held.length === 0);
    await pick(main, '延後');
    await settled('選延後', main, 'wait', '等待外部', HELD_MS);
    ok((await text('[data-row="stuck"]')).includes('已選擇「延後」，等待定位器到貨'), `該寫選了延後、等待事項，寫的是「${await text('[data-row="stuck"]')}」`);
    await shot('845-等待中');
    await tap(btn('B88'));
    await until('結束等待：AI 該帶著答案做完、停在方向確認', async () => (await jobOf(main))?.you?.kind === 'confirm_direction', HELD_MS);
    await asked(main, '結束等待');

    // ---- 要求修改：退回去重做，又問一次；選不做就結束 ----
    await pop('revise');
    await page.locator('.pop.p-revise textarea').first().fill('先講清楚要測幾家店');
    await tap(btn('B58'));
    await until('要求修改：AI 該重做、再問一次', async () => (await jobOf(main))?.you?.kind === 'choose', HELD_MS);
    await asked(main, '要求修改');
    await pick(main, '不做');
    await settled('選不做', main, 'ended', '已結束', HELD_MS);

    // ---- 重新開啟：開始過的，從清單另開一件 ----
    await page.click('#corner');
    await page.click(`#ended [data-ended="${main}"] summary`);
    await shot('845-已結束');
    await tap(page.locator(`#ended [data-ended="${main}"] [data-button="B90"]`));
    await until('從清單重新開啟：該打開另開的那件', async () => ![null, String(main)].includes(await page.getAttribute('.drawer', 'data-job').catch(() => null)));
    const again = Number(await page.getAttribute('.drawer', 'data-job'));
    ok((await text('.dfoot')).includes(`由 ${(await jobOf(main)).code} 重新開啟`) && (await jobOf(again))?.card?.came_from?.id === main, '另開的那件該寫從哪件來');
    ok((await jobOf(again))?.state === 'not_started', '另開的那件不該自己開始');

    // ---- 暫不處理的五種 ----
    const day = new Date(Date.now() + 40 * 86_400_000).toISOString().slice(0, 10);
    for (const [kind, value, says] of [['outside', '線上團隊', '等待外部'], ['notice', '主管看過', '等待通知'], ['date', day, '指定日期'], ['job', String(first), '前置工作'], ['pause', null, '暫停']]) {
      // 停在答題時按〔暫停〕，那題就沒了：先答完，停在方向確認再試。
      if (kind === 'pause') {
        await pick(ways, '開始');
        await until('換地圖那件該停在方向確認', async () => (await jobOf(ways))?.you?.kind === 'confirm_direction' && (await btn('B57').count()) === 1, HELD_MS);
      }
      await see(ways);
      await pop('wait');
      if (kind === 'outside') await shot('845-暫不處理');
      if (value) {
        await page.click(`[data-k="way:${kind}"]`);
        await page.fill(`[data-draft="wait:${kind}:${ways}"]`, value);
        await tap(page.locator('.pop [data-button="B87"]').first());
      } else await tap(page.locator('.pop [data-button="B22"]').first());
      await settled(`暫不處理・${says}`, ways, value ? 'wait' : 'paused', says);
      await tap(btn(value ? 'B88' : 'B38'));
      if (value) await asked(ways, `${says}之後結束等待`);
      else await until('按〔繼續〕：該離開暫停', async () => (await jobOf(ways))?.place === 'this_week');
    }

    // ---- 新增工作 ----
    const add = async (title, how) => {
      await close();
      await page.click('#new-open');
      await page.fill('#nw-title', title);
      await page.fill('#nw-purpose', '走一遍要用');
      await page.locator('.nw-type input[value="topic"]').check({ force: true });
      await page.selectOption('#nw-project', '不分專案');
      if (how === 'hold') await shot('845-新增工作');
      await tap(page.locator(`[data-k="new:${how}"]`));
      await until(`新增「${title}」：該打開新的那件`, async () => (await text('.drawer h3')) === title);
      return Number(await page.getAttribute('.drawer', 'data-job'));
    };
    const needs = async () => Number(await text('.needbtn .n'));
    // 開著的那件（剛重新開啟的）關掉才算看過，先關再數。
    await close();
    const before = await needs();
    const parked = await add('晚點再說的', 'hold');
    ok((await jobOf(parked))?.place === 'undecided', `加入等待中的該尚未決定是否執行：${(await jobOf(parked))?.place}`);
    // 剛開好、沒人動過的算新的；網頁馬上打開它、記成看過，開著時照舊是新的，關掉才回到等待中。
    // 要等看過記好、讀回來、重畫完才看：太早看的話，點開時不留著算新的也照樣過。
    await until('新開的那件該記成看過', async () => seenBack.some((x) => x.job === parked && x.ok) && Number.isFinite((await jobOf(parked))?.seen_at), HELD_MS);
    await until('記成看過讀回來之後該重畫過', () => page.evaluate((id) => window.__seenDrawn.includes(id), parked), HELD_MS);
    ok((await pile(parked)) === 'need' && (await count(`#main [data-id="${parked}"].is-new`)) === 1 && (await needs()) === before + 1, `加入等待中的那件開著時該是新的、件數多 1：${await pile(parked)}、${await needs()}（原本 ${before}）`);
    await close();
    await unfold();
    ok((await pile(parked)) === 'wait' && (await needs()) === before, `關掉後該回到等待中、件數回到 ${before}：${await pile(parked)}、${await needs()}`);
    const quick = await add('馬上做的', 'start');
    await asked(quick, '新增並開始');

    // ---- 開指揮線 ----
    await pop('more');
    await page.fill(`#wrap-${quick}`, '店內導航');
    await tap(btn('B91'));
    await until('開指揮線：上面該多一件', async () => !!(await jobOf(quick))?.parent);
    await settled('開指揮線', quick, 'need', /需要處理|已讀未回覆/);
    ok((await text('.leadbar')).includes('店內導航'), '指揮線那排該有「店內導航」');

    // ---- 重新開啟：沒開始過就放棄的，從說明接回原本那件 ----
    await see(parked);
    const drop = page.locator('.dfoot .fresh button', { hasText: '放棄' });
    await tap(drop);
    const reason = page.locator('.dfoot .reason input, .dfoot .reason textarea').first();
    if (await reason.count()) {
      await reason.fill('先不做');
      await tap(page.locator('.dfoot button', { hasText: '放棄' }).last());
    }
    await until('放棄：說明該寫已結束', async () => (await text('.now-h')).includes('已結束'));
    await tap(btn('B90'));
    await until('從說明重新開啟：該回到原本那件', async () => (await jobOf(parked))?.place === 'undecided' && (await page.getAttribute('.drawer', 'data-job')) === String(parked));

    // ---- 自動開始：等的那件做完，開關、額度一關一關放 ----
    await pop('wait');
    await page.click('[data-k="way:job"]');
    await page.fill(`[data-draft="wait:job:${parked}"]`, String(first));
    await tap(page.locator('.pop [data-button="B87"]').first());
    await settled('前置工作', parked, 'wait', '前置工作');
    const flip = async (code, want) => {
      await close();
      if (!(await count('.autop'))) await page.click('#auto-btn');
      await tap(page.locator(`.autop [data-button="${code}"]`));
      await until(`開關 ${code} 該變成 ${want}`, async () => (await page.getAttribute(`.autop [data-button="${code}"]`, 'aria-checked').catch(() => null)) === String(want));
    };
    await flip('B93', false);
    await shot('845-自動開始');
    await pick(first, '開始');
    await until('先做的那件該停在方向確認', async () => (await jobOf(first))?.you?.kind === 'confirm_direction', HELD_MS);
    await until('先做的那件：該換成確認方向的按鈕', async () => (await btn('B57').count()) === 1);
    await tap(btn('B57'));
    await until('先做的那件該做完', async () => (await jobOf(first))?.state === 'finished', HELD_MS);
    const held = (by) => until(`條件已達成該被擋著（${by}）`, async () => (await jobOf(parked))?.card?.wait?.held_by === by, HELD_MS);
    await held('switch');
    await see(parked);
    await until('說明該寫自動開始已關閉', async () => (await text('[data-row="stuck"]')).includes('自動開始已關閉'));
    await flip('B93', true);
    await held('pace');
    await see(parked);
    await until('說明該寫超過每日進度', async () => (await text('[data-row="stuck"]')).includes('用量超過每日進度'));
    ok((await jobOf(parked))?.state === 'waiting', '超過每天進度時不該開始');
    await flip('B94', true);
    await until('忽略每日額度：該自己開始', async () => (await jobOf(parked))?.you?.kind === 'choose', HELD_MS);
    await see(parked);
    await asked(parked, '自己開始之後');

    // ---- 登記主線之後：選單多出「不分專案（那條）」，選了開出來就掛那條 ----
    // 一登記就取消不掉，所以放在最後：前面各步都在沒登記主線時走。用〔先放等待中〕開，不多一件 AI 在跑。
    await cli('mainline', 'set', '網頁檢查主線');
    await close();
    await page.reload({ waitUntil: 'load' });
    await ready();
    await page.click('#new-open');
    await page.fill('#nw-title', '掛主線的');
    await page.fill('#nw-purpose', '走一遍要用');
    await page.locator('.nw-type input[value="topic"]').check({ force: true });
    const unscoped = '不分專案（網頁檢查主線）';
    ok((await page.locator('#nw-project option', { hasText: unscoped }).count()) === 1, `登記主線後選單該有「${unscoped}」`);
    await page.selectOption('#nw-project', { label: unscoped });
    await tap(page.locator('[data-k="new:hold"]'));
    await until('新增「掛主線的」：該打開新的那件', async () => (await text('.drawer h3')) === '掛主線的');
    const lined = Number(await page.getAttribute('.drawer', 'data-job'));
    ok((await jobOf(lined))?.stream === '網頁檢查主線', `選了「${unscoped}」開出來的該掛那條：${(await jobOf(lined))?.stream}`);

    // 頁尾額度：整包有帳號就每個帳號都寫出來，沒有就不畫。額度是 AI 跑完回報的，假的 AI 不報，平常是沒有的那種；
    // 上面那支假 cswap 只管每天進度，不進帳號資料。
    await close();
    const accounts = await page.evaluate(async () => (await (await fetch('api/home', { cache: 'no-store' })).json()).accounts ?? []);
    const quota = await text('#quota');
    ok(accounts.length ? accounts.every((a) => quota.includes(a.account)) : (await count('#quota')) === 0, `頁尾額度該照帳號資料畫：帳號 ${accounts.map((a) => a.account).join('、') || '沒有'}，頁尾寫「${quota}」`);

    for (const width of [845, 1200, 1920]) {
      await page.setViewportSize({ width, height: 900 });
      for (const l of ['1', '2', '3']) {
        await close();
        await page.click(`[data-go="${l}"]`);
        await page.waitForTimeout(200);
        await shot(`${width}-看板${l}`);
      }
      await see(ways);
      await page.waitForTimeout(300);
      await shot(`${width}-說明`);
    }
    bad.push(...opened.consoleErrors.map((e) => `新面板：主控台錯誤：${e}`));
  } catch (e) {
    bad.push(`新面板：走到一半停下：${String(e?.message ?? e).split('\n').slice(0, 3).join(' ')}`);
    if (page) await snap(page, { path: join(out, 'work-real-停下的地方.png') }).catch(() => {});
  } finally {
    await page?.close();
    await f.stop();
  }
  return bad;
}
