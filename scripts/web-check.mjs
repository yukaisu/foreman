#!/usr/bin/env node
// 新首頁的真瀏覽器檢查：每份假資料 × 寬 1000、500 打開一次，查
//   橫向捲動、主控台錯誤、安全設定攔截、看得到的字小於 14px、字對背景對比不到 4.5:1，
//   以及頁頂（連線燈、配對、〔記下〕能不能按、系統橫條）、左欄與本週總表跟假資料原文算出來的對不對得上：
//   按〔全部攤開〕後每件該出現的工作恰好一次（依狀態、依主線各數一次）、分頁標題與件數、黃點、等你組的順序、
//   模式標示、按鈕停不停用、搜尋框逐字打。剛打開與全部攤開後各量一次字級與對比、各截一張圖。
// 結尾印一行總數；任一項不是 0 就結束碼 1。
//
//   node scripts/web-check.mjs                     全部情境，截圖寫到 target/web-shots/
//   node scripts/web-check.mjs --out <資料夾>       截圖改寫到別處
//   node scripts/web-check.mjs --url <網址或檔案>   只查那一頁的字級與對比（拿示意圖原稿校算法用）
//   node scripts/web-check.mjs --self-test         開 web/tests/pages/bad-contrast.html，四類壞示範都要報得出來
//
// 要 playwright：先找一般 import 找得到的，再找環境變數 FOREMAN_PLAYWRIGHT（playwright 套件資料夾），
// 再找家目錄 npm 快取（~/.npm/_npx/*/node_modules/playwright）裡最新一份。
import { mkdir, readFile, readdir } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { start, fixtureNames, WEB_ROOT } from './web-dev.mjs';
import { LOCAL_ONLY, pressable } from '../web/js/rules.js';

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
    } else if (el instanceof HTMLSelectElement) {
      // 下拉收著時 option 沒有版面位置，量 select 自己：字是選中那項、字色是 select 的字色。
      text = el.selectedOptions[0]?.textContent ?? '';
      colorText = getComputedStyle(el).color;
    } else if (el instanceof HTMLOptionElement) {
      continue;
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

// 等你組由上到下的類別順序：自己從格式說明 `you.kind` 表讀，不 import 畫面的 board.js。
async function kindOrderFromDoc() {
  const doc = await readFile(join(WEB_ROOT, 'format', 'README.md'), 'utf8');
  const sec = doc.split('**`you.kind` 等你的哪一類**')[1]?.split('\n\n')[1] ?? '';
  const codes = [...sec.matchAll(/^\| `([a-z_]+)` \|/gm)].map((m) => m[1]);
  if (codes.length < 14) throw new Error(`格式說明的 you.kind 表只讀到 ${codes.length} 個代號`);
  return codes;
}

const FIVE = ['undecided', 'later', 'paused', 'done', 'dropped'];
const unreadable = (j) => j.state === 'failed' && j.you?.kind === 'unreadable';

// 左欄與總表該長什麼樣：只讀假資料原文，不經過畫面的 board.js。
function expectedBoard(fx) {
  const s = fx.snapshot;
  const should = new Set(s.jobs.filter((j) => j.place === 'this_week' || j.place === 'undecided' || unreadable(j)).map((j) => j.id));
  const waiting = new Set(s.jobs.filter((j) => (j.place === 'this_week' && ['needs_you', 'failed'].includes(j.state)) || unreadable(j)).map((j) => j.id));
  const tab = waiting.size + s.revisions.length;
  const count = s.jobs.filter((j) => j.place === 'this_week' || unreadable(j)).length;
  const fresh = (j) => {
    const marks = [j.seen_at, s.last_seen_all_at].filter((v) => v !== null && v !== undefined);
    return marks.length === 0 || j.changed_at > Math.max(...marks);
  };
  const places = Object.fromEntries(FIVE.map((p) => [p, { n: s.jobs.filter((j) => j.place === p).length, dot: s.jobs.some((j) => j.place === p && fresh(j)) }]));
  // 等你組每一列該標的類別：讀不出來就是 unreadable；格式說明表裡沒有的（或 revision）照 other。
  const kindOf = new Map([...waiting].map((id) => {
    const j = s.jobs.find((x) => x.id === id);
    const k = unreadable(j) ? 'unreadable' : j.you?.kind;
    return [id, k];
  }));
  return {
    kindOf, waitingRows: waiting.size + s.revisions.length,
    should, revs: s.revisions.length, title: tab ? `${tab} 件等你 · now` : 'now', count: `${count} 件`, places,
    // 〔選單〕黃點：五個去處、記下的事、檢討與試行有新的，或今天該做週規劃、週回顧。
    menuDot: FIVE.some((p) => places[p].dot) || s.notes.some((n) => n.at > (s.last_seen_all_at ?? -Infinity))
      || s.checks.some((c) => c.since > (s.last_seen_all_at ?? -Infinity)) || ['plan', 'review'].includes(s.week?.nudge),
    mode: s.mode,
    // 回顧中預設攤開的做完組：收在本週指揮線攤開處的子工作不算（要按〔攤開子線〕）。
    finished: s.jobs.filter((j) => j.place === 'this_week' && j.state === 'finished' && !(j.parent && s.jobs.some((p) => p.id === j.parent.id && p.place === 'this_week'))).map((j) => j.id),
  };
}

// 數畫面上每件 data-job 出現幾次、data-rev 幾個，跟該出現的比。
async function countBoard(page, want, label) {
  const got = await page.evaluate(() => ({
    jobs: [...document.querySelectorAll('#board [data-job]')].map((e) => Number(e.dataset.job)),
    revs: document.querySelectorAll('#board [data-rev]').length,
  }));
  const bad = [];
  const times = new Map();
  for (const id of got.jobs) times.set(id, (times.get(id) ?? 0) + 1);
  for (const id of want.should) if (times.get(id) !== 1) bad.push(`${label}：#${id} 出現 ${times.get(id) ?? 0} 次，該是 1 次`);
  for (const [id, n] of times) if (!want.should.has(id)) bad.push(`${label}：#${id} 不該出現，出現 ${n} 次`);
  seen.jobs += got.jobs.length;
  if (got.revs !== want.revs) bad.push(`${label}：改版報告 ${got.revs} 份，該是 ${want.revs} 份`);
  return bad;
}

// 剛打開時：分頁標題、總表件數、左欄件數與黃點、〔選單〕黃點、等你組順序、模式標示。
// 各項比了幾筆，印在結尾那行：數字是 0 就代表那項檢查空轉。
const seen = { youRows: 0, jobs: 0, buttons: 0, week: 0, pick: 0 };

async function checkFresh(page, want, width, order) {
  const got = await page.evaluate(() => ({
    title: document.title,
    count: document.querySelector('#board .bh .n')?.textContent ?? null,
    places: Object.fromEntries([...document.querySelectorAll('#side [data-place]')].map((e) => [e.dataset.place, { n: e.querySelector('.n').textContent, dot: !!e.querySelector('.dot') }])),
    menuDot: !!document.querySelector('#menu .dot'),
    kinds: [...document.querySelectorAll('[data-group="you"] > [data-kind]')].map((e) => e.dataset.kind),
    youRows: [...document.querySelectorAll('[data-group="you"] > [data-job], [data-group="you"] > [data-rev]')].map((e) => ({ job: e.dataset.job ?? null, kind: e.dataset.kind ?? null })),
    modeEntry: document.querySelector('#side [data-mode]')?.dataset.mode ?? null,
    modeSum: !!document.querySelector('[data-sum="mode"]'),
    jobs: [...document.querySelectorAll('#board [data-job]')].map((e) => Number(e.dataset.job)),
  }));
  const bad = [];
  if (got.title !== want.title) bad.push(`分頁標題是「${got.title}」，該是「${want.title}」`);
  if (got.count !== want.count) bad.push(`總表件數是「${got.count}」，該是「${want.count}」`);
  if (width >= 1000) {
    for (const p of FIVE) {
      const g = got.places[p];
      if (!g) bad.push(`左欄沒有「${p}」`);
      else if (g.n !== String(want.places[p].n) || g.dot !== want.places[p].dot) bad.push(`左欄「${p}」是 ${g.n}${g.dot ? '＋黃點' : ''}，該是 ${want.places[p].n}${want.places[p].dot ? '＋黃點' : ''}`);
    }
  } else if (got.menuDot !== want.menuDot) {
    bad.push(`〔選單〕黃點${got.menuDot ? '有' : '沒有'}，該${want.menuDot ? '有' : '沒有'}`);
  }
  // 等你組：列數要對（不然拿掉標記也會空過）、每列標的類別要等於原文、由上到下不倒退。
  if (got.youRows.length !== want.waitingRows) bad.push(`等你組有 ${got.youRows.length} 列，該是 ${want.waitingRows} 列`);
  for (const r of got.youRows) {
    const raw = r.job === null ? 'revision' : want.kindOf.get(Number(r.job));
    // 工作的 you.kind 寫 revision（格式外）也算 other：revision 只給改版報告那列用。
    const wantKind = r.job === null ? 'revision' : order.includes(raw) && raw !== 'revision' ? raw : 'other';
    if (r.kind !== wantKind) bad.push(`等你組 ${r.job === null ? '改版報告' : `#${r.job}`} 標成 ${r.kind}，原文是 ${wantKind}`);
  }
  const rank = got.kinds.map((k) => order.indexOf(k));
  for (let i = 0; i < rank.length; i++) {
    if (rank[i] < 0) bad.push(`等你組第 ${i + 1} 列的類別 ${got.kinds[i]} 不在格式說明的表裡`);
    else if (i > 0 && rank[i] < rank[i - 1]) bad.push(`等你組第 ${i + 1} 列是 ${got.kinds[i]}，排在 ${got.kinds[i - 1]} 後面不對`);
  }
  seen.youRows += got.youRows.length;
  const inMode = want.mode === 'planning' || want.mode === 'review';
  if (inMode && (got.modeEntry !== want.mode || !got.modeSum)) bad.push(`${want.mode} 模式：左欄標示 ${got.modeEntry}、摘要行多一行 ${got.modeSum}`);
  if (!inMode && (got.modeEntry || got.modeSum)) bad.push('平常模式卻有模式標示');
  if (want.mode === 'review') for (const id of want.finished) if (!got.jobs.includes(id)) bad.push(`回顧中沒按攤開就該看得到做完的 #${id}`);
  return bad;
}

// 會改東西的按鈕停不停用：跟 pressable 對原文算的比；平常那份按一顆能按的要寫「還沒接上」，沒配對那份硬按停用的不寫。
async function checkButtons(page, fx, name) {
  const s = fx.snapshot;
  const up = fx.transport === 'up';
  const shown = await page.evaluate(() => [...document.querySelectorAll('#board button[data-button], #board input[data-button]')].map((e) => ({
    code: e.dataset.button, job: e.closest('[data-job]')?.dataset.job ?? null, disabled: e.disabled,
  })));
  const byId = new Map(s.jobs.map((j) => [String(j.id), j]));
  const bad = [];
  let checked = 0;
  for (const b of shown) {
    if (LOCAL_ONLY.has(b.code)) {
      if (b.disabled) bad.push(`${b.code}（#${b.job}）只在畫面上動，不該停用`);
      continue;
    }
    const list = b.job ? byId.get(b.job)?.buttons ?? {} : s.buttons;
    const st = pressable({ up, snapshot: s, button: list[b.code] });
    checked++;
    if (st === null) bad.push(`${b.code}（#${b.job}）後端沒列，不該畫`);
    else if (st.can === b.disabled) bad.push(`${b.code}（#${b.job ?? '頁面'}）該${st.can ? '能按' : '停用'}，畫面${b.disabled ? '停用' : '能按'}`);
  }
  if (checked === 0) bad.push('一顆會改東西的按鈕都沒找到');
  seen.buttons += checked;
  if (name === 'normal') {
    const btn = page.locator('#board [data-job] button[data-button="B12"]:not([disabled])').first();
    await btn.click();
    const said = await btn.evaluate((e) => [...e.closest('[data-job]').querySelectorAll('.res[aria-live]')].some((r) => r.textContent === '還沒接上'));
    if (!said) bad.push('按了能按的選項鈕，那一列沒寫「還沒接上」');
  }
  if (name === 'unpaired') {
    const btn = page.locator('#board [data-job] button[data-button][disabled]').first();
    await btn.click({ force: true });
    const said = await btn.evaluate((e) => [...e.closest('[data-job]').querySelectorAll('.res[aria-live]')].some((r) => r.textContent === '還沒接上'));
    if (said) bad.push('硬按停用的按鈕，那一列卻寫了「還沒接上」');
  }
  return bad;
}

// 搜尋框一個字一個字打：打完框裡是整串字、游標還在框裡、分頁標題不變，只剩符合的列；清掉回原樣。
async function checkSearch(page, fx, before) {
  const s = fx.snapshot;
  const q = '搜尋結果加上庫存';
  const bad = [];
  const title = await page.title();
  const box = page.locator('#board input.search');
  await box.click();
  await box.pressSequentially(q);
  const got = await page.evaluate(() => ({
    value: document.querySelector('#board input.search').value,
    focused: document.activeElement?.matches('#board input.search') ?? false,
    title: document.title,
    jobs: [...new Set([...document.querySelectorAll('#board [data-job]')].map((e) => Number(e.dataset.job)))].sort((a, b) => a - b),
  }));
  const hit = (j) => [j.title, j.you?.asks, j.stream, j.project].some((v) => typeof v === 'string' && v.toLowerCase().includes(q.toLowerCase()));
  const want = s.jobs.filter((j) => before.should.has(j.id) && hit(j)).map((j) => j.id).sort((a, b) => a - b);
  if (got.value !== q) bad.push(`搜尋框逐字打完是「${got.value}」，該是「${q}」`);
  if (!got.focused) bad.push('搜尋框打字時游標跑掉了');
  if (got.title !== title) bad.push(`搜尋時分頁標題變成「${got.title}」`);
  if (got.jobs.join(',') !== want.join(',')) bad.push(`搜尋後剩 [${got.jobs}]，該是 [${want}]`);
  await box.fill('');
  bad.push(...(await countBoard(page, before, '清掉搜尋字')));
  return bad;
}

// ---- 每週功能：從假資料原文自己算，不 import 畫面的 week.js、text.js ----
const PICK_SAID = { keep: '留在本週', later: '移到「以後」', paused: '移到「暫停」', dropped: '放棄' };
const PART_NAME = { done: '昨天做完', doing: '現在在做', you: '今天等我處理' };
const hasPick = (j) => !!j.buttons && Object.hasOwn(j.buttons, 'B44');

function expectedWeek(fx) {
  const s = fx.snapshot;
  const wk = s.week;
  const inWeek = s.jobs.filter((j) => j.place === 'this_week');
  const goals = (wk?.goals ?? []).map((g) => ({
    id: g.id, text: g.text,
    done: inWeek.filter((j) => j.goal === g.id && j.state === 'finished').length,
    total: inWeek.filter((j) => j.goal === g.id).length,
  }));
  const seenAt = s.last_seen_all_at ?? -Infinity;
  const before = wk?.done_before ?? [];
  const avg = before.length ? Math.round(before.reduce((a, b) => a + b, 0) / before.length) : null;
  const lines = (s.standup?.lines ?? []).filter((l) => l.dropped !== true);
  const streams = new Map();
  for (const l of lines) {
    const k = l.stream || '沒寫主線';
    if (!streams.has(k)) streams.set(k, { done: [], doing: [], you: [] });
    streams.get(k)[l.part].push(l.text);
  }
  const copy = [...streams].map(([k, p]) => [k, ...['done', 'doing', 'you'].flatMap((part) => (p[part].length ? [PART_NAME[part], ...p[part].map((t) => `・${t}`)] : []))].join('\n')).join('\n\n');
  return {
    goals,
    notes: s.notes.length, notesDot: s.notes.some((n) => n.at > seenAt),
    checks: s.checks.length, checksDot: s.checks.some((c) => c.since > seenAt),
    nudge: wk?.nudge ?? null,
    planned: inWeek.length, avg, diff: avg === null ? null : inWeek.length - avg,
    done: inWeek.filter((j) => j.state === 'finished').length,
    notDone: inWeek.filter((j) => j.state !== 'finished').length,
    unpicked: inWeek.filter((j) => hasPick(j) && j.review_pick == null).length,
    b41: s.buttons.B41 ? pressable({ up: fx.transport === 'up', snapshot: s, button: s.buttons.B41 })?.can : null,
    picks: new Map(s.jobs.filter(hasPick).map((j) => [j.id, j.review_pick ?? null])),
    goalOf: new Map(s.jobs.map((j) => [j.id, j.goal ?? null])),
    standupLines: lines.length, copy,
    pickList: { undecided: s.jobs.filter((j) => j.place === 'undecided').map((j) => j.id), later: s.jobs.filter((j) => j.place === 'later').map((j) => j.id), notes: s.notes.map((n) => n.id) },
  };
}

// 剛打開時：左欄本週目標與件數、兩個入口、模式那句的數字、〔全部開始〕、黃字、每列目標下拉。
async function checkWeek(page, fx, w, width) {
  const s = fx.snapshot;
  const got = await page.evaluate(() => ({
    goals: [...document.querySelectorAll('#side [data-goal]')].map((e) => ({ id: Number(e.dataset.goal), text: e.querySelector('.nm').textContent, n: e.querySelector('.lg').textContent })),
    notes: document.querySelector('#side [data-list="notes"]') && { n: document.querySelector('#side [data-list="notes"] .n').textContent, dot: !!document.querySelector('#side [data-list="notes"] .dot') },
    checks: document.querySelector('#side [data-list="checks"]') && { n: document.querySelector('#side [data-list="checks"] .n').textContent, dot: !!document.querySelector('#side [data-list="checks"] .dot') },
    entries: Object.fromEntries([...document.querySelectorAll('#side [data-entry]')].map((e) => [e.dataset.entry, e.dataset.new === 'yes'])),
    mode: document.querySelector('[data-sum="mode"]')?.textContent ?? null,
    b41: (() => { const b = document.querySelector('[data-sum="mode"] [data-button="B41"]'); return b ? !b.disabled : null; })(),
    warn: !!document.querySelector('[data-sum="mode"] [data-warn="unpicked"]'),
    selects: [...document.querySelectorAll('#board [data-job] > div > .l2 select[data-button="B35"]')].map((e) => ({
      job: Number(e.closest('[data-job]').dataset.job), opts: [...e.options].map((o) => o.textContent), sel: e.selectedOptions[0]?.textContent ?? null,
    })),
  }));
  const bad = [];
  let n = 0;
  const eq = (what, a, b) => {
    n++;
    if (a !== b) bad.push(`${what}是「${a}」，該是「${b}」`);
  };
  if (width >= 1000) {
    eq('左欄本週目標個數', got.goals.length, w.goals.length);
    for (const g of w.goals) eq(`左欄目標 ${g.id}`, got.goals.find((x) => x.id === g.id)?.n, `做完 ${g.done}／共 ${g.total}`);
    eq('左欄記下的事件數', got.notes?.n, String(w.notes));
    eq('左欄記下的事黃點', got.notes?.dot, w.notesDot);
    eq('左欄檢討與試行件數', got.checks?.n, String(w.checks));
    eq('左欄檢討與試行黃點', got.checks?.dot, w.checksDot);
    eq('〔週規劃〕黃點', got.entries.plan, w.nudge === 'plan');
    eq('〔週回顧〕黃點', got.entries.review, w.nudge === 'review');
  }
  const has = (what, text) => {
    n++;
    if (!got.mode?.includes(text)) bad.push(`${what}該有「${text}」，畫面是「${got.mode}」`);
  };
  if (s.mode === 'planning') {
    has('規劃中那句', `這週排了 ${w.planned} 件`);
    if (w.avg !== null) {
      has('規劃中那句', `平均做完 ${w.avg} 件`);
      has('規劃中那句', w.diff > 0 ? `多了 ${w.diff} 件` : w.diff < 0 ? `還排得下 ${-w.diff} 件` : '剛好');
    }
    eq('〔全部開始〕能按', got.b41, w.b41);
    eq('「上週沒選去處」黃字', got.warn, w.unpicked > 0);
    if (w.unpicked) has('黃字', `還有 ${w.unpicked} 件沒選`);
  }
  if (s.mode === 'review') {
    has('回顧中那句', `做完 ${w.done} 件、沒做完 ${w.notDone} 件`);
    has('回顧中那句', w.unpicked ? `還有 ${w.unpicked} 件沒選去處` : '都選了去處');
  }
  for (const sel of got.selects) {
    const g = w.goals.find((x) => x.id === w.goalOf.get(sel.job));
    eq(`#${sel.job} 目標下拉的選項`, sel.opts.join('、'), w.goals.length ? [...w.goals.map((x) => x.text), '不掛目標'].join('、') : '還沒有本週目標');
    if (w.goals.length) eq(`#${sel.job} 目標下拉選中的`, sel.sel, g ? g.text : '不掛目標');
  }
  seen.week += n;
  return bad;
}

// 全部攤開後：每件有去處鈕的都畫出四顆、選了的那顆上色、結果字對得上；做完組依目標分段的段標。
async function checkPicks(page, fx, w) {
  const got = await page.evaluate(() => ({
    rows: [...document.querySelectorAll('#board [data-job]')].map((e) => {
      const pick = e.querySelector(':scope > div > .pick');
      return pick && {
        job: Number(e.dataset.job), n: pick.querySelectorAll('[data-button="B44"]').length,
        on: [...pick.querySelectorAll('[data-button="B44"].on')].map((b) => b.dataset.to), said: pick.querySelector('[data-pick]')?.textContent ?? null,
      };
    }).filter(Boolean),
    secs: [...document.querySelectorAll('[data-group="finished"] .goalsec')].map((e) => ({ id: e.dataset.goal, n: e.querySelector('.n').textContent })),
  }));
  const bad = [];
  let n = 0;
  const shown = new Set(got.rows.map((r) => r.job));
  for (const [id, to] of w.picks) {
    if (fx.snapshot.jobs.find((j) => j.id === id)?.place !== 'this_week') continue;
    n++;
    if (!shown.has(id)) bad.push(`#${id} 有去處鈕，畫面上沒有那一排`);
  }
  for (const r of got.rows) {
    n++;
    const to = w.picks.get(r.job);
    if (to === undefined) bad.push(`#${r.job} 沒有 B44 卻畫了去處鈕`);
    else if (r.n !== 4 || r.on.join() !== (to ?? '') || r.said !== (to ? PICK_SAID[to] : '還沒選去處')) {
      bad.push(`#${r.job} 去處鈕 ${r.n} 顆、上色 [${r.on}]、結果字「${r.said}」，該是 4 顆、[${to ?? ''}]、「${to ? PICK_SAID[to] : '還沒選去處'}」`);
    }
  }
  if (fx.snapshot.mode === 'review') {
    for (const sec of got.secs) {
      n++;
      const g = w.goals.find((x) => String(x.id) === sec.id);
      if (g && sec.n !== `做完 ${g.done}／共 ${g.total}`) bad.push(`做完組「${g.text}」段標是「${sec.n}」，該是「做完 ${g.done}／共 ${g.total}」`);
    }
    if (!got.secs.length) bad.push('回顧中做完組沒有依目標分段');
  }
  seen.week += n;
  return bad;
}

// 早會稿：攤開後句數等於沒拿掉的；〔複製〕讀回剪貼簿跟原文組的一樣（不含拿掉的）。
async function checkStandup(page, w) {
  const bad = [];
  await page.click('[data-sum="standup"] [data-button="B05"]');
  const lines = await page.locator('[data-sum="standup"] [data-line]').count();
  if (lines !== w.standupLines) bad.push(`早會稿攤開 ${lines} 句，該是 ${w.standupLines} 句`);
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  await page.click('[data-sum="standup"] [data-act="copy"]');
  const text = await page.evaluate(() => navigator.clipboard.readText());
  if (text !== w.copy) bad.push(`〔複製〕出來的字跟原文組的不一樣：\n${text}\n---- 該是 ----\n${w.copy}`);
  seen.week += 2;
  return bad;
}

// 回顧中：先收起做完組，再點早會稿裡指到做完工作、指揮線底下子工作的句子，那件要捲到視窗內並亮一下。
async function checkReveal(page, fx) {
  const bad = [];
  const fin = page.locator('[data-group="finished"] .gh button[data-button="B30"]');
  if ((await fin.getAttribute('aria-expanded')) === 'true') await fin.click();
  const s = fx.snapshot;
  const targets = s.standup.lines.filter((l) => !l.dropped && Number.isFinite(l.job));
  const hidden = targets.filter((l) => {
    const j = s.jobs.find((x) => x.id === l.job);
    return j.state === 'finished' || j.parent;
  });
  for (const l of hidden) {
    await page.click(`[data-sum="standup"] [data-line="${l.n}"] .lt`);
    const ok = await page.evaluate((id) => {
      const el = document.querySelector(`#groups [data-job="${id}"]`);
      if (!el) return 'not-found';
      const r = el.getBoundingClientRect();
      const inView = r.bottom > 0 && r.top < window.innerHeight;
      return inView && el.classList.contains('flash') ? 'ok' : `inView=${inView} flash=${el.classList.contains('flash')}`;
    }, l.job);
    if (ok !== 'ok') bad.push(`點早會稿第 ${l.n} 句找 #${l.job}：${ok}`);
  }
  if (!hidden.length) bad.push('回顧中早會稿沒有指到收起處的句子，點一句找那件的檢查空轉');
  seen.week += hidden.length;
  return bad;
}

// 挑選欄：還沒決定、以後、記下的事每件恰好出現一次（逐個分頁數）。
async function checkPicker(page, w) {
  const bad = [];
  for (const tab of ['undecided', 'later', 'notes']) {
    await page.click(`#panel [data-tab="${tab}"]`);
    const ids = await page.evaluate((t) => [...document.querySelectorAll(t === 'notes' ? '#panel [data-note]' : '#panel [data-job]')].map((e) => Number(t === 'notes' ? e.dataset.note : e.dataset.job)), tab);
    const want = w.pickList[tab];
    seen.pick += want.length;
    const times = new Map();
    for (const id of ids) times.set(id, (times.get(id) ?? 0) + 1);
    for (const id of want) if (times.get(id) !== 1) bad.push(`挑選欄「${tab}」#${id} 出現 ${times.get(id) ?? 0} 次`);
    for (const id of times.keys()) if (!want.includes(id)) bad.push(`挑選欄「${tab}」不該有 #${id}`);
  }
  await page.click('#panel [data-tab="undecided"]');
  return bad;
}

// 拖拉：第一張能按〔→ 本週〕的卡拖到總表，結果字要跟重新開頁直接按那顆一樣。
async function checkDrag(browser, url) {
  const bad = [];
  const sel = '#panel [data-job]:has([data-button="B39"]:not([disabled]))';
  const resOf = (p, id) => p.locator(`#panel [data-job="${id}"] .res[aria-live]`).first().textContent();
  const a = await browser.newPage({ viewport: { width: 1000, height: HEIGHT } });
  await a.goto(url);
  await a.waitForSelector('body[data-ready="yes"]');
  const id = await a.locator(sel).first().getAttribute('data-job');
  await a.locator(sel).first().dragTo(a.locator('#board .bh'));
  const dragged = await resOf(a, id);
  await a.close();
  const b = await browser.newPage({ viewport: { width: 1000, height: HEIGHT } });
  await b.goto(url);
  await b.waitForSelector('body[data-ready="yes"]');
  await b.click(`#panel [data-job="${id}"] [data-button="B39"]`);
  const pressed = await resOf(b, id);
  await b.close();
  seen.pick++;
  if (!dragged || dragged !== pressed) bad.push(`把 #${id} 拖進總表寫「${dragged}」，直接按〔→ 本週〕寫「${pressed}」`);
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
  const total = { hscroll: 0, console: 0, csp: 0, small: 0, contrast: 0, top: 0, board: 0, week: 0, pick: 0 };
  const order = [...(await kindOrderFromDoc())];
  try {
    for (const name of names) {
      const fx = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', `${name}.json`), 'utf8'));
      const want = expectedTop(fx);
      const wantBoard = expectedBoard(fx);
      const wantWeek = expectedWeek(fx);
      const weekBefore = seen.week;
      for (const width of WIDTHS) {
        const { page, consoleErrors } = await openPage(browser, width, `${srv.url}?f=${name}`);
        const ready = await page.waitForSelector('body[data-ready="yes"]', { timeout: 5000 }).then(() => true, () => false);
        const m = await measure(page);
        // 先截圖再試按 Enter，截圖才是剛打開的樣子。
        await page.screenshot({ path: join(out, `${name}-${width}.png`), fullPage: true });
        const topBad = ready ? compareTop(want, await shownTop(page)) : ['頁面沒畫完（body 沒有 data-ready）'];
        const boardBad = [];
        const weekBad = [];
        const pickBad = [];
        const mOpen = { hscroll: false, csp: [], findings: [], checked: 1 };
        const mBoard = { hscroll: false, csp: [], findings: [], checked: 1 };
        if (ready && fx.snapshot.mode === 'planning') {
          // 規劃中一打開就是挑選欄：寬 500 佔滿全寬、總表收起，按〔← 回總表〕才是總表（跟示意圖 planning-500 比的是那張）。
          const full = await page.evaluate(() => {
            const p = document.getElementById('panel');
            const b = document.getElementById('board');
            return { panel: !p.hidden && p.getBoundingClientRect().width, board: b.getClientRects().length > 0 };
          });
          if (!full.panel) pickBad.push('規劃中一打開沒有挑選欄');
          else if (width < 1000 && (full.board || full.panel < width - 40)) pickBad.push(`寬 ${width} 挑選欄寬 ${Math.round(full.panel)}、總表${full.board ? '看得到' : '收起'}，該佔滿全寬、總表收起`);
          if (width === WIDTHS[0]) pickBad.push(...(await checkPicker(page, wantWeek)));
          if (width < 1000) {
            await page.click('#panel .back');
            Object.assign(mBoard, await measure(page));
            await page.screenshot({ path: join(out, `${name}-${width}-board.png`), fullPage: true });
          }
        }
        if (ready) {
          boardBad.push(...(await checkFresh(page, wantBoard, width, order)));
          weekBad.push(...(await checkWeek(page, fx, wantWeek, width)));
          // 早會稿先攤開（句數、複製），回顧中再拿它點一句找那件。
          if (width === WIDTHS[0] && fx.snapshot.standup) weekBad.push(...(await checkStandup(page, wantWeek)));
          if (width === WIDTHS[0] && fx.snapshot.mode === 'review') weekBad.push(...(await checkReveal(page, fx)));
          if (width === WIDTHS[0] && ['normal', 'unpaired', 'offline'].includes(name)) boardBad.push(...(await checkButtons(page, fx, name)));
          // 按〔全部攤開〕：每件該出現的恰好一次；量攤開後的字與對比、截圖；再切〔依主線〕數一次。
          await page.click('#board button[data-button="B09"]');
          boardBad.push(...(await countBoard(page, wantBoard, '全部攤開')));
          weekBad.push(...(await checkPicks(page, fx, wantWeek)));
          Object.assign(mOpen, await measure(page));
          await page.screenshot({ path: join(out, `${name}-${width}-open.png`), fullPage: true });
          await page.click('#board .seg button:has-text("依主線")');
          boardBad.push(...(await countBoard(page, wantBoard, '依主線')));
          await page.click('#board .seg button:has-text("依狀態")');
          if (name === 'normal' && width === WIDTHS[0]) boardBad.push(...(await checkSearch(page, fx, wantBoard)));
        }
        await page.close();
        if (ready && fx.snapshot.mode === 'planning' && width === WIDTHS[0]) pickBad.push(...(await checkDrag(browser, `${srv.url}?f=${name}`)));
        const all = [...m.findings, ...mOpen.findings, ...mBoard.findings];
        const small = all.filter((f) => f.type === 'small');
        const contrast = all.filter((f) => f.type === 'contrast');
        total.hscroll += (m.hscroll ? 1 : 0) + (mOpen.hscroll ? 1 : 0) + (mBoard.hscroll ? 1 : 0);
        total.console += consoleErrors.length;
        total.csp += m.csp.length + mOpen.csp.length + mBoard.csp.length;
        total.small += small.length;
        total.contrast += contrast.length;
        total.top += topBad.length;
        total.board += boardBad.length;
        total.week += weekBad.length;
        total.pick += pickBad.length;
        const lines = [
          ...(m.hscroll ? ['有橫向捲動'] : []),
          ...(mOpen.hscroll ? ['全部攤開後有橫向捲動'] : []),
          ...(mBoard.hscroll ? ['回總表後有橫向捲動'] : []),
          ...consoleErrors.map((e) => `主控台錯誤：${e}`),
          ...[...m.csp, ...mOpen.csp, ...mBoard.csp].map((c) => `安全設定攔截：${c}`),
          ...small.map((f) => `字太小 ${f.detail}：${f.label}`),
          ...contrast.map((f) => `對比不夠 ${f.detail}：${f.label}`),
          ...topBad.map((b) => `頁頂對不上：${b}`),
          ...boardBad.map((b) => `總表對不上：${b}`),
          ...weekBad.map((b) => `每週內容對不上：${b}`),
          ...pickBad.map((b) => `挑選欄對不上：${b}`),
        ];
        if (m.checked === 0 || mOpen.checked === 0) {
          lines.push('一段字都沒量到');
          total.top++;
        }
        if (lines.length) {
          console.log(`${name} 寬 ${width}：`);
          report(lines);
        }
      }
      // 每週內容比到 0 項就是檢查空轉（例如選擇器對不上畫面），算錯。
      if (['planning', 'review', 'normal'].includes(name) && seen.week === weekBefore) {
        console.log(`${name}：每週內容一項都沒比到`);
        total.week++;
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
    `${names.length} 份情境 × 寬 ${WIDTHS.join('、')}（剛打開與全部攤開各量一次）：橫向捲動 ${total.hscroll}、主控台錯誤 ${total.console}、安全設定攔截 ${total.csp}、` +
      `小於 ${MIN_PX}px 的字 ${total.small}、對比不夠 ${total.contrast}、頁頂對不上 ${total.top}、總表對不上 ${total.board}` +
      `（數了 ${seen.jobs} 列工作、比了 ${seen.youRows} 列等你的類別、${seen.buttons} 顆會改東西的按鈕）、` +
      `每週內容對不上 ${total.week}（比了 ${seen.week} 項）、挑選欄對不上 ${total.pick}（比了 ${seen.pick} 件）；截圖在 ${rel}`,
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
      selectSmall: count('select', 'small'),
      selectContrast: count('select', 'contrast'),
      ok: findings.filter((f) => f.where === 'ok').length,
    };
    console.log(
      `自我檢查：對比不夠 ${got.contrast} 處、字太小 ${got.small} 處、疊在半透明底上不夠 ${got.overlay} 處、` +
        `下拉字太小 ${got.selectSmall} 處、下拉對比不夠 ${got.selectContrast} 處、合格那段 ${got.ok} 處（前五類都要至少 1，合格那段要 0）`,
    );
    report(findings.filter((f) => f.where === 'ok').map((f) => `合格那段被報了：${f.label} ${f.detail}`));
    return got.contrast > 0 && got.small > 0 && got.overlay > 0 && got.selectSmall > 0 && got.selectContrast > 0 && got.ok === 0;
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
