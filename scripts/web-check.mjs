#!/usr/bin/env node
// 新首頁的真瀏覽器檢查：每份假資料 × 寬 1000、500 打開一次，查
//   橫向捲動、主控台錯誤、安全設定攔截、看得到的字小於 14px、字對背景對比不到 4.5:1，
//   以及頁頂（連線燈、配對、〔記下〕能不能按、系統橫條）跟假資料原文算出來的對不對得上。
// 結尾印一行總數；任一項不是 0 就結束碼 1。
//
//   node scripts/web-check.mjs                     全部情境，截圖寫到 target/web-shots/
//   node scripts/web-check.mjs --out <資料夾>       截圖改寫到別處
//   node scripts/web-check.mjs --url <網址或檔案>   只查那一頁的字級與對比（拿示意圖原稿校算法用）
//   node scripts/web-check.mjs --self-test         開 web/tests/pages/bad-contrast.html，三類壞示範都要報得出來
//
// 要 playwright：先找一般 import 找得到的，再找環境變數 FOREMAN_PLAYWRIGHT（playwright 套件資料夾），
// 再找家目錄 npm 快取（~/.npm/_npx/*/node_modules/playwright）裡最新一份。
import { mkdir, readFile, readdir } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { start, fixtureNames, WEB_ROOT } from './web-dev.mjs';
import { pressable } from '../web/js/rules.js';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..');
// 寬度：已點頭的示意圖量的就是桌機 1000、手機 500（版面在 640 換排法），兩邊各開一次。
// 要多量更窄的手機（例如 360）就加進來；拿掉任一種要先有新的示意圖寬度取代它。
const WIDTHS = [1000, 500];
const HEIGHT = 900;
// 字級下限：使用者定的「字都不小於 14px」（交付規格第 3 節內文 14px），要放寬先改規格。
const MIN_PX = 14;
// 對比下限：WCAG AA 一般字 4.5:1；規格第 1 節規定每段字都照這個，不用大字的 3:1。
const MIN_RATIO = 4.5;
// 不存在的情境名：頁面要寫「拿不到資料」、〔記下〕不畫，按 Enter 也送不出去。
const MISSING = 'no-such-scenario';

function arg(name) {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : undefined;
}

function versionKey(v) {
  return v.split('.').map((n) => Number.parseInt(n, 10) || 0);
}

async function loadPlaywright() {
  try {
    return await import('playwright');
  } catch {}
  const dirs = [];
  if (process.env.FOREMAN_PLAYWRIGHT) dirs.push(process.env.FOREMAN_PLAYWRIGHT);
  const npx = join(homedir(), '.npm', '_npx');
  if (existsSync(npx)) {
    const found = [];
    for (const d of await readdir(npx)) {
      const pkg = join(npx, d, 'node_modules', 'playwright');
      if (!existsSync(join(pkg, 'package.json'))) continue;
      const { version } = JSON.parse(await readFile(join(pkg, 'package.json'), 'utf8'));
      found.push({ pkg, key: versionKey(version) });
    }
    found.sort((a, b) => {
      for (let i = 0; i < 3; i++) if (a.key[i] !== b.key[i]) return b.key[i] - a.key[i];
      return 0;
    });
    dirs.push(...found.map((f) => f.pkg));
  }
  for (const d of dirs) {
    try {
      return await import(pathToFileURL(join(d, 'index.mjs')).href);
    } catch {}
  }
  console.error('找不到 playwright。裝法：npx -y playwright@latest install chromium（會放進家目錄 npm 快取，這支會自己找到）；');
  console.error('或把 playwright 套件資料夾放在環境變數 FOREMAN_PLAYWRIGHT。');
  process.exit(2);
}

// 在頁面裡跑：找出每個看得到的字，量字級與它對實際背景的對比。
// 背景照 WCAG 的算法：從最外層往內把每一層背景色（含半透明）疊起來，字色有透明度也疊上去。
function measureInPage({ minPx, minRatio }) {
  const parse = (c) => {
    const m = c.match(/^rgba?\(([\d.]+),\s*([\d.]+),\s*([\d.]+)(?:,\s*([\d.]+))?\)$/);
    return m ? [Number(m[1]), Number(m[2]), Number(m[3]), m[4] === undefined ? 1 : Number(m[4])] : null;
  };
  const over = (top, under) => {
    const a = top[3];
    return [0, 1, 2].map((i) => top[i] * a + under[i] * (1 - a)).concat(1);
  };
  const lum = (c) => {
    const ch = c.slice(0, 3).map((v) => {
      const s = v / 255;
      return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * ch[0] + 0.7152 * ch[1] + 0.0722 * ch[2];
  };
  const ratio = (a, b) => {
    const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
    return (hi + 0.05) / (lo + 0.05);
  };
  const background = (el) => {
    const layers = [];
    for (let n = el; n; n = n.parentElement) layers.push(getComputedStyle(n).backgroundColor);
    let bg = [255, 255, 255, 1];
    for (const c of layers.reverse()) {
      const p = parse(c);
      if (p && p[3] > 0) bg = over(p, bg);
    }
    return bg;
  };
  const visible = (el) => {
    if (!el.getClientRects().length) return false;
    const r = el.getBoundingClientRect();
    if (r.width === 0 || r.height === 0) return false;
    for (let n = el; n; n = n.parentElement) {
      const s = getComputedStyle(n);
      if (s.visibility === 'hidden' || Number(s.opacity) === 0) return false;
    }
    return true;
  };
  const findings = [];
  let checked = 0;
  for (const el of document.body.querySelectorAll('*')) {
    if (el.closest('svg, script, style, title')) continue;
    let text = '';
    let colorText;
    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
      text = el.value || el.placeholder;
      colorText = el.value ? getComputedStyle(el).color : getComputedStyle(el, '::placeholder').color;
    } else {
      for (const n of el.childNodes) if (n.nodeType === Node.TEXT_NODE) text += n.textContent;
      colorText = getComputedStyle(el).color;
    }
    text = text.trim();
    if (!text || !visible(el)) continue;
    checked++;
    const where = el.closest('[data-expect]')?.dataset.expect ?? null;
    const label = `${el.tagName.toLowerCase()}${el.id ? '#' + el.id : ''}「${text.slice(0, 24)}」`;
    const px = Number.parseFloat(getComputedStyle(el).fontSize);
    if (px < minPx) findings.push({ type: 'small', where, label, detail: `${px}px` });
    const fg = parse(colorText);
    if (!fg) {
      findings.push({ type: 'contrast', where, label, detail: `看不懂的字色 ${colorText}` });
      continue;
    }
    const bg = background(el);
    const r = ratio(over(fg, bg), bg);
    if (r < minRatio) findings.push({ type: 'contrast', where, label, detail: `${r.toFixed(2)}:1` });
  }
  return { findings, checked };
}

async function openPage(browser, width, url) {
  const page = await browser.newPage({ viewport: { width, height: HEIGHT } });
  const consoleErrors = [];
  page.on('console', (m) => m.type() === 'error' && consoleErrors.push(m.text()));
  page.on('pageerror', (e) => consoleErrors.push(String(e)));
  await page.addInitScript(() => {
    window.__cspHits = [];
    document.addEventListener('securitypolicyviolation', (e) => window.__cspHits.push(`${e.violatedDirective} ${e.blockedURI}`));
  });
  await page.goto(url, { waitUntil: 'load' });
  return { page, consoleErrors };
}

async function measure(page) {
  const hscroll = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
  const csp = await page.evaluate(() => window.__cspHits ?? []);
  const { findings, checked } = await page.evaluate(measureInPage, { minPx: MIN_PX, minRatio: MIN_RATIO });
  return { hscroll, csp, findings, checked };
}

// 頁頂該長什麼樣：從假資料原文算。系統橫條與連線、配對自己算，不經過畫面的 text.js；
// 〔記下〕能不能按照計畫直接用畫面同一支 rules.js（那支的四個條件另有 rules.test.mjs 逐一拿掉驗）。
function expectedTop(fx) {
  const s = fx.snapshot;
  const sys = [];
  if (fx.transport !== 'up') sys.push('stale');
  if (s.buttons_open !== true) sys.push('buttons_off');
  if (s.upgrade_raw !== null) sys.push('upgrade');
  for (const _ of s.health) sys.push('health');
  const b01 = pressable({ up: fx.transport === 'up', snapshot: s, button: s.buttons.B01 });
  const staleMin = Math.max(0, Math.floor((fx.now - s.at) / 60000));
  return {
    conn: fx.transport === 'up' ? 'ok' : 'unstable',
    paired: s.paired === true ? 'yes' : 'no',
    sys,
    b01: b01 === null ? 'none' : b01.can ? 'on' : 'off',
    staleText: fx.transport !== 'up' && staleMin < 60 ? `資料停在 ${staleMin} 分鐘前` : null,
  };
}

async function shownTop(page) {
  // 在輸入框按 Enter：〔記下〕停用或沒畫時，旁邊不能出現「還沒接上」（那代表送出去了）。
  await page.fill('#cap-text', '測一句');
  await page.press('#cap-text', 'Enter');
  return page.evaluate(() => {
    const btn = document.getElementById('cap-btn');
    const stale = document.querySelector('[data-sys="stale"]');
    return {
      conn: document.getElementById('conn').dataset.conn,
      paired: document.getElementById('pair').dataset.paired,
      sys: [...document.querySelectorAll('[data-sys]')].map((e) => e.dataset.sys),
      b01: btn.hidden ? 'none' : btn.disabled ? 'off' : 'on',
      staleText: stale ? stale.textContent : null,
      sentWhileOff: (btn.hidden || btn.disabled) && document.getElementById('cap-res').textContent === '還沒接上',
    };
  });
}

function compareTop(want, got) {
  const bad = [];
  for (const k of ['conn', 'paired', 'b01']) if (want[k] !== got[k]) bad.push(`${k} 該是 ${want[k]}，畫面是 ${got[k]}`);
  if (want.sys.join(',') !== got.sys.join(',')) bad.push(`系統橫條該是 [${want.sys}]，畫面是 [${got.sys}]`);
  if (want.staleText && !got.staleText?.includes(want.staleText)) bad.push(`系統橫條該有「${want.staleText}」，畫面是「${got.staleText}」`);
  if (got.sentWhileOff) bad.push('〔記下〕停用或沒畫，按 Enter 卻送出去了');
  return bad;
}

function report(lines) {
  for (const l of lines) console.log(`  ${l}`);
}

async function runFixtures(chromium) {
  const out = resolve(arg('--out') ?? join(REPO, 'target', 'web-shots'));
  await mkdir(out, { recursive: true });
  const srv = await start({ port: 0 });
  const browser = await chromium.launch();
  const names = await fixtureNames();
  const total = { hscroll: 0, console: 0, csp: 0, small: 0, contrast: 0, top: 0 };
  try {
    for (const name of names) {
      const fx = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', `${name}.json`), 'utf8'));
      const want = expectedTop(fx);
      for (const width of WIDTHS) {
        const { page, consoleErrors } = await openPage(browser, width, `${srv.url}?f=${name}`);
        const ready = await page.waitForSelector('body[data-ready="yes"]', { timeout: 5000 }).then(() => true, () => false);
        const m = await measure(page);
        // 先截圖再試按 Enter，截圖才是剛打開的樣子。
        await page.screenshot({ path: join(out, `${name}-${width}.png`), fullPage: true });
        const topBad = ready ? compareTop(want, await shownTop(page)) : ['頁面沒畫完（body 沒有 data-ready）'];
        await page.close();
        const small = m.findings.filter((f) => f.type === 'small');
        const contrast = m.findings.filter((f) => f.type === 'contrast');
        total.hscroll += m.hscroll ? 1 : 0;
        total.console += consoleErrors.length;
        total.csp += m.csp.length;
        total.small += small.length;
        total.contrast += contrast.length;
        total.top += topBad.length;
        const lines = [
          ...(m.hscroll ? ['有橫向捲動'] : []),
          ...consoleErrors.map((e) => `主控台錯誤：${e}`),
          ...m.csp.map((c) => `安全設定攔截：${c}`),
          ...small.map((f) => `字太小 ${f.detail}：${f.label}`),
          ...contrast.map((f) => `對比不夠 ${f.detail}：${f.label}`),
          ...topBad.map((b) => `頁頂對不上：${b}`),
        ];
        if (m.checked === 0) {
          lines.push('一段字都沒量到');
          total.top++;
        }
        if (lines.length) {
          console.log(`${name} 寬 ${width}：`);
          report(lines);
        }
      }
    }
    // 不存在的情境：只查頁頂退路，不截圖、不算進情境數。
    const { page, consoleErrors } = await openPage(browser, WIDTHS[0], `${srv.url}?f=${MISSING}`);
    await page.waitForSelector('body[data-ready="yes"]', { timeout: 5000 }).catch(() => {});
    const got = await shownTop(page);
    await page.close();
    const missBad = compareTop({ conn: 'unstable', paired: 'no', sys: ['no_data'], b01: 'none', staleText: null }, got);
    if (consoleErrors.length || missBad.length) {
      console.log(`?f=${MISSING}：`);
      report([...consoleErrors.map((e) => `主控台錯誤：${e}`), ...missBad.map((b) => `頁頂對不上：${b}`)]);
    }
    total.console += consoleErrors.length;
    total.top += missBad.length;
  } finally {
    await browser.close();
    srv.server.close();
  }
  const rel = out.startsWith(REPO) ? out.slice(REPO.length + 1) + '/' : out;
  console.log(
    `${names.length} 份情境 × 寬 ${WIDTHS.join('、')}：橫向捲動 ${total.hscroll}、主控台錯誤 ${total.console}、安全設定攔截 ${total.csp}、` +
      `小於 ${MIN_PX}px 的字 ${total.small}、對比不夠 ${total.contrast}、頁頂對不上 ${total.top}；截圖在 ${rel}`,
  );
  return Object.values(total).every((v) => v === 0);
}

function toUrl(target) {
  return /^[a-z]+:\/\//.test(target) ? target : pathToFileURL(resolve(target)).href;
}

async function runOne(chromium, target) {
  const browser = await chromium.launch();
  let ok = true;
  try {
    for (const width of WIDTHS) {
      const { page, consoleErrors } = await openPage(browser, width, toUrl(target));
      const m = await measure(page);
      await page.close();
      const small = m.findings.filter((f) => f.type === 'small');
      const contrast = m.findings.filter((f) => f.type === 'contrast');
      console.log(`寬 ${width}：量了 ${m.checked} 段字，橫向捲動 ${m.hscroll ? 1 : 0}、主控台錯誤 ${consoleErrors.length}、小於 ${MIN_PX}px 的字 ${small.length}、對比不夠 ${contrast.length}`);
      report([...small, ...contrast].map((f) => `${f.type === 'small' ? '字太小' : '對比不夠'} ${f.detail}：${f.label}`));
      if (m.hscroll || small.length || contrast.length || m.checked === 0) ok = false;
    }
  } finally {
    await browser.close();
  }
  return ok;
}

async function selfTest(chromium) {
  const browser = await chromium.launch();
  try {
    const { page } = await openPage(browser, 1000, toUrl(join(WEB_ROOT, 'tests', 'pages', 'bad-contrast.html')));
    const { findings } = await measure(page);
    const count = (where, type) => findings.filter((f) => f.where === where && f.type === type).length;
    const got = {
      contrast: count('contrast', 'contrast'),
      small: count('small', 'small'),
      overlay: count('overlay', 'contrast'),
      ok: findings.filter((f) => f.where === 'ok').length,
    };
    console.log(`自我檢查：對比不夠 ${got.contrast} 處、字太小 ${got.small} 處、疊在半透明底上不夠 ${got.overlay} 處、合格那段 ${got.ok} 處（前三類都要至少 1，合格那段要 0）`);
    report(findings.filter((f) => f.where === 'ok').map((f) => `合格那段被報了：${f.label} ${f.detail}`));
    return got.contrast > 0 && got.small > 0 && got.overlay > 0 && got.ok === 0;
  } finally {
    await browser.close();
  }
}

const { chromium } = await loadPlaywright();
let ok;
if (process.argv.includes('--self-test')) ok = await selfTest(chromium);
else if (arg('--url')) ok = await runOne(chromium, arg('--url'));
else ok = await runFixtures(chromium);
process.exit(ok ? 0 : 1);
