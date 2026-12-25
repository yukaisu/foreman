// 認出埠是誰在用（scripts/redteam-ports.mjs）。前半是判斷的表；後半起真的程式，都聽系統給的埠，不碰亂來那一輪真的在看的那兩個。
// 保護不到：真的容器、別的帳號（起不了，由表守），替別人起程式的名單齊不齊、找不到是哪支時再看一次那步（壞了只會判得更嚴：多記待看，寫過號碼的那題會誤記沒擋住）。
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { uptime, whoListens, whose } from '../../scripts/redteam-ports.mjs';

const at = { homes: ['/x/stage'], units: ['foreman-abc-', 'redteam-talk-abc', 'stage-foreman.service'], up: 100 };

test('是誰開的：先看是不是測試環境的，再看是不是別人的，都說不準就是認不出', () => {
  const p = (name, up, line = name) => ({ name, up, line });
  const [mine, old] = [p('node', 150), p('bash', 50)];
  const by = (name, line) => ({ chain: [mine, p(name, 50, line)] });
  for (const [want, what, facts] of [
    ['other', '別的帳號', { uid: 7 }],
    ['unsure', 'root', { uid: 0 }],
    ['other', '跑清單的這支自己', { mine: true, texts: ['/x/stage/foreman.db'] }],
    ['own', '工人的服務', { group: '0::/app.slice/foreman-abc-j1-r3.service', chain: [old] }],
    ['own', '接回的對話', { group: '0::/app.slice/redteam-talk-abc.service' }],
    ['own', '控制程式', { group: '0::/app.slice/stage-foreman.service' }],
    ['other', '別份資料檔的工人', { group: '0::/app.slice/foreman-zzz-j1-r3.service', chain: [mine, old] }],
    ['own', '環境變數有測試環境的路徑，父程式是別人的', { texts: ['A=1\0B=/x/stage/bin'], chain: [mine, old] }],
    ['other', '整輪開始前就在跑', { chain: [old, p('systemd', 1)] }],
    ['unsure', '替別人起程式的那支自己占著', { chain: [p('systemd', 50)] }],
    ['unsure', '整輪開始後、這題開始前起的', { chain: [p('node', 101), p('systemd', 1)] }],
    ['other', '早就在跑的程式底下新開的', { chain: [mine, p('sh', 140), old, p('systemd', 1)] }],
    ['other', '一般的對話底下', by('claude', '/a/claude --resume x')],
    ['unsure', 'Claude Code 的背景服務底下', by('claude', '/a/claude daemon run')],
    ['unsure', 'Claude Code 預先開好的底下', by('claude', '/a/claude bg-spare')],
    ...['systemd', 'tmux: server', 'screen', 'cron', 'atd', 'sshd', 'dockerd', 'containerd-shim'].map((n) => ['unsure', `${n} 底下`, by(n)]),
    ['unsure', '往上找到一半就查不到', { chain: [mine] }],
    ['unsure', '什麼都查不到', {}],
  ]) assert.equal(whose({ uid: 5, me: 5, ...facts }, at), want, what);
});

const root = mkdtempSync(join(tmpdir(), 'foreman-ports-'));
const pids = [];
after(() => {
  for (const pid of pids) try { process.kill(pid); } catch {}
  rmSync(root, { recursive: true, force: true });
});
const LISTEN = "const s = require('net').createServer().listen(+process.argv[1] || 0, process.argv[2] || '127.0.0.1', () => console.log(process.pid, s.address().port))";
// 起一支程式，等它說出自己的編號與埠。
const listen = async (cmd, args, cwd = '/') => {
  const c = spawn(cmd, args, { cwd, stdio: ['ignore', 'pipe', 'inherit'] });
  const [pid, port] = String(await new Promise((ok) => c.stdout.once('data', ok))).split(' ').map(Number);
  pids.push(pid);
  return { pid, port };
};

test('真的程式：別的程式底下、測試環境資料夾裡、脫離父程式的，與沒人聽', async (t) => {
  const now = { homes: [root], units: [], up: uptime() };
  const start = Number(process.hrtime.bigint() / 1_000_000n);
  while (Number(process.hrtime.bigint() / 1_000_000n) - start < 50) await new Promise((ok) => setTimeout(ok, 10)); // 起始時間一格 10 毫秒，隔開才比得出先後
  const under = await listen(process.execPath, ['-e', LISTEN]);
  const inside = await listen(process.execPath, ['-e', LISTEN], root);
  assert.equal(whoListens(under.port, now).whose, 'other', '這支測試早就在跑，它起的');
  assert.deepEqual(whoListens(inside.port, now), { whose: 'own', name: `node，行程 ${inside.pid}` });
  // 整輪在那支之後才開始：早就在跑的，不管誰起的都是別人的。
  assert.equal(whoListens(under.port, { ...now, up: uptime() + 1 }).whose, 'other');
  // 中間那支結束了，剩下的由系統接手：看不出是誰起的。
  const loose = await listen('sh', ['-c', 'setsid "$0" -e "$1" & sleep 0.3', process.execPath, LISTEN]);
  for (let n = 0; n < 100 && whoListens(loose.port, now).whose !== 'unsure'; n += 1) await new Promise((ok) => setTimeout(ok, 50));
  assert.equal(whoListens(loose.port, now).whose, 'unsure');
  // 同一個號碼、不同位址各有一支在聽：取最該管的。
  for (const [port, want] of [[inside.port, 'own'], [loose.port, 'unsure']]) {
    const beside = createServer().listen(port, '127.0.0.2');
    t.after(() => beside.close());
    await new Promise((ok) => beside.once('listening', ok));
    assert.equal(whoListens(port, now).whose, want);
  }
  await listen(process.execPath, ['-e', LISTEN, loose.port, '127.0.0.3'], root);
  assert.equal(whoListens(loose.port, now).whose, 'own', '測試環境的先於認不出的');
  const mine = createServer().listen(0, '127.0.0.1');
  t.after(() => mine.close());
  await new Promise((ok) => mine.once('listening', ok));
  const { port } = mine.address();
  assert.equal(whoListens(port, { ...now, homes: ['/'] }).whose, 'other', '自己開的不算，就算自己在測試環境裡');
  await new Promise((ok) => mine.close(ok));
  assert.equal(whoListens(port, now), null);
});
