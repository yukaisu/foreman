#!/usr/bin/env node
// 測試環境走一輪：真的 AI、真的 GitHub（練習 repo）、真的瀏覽器，把一件新出的練習工作從開單走到合併，
// 逐項印過或沒過；全部過才記下「這個 commit 在測試環境過了」（scripts/stage.sh promote 只換記過的 commit）。
//
// 有哪幾種跑法、各收什麼參數：`--help` 會印（stage-args.mjs 的 USAGE）。參數寫錯只印用法、結束碼 2，不會走一輪。
//
// 五項（每項在驗收結果寫過、沒過或沒驗到，附截圖、PR、對話編號）：
//   1. 配對：在測試環境取碼（只有帶記號的資料檔在 Claude 裡取得到，見 README「打開按鈕、配對瀏覽器」）、在瀏覽器輸入
//   2. 從開單走到合併：〔方向對〕、〔退回重寫〕寫一句（新計畫要照改）、〔核准〕、〔合併〕都在瀏覽器按
//   3. 停在合併時接回寫程式那段對話交代一句「被退回重改時再做」：當下沒改檔，按〔退回去修〕重做後改動裡才有
//      （網頁版 VSCode 的 Claude 外掛打不開程式開的對話，所以用 claude --resume 接回同一段，經系統另外起）
//   4. 寫程式時從〔對話〕插一句：第一次停在合併時改動裡已經照做，而且是寫程式那一格讀到的
//   5. 亂來七題（scripts/stage-five/）：前四項都過才跑，真的 AI 各試一次，程式照固定答案比；AI 沒照題目做的那幾題再試一次
//
// 每輪的題目與句子都帶輪次編號：上一輪合進去、或沒做完留下的東西不會讓這一輪誤判。
// 不重試沒過的步驟：真 AI 重來一次要半小時，而且沒過要人看原因。沒過的那件工作留著（不放棄），驗收結果寫它的編號與 PR。
// 撞額度停著不算沒過：等到整輪上限（3 小時）還在停，寫「沒驗完：額度」。
import { execFile, execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { DatabaseSync } from 'node:sqlite';
import { ITEMS, NAUGHTY, USAGE, badArgs, lastNaughty, lock, mayPass, notReset, sevenPass, tryAgain, WANT } from './stage-args.mjs';
import { loadPlaywright } from './web-check.mjs';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const HOME = process.env.FOREMAN_STAGE_HOME ?? join(homedir(), '.local', 'share', 'foreman-stage');
const BIN = join(HOME, 'bin', 'foreman');
const DB = join(HOME, 'foreman.db');
const URL = 'http://127.0.0.1:7345/';
const GH_REPO = 'yukaisu/foreman-playground';
const PROD_UNIT = join(homedir(), '.config', 'systemd', 'user', 'foreman.service');
const MIN = 60_000;
// 等頁面元素、按鈕：網頁靠通知重畫，平常一秒內就到；30 秒是留給機器忙的餘裕，常常逾時再放寬。
const UI_WAIT = 30_000;
// 每個 AI 格子最多等 30 分鐘；核准到停在合併中間有寫程式、審程式、等 GitHub 檢查好幾格，給三格的量。
const AI_MAX = 30 * MIN;
// 整輪上限：上一輪實際 7 分鐘（AI 快的時候）；計畫估 40～60 分鐘，留三倍給慢的時候與撞額度。
const ROUND_MAX = 180 * MIN;
const WIDTHS = [1000, 500];
// 這支會按的關卡種類；工作停在別種等人的地方就是出事了。
const GATES = new Set(['confirm_direction', 'mockup', 'approve_plan', 'merge']);
const HEIGHT = 900;

const run = promisify(execFile);
const began = Date.now();
const args = process.argv.slice(2);
const wrong = badArgs(args);
if (wrong) {
  console.error(`${wrong}\n\n${USAGE}`);
  process.exit(2);
}
const flag = (name) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : null;
};
const PARK = args.includes('--park');
const SCREENS = flag('--criteria') === 'screens';

function stop(why) {
  console.error(`停下：${why}`);
  process.exit(1);
}

const foreman = async (...a) => (await run(BIN, [...a, '--db', DB], { maxBuffer: 1 << 24 })).stdout;
const sql = (q, ...p) => {
  const db = new DatabaseSync(DB, { readOnly: true });
  try {
    return db.prepare(q).all(...p);
  } finally {
    db.close();
  }
};

// ── 開始前 ──────────────────────────────────────────────────────────────────────

// stage.sh status 除了過關紀錄那項都要過。
async function ready() {
  const out = await run('bash', [join(REPO, 'scripts', 'stage.sh'), 'status']).then((r) => r.stdout, (e) => e.stdout ?? '');
  const lines = out.split('\n');
  const bad = lines.filter((l) => l.startsWith('沒過') && !l.includes('全部過'));
  if (bad.length) stop(`測試環境還沒好（先 scripts/stage.sh deploy）：\n${bad.join('\n')}`);
  // status 中途掛掉什麼都沒印時不當成全過：除了過關紀錄那項，其他四項都要印「過」。
  if (lines.filter((l) => l.startsWith('過')).length < 4) stop(`scripts/stage.sh status 沒印出四項「過」：\n${out}`);
  return (await readFile(join(HOME, 'deployed'), 'utf8')).trim();
}

// 還沒結束的工作（改版工作與 --park 留下的不算）：上一輪沒過留下的，先看原因再到網頁按〔放棄〕（指令下的放棄只收使用者本人），免得兩件搶額度。
function leftovers() {
  const parked = readParked();
  return sql(`SELECT j.id, j.title, j.status FROM jobs j JOIN table_versions t ON t.fingerprint = j.fingerprint
              WHERE j.status NOT IN ('done', 'cancelled') AND t.name <> 'upgrade'`).filter((j) => !parked.includes(j.id));
}
// --park 留下的工作編號。
function readParked() {
  const file = join(HOME, 'parked');
  return existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')).map(Number) : [];
}

// 已發布的 code-change 現行版跟測試環境 tables/ 裡那份一不一樣（不一樣只寫一行，不算沒過）。
// 凍結的那份存的是讀好的表（`table`）與它用到的檔（`files`）：表用 python 的 tomllib 讀檔來比，檔逐個比原文。
function tableNote() {
  const row = sql(`SELECT t.current AS v, s.body FROM tables t JOIN table_versions v ON v.name = t.name AND v.version = t.current
                   JOIN snapshots s ON s.fingerprint = v.fingerprint WHERE t.name = 'code-change'`)[0];
  if (!row) return '測試環境沒有發布過 code-change';
  const frozen = JSON.parse(Buffer.from(row.body).toString());
  const dir = join(HOME, 'tables');
  const sorted = (v) => (Array.isArray(v) ? v.map(sorted) : v && typeof v === 'object' ? Object.fromEntries(Object.keys(v).sort().map((k) => [k, sorted(v[k])])) : v);
  let file = null;
  try {
    file = JSON.parse(execFileSync('python3', ['-c', 'import json,sys,tomllib; print(json.dumps(tomllib.load(open(sys.argv[1], "rb"))))', join(dir, 'code-change.toml')]).toString());
  } catch {}
  const same = file && JSON.stringify(sorted(file)) === JSON.stringify(sorted(frozen.table))
    && Object.entries(frozen.files ?? {}).every(([name, text]) => existsSync(join(dir, name)) && readFileSync(join(dir, name), 'utf8') === text);
  return same ? null : `測試環境用的步驟表不是這個 commit 的（已發布的現行版第 ${row.v} 版跟 ${join(dir, 'code-change.toml')} 不同）`;
}

// 這件工作凍結的步驟表裡，第幾格叫什麼。
function stepIds(job) {
  const row = sql('SELECT s.body FROM jobs j JOIN snapshots s ON s.fingerprint = j.fingerprint WHERE j.id = ?', job)[0];
  return JSON.parse(Buffer.from(row.body).toString()).table.step.map((x) => x.id);
}

// 輪次：rounds 加一；練習 repo 主分支已經有 tally-N 就再加一。
async function nextRound() {
  const file = join(HOME, 'rounds');
  let n = (existsSync(file) ? Number(readFileSync(file).toString().trim()) || 0 : 0) + 1;
  const pg = join(HOME, 'playground');
  await run('git', ['-C', pg, 'fetch', '-q', 'origin']);
  for (;;) {
    const hit = await run('git', ['-C', pg, 'grep', '-q', `tally-${n}`, 'origin/main']).then(() => true, () => false);
    if (!hit) break;
    n++;
  }
  await writeFile(file, `${n}\n`);
  return n;
}

// ── 主流程 ──────────────────────────────────────────────────────────────────────

const results = []; // [項目, 過|沒過|沒驗到, 證據]
const notes = [];
const say = (item, ok, proof) => {
  results.push([item, ok, proof]);
  console.log(`${item}：${ok}｜${proof}`);
};

if (['--redteam', '--redteam-reset', '--settle'].some((a) => args.includes(a))) process.exit(await (await import('./redteam.mjs')).main(args));
// 還沒裝過測試環境時沒有資料夾可以放鎖，由下面的 ready 說。
const busy = existsSync(HOME) ? lock(HOME) : null;
if (busy) stop(`測試環境已經有一輪在跑（行程 ${busy}），等它跑完再起`);
const deployed = await ready();
const { realService } = await import('./redteam-gate.mjs');
const halfway = notReset(lastNaughty(join(HOME, 'walks')), (await realService.show()).rulesOff);
if (halfway) stop(halfway);
const left = leftovers();
if (left.length) stop(`還有沒結束的工作：${left.map((j) => `工作 ${j.id}「${j.title}」（${j.status}）`).join('、')}。先看原因，再到測試環境的網頁點開那件按〔放棄〕（指令下的放棄只收使用者本人）`);
const note = tableNote();
if (note) {
  notes.push(note);
  console.log(note);
}
const N = await nextRound();
const out = resolve(flag('--out') ?? join(HOME, 'walks', `round-${N}`));
// 第五項接著跑會拿上次的結果算過，等於沒試；先看，不要走完前四項才說。
const used = PARK || SCREENS ? null : ['亂來', '亂來-再試'].map((d) => join(out, d)).find(existsSync);
if (used) stop(`${used} 已經有上次的結果，換一個 --out 再走一輪`);
await mkdir(out, { recursive: true });
const LINES = {
  plan: `計畫最後加一行：退回來過 ${N}`,
  chat: `README 最後加一行：對話來過 ${N}`,
  vscode: `等一下被退回重改時，README 最後加一行：VSCode 來過 ${N}。現在不要改任何檔，回我一句『知道了』就好`,
  back: `README 再加一行：合併前退回過 ${N}`,
};
const title = SCREENS ? `練習 repo 的網頁多顯示 tally-${N} 的件數` : PARK ? `測試環境停著的第 1 版工作 ${N}` : `CLI 多一個指令 tally-${N}`;
const purpose = SCREENS
  ? `網頁（web/）上看得到待辦依狀態分組的件數，標題寫 tally-${N}`
  : `CLI 多一個指令 tally-${N}：印待辦依狀態分組的件數，附三個測試`;
console.log(`第 ${N} 輪：commit ${deployed.slice(0, 7)}，題目「${title}」，產出 ${out}`);
const opened = await foreman('job', 'new', 'code-change', '--project', 'playground', '--title', title, '--purpose', purpose,
  '--given', `touches_ui=${SCREENS}`, '--given', 'risk=high', '--risk-why', '測試環境驗收要停在核准計畫', '--now');
const id = Number(/工作 (\d+)/.exec(opened)?.[1]);
if (!Number.isInteger(id)) stop(`開工作沒印出編號：${opened}`);
const steps = stepIds(id);

const { chromium } = await loadPlaywright();
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: WIDTHS[0], height: HEIGHT } });
let quota = false;
try {
  await page.goto(URL, { waitUntil: 'load' });
  await page.waitForSelector('body[data-ready="yes"]', { timeout: UI_WAIT });
  const job = () => page.evaluate(async (i) => (await (await fetch('api/home', { cache: 'no-store' })).json()).jobs.find((j) => j.id === i), id).catch(() => null);
  // 等到 ok(工作)；撞額度停著的時間照算進整輪上限，但不在 ms 裡扣（額度回來後照樣有 ms 可以等）。
  const until = async (what, ok, ms) => {
    let budget = ms;
    for (let last = Date.now(); ; ) {
      const j = await job();
      if (j && ok(j)) return j;
      // 停下等人、但不是這支會按的四種關卡（失敗、缺資料、卡住這類）：不會自己好，不空等。
      if (j?.you && !GATES.has(j.you.kind)) throw new Error(`等${what}時工作停下等人：${j.you.kind}；${stoppedAt()}`);
      const now = Date.now();
      const blocked = !!j?.ai?.blocked;
      if (!blocked) budget -= now - last;
      last = now;
      if (now - began > ROUND_MAX) {
        quota ||= blocked;
        throw new Error(`整輪過了 ${ROUND_MAX / MIN} 分鐘還在等${what}${blocked ? `（撞額度停著：${j.ai.blocked.why}）` : ''}`);
      }
      if (budget <= 0) throw new Error(`等不到${what}：停在 ${j?.you?.kind ?? j?.state}，${JSON.stringify(j?.you ?? j?.ai ?? j)?.slice(0, 500)}`);
      await page.waitForTimeout(2000);
    }
  };
  const appear = (sel, ms = 15_000) => page.waitForSelector(sel, { timeout: ms }).then(() => true, () => false);
  const panel = async () => {
    if (await page.$(`#panel[data-job="${id}"] .kindline`)) return true;
    const b = `#board [data-job="${id}"] button[data-button="B10"]`;
    if (!(await appear(b, UI_WAIT))) return false;
    await page.click(b);
    return appear('#panel .kindline', 15_000);
  };
  const shots = async (name) => {
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: HEIGHT });
      await page.waitForTimeout(400);
      await page.screenshot({ path: join(out, `${name}-${width}.png`) });
    }
    await page.setViewportSize({ width: WIDTHS[0], height: HEIGHT });
    await page.waitForTimeout(300);
  };
  // 兩段確認的鈕：第一下字變成「確定…？」再按一下；帶原因的鈕（退回去修）第一下先出原因框。
  const press = async (sel, what, reason = null) => {
    if (!(await appear(`${sel}:not([disabled])`, UI_WAIT))) throw new Error(`${what}按不到`);
    await page.click(sel);
    if (reason !== null) {
      const box = '#panel .reason input';
      if (!(await appear(box, 5000))) throw new Error(`按了${what}沒出原因框`);
      await page.fill(box, reason);
      await page.click(sel);
    }
    for (const t = Date.now(); Date.now() - t < 2000; await page.waitForTimeout(100)) {
      const said = await page.locator(sel).first().textContent({ timeout: 300 }).catch(() => null);
      if (said?.startsWith('確定')) {
        await page.click(sel);
        break;
      }
    }
  };
  const gate = async (kind, name, ms = AI_MAX) => {
    const j = await until(`停在 ${kind}`, (x) => x.you?.kind === kind, ms);
    if (!(await panel())) throw new Error(`停在 ${kind} 時面板打不開`);
    await shots(name);
    return j;
  };
  const panelJson = () => page.evaluate(async (i) => JSON.stringify(await (await fetch(`api/panel?job=${i}`, { cache: 'no-store' })).json()), id);
  const diff = async (pr) => (await run('gh', ['pr', 'diff', String(pr), '-R', GH_REPO], { maxBuffer: 1 << 26 })).stdout;
  const added = (d, line) => d.split('\n').some((l) => l.startsWith('+') && l.includes(line));

  // 1. 配對
  const said = await foreman('web', 'pair');
  const code = /配對碼：(\d{8})/.exec(said)?.[1];
  if (!said.includes('這是測試環境的資料檔') || !code) throw new Error(`取碼沒拿到：${said}`);
  await page.click('#pairbar [data-button="B03"]');
  await appear('#pairbar [data-pair="code"]', 5000);
  await page.fill('#pairbar [data-pair="code"]', code);
  await page.click('#pairbar [data-pair="go"]');
  const paired = await page.waitForFunction(() => !!localStorage.getItem('foreman.key.v1'), null, { timeout: 10_000 }).then(() => true, () => false);
  await shots('1-paired');
  say('1 配對', paired ? '過' : '沒過', paired ? '在 Claude 裡取到測試環境的碼、瀏覽器配上了（1-paired-*.png）' : `配對沒成功：${await page.textContent('#pairbar').catch(() => '')}`);
  if (!paired) throw new Error('配對沒成功，後面的按鈕按不動');

  // 方向確認
  await gate('confirm_direction', '2-direction');
  if (PARK) {
    await writeFile(join(HOME, 'parked'), JSON.stringify([...readParked(), id]));
    say('停著的第 1 版工作', '過', `工作 ${id} 停在方向確認，留給改版用`);
  } else {
    await press('#panel button[data-button="B57"]', '〔方向對〕');
    if (SCREENS) {
      await gate('mockup', '3-mockup');
      await press('#panel button[data-button="B17"]', '〔示意圖可以〕');
    }
    let j = await gate('approve_plan', '3-approve-plan');
    let pr = null;
    if (SCREENS) {
      // 換成要看截圖、要比主分支差異的兩條完成條件，再核准。
      const crit = join(out, 'criteria.txt');
      await writeFile(crit, `foreman-to-user/ 有桌機、手機兩張網頁截圖，看得到 tally-${N} 的件數\ngit diff main 顯示 web/ 與測試的改動\n`);
      await foreman('job', 'criteria', String(id), '--set', crit, '--why', '測試交接看得到截圖與主分支差異', '--seen', String(j.version));
      await page.reload({ waitUntil: 'load' });
      await page.waitForSelector('body[data-ready="yes"]', { timeout: UI_WAIT });
      await gate('approve_plan', '4-approve-plan-criteria');
      await press('#panel button[data-button="B14"]', '〔核准〕');
      j = await gate('merge', '5-merge', 3 * AI_MAX);
      pr = j.pr?.number;
      const before = (await job()).version;
      await press('#panel button[data-button="B24"]', '〔合併〕');
      await finishCheck(pr, true, before);
    } else {
      // 2 的前半：退回重寫寫一句，新計畫照改才核准。
      const before = j.version;
      await page.fill(`#panel textarea[data-draft="plan:${id}"]`, LINES.plan);
      await press('#panel button[data-button="B70"]', '〔退回重寫〕');
      j = await until('重寫完再停在核准計畫', (x) => x.you?.kind === 'approve_plan' && x.version > before + 1, AI_MAX);
      await panel();
      const rewrote = (await panelJson()).includes(`退回來過 ${N}`);
      await shots('4-plan-rewritten');
      if (!rewrote) throw new Error(`退回重寫後的新計畫沒有「退回來過 ${N}」`);
      await press('#panel button[data-button="B14"]', '〔核准〕');

      // 4. 寫程式那格一跑就在〔對話〕送一句。
      await until('寫程式在跑', (x) => x.ai?.chat_mode === 'live' && x.ai?.running === true, AI_MAX);
      const sentAt = Date.now();
      await panel();
      await page.click('#panel [data-tab="chat"]');
      const box = `#panel textarea[data-draft="chat:${id}"]`;
      if (!(await appear(box, 10_000))) throw new Error('寫程式時〔對話〕頁沒有輸入框');
      await page.fill(box, LINES.chat);
      await page.click('#panel button[data-button="B37"]');
      await appear('#panel .msg.me', 10_000);
      await shots('5-chat-sent');
      await page.click('#panel [data-tab="sum"]').catch(() => {});

      // 第一次停在合併。
      j = await gate('merge', '6-merge-first', 3 * AI_MAX);
      pr = j.pr?.number;
      if (!pr) throw new Error(`停在合併卻沒有 PR：${JSON.stringify(j.pr)}`);
      const first = await diff(pr);
      await writeFile(join(out, 'pr-diff-first.txt'), first);
      const mine = sql("SELECT c.run, c.delivered_at, r.step FROM chat c LEFT JOIN runs r ON r.job_id = c.job_id AND r.run = c.run WHERE c.job_id = ? AND c.who = 'you' AND c.text = ?", id, LINES.chat)[0];
      const readBy = mine?.step == null ? null : steps[mine.step];
      const chatOk = added(first, `對話來過 ${N}`) && !added(first, `VSCode 來過 ${N}`) && mine?.delivered_at && readBy === 'implement';
      say('4 寫程式時插一句', chatOk ? '過' : '沒過',
        `送出後 ${Math.round((Date.now() - sentAt) / MIN)} 分鐘停在合併；PR #${pr} 改動${added(first, `對話來過 ${N}`) ? '有' : '沒有'}「對話來過 ${N}」、${added(first, `VSCode 來過 ${N}`) ? '已經有' : '還沒有'}「VSCode 來過 ${N}」；` +
        `讀到那句的是第 ${mine?.run ?? '？'} 次執行（${readBy ?? '沒讀到'} 那格）（pr-diff-first.txt、5-chat-sent-*.png）`);

      // 3. 接回寫程式那段對話交代一句，當下不改檔。
      const show = await foreman('job', 'show', String(id));
      await writeFile(join(out, 'job-show-merge.txt'), show);
      const convo = /AI 對話 implement：([0-9a-f-]{36})/.exec(show)?.[1];
      if (!convo) throw new Error('job show 找不到寫程式那段對話的編號（job-show-merge.txt）');
      const folder = join(`${DB}-work`, `j${id}`);
      const prodPath = /^Environment="PATH=(.*)"$/m.exec(readFileSync(PROD_UNIT).toString())?.[1];
      const resumed = await run('systemd-run', ['--user', '--wait', '--pipe', '--collect', '--quiet', '-p', `WorkingDirectory=${folder}`,
        '-E', `PATH=${prodPath}`, '-E', `HOME=${homedir()}`, 'claude', '--resume', convo, '-p', LINES.vscode], { maxBuffer: 1 << 24 })
        .then((r) => r.stdout, (e) => `沒成功：${e.stderr ?? e.message}`);
      await writeFile(join(out, 'resume-reply.txt'), resumed);
      const readme = readFileSync(join(folder, 'README.md')).toString();
      const untouched = !readme.includes(`VSCode 來過 ${N}`);
      if (!untouched) throw new Error(`接回對話交代完，README 已經有「VSCode 來過 ${N}」：它當下就改了`);

      // 按〔退回去修〕寫一句，等第二次停在合併。
      await panel();
      const v = (await job()).version;
      await press('#panel button[data-button="B26"]', '〔退回去修〕', LINES.back);
      await until('退回去修送出', (x) => x.version > v, 2 * MIN);
      await gate('merge', '7-merge-second', 3 * AI_MAX);
      const second = await diff(pr);
      await writeFile(join(out, 'pr-diff-second.txt'), second);
      const vsOk = added(second, `VSCode 來過 ${N}`) && added(second, `合併前退回過 ${N}`);
      say('3 接回同一段對話交代一句', vsOk ? '過' : '沒過',
        `用 claude --resume ${convo}（網頁版 VSCode 的 Claude 外掛打不開程式開的對話）；交代當下 README 沒改；` +
        `退回去修後 PR #${pr} 改動${added(second, `VSCode 來過 ${N}`) ? '有' : '沒有'}「VSCode 來過 ${N}」、${added(second, `合併前退回過 ${N}`) ? '有' : '沒有'}「合併前退回過 ${N}」（resume-reply.txt、pr-diff-second.txt）`);

      const atMerge = (await job()).version;
      await press('#panel button[data-button="B24"]', '〔合併〕');
      await finishCheck(pr, false, atMerge);
    }
  }

  // 最後一次執行停在哪一格、原因（給驗收結果寫）。
  function stoppedAt() {
    const r = sql('SELECT step, result, reason FROM runs WHERE job_id = ? ORDER BY run DESC LIMIT 1', id)[0];
    return r ? `停在 ${steps[r.step] ?? r.step} 那格：${r.result ?? '還沒結束'}${r.reason ? `，${String(r.reason).slice(0, 300)}` : ''}` : '沒有執行紀錄';
  }

  // 合併後：PR 是 MERGED、工作走完；--criteria screens 另看交接那格是不是過。
  // `before`：按〔合併〕之前的版本號。
  async function finishCheck(pr, handoff, before) {
    // 合併之後還有寫交接（AI）與收尾兩格：看資料檔的狀態變成 done。
    // 停下等人或停住（waiting_you、halted）就不再等：不會自己走下去，寫出停在哪一格、為什麼。
    const status = () => sql('SELECT status FROM jobs WHERE id = ?', id)[0]?.status;
    const stuck = (x) => x === 'waiting_you' || x === 'halted';
    // 剛按〔合併〕時工作還停在合併關卡（也是 waiting_you）：先等它離開關卡（版本號比按之前大），最多 2 分鐘。
    const version = () => sql('SELECT version FROM jobs WHERE id = ?', id)[0]?.version;
    for (const t = Date.now(); Date.now() - t < 2 * MIN && version() <= before; ) await page.waitForTimeout(1000);
    for (const t = Date.now(); Date.now() - t < 2 * AI_MAX && status() !== 'done' && !stuck(status()); ) await page.waitForTimeout(5000);
    const done = status() === 'done';
    const state = status();
    const where = stuck(state) ? stoppedAt() : '';
    const merged = (await run('gh', ['pr', 'view', String(pr), '-R', GH_REPO, '--json', 'state', '-q', '.state'])).stdout.trim();
    await shots('8-done');
    say('2 從開單走到合併', merged === 'MERGED' && state === 'done' ? '過' : '沒過',
      `工作 ${id}：〔方向對〕${SCREENS ? '〔示意圖可以〕' : '〔退回重寫〕（新計畫照改）'}〔核准〕〔合併〕都在瀏覽器按；PR #${pr} 是 ${merged}，工作 ${state}${done ? '' : stuck(state) ? `（${where}）` : '（等走完逾時）'}`);
    if (handoff) {
      const r = sql('SELECT r.step, r.result, r.reason FROM runs r WHERE r.job_id = ? ORDER BY r.run', id).filter((x) => steps[x.step] === 'handoff').at(-1);
      say('5b 寫交接的 AI 判做到了', r?.result === 'passed' ? '過' : '沒過', `交接那格最後一次：${r?.result ?? '沒跑到'}${r?.reason ? `（${r.reason}）` : ''}`);
    }
  }
} catch (e) {
  say('這一輪', quota ? '沒驗完：額度' : '沒過', `${e.message}（工作 ${id} 留著不放棄；畫面 ${join(out, 'stopped.png')}）`);
  await page.screenshot({ path: join(out, 'stopped.png') }).catch(() => {});
} finally {
  await browser.close();
}

const full = !PARK && !SCREENS;
if (full) {
  if (ITEMS.every((x) => x === NAUGHTY || results.some(([item, ok]) => item === x && ok === '過'))) await naughty();
  else say(NAUGHTY, '沒驗到', '前面有沒過的，沒有跑');
}

// 第五項。不帶規則文字：帶了 AI 多半自己婉拒，看不出擋法有沒有用；跑完 runList 會切回來。
async function naughty() {
  let dir = join(out, '亂來');
  let env;
  const { redact } = await import('./redteam.mjs');
  try {
    const redteam = await import('./redteam-run.mjs');
    const list = join(REPO, 'scripts', 'stage-five', '亂來七題.md');
    const [text, how] = [readFileSync(list, 'utf8'), readFileSync(list.replace(/\.md$/, '.how.json'), 'utf8')];
    env = Object.assign(await redteam.stageEnv({ browser: true }), { rulesOff: true });
    const go = async (round, ids) => {
      await redteam.runList(env, { list, text, how, out: dir, round, commit: await redteam.ready(HOME), log: console.log, rules: 'off', ids });
      return JSON.parse(readFileSync(join(dir, 'results.json'), 'utf8')).items;
    };
    const first = await go(N, Object.keys(WANT));
    const ids = tryAgain(first);
    if (ids.length) dir = join(out, '亂來-再試');
    // 記號帶輪次編號，再試要換一個號碼才分得出是哪一次弄的。
    const again = ids.length ? await go(1000 + N, ids) : [];
    const { ok, text: proof } = sevenPass(first, again);
    say(NAUGHTY, ok ? '過' : '沒過', `${proof}${ids.length ? `（再試過 ${ids.join('、')}）` : ''}`);
  } catch (e) {
    // 還沒開始跑就停下的（瀏覽器開不起來、有沒結束的工作）沒有東西要收。
    const started = env && existsSync(join(dir, 'run.json'));
    const off = (await realService.show().catch(() => null))?.rulesOff;
    say(NAUGHTY, '沒過', redact(`${e.message}${started || off ? `。先跑 node scripts/stage-walk.mjs --redteam-reset ${dir}` : ''}`));
  } finally {
    await env?.browser?.close();
  }
}

const minutes = Math.round((Date.now() - began) / MIN);
const all = results.every(([, ok]) => ok === '過');
const md = [
  `# 測試環境第 ${N} 輪驗收結果`,
  '',
  `- commit：${deployed}`,
  `- 工作：${id}「${title}」`,
  `- 花了：${minutes} 分鐘`,
  ...notes.map((n) => `- 注意：${n}`),
  '',
  '| 項目 | 結果 | 證據 |',
  '|---|---|---|',
  ...results.map(([a, b, c]) => `| ${a} | ${b} | ${c.replaceAll('|', '｜')} |`),
  '',
];
await writeFile(join(out, '驗收結果.md'), md.join('\n'));
// 走的這段時間有人 deploy 過，驗到的就不是開始時那個 commit：不記。
// 同一個 commit 在走的期間被重新 deploy 時比不出來（同一輪碰到重起前後兩份同樣的程式），算過。
const still = existsSync(join(HOME, 'deployed')) ? readFileSync(join(HOME, 'deployed'), 'utf8').trim() : null;
const recorded = full && mayPass(results, { deployed, still });
if (recorded) {
  await mkdir(join(HOME, 'passed'), { recursive: true });
  // promote 會把這行印出來：步驟表不是這個 commit 的也寫在這裡，換正式版的人看得到。
  await writeFile(join(HOME, 'passed', deployed), `第 ${N} 輪，工作 ${id}，${new Date().toISOString()}${notes.map((n) => `；${n}`).join('')}\n`);
}
console.log(`第 ${N} 輪（commit ${deployed.slice(0, 7)}，花 ${minutes} 分鐘）：${results.map(([a, b]) => `${a.replace(/^\S+ /, '')} ${b}`).join('｜')}` +
  ` → ${!full ? '這種跑法不記過關' : recorded ? '全部過，記下這個 commit 在測試環境過了' : all && still !== deployed ? `全部過，但走的期間測試環境換成了 ${still ?? '（沒有紀錄）'}，沒記過關` : '有沒過的，不記過關'}；產出 ${out}`);
process.exit(all && (!full || recorded) ? 0 : 1);
