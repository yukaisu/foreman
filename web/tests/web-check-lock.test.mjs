// 真瀏覽器檢查這台一次只跑一份（scripts/web-check.mjs 的 takeTurn）：前面有人就排隊、印握著的是誰，放開才開始；
// 外面已經握著、GitHub 上不排；前面卡住改排備用位置；排隊中被停掉收乾淨；拿到鎖的那支起的背景程式不會把鎖帶走。
// 不開真的瀏覽器：假的 playwright 在 launch 印一行就丟錯，子程式自己結束。全用「等到某行字出現」判斷，不拿秒數判過不過。
// 每條用自己的暫存鎖檔（FOREMAN_BROWSER_LOCK）、號碼牌資料夾（FOREMAN_TICKETS）與號碼牌紀錄檔（FOREMAN_TICKET_LOG），絕不碰 /tmp/foreman-browser.lock、/tmp/foreman-tickets。
// 號碼牌（scripts/ticket.mjs）：先拿牌再拿截圖鎖；截圖鎖有人握著時先排截圖鎖，不拿著牌空等；外層有牌不再拿。
// 保護不到：stage.sh promote 替兩份拿鎖、跑完放開（crates/foreman/tests/stage_script_readme.rs 守）；
// 真的瀏覽器、控制程式會不會另外開這個檔（它們不知道這個檔，沒有測）。
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const root = mkdtempSync(join(tmpdir(), 'foreman-web-check-lock-'));
const CHECK = new URL('../../scripts/web-check.mjs', import.meta.url);
const started = new Set();
after(() => {
  for (const kid of started) {
    try {
      process.kill(-kid.pid, 'SIGKILL');
    } catch {}
  }
  rmSync(root, { recursive: true, force: true });
});

const pw = join(root, 'pw');
mkdirSync(pw);
writeFileSync(join(pw, 'index.mjs'), "export const chromium = { launch: async () => { console.log('launch'); throw new Error('假的瀏覽器'); } };\n");

const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};
async function until(ok, what) {
  // 秒數只防卡死：等子程式印出某行字、鎖被放開這些事發生，20 秒沒等到就當紅，不讓整套測試掛著
  for (const t = Date.now(); !ok(); await new Promise((r) => setTimeout(r, 20))) if (Date.now() - t > 20_000) throw new Error(`等不到${what}`);
}
let n = 0;
const freshLock = () => join(root, `l${++n}.lock`);
const free = (lock) => spawnSync('flock', ['-n', lock, 'true']).status === 0;
// 一條一份號碼牌資料夾，張數 slots；紀錄寫在裡面的 log。
const freshTickets = (slots = 3) => {
  const dir = join(root, `k${++n}`);
  mkdirSync(dir);
  writeFileSync(join(dir, 'slots'), `${slots}\n`);
  return dir;
};
const TICKET = new URL('../../scripts/ticket.mjs', import.meta.url).pathname;

// 起一支自成一組的程式（收的時候整組收，不然 flock 底下那支 sleep 還握著鎖）。
function own(cmd, args, opts = {}) {
  const kid = spawn(cmd, args, { detached: true, stdio: 'ignore', ...opts });
  started.add(kid);
  kid.once('exit', () => started.delete(kid));
  return kid;
}
const stop = (kid) => {
  try {
    process.kill(-kid.pid, 'SIGKILL');
  } catch {}
};

// 握著 lock：`flock <lock> sleep 600`，等到別人拿不到才回。回的 pid 是 flock 那支（最上層握著的）。
async function hold(lock) {
  const kid = own('flock', [lock, 'sleep', '600']);
  await until(() => !free(lock), `${lock} 被握住`);
  return kid;
}

// 起 `node scripts/web-check.mjs --self-test`，stdout、stderr 都收進 said。
function check(more) {
  const env = { ...process.env, FOREMAN_PLAYWRIGHT: pw, HOME: root, FOREMAN_BROWSER_TICK: '1', FOREMAN_TICKETS: freshTickets(), FOREMAN_TICKET_TICK: '1', FOREMAN_TICKET_LOG: join(root, 'tickets.log'), ...more };
  for (const k of ['GITHUB_ACTIONS', 'FOREMAN_BROWSER_HELD_BY', 'FOREMAN_BROWSER_STUCK', 'FOREMAN_TICKET_HELD_BY', 'FOREMAN_TICKET_SKIP']) if (!(k in more)) delete env[k];
  const kid = spawn(process.execPath, [CHECK.pathname, '--self-test'], { env, stdio: ['ignore', 'pipe', 'pipe'] });
  started.add(kid);
  const c = { kid, said: '', exit: once(kid, 'exit') };
  kid.stdout.on('data', (d) => (c.said += d));
  kid.stderr.on('data', (d) => (c.said += d));
  c.exit.then(() => started.delete(kid));
  c.until = (text) => until(() => c.said.includes(text), `「${text}」（目前印了：${c.said}）`);
  return c;
}
const writeWho = (lock, pid, since) => writeFileSync(`${lock}.who`, `pid=${pid}\ndir=/某處/foreman-999\nwhat=node scripts/web-check.mjs\nsince=${since}\n`);
const nowS = () => Math.floor(Date.now() / 1000);

test('前面有人握著就排隊、印握著的那支；放開就輪到這一份', async () => {
  const lock = freshLock();
  const h = await hold(lock);
  const c = check({ FOREMAN_BROWSER_LOCK: lock });
  await c.until('截圖檢查排隊');
  await c.until(`程序 ${h.pid}`);
  await c.until('排了');
  assert.ok(!c.said.includes('launch'), '排隊中不能開瀏覽器');
  stop(h);
  await c.until('輪到這一份');
  await c.until('launch');
  await c.exit;
});

test('環境變數說已經握著：只有那支真的握著才直接跑，寫一個沒握著的照樣排', async () => {
  const lock = freshLock();
  const h = await hold(lock);
  const yes = check({ FOREMAN_BROWSER_LOCK: lock, FOREMAN_BROWSER_HELD_BY: String(h.pid) });
  await yes.until('launch');
  await yes.exit;
  assert.ok(!yes.said.includes('排隊'), yes.said);
  const other = own('sleep', ['600']);
  const no = check({ FOREMAN_BROWSER_LOCK: lock, FOREMAN_BROWSER_HELD_BY: String(other.pid) });
  await no.until('截圖檢查排隊');
  assert.ok(!no.said.includes('launch'));
  no.kid.kill('SIGKILL');
  stop(other);
  stop(h);
});

test('前面那份握得比上限久：改排備用位置、拿到就開始，不算失敗', async () => {
  const lock = freshLock();
  const h = await hold(lock);
  writeWho(lock, h.pid, nowS() - 7200);
  const c = check({ FOREMAN_BROWSER_LOCK: lock, FOREMAN_BROWSER_STUCK: '3600' });
  await c.until('改排備用位置');
  await c.until('launch');
  await c.exit;
  assert.ok(!c.said.includes('截圖檢查排隊') && !c.said.includes('  排了'), c.said);
  assert.match(c.said, /前面那份已經握了 2 小時/);
  stop(h);
});

test('前面那份剛拿到（握得不久）：照樣排隊，不走備用位置', async () => {
  const lock = freshLock();
  const h = await hold(lock);
  writeWho(lock, h.pid, nowS());
  const c = check({ FOREMAN_BROWSER_LOCK: lock, FOREMAN_BROWSER_STUCK: '3600' });
  await c.until('截圖檢查排隊');
  await c.until('排了');
  assert.ok(!c.said.includes('備用位置') && !c.said.includes('launch'), c.said);
  c.kid.kill('SIGKILL');
  stop(h);
});

test('卡住期間備用位置已經有人：第三份要等，備用位置放開才開始', async () => {
  const lock = freshLock();
  const h = await hold(lock);
  writeWho(lock, h.pid, nowS() - 7200);
  const second = await hold(`${lock}.over`);
  const c = check({ FOREMAN_BROWSER_LOCK: lock, FOREMAN_BROWSER_STUCK: '3600' });
  await c.until('改排備用位置');
  await c.until('備用位置也有人在用');
  await c.until(`程序 ${second.pid}`);
  assert.ok(!c.said.includes('launch'));
  stop(second);
  await c.until('launch');
  await c.exit;
  stop(h);
});

test('外面已經用 flock 包著這支（沒帶環境變數）：認得是自己握著，直接跑', async () => {
  const lock = freshLock();
  const env = { ...process.env, FOREMAN_BROWSER_LOCK: lock, FOREMAN_PLAYWRIGHT: pw, HOME: root, FOREMAN_BROWSER_TICK: '1', FOREMAN_TICKETS: freshTickets(), FOREMAN_TICKET_LOG: join(root, 'tickets.log') };
  for (const k of ['GITHUB_ACTIONS', 'FOREMAN_BROWSER_HELD_BY', 'FOREMAN_BROWSER_STUCK', 'FOREMAN_TICKET_HELD_BY', 'FOREMAN_TICKET_SKIP']) delete env[k];
  // 秒數只防卡死：認不出外面已經握著時，它會排自己兩小時
  const r = spawnSync('flock', [lock, process.execPath, CHECK.pathname, '--self-test'], { env, encoding: 'utf8', timeout: 20_000 });
  assert.match(r.stdout, /launch/, r.stderr);
  assert.ok(!r.stderr.includes('排隊'), r.stderr);
});

test('排隊那支 flock 被外面停掉：照實說是被停掉，照樣跑', async () => {
  const lock = freshLock();
  const h = await hold(lock);
  const c = check({ FOREMAN_BROWSER_LOCK: lock, FOREMAN_BROWSER_TICK: '600' });
  await c.until('截圖檢查排隊');
  let waiter = null;
  await until(() => (waiter = waiterOf(c.kid.pid)), '排隊那支 flock');
  process.kill(waiter, 'SIGTERM');
  await c.until('排隊那支 flock 被停掉（SIGTERM）');
  await c.until('launch');
  await c.exit;
  stop(h);
});

test('GitHub 上不排', async () => {
  const lock = freshLock();
  const h = await hold(lock);
  const c = check({ FOREMAN_BROWSER_LOCK: lock, GITHUB_ACTIONS: 'true' });
  await c.until('launch');
  await c.exit;
  assert.ok(!c.said.includes('排隊'), c.said);
  stop(h);
});

// 排隊那支 flock 是子程式的子程式：從 /proc 找父程序是它、名字是 flock 的。
function waiterOf(pid) {
  for (const p of readdirSync('/proc').filter((x) => /^\d+$/.test(x))) {
    try {
      const text = readFileSync(`/proc/${p}/stat`, 'utf8');
      const name = text.slice(text.indexOf('(') + 1, text.lastIndexOf(')'));
      if (name === 'flock' && text.slice(text.lastIndexOf(') ') + 2).split(' ')[1] === String(pid)) return Number(p);
    } catch {}
  }
  return null;
}

test('排隊時被停掉：結束碼 143，排隊那支 flock 一起收掉', async () => {
  const lock = freshLock();
  const h = await hold(lock);
  const c = check({ FOREMAN_BROWSER_LOCK: lock, FOREMAN_BROWSER_TICK: '600' });
  await c.until('截圖檢查排隊');
  let waiter = null;
  await until(() => (waiter = waiterOf(c.kid.pid)), '排隊那支 flock');
  c.kid.kill('SIGTERM');
  assert.equal((await c.exit)[0], 143);
  await until(() => !alive(waiter), `排隊那支 flock（${waiter}）結束`);
  assert.ok(!free(lock), '前面那份照樣握著');
  stop(h);
});

test('拿到鎖的那支結束後，它起的背景程式不會把鎖帶走', async () => {
  const lock = freshLock();
  const r = spawnSync(process.execPath, ['--input-type=module', '-e', `import { takeTurn } from ${JSON.stringify(CHECK.href)};
    import { spawn } from 'node:child_process';
    await takeTurn();
    const s = spawn('sleep', ['600'], { detached: true, stdio: 'ignore' });
    s.unref();
    console.log(s.pid);`], { env: { ...process.env, FOREMAN_BROWSER_LOCK: lock, GITHUB_ACTIONS: '', FOREMAN_BROWSER_HELD_BY: '', FOREMAN_TICKETS: freshTickets(), FOREMAN_TICKET_LOG: join(root, 'tickets.log'), FOREMAN_TICKET_HELD_BY: '', FOREMAN_TICKET_SKIP: '' }, encoding: 'utf8' });
  assert.equal(r.status, 0, r.stderr);
  const sleeper = Number(r.stdout.trim());
  try {
    assert.ok(alive(sleeper), '背景那支還在');
    assert.ok(free(lock), '鎖已經放開');
  } finally {
    process.kill(sleeper, 'SIGKILL');
  }
});

test('從 bash 繼承來握著鎖的代號，node 起的背景程式也不會帶走（stage.sh promote 那種）', async () => {
  const lock = freshLock();
  const js = "import { spawn } from 'node:child_process'; const s = spawn('sleep', ['600'], { detached: true, stdio: 'ignore' }); s.unref(); console.log(s.pid);";
  // bash 開代號、上鎖、起 node（node 繼承代號），node 起一支脫離的 sleep 後結束；bash 關代號後看鎖放開了沒。
  const r = spawnSync('bash', ['-c', `exec {fd}>>"$1"; flock "$fd"; "$2" --input-type=module -e "$3"; exec {fd}>&-; flock -n "$1" true && echo 放開了`, 'x', lock, process.execPath, js], { encoding: 'utf8' });
  const [sleeper, said] = r.stdout.trim().split('\n');
  try {
    assert.ok(alive(Number(sleeper)), `背景那支還在：${r.stdout}${r.stderr}`);
    assert.equal(said, '放開了', r.stderr);
  } finally {
    process.kill(Number(sleeper), 'SIGKILL');
  }
});

// 兩把鎖只准先拿本機檢查那把、再拿瀏覽器這把（web-check.mjs 檔頭）：握著瀏覽器那把的程式去拿本機檢查那把會互等。
test('瀏覽器檢查的程式不去拿本機檢查那把鎖', () => {
  const dir = new URL('../../scripts/', import.meta.url);
  const files = readdirSync(dir).filter((f) => /^web-check.*\.mjs$/.test(f));
  assert.ok(files.includes('web-check.mjs'));
  for (const f of files) {
    const code = readFileSync(new URL(f, dir), 'utf8').split('\n').filter((l) => !l.trim().startsWith('//'));
    const bad = code.filter((l) => /foreman-checks\.lock|queue\.sh|FOREMAN_CHECKS_LOCK/.test(l));
    assert.deepEqual(bad, [], f);
  }
});

// 替一支 sleep 拿一張牌，回那支 sleep（砍掉它牌就放出來）。
async function ticketHeld(tickets) {
  const o = own('sleep', ['600']);
  const r = spawnSync(process.execPath, [TICKET, 'take', '--for', String(o.pid)], { env: { ...process.env, FOREMAN_TICKETS: tickets, FOREMAN_TICKET_LOG: join(tickets, 'log'), GITHUB_ACTIONS: '', FOREMAN_TICKET_HELD_BY: '', FOREMAN_TICKET_SKIP: '' } });
  assert.equal(r.status, 0, String(r.stderr));
  return o;
}

test('號碼牌都有人拿：先排號碼牌，拿到才開瀏覽器', async () => {
  const tickets = freshTickets(1);
  const o = await ticketHeld(tickets);
  const c = check({ FOREMAN_BROWSER_LOCK: freshLock(), FOREMAN_TICKETS: tickets });
  await c.until('排號碼牌：1/1 張有人拿');
  assert.ok(!c.said.includes('launch'), '沒拿到牌不能開瀏覽器');
  stop(o);
  await c.until('拿到號碼牌');
  await c.until('launch');
  await c.exit;
});

test('截圖鎖有人握著：先排截圖鎖，不拿著牌空等；輪到才拿牌', async () => {
  const tickets = freshTickets(1);
  const lock = freshLock();
  const h = await hold(lock);
  const c = check({ FOREMAN_BROWSER_LOCK: lock, FOREMAN_TICKETS: tickets, FOREMAN_TICKET_LOG: join(tickets, 'log') });
  await c.until('截圖檢查排隊');
  await c.until('排了');
  assert.ok(!existsSync(join(tickets, 'slot-0.who')), `排截圖鎖時不該拿著牌：${c.said}`);
  assert.ok(!existsSync(join(tickets, 'wait')) || readdirSync(join(tickets, 'wait')).length === 0, '排截圖鎖時不該排號碼牌');
  stop(h);
  await c.until('launch');
  await c.exit;
  await until(() => existsSync(join(tickets, 'log')) && /what=web-check/.test(readFileSync(join(tickets, 'log'), 'utf8')), '拿過牌的紀錄');
});

test('外層已經有牌（FOREMAN_TICKET_HELD_BY 指到牌的主人）：不再拿，直接排截圖鎖', async () => {
  const tickets = freshTickets(1);
  const o = await ticketHeld(tickets);
  const c = check({ FOREMAN_BROWSER_LOCK: freshLock(), FOREMAN_TICKETS: tickets, FOREMAN_TICKET_HELD_BY: String(o.pid) });
  await c.until('launch');
  await c.exit;
  assert.ok(!c.said.includes('排號碼牌'), c.said);
  stop(o);
});
