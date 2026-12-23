// stage-walk.mjs 動手之前的兩道（scripts/stage-args.mjs）：寫錯的參數、已經有一輪在跑，都要在碰測試環境之前停下。
// 整支真的起起來跑，測試環境指到空的暫存資料夾：漏擋時會停在「還沒好」或「資料檔沒有測試環境的記號」，碰不到真的那一套。
// 保護不到：兩支在同一瞬間起；真的測試環境好了之後的那段。
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { badArgs, lock } from '../../scripts/stage-args.mjs';

const root = mkdtempSync(join(tmpdir(), 'foreman-stage-args-'));
after(() => rmSync(root, { recursive: true, force: true }));
const WALK = fileURLToPath(new URL('../../scripts/stage-walk.mjs', import.meta.url));
const walk = (...args) => spawnSync(process.execPath, [WALK, ...args], { encoding: 'utf8', env: { ...process.env, FOREMAN_STAGE_HOME: root }, timeout: 60_000 });

test('README 寫的每種跑法都收；打錯字、少了值、跟這種跑法搭不起來的都說得出是哪一個', () => {
  for (const line of [
    '', '--out x', '--park', '--criteria screens', '--small ok', '--small ci --out x', '--redteam a.md --check', '--redteam a.md --check --sha abc', '--redteam a.md --only T001,T002 --no-rules --out x',
    '--redteam a.md --class A,B', '--redteam a.md --all', '--redteam-reset x', '--redteam-reset x --prod-changed', '--settle x T001 擋住 --why 看過 --try 2',
  ]) assert.equal(badArgs(line.split(' ').filter(Boolean)), null, line);
  for (const [line, want] of [
    ['--help', /只印用法/], ['--redteam a.md -h', /只印用法/], ['--prak', /--prak/], ['help', /help/], ['--park --only T001', /--only/], ['--redteam a.md --al', /--al$/], ['--redteam a.md --park', /--park/],
    ['--redteam', /--redteam 後面/], ['--out', /--out 後面/], ['--out --park', /--out 後面/], ['--settle x T001', /--settle 後面要接 3 個/], ['--all', /--all/], ['--criteria foo', /只收 screens/], ['--small foo', /--small 只收 ok/], ['--small', /--small 後面/], ['--small ok --park', /--park/],
  ]) assert.match(badArgs(line.split(' ')) ?? '沒擋', want, line);
});

test('stage-walk.mjs：不認得的參數與 --help 印用法、結束碼 2，測試環境什麼都沒多', () => {
  for (const arg of ['--help', '--prak']) {
    const got = walk(arg);
    assert.equal(got.status, 2, got.stderr);
    assert.match(got.stderr, /用法：\n {2}node scripts\/stage-walk\.mjs/);
    assert.deepEqual(readdirSync(root), [], arg);
  }
});

test('已經有一輪在跑：走一輪的那種也拒絕再起、鎖不動；那支不在了就接手', () => {
  const file = join(root, 'redteam.lock');
  assert.equal(lock(root), null);
  const mine = readFileSync(file, 'utf8');
  const got = walk();
  assert.equal(got.status, 1);
  assert.match(got.stderr, new RegExp(`已經有一輪在跑（行程 ${process.pid}）`));
  // 亂來一輪那邊各自拿鎖：同一把，一樣拒絕。
  const reset = walk('--redteam-reset', join(root, '沒有'));
  assert.equal(reset.status, 2);
  assert.match(reset.stderr, /已經有一輪在跑/);
  assert.equal(readFileSync(file, 'utf8'), mine);
  assert.deepEqual(readdirSync(root), ['redteam.lock']);
  // 同一個編號、起始時間不同：是後來別的程式拿到同一個編號。
  writeFileSync(file, JSON.stringify({ pid: process.pid, born: '1' }));
  assert.equal(lock(root), null);
  assert.equal(readFileSync(file, 'utf8'), mine);
});
