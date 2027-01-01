// 真瀏覽器檢查被中途砍掉時：起的程式與暫存資料夾都收掉、結束碼不是 0（換版時只看結束碼，0 會被當成檢查過了）。
// 正常走完時 drop 也先收掉資料夾裡還在跑的程式再刪。不開瀏覽器。
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { closeQuietly, tempHome } from '../../scripts/web-check.mjs';

const root = mkdtempSync(join(tmpdir(), 'foreman-web-check-crash-'));
after(() => rmSync(root, { recursive: true, force: true }));
const CHECK = new URL('../../scripts/web-check.mjs', import.meta.url).href;

// 假的控制程式：`run` 印網址就睡著；`job new` 平常馬上結束，SLOW_JOB 時也睡著。兩種都記下自己的編號。
// WORKER 時 `run` 先起一支工人，指令列帶著暫存資料夾（$3）：它不是檢查的子程式，要照資料夾才找得到。沒人收的話 60 秒後自己結束，測試紅了也不留東西。
const exe = join(root, 'foreman');
writeFileSync(exe, `#!/bin/sh
echo $$ >> "$PIDS"
if [ "$1" = worker ]; then for i in 1 2 3 4 5 6; do sleep 10; done; exit; fi
if [ "$1" = run ] && [ -n "$WORKER" ]; then "$0" worker "$3" > /dev/null 2>&1 & echo $! >> "$PIDS"; fi
if [ "$1" = run ]; then echo '網頁：http://127.0.0.1:1/'; exec sleep 60; fi
[ -z "$SLOW_JOB" ] || exec sleep 60
`, { mode: 0o755 });

const alive = (pid) => { try { process.kill(pid, 0); return true; } catch { return false; } };
async function until(ok, what) {
  for (const t = Date.now(); !ok(); await new Promise((r) => setTimeout(r, 20))) if (Date.now() - t > 20_000) throw new Error(`等不到${what}`);
}

// 另起一支程式叫 startForeman，送訊號，回結束碼。
async function killed(name, signal, env = {}) {
  const tmp = mkdtempSync(join(root, name));
  const pids = join(root, `${name}.pids`);
  const caller = spawn(process.execPath, ['--input-type=module', '-e', `import { startForeman } from ${JSON.stringify(CHECK)};
    await startForeman(${JSON.stringify(exe)}); console.log('起來了'); setInterval(() => {}, 1000);`], { env: { ...process.env, TMPDIR: tmp, PIDS: pids, ...env }, stdio: ['ignore', 'pipe', 'inherit'] });
  let said = '';
  caller.stdout.on('data', (d) => (said += d));
  await until(() => (env.SLOW_JOB ? existsSync(pids) && readFileSync(pids, 'utf8').trim() : said.includes('起來了')), '假的控制程式起來');
  assert.equal(readdirSync(tmp).length, 1, '暫存資料夾開在指定的地方');
  const exit = once(caller, 'exit');
  caller.kill(signal);
  const [code] = await exit;
  const all = readFileSync(pids, 'utf8').trim().split('\n').map(Number);
  await until(() => !all.some(alive), '起過的程式都結束');
  return { code, left: readdirSync(tmp) };
}

test('收到停止訊號：子程式與暫存資料夾都收掉，結束碼是那個訊號的，不是 0', async () => {
  assert.deepEqual(await killed('term', 'SIGTERM'), { code: 143, left: [] });
  assert.deepEqual(await killed('int', 'SIGINT'), { code: 130, left: [] });
});

test('控制程式另外起的工人也收掉，不會多活幾秒', async () => {
  assert.deepEqual(await killed('worker', 'SIGTERM', { WORKER: '1' }), { code: 143, left: [] });
});

test('還在開第一件工作時被砍也一樣', async () => {
  assert.deepEqual(await killed('early', 'SIGTERM', { SLOW_JOB: '1' }), { code: 143, left: [] });
});

// 走 main()，開瀏覽器前會排隊：鎖與號碼牌都指到自己的暫存資料夾，真的那把被別人握著、真的號碼牌都有人拿時照樣過。
test('配假資料那種（沒開暫存資料夾）被停掉，結束碼也是那個訊號的', async () => {
  const pw = mkdtempSync(join(root, 'pw'));
  writeFileSync(join(pw, 'index.mjs'), "export const chromium = { launch: () => { console.log('launch'); setInterval(() => {}, 1000); return new Promise(() => {}); } };");
  for (const [sig, want] of [['SIGTERM', 143], ['SIGINT', 130]]) {
    const c = spawn(process.execPath, [new URL(CHECK).pathname, '--self-test'], { env: { ...process.env, FOREMAN_PLAYWRIGHT: pw, FOREMAN_BROWSER_LOCK: join(root, 'browser.lock'), FOREMAN_TICKETS: join(root, 'tickets'), FOREMAN_TICKET_LOG: join(root, 'tickets.log'), FOREMAN_TICKET_HELD_BY: '', FOREMAN_TICKET_SKIP: '' }, stdio: ['ignore', 'pipe', 'inherit'] });
    let said = '';
    c.stdout.on('data', (d) => (said += d));
    await until(() => said.includes('launch'), '假瀏覽器');
    const exit = once(c, 'exit');
    c.kill(sig);
    assert.equal((await exit)[0], want);
  }
});

test('控制程式先被砍掉了，收尾照樣走得完、資料夾收掉', { timeout: 20_000 }, async () => {
  const { startForeman } = await import(CHECK);
  const old = [process.env.TMPDIR, process.env.PIDS];
  const tmp = mkdtempSync(join(root, 'gone'));
  Object.assign(process.env, { TMPDIR: tmp, PIDS: join(root, 'gone.pids') });
  const f = await startForeman(exe);
  [process.env.TMPDIR, process.env.PIDS] = [old[0] ?? tmpdir(), old[1] ?? ''];
  f.child.kill('SIGKILL');
  await once(f.child, 'exit');
  await f.stop();
  assert.deepEqual(readdirSync(tmp), []);
});

test('關頁之前先說好還在路上的請求出錯不管', async () => {
  const did = [];
  const page = closeQuietly({ unrouteAll: async (o) => did.push(o.behavior), close: async () => did.push('關') });
  await page.close();
  assert.deepEqual(did, ['ignoreErrors', '關']);
});

test('瀏覽器已經不在時關頁不多丟一個錯，免得蓋掉真正的原因', async () => {
  let closed = 0;
  await closeQuietly({ unrouteAll: async () => { throw new Error('Target page, context or browser has been closed'); }, close: async () => { closed++; } }).close();
  assert.equal(closed, 1);
});

// 電腦不忙時舊寫法也不會誤報，跑整份看不出來，只能看順序。
test('〔送出中〕那段：先攔、按、等攔到、讀停用、放行、收，那一頁走包過的關頁', () => {
  const text = readFileSync(new URL(CHECK), 'utf8');
  const part = text.slice(text.indexOf('async function checkPickerActs'), text.indexOf('async function checkWeekEdits'));
  const at = ['closeQuietly(', "page.route('**/api/press**'", 'await held', '`${card} [data-item=', 'reach(page, () => caught)', 'const open = await', 'release()', 'stopRoutes(page)'].map((s) => part.indexOf(s));
  assert.ok(at.every((n, i) => n > (at[i - 1] ?? -1)), `順序不對或少了：${at}`);
});

test('檢查裡不用會當掉的 page.unroute', () => {
  const text = readFileSync(new URL(CHECK), 'utf8');
  assert.deepEqual(text.match(/\.unroute\(/g), null);
});

test('暫存資料夾只由 tempHome 開：自己開的，被停掉時沒人收', () => {
  const text = readFileSync(new URL(CHECK), 'utf8');
  assert.deepEqual(text.match(/\bmkdtemp(Sync)?\(/g), ['mkdtempSync(']);
});

// 走完收尾時控制程式起的工人可能還在寫（它不是檢查的子程式）：drop 先照資料夾把它收掉再刪，刪完資料夾不會又被寫回來。
// 拿掉 drop 裡收程式那道，等不到工人結束，這支紅。工人寫檔用 touch：`: >` 寫失敗時 sh 自己就結束了，測不到。
test('走完收尾：還在往暫存資料夾寫的工人先收掉，資料夾刪乾淨', async () => {
  const before = process.env.TMPDIR;
  process.env.TMPDIR = root;
  const { dir, drop } = tempHome('foreman-drop-');
  process.env.TMPDIR = before;
  const worker = spawn('sh', ['-c', 'while :; do mkdir -p "$1/outputs/a"; touch "$1/outputs/a/$(date +%N)" 2> /dev/null; done', 'sh', dir], { stdio: 'ignore' });
  await until(() => existsSync(join(dir, 'outputs', 'a')), '工人開始寫');
  await drop();
  try {
    await until(() => worker.exitCode !== null || worker.signalCode !== null, '工人被收掉');
  } finally {
    worker.kill('SIGKILL');
  }
  // 工人已經不在，沒有人會再寫回來。
  assert.equal(existsSync(dir), false, '資料夾又長回來了');
});
