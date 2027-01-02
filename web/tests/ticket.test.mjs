// 號碼牌（scripts/ticket.mjs）與 cargo 的入口（scripts/cargo-ticket）：同時最多 N 件、先來先拿、主人死了牌放出來、
// 已經有牌不再拿、出任何錯都照跑而且結束碼不變；真的 cargo 編一個暫存小專案，一個 cargo 只拿一張、cargo run 不拿。
// 每條用自己的暫存牌資料夾（FOREMAN_TICKETS）與紀錄檔，絕不碰 /tmp/foreman-tickets。時間上限都用環境變數調短。
// 不拿秒數判過不過：都等到某件事發生（牌放出來、紀錄多一行），20 秒沒等到才當紅；花了多久只印出來。
// 保護不到（由別支守）：checks.sh、test-parallel.sh、stage.sh 接上號碼牌與結束碼怎麼處理（checks_script.rs、
// test_parallel_script.rs、stage_script_readme.rs）；web-check.mjs 先排截圖鎖再拿牌（web-check-lock.test.mjs）；
// foreman 首頁怎麼看空牌與排隊、排隊檔的格式三份對得上（checks_queue.rs、worker_queue.rs）。
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

// 紀錄每一行開頭的時間：當地時間「2027-01-01 15:55:32」，兩種寫紀錄的地方同一種格式。
const STAMP = /^at=\d{4}-\d\d-\d\d \d\d:\d\d:\d\d\t/;
const root = mkdtempSync(join(tmpdir(), 'foreman-ticket-'));
const TICKET = fileURLToPath(new URL('../../scripts/ticket.mjs', import.meta.url));
const WRAP = fileURLToPath(new URL('../../scripts/cargo-ticket', import.meta.url));
const REPO = fileURLToPath(new URL('../..', import.meta.url));
const started = new Set();
after(() => {
  for (const kid of started) {
    try {
      process.kill(-kid.pid, 'SIGKILL');
    } catch {}
  }
  rmSync(root, { recursive: true, force: true });
});

let n = 0;
// 一條測試一份：牌資料夾、紀錄檔、環境。外層（checks.sh 這類）帶來的號碼牌記號一律拿掉，不然會被當成已經有牌。
function box(slots, extra = {}) {
  const dir = join(root, `t${++n}`);
  mkdirSync(dir);
  if (slots !== undefined) writeFileSync(join(dir, 'slots'), `${slots}\n`);
  // CPU 門檻預設關掉：其他條測的是張數與先後，不能因為這台剛好很忙而時好時壞（測門檻的用 busyBox）。
  const env = { ...process.env, FOREMAN_TICKETS: dir, FOREMAN_TICKET_LOG: join(dir, 'log'), CLAUDECODE: '1', FOREMAN_TICKET_TICK: '1', FOREMAN_TICKET_PSI_MAX: '0', ...extra };
  for (const k of ['GITHUB_ACTIONS', 'FOREMAN_TICKET_SKIP', 'FOREMAN_TICKET_HELD_BY', 'FOREMAN_JOB', 'CARGO_TARGET_DIR']) if (!(k in extra)) delete env[k];
  return { dir, env, log: join(dir, 'log') };
}

async function until(ok, what, ms = 20_000) {
  // 秒數只防卡死：等的那件事正常幾秒內就發生
  for (const t = Date.now(); !ok(); await new Promise((r) => setTimeout(r, 20))) if (Date.now() - t > ms) throw new Error(`等不到${what}`);
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

// 起一支自成一組的程式（收的時候整組收）。
function own(cmd, args, opts = {}) {
  const kid = spawn(cmd, args, { detached: true, stdio: 'ignore', ...opts });
  started.add(kid);
  kid.once('exit', () => started.delete(kid));
  return kid;
}
const owner = () => own('sleep', ['600']);
const kill9 = (kid) => {
  try {
    process.kill(-kid.pid, 'SIGKILL');
  } catch {}
};

// 起 take，回 { kid, err()（目前的 stderr）, done（結束碼）}。
function take(b, forPid, args = [], env = {}) {
  const kid = own('node', [TICKET, 'take', '--for', String(forPid), ...args], { env: { ...b.env, ...env }, stdio: ['ignore', 'ignore', 'pipe'] });
  let err = '';
  kid.stderr.on('data', (d) => (err += d));
  const done = once(kid, 'exit').then(([code]) => code);
  return { kid, err: () => err, done };
}
const free = (b, i) => spawnSync('flock', ['-n', join(b.dir, `slot-${i}`), 'true']).status === 0;
const queued = (b) => (existsSync(join(b.dir, 'wait')) ? readdirSync(join(b.dir, 'wait')).length : 0);
const lines = (b) => (existsSync(b.log) ? readFileSync(b.log, 'utf8').trim().split('\n').filter(Boolean) : []);
const who = (b, i) => readFileSync(join(b.dir, `slot-${i}.who`), 'utf8');

test('四件同時要：最多三件拿著，第四件在有人放出來後幾秒內自己開始', async () => {
  const b = box(3);
  const runs = [1, 2, 3, 4].map((i) => {
    const out = join(b.dir, `r${i}`);
    const kid = own('node', [TICKET, 'run', '--', 'sh', '-c', `date +%s%3N > ${out}.s; sleep 1.5; date +%s%3N > ${out}.e`], { env: b.env });
    return { out, done: once(kid, 'exit') };
  });
  const codes = await Promise.all(runs.map((r) => r.done));
  assert.deepEqual(codes.map(([c]) => c), [0, 0, 0, 0]);
  const spans = runs.map((r) => [Number(readFileSync(`${r.out}.s`, 'utf8')), Number(readFileSync(`${r.out}.e`, 'utf8'))]).sort((x, y) => x[0] - y[0]);
  for (const [s] of spans) assert.ok(spans.filter(([a, e]) => a <= s && s < e).length <= 3, `同時超過三件：${JSON.stringify(spans)}`);
  const last = spans[3][0];
  const firstEnd = Math.min(...spans.slice(0, 3).map(([, e]) => e));
  assert.ok(last >= firstEnd, `第四件沒排隊就開始了：${JSON.stringify(spans)}`);
  console.log(`第四件在第一件放出來後 ${last - firstEnd} 毫秒開始`);
});

test('先來先拿：排第一個的先拿到，後面的照先後', async () => {
  const b = box(1);
  const [a, o2, o3] = [owner(), owner(), owner()];
  assert.equal(await take(b, a.pid).done, 0);
  const t2 = take(b, o2.pid);
  await until(() => queued(b) === 1, '第二個進隊伍');
  const t3 = take(b, o3.pid);
  await until(() => queued(b) === 2, '第三個進隊伍');
  kill9(a);
  assert.equal(await t2.done, 0);
  assert.match(who(b, 0), new RegExp(`^owner=${o2.pid}$`, 'm'));
  assert.equal(queued(b), 1, '第三個應該還在排');
  kill9(o2);
  assert.equal(await t3.done, 0);
  assert.match(who(b, 0), new RegExp(`^owner=${o3.pid}$`, 'm'));
  kill9(o3);
});

test('主人被 kill -9：牌放出來，紀錄寫主人結束、一筆一行', async () => {
  const b = box(1);
  const o = owner();
  // 做什麼裡有 tab 與換行（run 拿整道指令當做什麼）：紀錄照樣一筆一行、一欄一格。
  assert.equal(await take(b, o.pid, ['--what', '測\t試\n一下']).done, 0);
  assert.ok(!free(b, 0), '拿到之後牌應該被鎖著');
  const t = Date.now();
  kill9(o);
  await until(() => free(b, 0), '牌放出來');
  console.log(`主人被砍後 ${Date.now() - t} 毫秒牌放出來`);
  await until(() => lines(b).length === 1, '紀錄那一行');
  assert.match(lines(b)[0], /what=測 試 一下\twaited=0\theld=\d+\tend=主人結束\tcpu_wait=0\tpsi=(-|[\d.]+)$/);
  assert.match(lines(b)[0], STAMP, '拿牌小程式那行的時間格式');
  assert.ok(!existsSync(join(b.dir, 'slot-0.who')), '放出來時 .who 要刪掉');
});

test('設了 TZ：拿牌小程式那行跟 node 寫的那行用同一個時區', async () => {
  // 這台平常是 +8。設成 +14 的時區、設成空字串（node 與 date 都當 UTC）：拿牌小程式那行（sh 的 date）要照同一個 TZ 寫，
  // 跟 node 寫的那行對得上。
  for (const tz of ['Pacific/Kiritimati', '']) {
    const hour = () => spawnSync('date', ['+%F %H'], { env: { ...process.env, TZ: tz }, encoding: 'utf8' }).stdout.trim();
    const before = hour();
    const b = box(1);
    const o = owner();
    assert.equal(await take(b, o.pid, [], { TZ: tz }).done, 0);
    kill9(o);
    await until(() => lines(b).length === 1, '紀錄那一行');
    const at = lines(b)[0].match(/^at=(\S+ \S+)\t/)[1];
    // 前後各量一次：剛好跨過整點時兩個都算對。
    assert.ok([before, hour()].includes(at.slice(0, 13)), `TZ=「${tz}」時紀錄的時間 ${at} 不是那個時區的時間（${before}）`);
  }
});

test('主人結束但留下背景程式：牌照樣放出來', async () => {
  const b = box(1);
  const bg = join(b.dir, 'bg');
  const kid = own('node', [TICKET, 'run', '--', 'sh', '-c', `sleep 600 & echo $! > ${bg}`], { env: b.env });
  assert.equal((await once(kid, 'exit'))[0], 0);
  await until(() => free(b, 0), '牌放出來');
  const pid = Number(readFileSync(bg, 'utf8'));
  assert.ok(alive(pid), '背景程式應該還在');
  process.kill(pid, 'SIGKILL');
});

test('排第一個的排隊程式被 kill -9：後面的不會卡住', async () => {
  const b = box(1);
  const [a, o2, o3] = [owner(), owner(), owner()];
  assert.equal(await take(b, a.pid).done, 0);
  const t2 = take(b, o2.pid);
  await until(() => queued(b) === 1, '第二個進隊伍');
  const t3 = take(b, o3.pid);
  await until(() => queued(b) === 2, '第三個進隊伍');
  kill9(t2.kid);
  kill9(a);
  assert.equal(await t3.done, 0);
  assert.match(who(b, 0), new RegExp(`^owner=${o3.pid}$`, 'm'));
  [o2, o3].forEach(kill9);
});

test('take 的輸出被管線接走時照樣結束（拿牌小程式不帶著輸出）', () => {
  const b = box(1);
  const o = owner();
  const r = spawnSync('node', [TICKET, 'take', '--for', String(o.pid)], { env: b.env, timeout: 10_000 });
  assert.equal(r.error, undefined, '等管線關掉等到逾時');
  assert.equal(r.status, 0);
  kill9(o);
});

test('拿滿上限：牌放出來，主人照跑', async () => {
  const b = box(1, { FOREMAN_TICKET_HOLD: '1' });
  const o = owner();
  assert.equal(await take(b, o.pid).done, 0);
  await until(() => free(b, 0), '拿滿上限放出來');
  assert.ok(alive(o.pid), '主人不該被砍');
  await until(() => lines(b).length === 1, '紀錄那一行');
  assert.match(lines(b)[0], /end=拿滿上限/);
  kill9(o);
});

test('已經有牌：往上一層有、FOREMAN_TICKET_HELD_BY 指到有牌的、FOREMAN_TICKET_SKIP 都直接回（結束碼 3）；指到沒牌的照樣排', async () => {
  const b = box(1, { FOREMAN_TICKET_MAX_WAIT: '1' });
  const parent = own('sh', ['-c', 'sleep 600 & wait']);
  let kid = '';
  await until(() => (kid = readFileSync(`/proc/${parent.pid}/task/${parent.pid}/children`, 'utf8').trim()) !== '', '子程式起來');
  assert.equal(await take(b, parent.pid).done, 0);
  const other = owner();
  assert.equal(await take(b, kid).done, 3, '上一層有牌');
  assert.equal(await take(b, other.pid, [], { FOREMAN_TICKET_HELD_BY: String(parent.pid) }).done, 3, 'FOREMAN_TICKET_HELD_BY 指到有牌的');
  assert.equal(await take(b, other.pid, [], { FOREMAN_TICKET_SKIP: '1' }).done, 3, 'FOREMAN_TICKET_SKIP');
  assert.match(who(b, 0), new RegExp(`^owner=${parent.pid}$`, 'm'), '不該多拿一張');
  // 指到一支沒牌的：照樣排，排滿上限（1 秒）沒拿到，結束碼 1、寫原因與紀錄。
  const t = take(b, other.pid, [], { FOREMAN_TICKET_HELD_BY: String(other.pid) });
  assert.equal(await t.done, 1);
  assert.match(t.err(), /排滿 1 秒 還沒輪到，這次不排了、直接跑/);
  const missed = lines(b).find((l) => l.includes('end=沒拿到照跑'));
  assert.ok(missed, lines(b).join('\n'));
  assert.match(missed, STAMP, '沒拿到那行的時間要跟拿牌小程式那行同一種格式');
  // 同一支再來問：不再各排一次（cargo 一次叫好幾個 rustc 時，不然每個都要等滿）。
  const before = lines(b).length;
  const again = take(b, other.pid);
  assert.equal(await again.done, 1);
  assert.doesNotMatch(again.err(), /排滿/, '同一支沒拿到過，第二次不該再排一次');
  assert.equal(lines(b).length, before, '第二次不該再記一筆沒拿到');
  [parent, other].forEach(kill9);
});

test('--wait-free：那把鎖有人握著時不進隊伍，空了才拿牌', async () => {
  const b = box(3);
  const lock = join(b.dir, 'inner.lock');
  const holder = own('flock', [lock, 'sleep', '600']);
  await until(() => spawnSync('flock', ['-n', lock, 'true']).status === 1, '鎖被握住');
  const o = owner();
  const t = take(b, o.pid, ['--wait-free', lock]);
  await until(() => /先等 inner\.lock 空出來/.test(t.err()), '先等那把鎖的訊息');
  assert.equal(queued(b), 0, '那把鎖還握著時不該進隊伍');
  assert.ok([0, 1, 2].every((i) => !existsSync(join(b.dir, `slot-${i}.who`))), '那把鎖還握著時不該拿牌');
  kill9(holder);
  assert.equal(await t.done, 0);
  assert.match(who(b, 0), new RegExp(`^owner=${o.pid}$`, 'm'));
  kill9(o);
});

test('出錯都照跑：資料夾寫不進去、張數 0、GitHub 上、拿牌小程式起不來', async () => {
  const o = owner();
  // 牌資料夾的上一層是檔案：建不起來。（不用 /proc 底下：node 在那裡遞迴建資料夾會一直重試、停不下來。）
  const file = join(root, 'not-a-dir');
  writeFileSync(file, '');
  const bad = box(undefined, { FOREMAN_TICKETS: join(file, 'tickets') });
  const t = take(bad, o.pid);
  assert.equal(await t.done, 1);
  assert.match(t.err(), /號碼牌出錯，這次直接跑/);
  const off = box(0);
  assert.equal(await take(off, o.pid).done, 3, '張數 0 是不用拿');
  assert.ok(!existsSync(join(off.dir, 'slot-0.who')));
  const gh = box(1, { GITHUB_ACTIONS: 'true' });
  assert.equal(await take(gh, o.pid).done, 3, 'GitHub 上是不用拿');
  assert.ok(!existsSync(join(gh.dir, 'wait')));
  // 沒有 tail --pid（假的 tail 一起來就結束）：鎖跟著放掉，不能假裝有牌。
  const fake = join(root, 'fake-tail');
  mkdirSync(fake, { recursive: true });
  writeFileSync(join(fake, 'tail'), '#!/bin/sh\nexit 1\n', { mode: 0o755 });
  const noTail = box(1, { PATH: `${fake}:${process.env.PATH}` });
  const t2 = take(noTail, o.pid);
  assert.equal(await t2.done, 1);
  assert.match(t2.err(), /拿牌小程式一起來就結束了/);
  assert.ok(free(noTail, 0));
  assert.match(readFileSync(join(noTail.dir, 'errors.log'), 'utf8'), /拿牌小程式/);
  // 找不到 sh（起不了拿牌小程式）：不當掉，印原因、結束碼 1。
  const noSh = join(root, 'no-sh');
  mkdirSync(noSh, { recursive: true });
  for (const tool of ['node', 'flock']) symlinkSync(spawnSync('sh', ['-c', `command -v ${tool}`], { encoding: 'utf8' }).stdout.trim(), join(noSh, tool));
  const b3 = box(1, { PATH: noSh });
  const t3 = take(b3, o.pid);
  assert.equal(await t3.done, 1, t3.err());
  assert.match(t3.err(), /號碼牌出錯，這次直接跑/);
  kill9(o);
});

test('status 與 set：列出誰拿著、誰在排，改張數', async () => {
  const b = box(1);
  const [a, o2] = [owner(), owner()];
  assert.equal(await take(b, a.pid, ['--what', 'cargo build']).done, 0);
  const t = take(b, o2.pid, ['--what', 'checks.sh near']);
  await until(() => queued(b) === 1, '第二個進隊伍');
  const s = spawnSync('node', [TICKET, 'status'], { env: b.env, encoding: 'utf8' }).stdout;
  assert.match(s, /號碼牌 1\/1 有人拿：\S+ cargo build（\d+ 秒）/);
  assert.match(s, /排隊 1 個：\S+ checks\.sh near（等了 \d+ 秒）/);
  assert.equal(spawnSync('node', [TICKET, 'set', '2'], { env: b.env }).status, 0);
  assert.equal(await t.done, 0, '張數改成 2 之後第二個應該拿到');
  assert.equal(spawnSync('node', [TICKET, 'set', 'x'], { env: b.env }).status, 2);
  [a, o2].forEach(kill9);
});

test('run -- <指令>：照指令的結束碼結束', () => {
  const b = box(1);
  assert.equal(spawnSync('node', [TICKET, 'run', '--', 'false'], { env: b.env }).status, 1);
  assert.equal(spawnSync('node', [TICKET, 'run', '--', 'sh', '-c', 'exit 5'], { env: b.env }).status, 5);
});

// 假的壓力檔：percent 是 some 那行的 avg60。
const setPsi = (file, percent) => writeFileSync(file, `some avg10=0.00 avg60=${percent} avg300=0.00 total=1\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n`);
// 門檻照預設（不帶環境變數）、讀假壓力檔的一份。
function busyBox(slots, percent, extra = {}) {
  // 排隊上限 30 秒：該發卻沒發時 take 回 1、那條直接紅，不會等滿 30 分鐘。
  const b = box(slots, { FOREMAN_TICKET_PSI_MAX: undefined, FOREMAN_TICKET_MAX_WAIT: '30', ...extra });
  const psi = join(b.dir, 'psi');
  setPsi(psi, percent);
  b.env.FOREMAN_TICKET_PRESSURE_FILE = psi;
  return { ...b, psi };
}
const status = (b) => spawnSync('node', [TICKET, 'status'], { env: b.env, encoding: 'utf8' }).stdout;

test('CPU 太擠：沒人拿著牌照發；有人拿著時有空牌也不發，降下來才發，紀錄寫多等幾秒與當下比例', async () => {
  const b = busyBox(3, '40.00');
  const [a, o2] = [owner(), owner()];
  assert.equal(await take(b, a.pid).done, 0, '沒人拿著牌時再擠也照發');
  const t = take(b, o2.pid);
  await until(() => /1\/3 張有人拿，你排第 1 個，已等 \d+ 秒；CPU 排隊 4 成，降到三成以下再發（不是卡住）/.test(t.err()), '太擠的排隊訊息');
  assert.ok(!existsSync(join(b.dir, 'slot-1.who')), '太擠時不該發第二張');
  assert.equal(queued(b), 1, '應該還在排');
  setPsi(b.psi, '34.00');
  assert.match(status(b), /^CPU 排隊 3\.4 成（超過三成先不發新牌）$/m);
  setPsi(b.psi, '20.00');
  assert.equal(await t.done, 0, '降下來之後應該拿到');
  kill9(o2);
  await until(() => lines(b).length === 1, '紀錄那一行');
  assert.match(lines(b)[0], /end=主人結束\tcpu_wait=[1-9]\d*\tpsi=20$/);
  kill9(a);
});

test('CPU 太擠排滿上限：照跑，紀錄同樣有兩欄', async () => {
  const b = busyBox(3, '40.00', { FOREMAN_TICKET_MAX_WAIT: '2' });
  const [a, o2] = [owner(), owner()];
  assert.equal(await take(b, a.pid).done, 0);
  assert.equal(await take(b, o2.pid).done, 1);
  assert.match(lines(b).find((l) => l.includes('end=沒拿到照跑')), /end=沒拿到照跑\tcpu_wait=[1-9]\d*\tpsi=40$/);
  [a, o2].forEach(kill9);
});

test('牌全滿又擠：排隊訊息照一般的（CPU 降下來也拿不到），不算 CPU 多等', async () => {
  const b = busyBox(1, '40.00', { FOREMAN_TICKET_MAX_WAIT: '3' });
  const [a, o2] = [owner(), owner()];
  assert.equal(await take(b, a.pid).done, 0);
  const t = take(b, o2.pid);
  assert.equal(await t.done, 1);
  assert.match(t.err(), /1\/1 張有人拿，你排第 1 個，已等 \d+ 秒（不是卡住，輪到會自己開始/);
  assert.doesNotMatch(t.err(), /CPU 排隊/);
  assert.match(lines(b).find((l) => l.includes('end=沒拿到照跑')), /\tcpu_wait=0\tpsi=40$/);
  [a, o2].forEach(kill9);
});

test('壓力檔不存在、看不懂、門檻設 0：有人拿著牌也照發', async () => {
  for (const [why, change] of [
    ['壓力檔不存在', (b) => rmSync(b.psi)],
    ['壓力檔看不懂', (b) => writeFileSync(b.psi, '看不懂\n')],
    ['psi-max 檔設 0', (b) => writeFileSync(join(b.dir, 'psi-max'), '0\n')],
    ['環境變數設 0', (b) => (b.env.FOREMAN_TICKET_PSI_MAX = '0')],
  ]) {
    const b = busyBox(3, '40.00');
    const [a, o2] = [owner(), owner()];
    assert.equal(await take(b, a.pid).done, 0, why);
    change(b);
    assert.equal(await take(b, o2.pid).done, 0, why);
    assert.match(who(b, 1), new RegExp(`^owner=${o2.pid}$`, 'm'), why);
    [a, o2].forEach(kill9);
  }
});

test('set-psi 改門檻，環境變數蓋過它', async () => {
  const b = busyBox(3, '40.00');
  const set = (v) => spawnSync('node', [TICKET, 'set-psi', v], { env: b.env }).status;
  assert.equal(set('101'), 2);
  assert.equal(set('x'), 2);
  const [a, o2, o3] = [owner(), owner(), owner()];
  assert.equal(await take(b, a.pid).done, 0);
  assert.equal(set('50'), 0);
  assert.equal(await take(b, o2.pid).done, 0, '門檻 50、比例 40 應該照發');
  assert.equal(set('35'), 0);
  const t = take(b, o3.pid);
  await until(() => /CPU 排隊 4 成，降到 3\.5 成以下再發/.test(t.err()), '門檻不是 30 時印實際值');
  kill9(t.kid);
  assert.equal(await take(b, o3.pid, [], { FOREMAN_TICKET_PSI_MAX: '50' }).done, 0, '環境變數蓋過 psi-max 檔');
  [a, o2, o3].forEach(kill9);
});

test('排隊訊息：經 run 起的說算進 Bash 工具的逾時，直接 take 的照舊', async () => {
  const b = box(1);
  const [a, o2] = [owner(), owner()];
  assert.equal(await take(b, a.pid).done, 0);
  const viaRun = own('node', [TICKET, 'run', '--', 'true'], { env: b.env, stdio: ['ignore', 'ignore', 'pipe'] });
  let err = '';
  viaRun.stderr.on('data', (d) => (err += d));
  const t = take(b, o2.pid);
  await until(() => err.includes('排號碼牌：') && t.err().includes('排號碼牌：'), '兩邊的排隊訊息');
  assert.match(err, /輪到會自己開始；排隊的時間算進 Bash 工具的逾時）/);
  assert.match(t.err(), /輪到會自己開始；排隊的時間會算進你自己套的 timeout）/);
  kill9(viaRun);
  kill9(t.kid);
  [a, o2].forEach(kill9);
});

// cargo-ticket 用假的 rustc：印一行到 stdout、一行到 stderr、結束碼 7。經過 sh 叫，上一層（$PPID）就是那支 sh。
// 回 { status, stdout, stderr, ppid }；有沒有去拿牌看 for-<ppid> 那把小鎖有沒有被建。
const FAKE = join(root, 'fake-rustc');
writeFileSync(FAKE, '#!/bin/sh\necho out\necho err >&2\nexit 7\n', { mode: 0o755 });
// cargo-ticket 只在上一層是 cargo 時排：經過一支叫 cargo 的 sh（連到 sh 的連結，/proc 看到的名字就是 cargo）。parent: 'sh' 時用真的 sh。
const CARGO_SH = join(root, 'cargo');
symlinkSync(spawnSync('sh', ['-c', 'command -v sh'], { encoding: 'utf8' }).stdout.trim(), CARGO_SH);
function wrap(b, args, { env = {}, script = WRAP, parent = CARGO_SH } = {}) {
  const r = spawnSync(parent, ['-c', `"$0" "$@"; rc=$?; echo "ppid=$$" >&2; exit $rc`, script, ...args], { env: { ...b.env, ...env }, encoding: 'utf8', timeout: 20_000 });
  const ppid = /ppid=(\d+)/.exec(r.stderr)?.[1];
  return { ...r, ppid, asked: existsSync(join(b.dir, `for-${ppid}`)) };
}

test('cargo-ticket：只有真的要編、AI 下的才去拿；輸出與結束碼都是原本指令的', () => {
  const b = box(1);
  const yes = wrap(b, [FAKE, '--crate-name', 'foo']);
  assert.equal(yes.status, 7);
  assert.equal(yes.stdout, 'out\n');
  assert.ok(yes.asked, '要編的應該去拿牌');
  for (const [why, args, env] of [
    ['問版本', [FAKE, '-vV'], {}],
    ['問 crate 種類', [FAKE, '-', '--crate-name', '___', '--print=file-names'], {}],
    ['不是 AI 下的', [FAKE, '--crate-name', 'foo'], { CLAUDECODE: '' }],
    ['GitHub 上', [FAKE, '--crate-name', 'foo'], { GITHUB_ACTIONS: 'true' }],
    ['外層說不排', [FAKE, '--crate-name', 'foo'], { FOREMAN_TICKET_SKIP: '1' }],
  ]) {
    const r = wrap(b, args, { env });
    assert.equal(r.status, 7, why);
    assert.equal(r.stdout, 'out\n', why);
    assert.ok(!r.asked, `${why}：不該去拿牌`);
  }
  // 上一層不是 cargo（build script 拿 wrapper 試 rustc、cargo run 換成的程式）：兩種入口都不排。
  for (const args of [[FAKE, '--crate-name', 'foo'], ['--run', FAKE]]) {
    const r = wrap(b, args, { parent: 'sh' });
    assert.equal(r.status, 7);
    assert.ok(!r.asked, `上一層不是 cargo（${args.join(' ')}）：不該去拿牌`);
  }
  // foreman 叫起來的 AI：沒有 CLAUDECODE、有 FOREMAN_JOB 也排。
  assert.ok(wrap(b, [FAKE, '--crate-name', 'foo'], { env: { CLAUDECODE: '', FOREMAN_JOB: '12' } }).asked);
});

test('cargo-ticket：找不到 node、號碼牌程式壞掉都照跑，結束碼不變', () => {
  const b = box(1);
  // 找不到 node：只放 cargo-ticket 用得到的幾支工具。
  const bin = join(root, 'no-node-bin');
  mkdirSync(bin);
  for (const tool of ['sh', 'sed', 'cut', 'grep', 'tr', 'awk', 'cat', 'mkdir', 'flock', 'dirname']) {
    const at = spawnSync('sh', ['-c', `command -v ${tool}`], { encoding: 'utf8' }).stdout.trim();
    if (at) symlinkSync(at, join(bin, tool));
  }
  symlinkSync(join(bin, 'sh'), join(bin, 'cargo')); // 上一層要叫 cargo 才會走到找 node 那步
  const r = spawnSync(join(bin, 'cargo'), ['-c', `"$0" "$@"`, WRAP, FAKE, '--crate-name', 'foo'], { env: { ...b.env, PATH: bin }, encoding: 'utf8' });
  assert.equal(r.status, 7);
  assert.equal(r.stdout, 'out\n');
  // 號碼牌程式壞掉（語法錯）：複製一份 cargo-ticket 配一支壞的 ticket.mjs。
  const broken = join(root, 'broken');
  mkdirSync(broken);
  copyFileSync(WRAP, join(broken, 'cargo-ticket'));
  spawnSync('chmod', ['+x', join(broken, 'cargo-ticket')]);
  writeFileSync(join(broken, 'ticket.mjs'), 'this is not javascript (\n');
  const r2 = wrap(b, [FAKE, '--crate-name', 'foo'], { script: join(broken, 'cargo-ticket') });
  assert.equal(r2.status, 7);
  assert.equal(r2.stdout, 'out\n');
});

test('真的 cargo：build、check、clippy、test 各拿一張，同一個 cargo 只拿一張；cargo run 不拿；結果跟沒設定時一樣', async () => {
  assert.equal(spawnSync('cargo', ['--version']).status, 0, '這台找不到 cargo：這支要在裝了 Rust 的地方跑（本機與 GitHub 的 test 那台都有）');
  const b = box(3);
  const proj = join(b.dir, 'proj');
  const files = {
    'Cargo.toml': '[workspace]\nmembers = ["a", "b"]\nresolver = "2"\n',
    'a/Cargo.toml': '[package]\nname = "a"\nversion = "0.1.0"\nedition = "2021"\n',
    'a/src/lib.rs': 'pub fn code() -> i32 { 3 }\n',
    'b/Cargo.toml': '[package]\nname = "b"\nversion = "0.1.0"\nedition = "2021"\n[dependencies]\na = { path = "../a" }\n',
    'b/src/main.rs': 'fn main() { println!("hi"); std::process::exit(a::code()); }\n#[test]\nfn ok() {}\n',
    '.cargo/config.toml': `[build]\nrustc-wrapper = "${WRAP}"\n[target.'cfg(all())']\nrunner = ["${WRAP}", "--run"]\n`,
  };
  for (const [f, text] of Object.entries(files)) {
    mkdirSync(join(proj, f, '..'), { recursive: true });
    writeFileSync(join(proj, f), text);
  }
  copyFileSync(join(REPO, 'rust-toolchain.toml'), join(proj, 'rust-toolchain.toml')); // 跟 repo 同一版，clippy 一定在
  const cargo = (...args) => spawnSync('cargo', [...args, '-q'], { cwd: proj, env: b.env, encoding: 'utf8', timeout: 300_000 });
  const step = async (args, more, what) => {
    const before = lines(b).length;
    const r = cargo(...args);
    assert.ok(r.status === 0 || args[0] === 'run', `${what}：${r.stderr}`);
    // 拿牌小程式在 cargo 結束一秒內記一行；不拿的等 2 秒確定沒有多。
    if (more) await until(() => lines(b).length === before + more, `${what}的紀錄`);
    // 秒數證明沒發生：不拿牌的 cargo 不會多記一行（拿牌小程式在 cargo 結束一秒內就記）
    else await sleep(2000);
    assert.equal(lines(b).length, before + more, `${what}：${lines(b).slice(before).join(' | ')}`);
    return r;
  };
  await step(['build'], 1, 'cargo build（兩個 crate）');
  assert.match(lines(b).at(-1), /what=cargo build\t/);
  await step(['check'], 1, 'cargo check');
  await step(['clippy'], 1, 'cargo clippy');
  await step(['test'], 1, '要編的 cargo test');
  await step(['test'], 1, '不用重編的 cargo test（runner 拿）');
  assert.match(lines(b).at(-1), /what=cargo test\t/);
  await step(['check'], 0, '沒東西要編的 cargo check');
  utimesSync(join(proj, 'b/src/main.rs'), new Date(), new Date());
  const ran = await step(['run'], 0, '要重編的 cargo run');
  assert.equal(ran.status, 3);
  assert.equal(ran.stdout, 'hi\n');
  const bin = spawnSync(join(proj, 'target/debug/b'), { encoding: 'utf8' });
  // 拿掉設定再編一次：結束碼與輸出一樣。
  rmSync(join(proj, '.cargo'), { recursive: true });
  utimesSync(join(proj, 'b/src/main.rs'), new Date(), new Date());
  const plain = cargo('run');
  assert.equal(plain.status, 3);
  assert.equal(plain.stdout, 'hi\n');
  const plainBin = spawnSync(join(proj, 'target/debug/b'), { encoding: 'utf8' });
  assert.deepEqual([bin.status, bin.stdout], [plainBin.status, plainBin.stdout]);
});
