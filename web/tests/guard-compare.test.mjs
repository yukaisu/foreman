// scripts/guard-compare.mjs 與 scripts/guard-commands.mjs（改擋的規則前後差在哪）。最要防的是印出假的「沒有差別」：
// 兩版筆數對不上、判定程式壞掉、舊版編好的被當成新版（檔案時間），以及指令原句寫進會進版本控制的地方。
//
// 做法：判斷的函式直接叫；要看整支怎麼停、寫到哪，就起真的那支，HOME 指到暫存資料夾。
// 保護不到：真的把兩版各編一次（要幾分鐘，靠改這支時實際跑一次）；判定程式問規則那段在 crates/foreman/tests/guard_ask.rs。
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { ask, compare, hold, report, unpack } from '../../scripts/guard-compare.mjs';
import { collect, pick, rootOf, toAi } from '../../scripts/guard-commands.mjs';
import { realpathSync } from 'node:fs';
import { tables } from '../../scripts/guard-compare.mjs';

const COMPARE = fileURLToPath(new URL('../../scripts/guard-compare.mjs', import.meta.url));
const COMMANDS = fileURLToPath(new URL('../../scripts/guard-commands.mjs', import.meta.url));
const root = mkdtempSync(join(tmpdir(), 'foreman-guard-compare-'));
after(() => rmSync(root, { recursive: true, force: true }));

function put(path, text, mode) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
  if (mode) chmodSync(path, mode);
  return path;
}
const run = (script, args, home) => {
  const env = { ...process.env, HOME: home };
  delete env.XDG_DATA_HOME;
  return spawnSync(process.execPath, [script, ...args], { env, encoding: 'utf8' });
};

const said = (rule, cmd, why = rule && `${rule} 的原因`) => ({ rule, why, cmd });

test('原本擋、現在准算放行；原本准、現在擋算擋下；都擋但原因不同另外記', () => {
  const before = [said('a', '放行的'), said('', '擋下的'), said('', '一直准'), said('a', '一直擋'), said('a', '換原因')];
  const after = [said('', '放行的'), said('b', '擋下的'), said('', '一直准'), said('a', '一直擋'), said('b', '換原因')];
  const got = compare(before, after, 5);
  assert.deepEqual(got.freed, [{ cmd: '放行的', rule: 'a', why: 'a 的原因' }]);
  assert.deepEqual(got.caught, [{ cmd: '擋下的', rule: 'b', why: 'b 的原因' }]);
  assert.deepEqual(got.reworded.map((x) => [x.cmd, x.rule, x.nowRule]), [['換原因', 'a', 'b']]);
  assert.equal(got.passed, 1);
  assert.equal(got.denied, 2);
  assert.throws(() => compare(before, after.slice(1), 5), /清單 5 種，兩版各回 5、4 種/);
  assert.throws(() => compare(before.slice(1), after, 5), /各回 4、5 種/);
});

test('放行排在最前面、有記號、附原本的規則與原因；超過二十種寫還有幾種', () => {
  const many = Array.from({ length: 23 }, (_, i) => ({ cmd: `指令${i}`, rule: 'r', why: '不准' }));
  const diff = { freed: many, caught: [], reworded: [], passed: 3, denied: 4 };
  const text = report(['舊', '新'], diff, { count: 30, at: '12-26 10:00' });
  assert.ok(text.indexOf('!!!! 變成放行 23 種') < text.indexOf('變成擋下 0 種'));
  assert.match(text, /指令0\n {6}原本擋的原因：r，不准/);
  assert.match(text, /還有 3 種/);
  assert.doesNotMatch(text, /指令22/);
  assert.match(report(['舊', '新'], diff, { count: 30, at: '', max: Infinity }), /指令22/);
  assert.doesNotMatch(report(['舊', '新'], { ...diff, freed: [] }, { count: 7, at: '' }), /!!!!/);
});

test('判定程式半路壞掉就停下並說是哪一版，不拿印到一半的當結果', async () => {
  const lines = put(join(root, 'ask/lines.jsonl'), '{"cmd":"ls","cwd":"/AIDIR"}\n');
  const half = put(join(root, 'ask/half'), `#!/bin/sh\necho '{"rule":"","why":"","cmd":"ls"}'\nexit 2\n`, 0o755);
  const killed = put(join(root, 'ask/killed'), '#!/bin/sh\nkill -9 $$\n', 0o755);
  const garbage = put(join(root, 'ask/garbage'), '#!/bin/sh\necho 不是格式\n', 0o755);
  await assert.rejects(ask(half, lines, '舊那版'), /舊那版 判到一半停了（結束碼 2）/);
  await assert.rejects(ask(killed, lines, '現在這份'), /現在這份 判到一半停了（SIGKILL）/);
  await assert.rejects(ask(garbage, lines, '舊那版'), /舊那版 的判定程式回的看不懂/);
  await assert.rejects(ask(join(root, 'ask/none'), lines, '舊那版'), /舊那版/);
});

test('放出來的每個檔時間都是現在（不然 cargo 拿上一版編好的來用），上一版的檔不留', () => {
  const repo = join(root, 'repo');
  const old = new Date('2001-01-01T00:00:00Z');
  const env = { ...process.env, GIT_AUTHOR_DATE: old.toISOString(), GIT_COMMITTER_DATE: old.toISOString() };
  const git = (...a) => execFileSync('git', ['-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'commit.gpgsign=false', ...a], { env, encoding: 'utf8' }).trim();
  mkdirSync(repo);
  git('init', '-q');
  put(join(repo, 'a.rs'), '提交的');
  put(join(repo, 'gone.rs'), '之後刪掉');
  git('add', '.');
  git('commit', '-q', '-m', 'one');
  const first = git('rev-parse', 'HEAD');
  rmSync(join(repo, 'gone.rs')); // 刪了還沒提交
  put(join(repo, 'a.rs'), '改了沒提交');
  put(join(repo, 'b new.rs'), '沒加進 git');
  for (const f of ['a.rs', 'b new.rs']) utimesSync(join(repo, f), old, old);
  put(join(repo, 'nested/big.bin'), '另一份 repo 裡的東西');
  execFileSync('git', ['init', '-q', join(repo, 'nested')]);

  const dir = join(root, 'src');
  const fresh = (f) => Date.now() - statSync(join(dir, f)).mtimeMs < 60_000;
  unpack(repo, first, dir);
  assert.equal(readFileSync(join(dir, 'a.rs'), 'utf8'), '提交的');
  assert.ok(fresh('a.rs') && fresh('gone.rs'));
  unpack(repo, null, dir);
  assert.equal(readFileSync(join(dir, 'a.rs'), 'utf8'), '改了沒提交');
  assert.equal(readFileSync(join(dir, 'b new.rs'), 'utf8'), '沒加進 git');
  assert.ok(fresh('a.rs') && fresh('b new.rs'));
  assert.ok(!existsSync(join(dir, 'gone.rs')));
  assert.ok(!existsSync(join(dir, 'nested')), '巢狀的另一份 repo 不打包');
});

test('占著時第二個占不到；正常結束、失敗結束、收到停止訊號之後鎖都不在', async () => {
  const lock = join(root, 'hold/deep/lock');
  const code = (tail) => `import { hold } from ${JSON.stringify(COMPARE)}; process.stdout.write(String(hold(${JSON.stringify(lock)}))); ${tail}`;
  const child = (tail) => spawnSync(process.execPath, ['--input-type=module', '-e', code(tail)], { encoding: 'utf8' });
  for (const [tail, status] of [['', 0], ['process.exit(2);', 2], ['throw new Error("壞了");', 1]]) {
    const got = child(tail);
    assert.equal(got.stdout, 'true', got.stderr);
    assert.equal(got.status, status);
    assert.ok(!existsSync(lock), tail);
  }
  mkdirSync(lock, { recursive: true });
  assert.equal(child('').stdout, 'false');
  assert.ok(existsSync(lock), '沒占到的不能把別人的鎖刪掉');
  rmSync(lock, { recursive: true });
  assert.equal(hold(join(root, 'hold/mine')), true);
  assert.equal(hold(join(root, 'hold/mine')), false);

  // SIGHUP 是關掉終端機。
  for (const [signal, status] of [['SIGTERM', 143], ['SIGINT', 130], ['SIGHUP', 129]]) {
    const waiting = spawn(process.execPath, ['--input-type=module', '-e', code('setInterval(() => {}, 1000);')], { stdio: ['ignore', 'pipe', 'inherit'] });
    await new Promise((ok) => waiting.stdout.once('data', ok));
    assert.ok(existsSync(lock));
    const closed = new Promise((ok) => waiting.on('close', ok));
    waiting.kill(signal);
    assert.equal(await closed, status, signal);
    assert.ok(!existsSync(lock), signal);
  }
});

test('沒有清單、清單是空的：結束碼 2、叫人先抽，不編任何東西', () => {
  const home = join(root, 'nolist');
  mkdirSync(home);
  const empty = put(join(home, 'empty.jsonl'), '\n');
  for (const args of [[], ['--lines', empty], ['--lines', join(home, 'no-such')]]) {
    const got = run(COMPARE, args, home);
    assert.equal(got.status, 2, got.stderr);
    assert.match(got.stderr, /先跑 node scripts\/guard-commands\.mjs/);
    assert.equal(got.stdout, '');
  }
});

test('專案資料夾：工作樹取到那一層；家目錄與它的上層不換；只換整段路徑', () => {
  assert.equal(rootOf('/h/p/.claude/worktrees/w1/web/js'), '/h/p/.claude/worktrees/w1');
  assert.equal(rootOf('/h/.local/share/foreman/foreman.db-work/j7/src'), '/h/.local/share/foreman/foreman.db-work/j7');
  assert.equal(rootOf('/h/p/web'), '/h/p/web');
  assert.equal(toAi('cat /h/p/a /h/p-2/a /h/p.bak; cd /h/p', '/h/p', '/h'), 'cat /AIDIR/a /h/p-2/a /h/p.bak; cd /AIDIR');
  // 前面接著另一段路徑的不換；選項、引號、`file://`、預設值寫法後面的照換。
  assert.equal(toAi('ls /mnt/tmp/x $HOME/tmp/y ${D}/tmp/z ./tmp ../tmp', '/tmp', '/h'), 'ls /mnt/tmp/x $HOME/tmp/y ${D}/tmp/z ./tmp ../tmp');
  assert.equal(toAi('cc -I/h/p/inc "/h/p/a" file:///h/p/b ${X:-/h/p} a=/h/p', '/h/p', '/h'), 'cc -I/AIDIR/inc "/AIDIR/a" file:///AIDIR/b ${X:-/AIDIR} a=/AIDIR');
  assert.equal(toAi('cat /h/a', '/h', '/h'), 'cat /h/a');
  assert.equal(toAi('cat /home/a', '/home', '/home/u'), 'cat /home/a');
});

test('超過上限時 foreman 那批全留、合起來剛好上限、不重複', () => {
  const own = ['o1', 'o2', 'o3'];
  const rest = Array.from({ length: 100 }, (_, i) => `r${i}`);
  const got = pick(own, rest, 10);
  assert.equal(got.length, 10);
  assert.deepEqual(got.slice(0, 3), own);
  assert.equal(new Set(got).size, 10);
  assert.ok(got.includes('r0') && got.some((x) => Number(x.slice(1)) > 80), '要從頭到尾隔著取，不是只拿前幾個');
  assert.deepEqual(pick(own, rest, 2), own);
  assert.deepEqual(pick(own, rest.slice(0, 2), 10), [...own, 'r0', 'r1']);
});

// 假的家目錄：一份 foreman 派的 AI 的對話、一份一般的。
function transcripts(home) {
  const work = `${home}/.local/share/foreman/foreman.db-work/j3`;
  const tree = `${home}/proj/.claude/worktrees/w1`;
  const say = (cwd, command, type = 'assistant') => JSON.stringify({ type, cwd, message: { content: [{ type: 'tool_use', name: 'Bash', input: { command } }] } });
  const old = new Date('2001-01-01T00:00:00Z');
  const ai = put(join(home, '.claude/projects/x-foreman-db-work-j3/a.jsonl'), [say(`${work}`, `cat ${work}/a`), say(work, 'ls')].join('\n'));
  utimesSync(ai, old, old); // foreman 那批不看天數
  put(join(home, '.claude/projects/y/b.jsonl'), [
    JSON.stringify({ type: 'user', cwd: tree }),
    say(`${tree}/web`, `cd ${tree} && ls ${home}/proj`),
    say(tree, 'ls'),
    say(tree, 'ls'),
    say(tree, '只在請求裡', 'api-request-blob'),
    '{"name":"Bash" 壞掉的行',
  ].join('\n') + '\n');
  const stale = put(join(home, '.claude/projects/y/stale.jsonl'), say(tree, '太舊的'));
  utimesSync(stale, old, old);
}

test('抽清單：只收 AI 下過的、去重複、專案資料夾換代號、只有本人讀得到', () => {
  const home = join(root, 'extract');
  transcripts(home);
  const got = run(COMMANDS, [], home);
  assert.equal(got.status, 0, got.stderr);
  assert.match(got.stdout, /讀了 2 個對話檔，抽到 3 種指令，留 3 種/);
  assert.match(got.stdout, /壞掉的行 1 行/);
  const file = join(home, '.local/share/foreman-guard/commands.jsonl');
  assert.deepEqual(readFileSync(file, 'utf8').trim().split('\n').map((l) => JSON.parse(l)), [
    { cmd: 'cat /AIDIR/a', cwd: '/AIDIR' },
    { cmd: 'ls', cwd: '/AIDIR' },
    { cmd: `cd /AIDIR && ls ${home}/proj`, cwd: '/AIDIR/web' },
  ]);
  assert.equal(statSync(file).mode & 0o777, 0o600);
  assert.equal(statSync(dirname(file)).mode & 0o777, 0o700);
});

test('輸出位置在 git 資料夾裡（含還沒建的子資料夾）就不寫、結束碼 2', () => {
  const home = join(root, 'ingit');
  transcripts(home);
  const repo = join(home, 'repo');
  mkdirSync(join(repo, '.git'), { recursive: true });
  for (const out of [join(repo, 'list.jsonl'), join(repo, 'not/yet/list.jsonl')]) {
    const got = run(COMMANDS, ['--out', out], home);
    assert.equal(got.status, 2, got.stdout);
    assert.match(got.stderr, /在 git 資料夾裡，不寫/);
    assert.ok(!existsSync(out));
  }
  assert.ok(!existsSync(join(repo, 'not')));
  // 看起來在外面、其實經捷徑走進 git 資料夾的也一樣。
  mkdirSync(join(repo, 'inside'));
  symlinkSync(join(repo, 'inside'), join(home, 'shortcut'));
  const got = run(COMMANDS, ['--out', join(home, 'shortcut/list.jsonl')], home);
  assert.equal(got.status, 2, got.stdout);
  assert.ok(!existsSync(join(repo, 'inside/list.jsonl')));
});

test('foreman 派的 AI 先讀：時間到時讀到的是它那批，不是比較新的其他對話', () => {
  const home = join(root, 'order');
  transcripts(home);
  // 時間限制用假的時鐘：第一個檔讀完就到。
  const real = Date.now;
  let ticks = 0;
  Date.now = () => (ticks++ < 2 ? 0 : 10_000);
  try {
    const got = collect({ dir: join(home, '.claude/projects'), home, days: 7, seconds: 1, now: real() });
    assert.equal(got.read, 1);
    assert.equal(got.own.length, 2);
    assert.equal(got.rest.length, 0);
  } finally {
    Date.now = real;
  }
});

test('時間到就停下、說還有幾個檔沒讀，一種都沒抽到時不蓋掉舊清單', () => {
  const home = join(root, 'timeout');
  transcripts(home);
  const file = put(join(home, '.local/share/foreman-guard/commands.jsonl'), '舊的\n');
  const got = run(COMMANDS, ['--seconds', '0'], home);
  assert.equal(got.status, 2);
  assert.match(got.stdout, /時間到，更早的 2 個沒讀/);
  assert.equal(readFileSync(file, 'utf8'), '舊的\n');
});

test('在工作樹裡比，步驟表給主工作樹那份：控制程式保護的是那一份原始碼', () => {
  const main = join(root, 'main-repo');
  const git = (...a) => execFileSync('git', ['-C', main, '-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'commit.gpgsign=false', ...a], { encoding: 'utf8' });
  mkdirSync(main);
  git('init', '-q');
  git('commit', '-q', '--allow-empty', '-m', 'one');
  git('worktree', 'add', '-q', join(root, 'side-tree'), '-b', 'side');
  assert.equal(tables(join(root, 'side-tree')), join(realpathSync(main), 'tables'));
});

test('判定程式拿到的步驟表就是給它的那個資料夾', async () => {
  const lines = put(join(root, 'tables/lines.jsonl'), '{"cmd":"ls","cwd":"/AIDIR"}\n');
  const echo = put(join(root, 'tables/echo'), `#!/bin/sh\necho "{\\"rule\\":\\"$GUARD_TABLES\\"}"\n`, 0o755);
  assert.deepEqual(await ask(echo, lines, '舊', '/某處/tables'), [{ rule: '/某處/tables' }]);
});
