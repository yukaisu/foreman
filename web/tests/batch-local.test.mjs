// scripts/batch-local.mjs（大檢查在自己的電腦跑：什麼時候跑、在哪個資料夾跑、什麼時候叫人、記 GitHub 用了幾分鐘）。
// 最要防的四種：沒測過的被標成全過；電腦擠或叫兩次時多跑一輪；沒跑起來卻沒人知道；同一個狀態一直叫人。
//
// 做法：判斷的函式直接叫；子指令起真的那支，兩支腳本複製到暫存 repo（另建一個光禿 repo 當 origin），HOME 也換掉。
// PATH 前面放假的 gh、cargo、jq、systemctl；假的 gh 把 GitHub 那邊的樣子記在 world.json，標過的狀態下一次問得到。
// 保護不到：真的 systemd 有沒有照時間叫它、GitHub 真的回的格式變了、git fetch 卡滿 2 分鐘會放棄、這台的 batch-tell 叫不叫得到人（裝好後各試一次，README〈大檢查〉）。
import { after, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { billed, busy, judge, note, slowText } from '../../scripts/batch-local.mjs';
import { BATCH_SIZE, LOOKS, STALE_MIN } from '../../scripts/batch.mjs';

const script = (name) => fileURLToPath(new URL(`../../scripts/${name}`, import.meta.url));
const top = mkdtempSync(join(tmpdir(), 'foreman-batch-local-'));
after(() => rmSync(top, { recursive: true, force: true }));

const HOUR = 3_600_000;
const QUIET = { io: 1, cpu: 10, mem: 80, shm: 40 };
const crowded = (what) => ({ BATCH_MEASURED: JSON.stringify({ ...QUIET, ...what }) });
const nap = (ms) => new Promise((ok) => setTimeout(ok, ms));

// 假的 gh。w.ci 是合併前的小檢查最近成功的幾輪（id 從 1000 起，at 是開工時間、min 是幾分鐘、kind 是哪一種，沒給就是讀不出來），w.ciDown 是只有它查不到，w.prTests 是變數 PR_TESTS；w.down 是連不上；w.noMark 是標不上狀態（w.cutOnNoMark 時標不上之後下一次問也斷一次）；w.cutAfter 是標完結果後斷一次；w.where 是開關；w.private 是不是私人；w.each 是每天那一個工作跑幾分鐘。
const GH = `#!${process.execPath}
const fs = require('node:fs');
const file = process.env.FAKE + '/world.json';
const w = JSON.parse(fs.readFileSync(file, 'utf8'));
const args = process.argv.slice(2);
const path = args.find((a) => /^(repos|graphql)/.test(a));
const field = (k) => args.find((a) => a.startsWith(k + '='))?.slice(k.length + 1);
const say = (x) => console.log(JSON.stringify(x));
if (w.down) { console.error('連不上 api.github.com'); process.exit(1); }
if (path.includes('/statuses/')) {
  if (w.noMark) { if (w.cutOnNoMark) fs.writeFileSync(file, JSON.stringify({ ...w, cut: true })); console.error('HTTP 403'); process.exit(1); }
  w.links = [...(w.links ?? []), field('target_url') ?? null];
  if (w.cutAfter && field('state') !== 'pending') w.cut = true; // 標完結果，下一次問就斷線
  const commit = w.commits.find((c) => c.oid === path.split('/').at(-1));
  commit.status = { context: { state: field('state').toUpperCase(), description: field('description'), targetUrl: null, createdAt: new Date().toISOString() } };
  fs.writeFileSync(file, JSON.stringify(w));
} else if (path === 'graphql') {
  if (w.cut) { fs.writeFileSync(file, JSON.stringify({ ...w, cut: false, cutAfter: false })); console.error('HTTP 502'); process.exit(1); }
  const sha = field('sha');
  say({ data: { repository: sha ? { object: w.commits.find((c) => c.oid === sha) ?? null } : { ref: { target: { history: { nodes: w.commits } } } } } });
} else if (path.includes('/variables')) say({ variables: [...(w.where ? [{ name: 'OTHER', value: 'x' }, { name: 'BATCH_WHERE', value: w.where }] : []), ...(w.prTests ? [{ name: 'PR_TESTS', value: w.prTests }] : [])] });
else if (path.includes('/workflows/ci.yml/runs')) {
  if (w.ciDown) { console.error('HTTP 502'); process.exit(1); }
  say({ workflow_runs: (w.ci ?? []).map((r) => ({ id: r.id, run_started_at: new Date(r.at).toISOString(), html_url: 'u' })) });
} else if (/\\/(runs|jobs)\\/1\\d{3}\\//.test(path)) {
  const r = w.ci.find((x) => path.includes('/' + x.id + '/'));
  fs.appendFileSync(process.env.FAKE + '/read', path + '\\n');
  if (path.endsWith('/logs')) console.log(r.kind ? '這次算：' + r.kind + '\\n過    62.0 秒  foreman/checks_script\\n3 個測試檔：3 過、0 不過；跑了 200 秒\\n---- 測試：過，210 秒' : r.docs ? '這次算：一般改動\\n只改文件，不跑測試' : '舊的');
  else say({ jobs: [{ id: r.id, name: 'rust (1)', conclusion: 'success', started_at: new Date(r.at).toISOString(), completed_at: new Date(r.at + r.min * 60000).toISOString() }] });
}
else if (path.includes('/runs/2/')) say({ conclusion: 'success', started_at: '2027-01-01T00:00:00Z', completed_at: '2027-01-01T09:00:00Z' });
else if (path.includes('/jobs')) say({ conclusion: 'success', started_at: '2027-01-01T00:00:00Z', completed_at: '2027-01-01T00:' + (w.each ?? 10) + ':00Z' });
else if (path.includes('/actions/runs?')) { say({ id: 1, conclusion: 'success' }); say({ id: 2, conclusion: 'skipped' }); }
else say({ private: !!w.private });
`;

const PASS = 'mkdir -p target/checks; echo 全過 > target/checks/result.txt';
let sites = 0;
// 暫存 repo 加假工具。checks 是假的 checks.sh 要做的事，每次被叫會在 ran 記一行「在哪個資料夾、編譯放哪」。
function site(checks = PASS) {
  const dir = join(top, String((sites += 1)));
  const [repo, bin, home] = ['repo', 'bin', 'home'].map((d) => join(dir, d));
  const put = (file, text, mode) => { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, text); if (mode) chmodSync(file, mode); };
  put(join(repo, '.gitignore'), '/target/\n/.claude/worktrees/\n');
  put(join(repo, 'scripts/checks.sh'), `echo "$PWD $CARGO_BUILD_BUILD_DIR" >> "$FAKE/ran"\n${checks}\n`);
  put(join(repo, 'scripts/web-check.mjs'), 'export async function loadPlaywright() {}\n');
  for (const f of ['batch.mjs', 'batch-local.mjs', 'batch-red.mjs']) copyFileSync(script(f), join(repo, 'scripts', f));
  put(join(bin, 'gh'), GH, 0o755);
  for (const tool of ['cargo', 'jq']) put(join(bin, tool), '#!/bin/sh\n', 0o755);
  put(join(bin, 'systemctl'), '#!/bin/sh\necho "$*" >> "$FAKE/systemctl"\n', 0o755);
  const git = (...args) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...args], { cwd: repo, encoding: 'utf8' }).trim();
  git('init', '-q', '-b', 'main');
  git('add', '-A');
  git('commit', '-q', '-m', '第一張');
  execFileSync('git', ['init', '-q', '--bare', join(dir, 'origin.git')]);
  git('remote', 'add', 'origin', join(dir, 'origin.git'));
  git('push', '-q', 'origin', 'main');

  const oid = git('rev-parse', 'HEAD');
  const share = join(home, '.local/share/foreman-batch');
  const env = { ...process.env, PATH: `${bin}:/usr/bin:/bin`, HOME: home, FAKE: dir, BATCH_SHM: dir, ...crowded({}) };
  for (const k of ['XDG_DATA_HOME', 'BATCH_NOW', 'NODE_OPTIONS', 'NODE_TEST_CONTEXT', 'GITHUB_RUN_ID']) delete env[k];
  const read = (file) => (existsSync(file) ? readFileSync(file, 'utf8').trim().split('\n') : []);
  const s = {
    dir, repo, bin, home, share, git, put, oid,
    tree: join(repo, '.claude/worktrees/batch'),
    dirt: join(repo, '.claude/worktrees/batch/x'), // 放了它，專用資料夾就算「有沒提交的改動」
    ran: () => read(join(dir, 'ran')),
    told: () => read(join(dir, 'told')),
    logs: () => (existsSync(join(share, 'logs')) ? readdirSync(join(share, 'logs')) : []),
    // GitHub 那邊現在的樣子：主分支只有一筆，state 沒給就是還沒測過。開關預設是這台。
    world(state, more = {}) {
      const status = state ? { context: { state, description: '紅：測試', targetUrl: null, createdAt: new Date(Date.now() - 1000).toISOString() } } : null;
      writeFileSync(join(dir, 'world.json'), JSON.stringify({ where: 'local', commits: [{ oid, messageHeadline: '第一張', status }], ...more }));
    },
    links: () => JSON.parse(readFileSync(join(dir, 'world.json'), 'utf8')).links,
    saved: () => JSON.parse(readFileSync(join(share, 'state.json'), 'utf8')),
    marked: () => JSON.parse(readFileSync(join(dir, 'world.json'), 'utf8')).commits[0].status?.context,
    // 叫人的那支：把話記進 told。code 不是 0 就是沒叫到。
    teller: (code = 0) => put(join(home, '.config/foreman/batch-tell'), `#!/bin/sh\necho "$1" >> "$FAKE/told"\nexit ${code}\n`, 0o755),
    mayRun: (code) => put(join(home, '.config/foreman/batch-may-run'), `#!/bin/sh\nexit ${code}\n`, 0o755),
    patch: (more) => put(join(share, 'state.json'), JSON.stringify({ ...JSON.parse(readFileSync(join(share, 'state.json'), 'utf8')), ...more })),
    async run(args, vars = {}, during) {
      // 自己一組：整組被叫停（systemd、Ctrl-C）的那支測試要能只停它。
      const child = spawn(process.execPath, [join(s.from ?? repo, 'scripts/batch-local.mjs'), ...args], { cwd: dir, env: { ...env, ...vars }, detached: true });
      let out = '';
      for (const pipe of [child.stdout, child.stderr]) pipe.on('data', (d) => { out += d; });
      const closed = new Promise((ok) => { child.on('close', ok); });
      await during?.(child);
      return { code: await closed, out };
    },
    async ticks(times, vars) {
      const outs = [];
      for (let i = 0; i < times; i += 1) outs.push((await s.run(['tick'], vars)).out);
      return outs;
    },
  };
  return s;
}

test('擠不擠：任一樣超過就不跑，讀不到也不跑', () => {
  assert.equal(busy(QUIET), null);
  assert.equal(busy({ io: 19.9, cpu: 39.9, mem: 35, shm: 20 }), null);
  for (const [bad, word] of [
    [{ io: 20 }, /硬碟忙/], [{ cpu: 40 }, /處理器忙/], [{ mem: 34.9 }, /記憶體只剩 34 GB/], [{ shm: 19.9 }, /shm 只剩 19 GB/],
    [{ io: NaN }, /硬碟/], [{ cpu: NaN }, /處理器/], [{ mem: NaN }, /記憶體/], [{ shm: NaN }, /shm/],
  ]) assert.match(busy({ ...QUIET, ...bad }), word);
});

test('分鐘數：不滿一分鐘算一分鐘，跳過與還沒完的不算', () => {
  const start = Date.parse('2027-01-05T00:00:00Z');
  const job = (seconds, conclusion = 'success') => ({ conclusion, started_at: new Date(start).toISOString(), completed_at: seconds === null ? null : new Date(start + seconds * 1000).toISOString() });
  assert.equal(billed([job(0), job(13), job(61), job(600, 'failure'), job(30, 'skipped'), job(null), { ...job(60), started_at: null }, { ...job(60), started_at: 'x' }]), 1 + 1 + 2 + 10);
});

// 首頁那幾句（狀態檔的 `alerts`，控制程式讀了顯示）。`note` 直接給時間測先後順序。
const T0 = Date.parse('2027-01-05T00:00:00Z');
// state 沒給是還沒測過；hours 是結果標上去的時間，從 T0 起算。
const commit = (name, state, hours = 0, description = '紅：clippy') => ({
  oid: name.repeat(40), messageHeadline: `第 ${name} 張`,
  status: state ? { context: { state, description, createdAt: new Date(T0 + hours * HOUR).toISOString() } } : null,
});

test('首頁那句「沒過」：兩種說明開頭都去掉，太長的只截中間', () => {
  const bare = {};
  note(bare, [commit('a', 'FAILURE', 0, null)], T0); // 人手動在 GitHub 標、沒寫說明
  assert.match(bare.alerts.result, /沒過的是：沒寫是哪一步。/);
  for (const description of ['紅：clippy', '在自己的電腦跑：紅：clippy']) {
    const state = {};
    note(state, [commit('a', 'FAILURE', 0, description)], T0);
    assert.match(state.alerts.result, /跑到 aaaaaaaa 第 a 張 這一版時沒過，.*沒過的是：clippy。/);
  }
  const state = {};
  note(state, [{ ...commit('a', 'FAILURE', 0, `紅：${'錯'.repeat(500)}`), messageHeadline: '長'.repeat(500) }], T0);
  assert.ok(state.alerts.result.includes(` ${'長'.repeat(199)}… 這一版`));
  assert.ok(state.alerts.result.includes(`${'錯'.repeat(199)}…。`));
  assert.ok(state.alerts.result.endsWith('請編輯器裡的 AI 照 README〈大檢查〉修。'));
});

test('舊的那筆在補跑：不拿它下面的舊結果來講', () => {
  // 原本綠、下面是舊的紅：補跑時不能冒出紅的。原本紅、下面是舊的綠：補跑時紅的那句不能收掉。
  for (const [was, below, shown] of [['SUCCESS', 'FAILURE', false], ['FAILURE', 'SUCCESS', true]]) {
    const state = {};
    const older = commit('c', below, -10);
    note(state, [commit('a'), commit('b', was, -1), older], T0);
    const before = state.alerts.result;
    assert.equal(before !== undefined, shown);
    note(state, [commit('a'), commit('b', 'PENDING', 0), older], T0 + 60_000);
    assert.equal(state.alerts.result, before, was);
  }
});

test('首頁那句「沒跑完」：紅了之後在管的那筆沒跑完、已開修正工作，首頁照樣寫編號；它下面的舊綠不算', () => {
  const state = { fix: { sha: 'a'.repeat(40), step: 'job', job: 'C9' } };
  note(state, [commit('a', 'ERROR', 0, '沒跑完：rust (2)'), commit('b', 'SUCCESS', -5)], T0);
  assert.match(state.alerts.result, /^大檢查沒跑完（.*跑到 aaaaaaaa 第 a 張 這一版時沒跑完，.*原因：rust \(2\)。.*已開修正工作 C9 查原因。$/);
  // 沒有在管（人手動叫的沒跑完）：照舊只看最近的結果。
  const bare = {};
  note(bare, [commit('a', 'ERROR', 0, '沒跑完：rust (2)'), commit('b', 'SUCCESS', -5)], T0);
  assert.equal(bare.alerts.result, undefined);
});

test('首頁那句「超過一天沒有新結果」：攢滿件數（或最近一輪紅）才開始算，有新結果重算', () => {
  const state = {};
  const old = commit('a', 'SUCCESS', -72);
  // 沒測過的 n 筆，新的在前。
  const piled = (n) => Array.from({ length: n }, (_, i) => commit(String.fromCharCode(0x4e00 + n - i)));
  const see = (commits, hours) => { note(state, commits, T0 + hours * HOUR); return state.alerts.untested; };
  // 不滿 BATCH_SIZE 件本來就不跑：放多久都不亮，也不開始計時。
  assert.equal(see([...piled(BATCH_SIZE - 1), old], 0), undefined);
  assert.equal(see([...piled(BATCH_SIZE - 1), old], 48), undefined);
  assert.equal(state.untested, undefined);
  assert.equal(see([...piled(BATCH_SIZE), old], 50), undefined); // 剛滿：從這一刻算
  assert.equal(see([...piled(BATCH_SIZE), old], 74), undefined);
  const text = see([...piled(BATCH_SIZE), old], 74.1);
  assert.match(text, /^大檢查超過一天沒有新結果，.*node scripts\/batch\.mjs status/);
  assert.equal(see([...piled(BATCH_SIZE + 1), old], 80), text);
  // 有結果的那筆在補跑、或掉出最近 100 筆：時間沒有變晚，不算新結果。
  assert.equal(see([...piled(BATCH_SIZE), commit('a', 'PENDING', 81)], 81), text);
  assert.equal(see(piled(BATCH_SIZE), 82), text);
  assert.equal(see([...piled(BATCH_SIZE), commit('b', 'ERROR', 83), old], 83), text); // 沒跑完不是結果
  assert.equal(see([commit('c'), commit('b', 'SUCCESS', 84), old], 84), undefined);
  // 最近一輪紅的：下一件合進來就該跑，一件就開始算。
  assert.equal(see([commit('d'), commit('c', 'FAILURE', 85), old], 85), undefined);
  assert.equal(see([commit('d'), commit('c', 'FAILURE', 85), old], 109), undefined);
  assert.ok(see([commit('d'), commit('c', 'FAILURE', 85), old], 109.1));
  assert.equal(see([commit('d', 'FAILURE', 110), old], 110), undefined);
  assert.equal(state.untested, undefined);
});

test('小檢查變慢：同一類連續 5 輪超過才亮、有一輪回到目標內就收；字不變；讀不出時間也會說', () => {
  const now = Date.parse('2026-12-30T02:20:00Z');
  const web = (...mins) => mins.map((min) => ({ kind: '只改網頁', min, slow: '測試：checks_script 62 秒、stage_script_readme 48 秒' }));
  const rest = (...mins) => mins.map((min) => ({ kind: '一般改動', min, slow: 'clippy（90 秒）' }));
  const lost = (n) => Array(n).fill({ kind: null });
  const say = (rounds, lit) => slowText(judge(rounds, lit, now));
  const WEB = '只改網頁的最近 5 輪都超過目標 3 分鐘（12/30 10:20 量到中位數 4.2 分鐘），主要慢在測試：checks_script 62 秒、stage_script_readme 48 秒。';
  const LOOK = '請編輯器裡的 AI 在 foreman 資料夾跑 node scripts/batch.mjs ci 看每一輪。';
  const five = web(4.2, 3.9, 9, 4.1, 5);
  assert.equal(say(five), `合併前的小檢查變慢了：${WEB}${LOOK}`);
  assert.equal(say(web(1, 4, 4, 4, 4)), undefined); // 才 4 輪
  assert.equal(say(web(4, 4, 4, 4)), undefined);
  assert.equal(say(web(4, 4, 4, 3, 4, 4)), undefined); // 剛好等於目標算回到目標內，前後不能連起來算
  assert.equal(say([...web(4, 4), ...rest(1), ...web(4, 4, 4)]).includes('只改網頁'), true); // 中間夾別類的不打斷
  assert.equal(say(rest(5.9, 6, 5, 4, 3)), undefined); // 一般改動看自己的目標
  // 亮著時分鐘數不跟著變；有一輪回到目標內就收。
  const lit = judge(five, {}, now);
  assert.deepEqual(judge([...five, ...web(8, 8)], lit, now + 9 * HOUR), lit);
  assert.equal(say([...five, ...web(2.9)], lit), undefined);
  assert.equal(say([...five, ...rest(2)], lit), `合併前的小檢查變慢了：${WEB}${LOOK}`); // 別類變快不算它的
  // 兩類都亮接成一則。
  const both = say([...five, ...rest(7, 7, 7, 7, 7)]);
  assert.equal(both, `合併前的小檢查變慢了：${WEB}一般改動的最近 5 輪都超過目標 6 分鐘（12/30 10:20 量到中位數 7.0 分鐘），主要慢在clippy（90 秒）。${LOOK}`);
  // 讀不出時間。
  assert.equal(say(lost(4)), undefined);
  assert.match(say([...five, ...lost(5)], lit), /^讀不到合併前的小檢查花多久：最近 5 輪都讀不出時間/);
  const blind = judge(lost(5), {}, now);
  assert.equal(say([...lost(5), ...web(2)], blind), undefined);
});

// 每支測試各有自己的暫存 repo，同時跑不會互相影響。
describe('起真的那支', { concurrency: 4 }, () => {
  test('tick：開關在這台、電腦有空、攢滿 BATCH_SIZE 件或上一輪紅了才跑；在專用資料夾跑，編譯放記憶體、跑完刪掉', async () => {
    const s = site();
    s.world(undefined, { where: undefined });
    let r = await s.run(['tick']);
    assert.equal(r.code, 0, r.out);
    assert.match(r.out, /開關在 GitHub/);

    s.world();
    r = await s.run(['tick'], crowded({ io: 50 }));
    assert.match(r.out, /還沒跑：硬碟忙/);
    s.mayRun(1);
    assert.match((await s.run(['tick'])).out, /batch-may-run 說先不要/);
    assert.deepEqual([s.ran(), s.marked()], [[], undefined]);

    s.mayRun(0);
    r = await s.run(['tick']);
    assert.equal(r.code, 0, r.out);
    const build = join(s.dir, 'foreman-batch-build');
    assert.deepEqual(s.ran(), [`${s.tree} ${build}`], r.out);
    assert.equal(existsSync(build), false);
    assert.equal(s.marked().description, '在自己的電腦跑：全過');
    assert.equal(s.git('status', '--porcelain'), '');

    // 件數跟 full.yml 同一條判斷：最新那筆（真的那筆）往下數到有結果的，不滿不跑、不管隔多久；剛好滿、上一輪紅了就跑。
    const fake = (n, status) => ({ oid: `${n}`.padStart(40, 'f'), messageHeadline: `第 ${n} 張`, status: status ? { context: { state: status, description: '紅：測試', targetUrl: null, createdAt: new Date(Date.now() - 1000).toISOString() } } : null });
    const piled = (n, last) => s.world(undefined, { commits: [{ oid: s.oid, messageHeadline: '第一張', status: null }, ...Array.from({ length: n - 1 }, (_, i) => fake(i + 2)), fake(99, last)] });
    piled(BATCH_SIZE - 1, 'SUCCESS');
    r = await s.run(['tick']);
    assert.match(r.out, new RegExp(`不用跑：上一輪之後又合了 ${BATCH_SIZE - 1} 件，滿 ${BATCH_SIZE} 件才跑`));
    s.patch({ began: 0 }); // 拿掉間隔也一樣：不看時間
    assert.match((await s.run(['tick'])).out, /不用跑：上一輪之後/);
    assert.equal(s.ran().length, 1);
    piled(BATCH_SIZE, 'SUCCESS');
    await s.run(['tick']);
    assert.equal(s.ran().length, 2);
    piled(1, 'FAILURE');
    await s.run(['tick']);
    assert.equal(s.ran().length, 3);
  });

  test('跑過的那筆不馬上再跑：跑完查不到 GitHub、跑到一半整組被砍（「在跑」還沒過期）、人用 round 跑過', async () => {
    const wait = async (s, how) => {
      assert.match((await s.run(['tick'])).out, /不用跑：最新一筆(已經全過|正在跑)/, how);
      assert.equal(s.ran().length, 1, how);
    };
    const cut = site();
    cut.world(undefined, { cutAfter: true });
    const r = await cut.run(['tick']);
    assert.equal(r.code, 2, r.out);
    await wait(cut, '跑完斷線');

    const hand = site();
    hand.world();
    await hand.run(['round']);
    await wait(hand, 'round');

    const killed = site('echo 起 >> "$FAKE/up"; for i in $(seq 600); do sleep 0.1; done');
    killed.world();
    await killed.run(['tick'], {}, async (child) => {
      for (let i = 0; i < 1200 && !existsSync(join(killed.dir, 'up')); i += 1) await nap(25);
      process.kill(-child.pid, 'SIGKILL');
    });
    await wait(killed, '整組被砍');
  });

  test('狀態檔原本是一份清單，跑到一半整組被砍：開跑的時間照樣記得住', async () => {
    const s = site('echo 起 >> "$FAKE/up"; for i in $(seq 600); do sleep 0.1; done');
    s.world();
    s.put(join(s.share, 'state.json'), '[]');
    await s.run(['tick'], {}, async (child) => {
      for (let i = 0; i < 1200 && !existsSync(join(s.dir, 'up')); i += 1) await nap(25);
      process.kill(-child.pid, 'SIGKILL');
    });
    assert.equal(typeof s.saved().began, 'number');
  });

  test('沒開始測的不算上一輪：round 碰到已經綠的、資料夾髒，與定時還在 git fetch 時被叫停', async () => {
    const s = site();
    s.world('SUCCESS');
    await s.run(['round']);
    writeFileSync(s.dirt, '');
    s.world();
    await s.run(['round']);
    rmSync(s.dirt);
    assert.equal(existsSync(join(s.share, 'state.json')), false);
    const slow = join(s.dir, 'slow');
    s.put(join(slow, 'git'), '#!/bin/sh\ncase "$*" in *fetch*) echo 卡 >> "$FAKE/stuck"; exec sleep 60 ;; esac\nexec /usr/bin/git "$@"\n', 0o755);
    await s.run(['tick'], { PATH: `${slow}:${s.bin}:/usr/bin:/bin` }, async (child) => {
      for (let i = 0; i < 1200 && !existsSync(join(s.dir, 'stuck')); i += 1) await nap(25);
      process.kill(-child.pid, 'SIGTERM');
    });
    assert.deepEqual(s.ran(), []);
    await s.run(['tick']);
    assert.equal(s.ran().length, 1);
  });

  test('真的開始測過（就算沒跑完），等多久與沒跑起來幾次就重新算', async () => {
    for (const how of ['tick', 'round']) {
      const s = site('exit 1');
      s.world();
      await s.run(['tick'], crowded({ io: 50 }));
      s.patch({ waiting: Date.now() - 9 * HOUR, late: true, failed: 2, stuck: true });
      await s.run([how]);
      assert.equal(s.marked().state, 'ERROR');
      assert.doesNotMatch(JSON.stringify(s.saved()), /waiting|late|failed|stuck/, how);
    }
  });

  test('狀態檔讀不懂就當空的；等待的開頭比現在還晚（時鐘調過）從現在重新算', async () => {
    const s = site();
    for (const bad of ['{', 'null', '5', '[]']) {
      s.world('SUCCESS');
      s.put(join(s.share, 'state.json'), bad);
      assert.equal((await s.run(['tick'])).code, 0, bad);
      assert.match(s.saved().note, /不用跑/, bad);
    }
    s.world();
    s.patch({ waiting: Date.now() + 48 * HOUR });
    await s.run(['tick'], crowded({ io: 50 }));
    assert.ok(s.saved().waiting <= Date.now());
  });

  test('開關不分大小寫；切到 GitHub 時，等多久與叫過沒重新算', async () => {
    const s = site();
    s.teller();
    s.world(undefined, { where: 'Local' });
    await s.run(['tick']);
    assert.equal(s.ran().length, 1);
    s.patch({ began: 0, waiting: 1, late: true, failed: 2, stuck: true });
    s.world(undefined, { where: 'github' });
    await s.run(['tick']);
    assert.doesNotMatch(JSON.stringify(s.saved()), /waiting|late|failed|stuck/);
  });

  test('主分支有新的一筆：抓得到、切得過去，跑的是新的那筆', async () => {
    const s = site();
    s.world();
    await s.run(['tick']);
    const other = join(s.dir, 'clone');
    s.git('clone', '-q', '-b', 'main', join(s.dir, 'origin.git'), other);
    s.git('-C', other, 'commit', '-q', '--allow-empty', '-m', '第二張');
    s.git('-C', other, 'push', '-q', 'origin', 'HEAD:main');
    const next = s.git('-C', other, 'rev-parse', 'HEAD');
    s.world(undefined, { commits: [{ oid: next, messageHeadline: '第二張', status: null }] });
    const r = await s.run(['round']);
    assert.equal(s.marked()?.state, 'SUCCESS', r.out);
    assert.equal(s.git('-C', s.tree, 'rev-parse', 'HEAD'), next);
  });

  test('專用資料夾刪到一半、裡面沒有 .git：停下，主資料夾的分支不能被切走；換成捷徑也停', async () => {
    const s = site();
    s.world();
    mkdirSync(join(s.tree, 'target'), { recursive: true });
    const halts = async () => {
      const r = await s.run(['tick']);
      assert.match(r.out, /不是完整的工作樹/);
      assert.match(r.out, /沒跑起來/);
      assert.equal(s.git('rev-parse', '--abbrev-ref', 'HEAD'), 'main');
    };
    await halts();
    // 換成指到別棵工作樹的捷徑也停：那棵有人在用。
    rmSync(s.tree, { recursive: true });
    s.git('worktree', 'add', '-q', '--detach', join(s.dir, 'other'));
    symlinkSync(join(s.dir, 'other'), s.tree);
    await halts();
  });

  test('在自己的電腦標的一律沒有連結，就算環境裡有 GitHub 那一輪的編號', async () => {
    const s = site();
    s.world();
    await s.run(['round'], { GITHUB_RUN_ID: '1', GITHUB_SERVER_URL: 'https://github.com', GITHUB_REPOSITORY: 'o/r' });
    assert.equal(s.marked().state, 'SUCCESS');
    assert.deepEqual(s.links(), [null, null]);
  });

  test('還在 git fetch 時下 off：一樣不把「幾分鐘前看過」寫回去；第一次看就跑一輪時照記', async () => {
    const s = site();
    s.world();
    await s.run(['tick']);
    assert.ok(s.saved().at);
    s.world();
    s.patch({ began: 0 });
    const slow = join(s.dir, 'slow');
    s.put(join(slow, 'git'), '#!/bin/sh\ncase "$*" in "fetch -q origin") echo 卡 >> "$FAKE/stuck"; while [ ! -e "$FAKE/go" ]; do sleep 0.05; done ;; esac\nexec /usr/bin/git "$@"\n', 0o755);
    await s.run(['tick'], { PATH: `${slow}:${s.bin}:/usr/bin:/bin` }, async () => {
      for (let i = 0; i < 1200 && !existsSync(join(s.dir, 'stuck')); i += 1) await nap(25);
      await s.run(['off']);
      s.put(join(s.dir, 'go'), '');
    });
    assert.equal(s.ran().length, 2);
    assert.equal(s.saved().at, undefined);
  });

  test('資料夾或腳本經過捷徑：照樣跑', async () => {
    const s = site();
    s.put(join(s.repo, '.git/info/exclude'), '/.claude/worktrees\n');
    mkdirSync(join(s.dir, 'big'));
    mkdirSync(join(s.repo, '.claude'));
    symlinkSync(join(s.dir, 'big'), join(s.repo, '.claude/worktrees'));
    symlinkSync(s.repo, join(s.dir, 'link'));
    s.from = join(s.dir, 'link');
    s.world();
    const r = await s.run(['round']);
    assert.equal(s.marked()?.state, 'SUCCESS', r.out);
  });

  test('跑到一半下 off：跑完不把「幾分鐘前看過」寫回去；叫人的指令跑不起來時印原因', async () => {
    const s = site('echo 起 >> "$FAKE/up"; while [ ! -e "$FAKE/go" ]; do sleep 0.05; done; mkdir -p target/checks; echo 紅：測試 > target/checks/result.txt; exit 1');
    s.world();
    s.put(join(s.home, '.config/foreman/batch-tell'), '#!/bin/sh\n'); // 忘了 chmod +x
    const r = await s.run(['tick'], {}, async () => {
      for (let i = 0; i < 1200 && !existsSync(join(s.dir, 'up')); i += 1) await nap(25);
      await s.run(['off']);
      await nap(1500); // 等它看到「開始測：」、存過一次
      s.put(join(s.dir, 'go'), '');
    });
    assert.equal(s.marked().state, 'FAILURE');
    assert.equal(s.saved().at, undefined);
    // 兩句走不同的管線，先後不固定。
    assert.match(r.out, /batch-tell 跑不起來：.*EACCES/);
    assert.match(r.out, /沒叫到，下次再叫/);
  });

  test('自動跑的那輪紅了：定時在這台再跑同一筆，還紅才交給 batch-fix 開修正工作、只開一次；首頁那句寫編號', async () => {
    const s = site('mkdir -p target/checks; echo 紅：測試 > target/checks/result.txt; exit 1');
    s.world();
    s.put(join(s.home, '.config/foreman/batch-fix'), '#!/bin/sh\necho "$1" >> "$FAKE/fixed"\necho C77\n', 0o755);
    await s.run(['tick']); // 攢滿了（一筆都沒測過）：跑一輪，紅
    assert.equal(s.marked().state, 'FAILURE');
    await s.run(['tick']); // 自動跑的紅了、上面沒有新的：在這台再跑同一筆
    assert.equal(s.ran().length, 2);
    assert.ok(!existsSync(join(s.dir, 'fixed')));
    await s.ticks(2); // 還紅：開工作；下一次不再開
    assert.equal(s.ran().length, 2);
    assert.deepEqual(readFileSync(join(s.dir, 'fixed'), 'utf8').trim().split('\n'), [`fix(full): 大檢查在 ${s.oid.slice(0, 8)} 沒過`]);
    assert.match(s.saved().alerts.result, /^大檢查沒過（合併後把全部測試跑一遍的那一輪）。.*再跑一次還是沒過，已開修正工作 C77 查原因。$/);
  });

  test('開關在 GitHub：攢滿了、讓它滿的那筆合進來滿 1 小時 GitHub 還沒開始，這台補跑；不到 1 小時、沒滿都不跑', async () => {
    const s = site();
    const at = (hours) => new Date(Date.now() - hours * HOUR).toISOString();
    const world = (n, hours) => writeFileSync(join(s.dir, 'world.json'), JSON.stringify({ where: 'github', commits: [
      ...Array.from({ length: n }, (_, i) => ({ oid: i ? String(i).repeat(40) : s.oid, messageHeadline: `第 ${i} 張`, committedDate: at(hours), status: null })),
      { oid: 'f'.repeat(40), messageHeadline: '綠的', committedDate: at(50), status: { context: { state: 'SUCCESS', description: '全過', targetUrl: 'https://x/actions/runs/9', createdAt: at(40) } } },
    ] }));
    for (const [n, hours] of [[BATCH_SIZE - 1, 5], [BATCH_SIZE, 0.5]]) {
      world(n, hours);
      assert.match((await s.run(['tick'])).out, /開關在 GitHub，這台只看紅綠/, `${n} 件、${hours} 小時`);
    }
    assert.deepEqual(s.ran(), []);
    world(BATCH_SIZE, 1.1);
    await s.run(['tick']);
    assert.equal(s.ran().length, 1);
    assert.equal(s.marked().state, 'SUCCESS');
  });

  test('tick：最新那筆自動跑的沒跑完：是更早那筆紅的下一輪、已拿它開了工作就不再跑；後來才沒跑完的補跑一次就停，免得一輪接一輪', async () => {
    const s = site('mkdir -p target/checks; echo 沒跑完：rust > target/checks/result.txt; exit 1');
    const older = 'e'.repeat(40);
    const red = { context: { state: 'FAILURE', description: '紅：測試', targetUrl: null, createdAt: new Date(Date.now() - 3 * HOUR).toISOString() } };
    const broken = { context: { state: 'ERROR', description: '沒跑完：rust', targetUrl: null, createdAt: new Date(Date.now() - 60_000).toISOString() } };
    s.world(undefined, { commits: [{ oid: s.oid, messageHeadline: '第一張', status: broken }, { oid: older, messageHeadline: '紅的', status: red }] });
    const fix = { sha: older, step: 'job', job: 'C9', since: 0, first: { state: 'red', description: '紅：測試', url: null } };
    s.put(join(s.share, 'state.json'), JSON.stringify({ auto: s.oid, fix: { ...fix, second: { oid: s.oid } } }));
    let outs = await s.ticks(2);
    assert.deepEqual(s.ran(), [], outs.join('\n'));
    assert.match(outs[1], /最新一筆沒跑完，紅了那段在管/);
    // 後來才沒跑完的：補跑沒跑起來（「在跑」標不上）不算補跑過，弄好之後補跑一次就停。
    s.put(join(s.share, 'state.json'), JSON.stringify({ auto: s.oid, fix }));
    // 標不上之後看紅綠又連不上 GitHub（turn 丟出去）也一樣不算。
    const world = JSON.parse(readFileSync(join(s.dir, 'world.json'), 'utf8'));
    writeFileSync(join(s.dir, 'world.json'), JSON.stringify({ ...world, noMark: true, cutOnNoMark: true }));
    await s.ticks(2);
    assert.deepEqual(s.ran(), []);
    assert.equal(s.saved().retried, undefined);
    writeFileSync(join(s.dir, 'world.json'), JSON.stringify(world));
    outs = await s.ticks(3);
    assert.equal(s.ran().length, 1, outs.join('\n'));
    assert.match(outs[2], /補跑一次還是沒跑完，不再自動跑/);
  });

  test('tick：補跑最新那筆沒跑完的，開跑前就記下補跑過：跑到一半整組被砍，狀態檔照樣記著補跑過', async () => {
    const s = site('echo 起 >> "$FAKE/up"; sleep 60');
    const older = 'e'.repeat(40);
    const red = { context: { state: 'FAILURE', description: '紅：測試', targetUrl: null, createdAt: new Date(Date.now() - 3 * HOUR).toISOString() } };
    const broken = { context: { state: 'ERROR', description: '沒跑完：rust', targetUrl: null, createdAt: new Date(Date.now() - 60_000).toISOString() } };
    s.world(undefined, { commits: [{ oid: s.oid, messageHeadline: '第一張', status: broken }, { oid: older, messageHeadline: '紅的', status: red }] });
    s.put(join(s.share, 'state.json'), JSON.stringify({ auto: s.oid, fix: { sha: older, step: 'job', job: 'C9', since: 0, first: { state: 'red', description: '紅：測試', url: null } } }));
    await s.run(['tick'], {}, async (child) => {
      for (let i = 0; i < 1200 && !existsSync(join(s.dir, 'up')); i += 1) await nap(25);
      process.kill(-child.pid, 'SIGKILL');
    });
    assert.equal(s.saved().retried, s.oid);
  });

  test('tick：紅的、在跑的不重跑；沒跑完的再跑', async () => {
    const s = site();
    for (const state of ['FAILURE', 'PENDING', 'SUCCESS']) {
      s.world(state);
      assert.match((await s.run(['tick'])).out, /不用跑/, state);
    }
    assert.deepEqual(s.ran(), []);
    s.world('ERROR');
    await s.run(['tick']);
    assert.equal(s.marked().state, 'SUCCESS');
  });

  test('一直沒空：滿 12 小時叫一次；跑過之後又等太久，照叫', async () => {
    const s = site();
    s.teller();
    const full = crowded({ cpu: 90 });
    for (const total of [1, 2]) {
      s.world();
      await s.run(['tick'], full);
      s.patch({ waiting: Date.now() - 11 * HOUR });
      await s.run(['tick'], full);
      assert.equal(s.told().length, total - 1);
      s.patch({ waiting: Date.now() - 13 * HOUR });
      await s.ticks(2, full);
      assert.equal(s.told().length, total);
      assert.match(s.told().at(-1), /等了 12 小時還沒跑：處理器忙/);
      s.world('SUCCESS');
      await s.run(['tick']);
    }
    assert.deepEqual(s.ran(), []);
  });

  test('叫人：紅、綠各一次；沒叫到下次再叫；在跑、查不到、都沒測過不算變', async () => {
    const s = site();
    const see = async (state, more) => {
      s.world(state, { where: undefined, ...more });
      const { code } = await s.run(['tick']);
      return [code, s.told().length];
    };
    assert.deepEqual(await see('FAILURE'), [0, 0]); // 還沒寫叫人的那支：不能記成叫過了
    s.teller(1);
    assert.deepEqual(await see('FAILURE'), [0, 1]);
    s.teller();
    assert.deepEqual(await see('FAILURE'), [0, 2]);
    assert.match(s.told().at(-1), /^大檢查沒過：[0-9a-f]{8} {2}第一張；紅：測試。/);
    for (const [state, more, code] of [['FAILURE', {}, 0], ['PENDING', {}, 0], ['FAILURE', { down: true }, 2], [undefined, {}, 0], ['FAILURE', {}, 0]]) assert.deepEqual(await see(state, more), [code, 2], String(state));
    assert.deepEqual(await see('SUCCESS'), [0, 3]);
    assert.match(s.told().at(-1), /^大檢查變回綠的：/);
    assert.deepEqual(await see('SUCCESS'), [0, 3]);
    // 綠的那筆在 GitHub 補跑時暫時寫「在跑」：不能拿它下面那筆舊的紅去叫。
    const mark = (state) => ({ context: { state, description: '紅：測試', targetUrl: null, createdAt: new Date().toISOString() } });
    const rerun = [{ oid: s.oid, messageHeadline: '第二張', status: mark('PENDING') }, { oid: 'a'.repeat(40), messageHeadline: '第一張', status: mark('FAILURE') }];
    assert.deepEqual(await see(undefined, { commits: rerun }), [0, 3]);
  });

  test('叫人：沒跑完之後真的紅了再叫；紅了之後沒跑完不再叫', async () => {
    const s = site();
    s.teller();
    for (const [state, total] of [['ERROR', 1], ['FAILURE', 2], ['ERROR', 2], ['SUCCESS', 3]]) {
      s.world(state, { where: undefined });
      await s.run(['tick']);
      assert.equal(s.told().length, total, state);
    }
  });

  test('tick：這一輪紅了，跑完當場叫人', async () => {
    const s = site('mkdir -p target/checks; echo 紅：clippy > target/checks/result.txt; exit 1');
    s.teller();
    s.world();
    const r = await s.run(['tick']);
    assert.match(s.told()[0], /^大檢查沒過：.*在自己的電腦跑：紅：clippy/, r.out);
    await s.run(['tick']);
    assert.equal(s.told().length, 1);
  });

  test('round：紅了留得到紀錄；已經綠的不留空紀錄；專用資料夾有沒提交的改動就停，不清掉', async () => {
    const s = site('mkdir -p target/checks; echo 紅：測試 > target/checks/result.txt; echo 細節; exit 1');
    s.world();
    let r = await s.run(['round']);
    assert.equal(r.code, 1, r.out);
    assert.equal(s.marked().state, 'FAILURE');
    assert.equal(s.logs().length, 1);
    assert.match(readFileSync(join(s.share, 'logs', s.logs()[0]), 'utf8'), /細節/);
    s.world('SUCCESS');
    assert.equal((await s.run(['round'])).code, 0);
    assert.equal(s.logs().length, 1);
    writeFileSync(s.dirt, '');
    s.world();
    r = await s.run(['round']);
    assert.equal(r.code, 1);
    assert.match(r.out, /什麼都沒標：\S*worktrees\/batch 裡有還沒提交的改動/);
    assert.equal(s.marked(), undefined);
    assert.ok(existsSync(s.dirt));
  });

  test('同時叫兩次只跑一輪；整組被叫停時標「沒跑完」', async () => {
    const s = site('trap "exit 143" TERM; echo 起 >> "$FAKE/up"; for i in $(seq 600); do sleep 0.1; done');
    s.world();
    const r = await s.run(['round'], {}, async (child) => {
      for (let i = 0; i < 1200 && !existsSync(join(s.dir, 'up')); i += 1) await nap(25);
      const two = await s.run(['round']);
      // 只印這句：再往下走的話，一開頭就會刪掉第一輪正在用的編譯資料夾。
      assert.deepEqual([two.code, two.out], [3, '這台已經有一輪在跑\n']);
      process.kill(-child.pid, 'SIGTERM');
    });
    assert.equal(s.marked().description, '在自己的電腦跑：沒跑完，沒有結果', r.out);
    assert.equal(s.ran().length, 1);
  });

  test('沒跑起來的不算跑過：下次就再試，連三次叫一次；弄好後再壞照叫；不留紀錄檔', async () => {
    const s = site();
    s.teller();
    s.world();
    await s.run(['tick']);
    const kept = s.logs().length;
    // 弄好的兩種走法：定時自己跑成、人用 round 跑成。兩種之後再壞都要再叫。先前標過「沒跑完」的也認得出這次沒跑起來。
    for (const [total, before, fix] of [[1, undefined, 'tick'], [2, undefined, 'round'], [3, 'ERROR', 'tick']]) {
      writeFileSync(s.dirt, '');
      s.world(before);
      s.patch({ began: 0, told: before ? 'broken' : 'green' });
      const outs = await s.ticks(4);
      assert.match(outs[3], /⚠ 連續 4 次沒跑起來/);
      assert.equal(s.told().length, total);
      assert.match(s.told().at(-1), /連續 3 次沒跑起來/);
      assert.equal(s.marked()?.state, before);
      assert.equal(s.logs().length, kept + total - 1);
      rmSync(s.dirt);
      await s.run([fix]);
      assert.equal(s.marked().state, 'SUCCESS');
      await s.run(['tick']);
      assert.doesNotMatch(readFileSync(join(s.share, 'state.json'), 'utf8'), /stuck|failed/);
      s.patch({ told: 'green' });
    }
  });

  test('少工具、抓不到程式也算沒跑起來；專用資料夾被刪掉會自己建回來', async () => {
    const s = site();
    s.world();
    await s.run(['tick']);
    rmSync(s.tree, { recursive: true });
    s.world();
    s.patch({ began: 0 });
    await s.run(['tick']);
    assert.equal(s.marked().state, 'SUCCESS');

    s.world();
    s.patch({ began: 0 });
    const few = join(s.dir, 'few');
    mkdirSync(few);
    for (const tool of ['git', 'sh', 'flock']) symlinkSync(`/usr/bin/${tool}`, join(few, tool));
    rmSync(join(s.bin, 'jq'));
    const r = await s.run(['tick'], { PATH: `${s.bin}:${few}` });
    assert.match(r.out, /找不到 jq/);
    assert.match(r.out, /沒跑起來/);
    const kept = s.logs().length;
    s.world(undefined, { noMark: true }); // 「在跑」標不上去：一樣是沒開始測，不留紀錄檔
    const refused = (await s.run(['tick'])).out;
    assert.match(refused, /403/);
    assert.match(refused, /連續 2 次沒跑起來/);
    assert.equal(s.logs().length, kept);
    s.world();
    s.git('remote', 'set-url', 'origin', join(s.dir, 'nowhere.git'));
    assert.match((await s.run(['tick'])).out, /連續 3 次沒跑起來/);
    assert.equal(s.marked(), undefined);
  });

  test('首頁那句「沒過」：沒設定叫人的、叫不到都照記；之後沒跑完字不變；變回綠的拿掉', async () => {
    const s = site();
    const see = async (state) => { s.world(state, { where: undefined }); await s.run(['tick']); return s.saved().alerts.result; };
    const first = await see('FAILURE');
    assert.match(first, /^大檢查沒過（.*沒過的是：測試。.*README〈大檢查〉修。$/);
    s.teller(1);
    assert.equal(await see('FAILURE'), first);
    assert.equal(await see('ERROR'), first);
    assert.equal(await see('SUCCESS'), undefined);
  });

  test('首頁那句等太久、起不來：該亮時記、字不變、開跑了就拿掉', async () => {
    const s = site();
    s.world();
    const full = crowded({ cpu: 90 });
    await s.run(['tick'], full);
    assert.ok(Math.abs(s.saved().untested.since - Date.now()) < 60_000);
    assert.equal(s.saved().alerts.late, undefined);
    s.patch({ waiting: Date.now() - 13 * HOUR });
    await s.run(['tick'], full);
    const late = s.saved().alerts.late;
    assert.match(late, /^大檢查等了 12 小時.*batch-local\.mjs round。$/);
    await s.run(['tick'], crowded({ io: 90 }));
    assert.equal(s.saved().alerts.late, late);
    await s.run(['tick']);
    assert.equal(s.saved().alerts.late, undefined);

    writeFileSync(s.dirt, '');
    s.world();
    s.patch({ began: 0 });
    await s.ticks(2);
    assert.equal(s.saved().alerts.stuck, undefined);
    await s.run(['tick']);
    const stuck = s.saved().alerts.stuck;
    assert.match(stuck, /連續好幾次跑不起來/);
    await s.run(['tick']);
    assert.equal(s.saved().alerts.stuck, stuck);
    rmSync(s.dirt);
    await s.run(['tick']);
    assert.equal(s.saved().alerts.stuck, undefined);

    // 開關切回 GitHub、最新那筆已在別處測過：不用這台跑了，兩句都收。
    for (const [state, more] of [[undefined, { where: undefined }], ['SUCCESS', {}]]) {
      s.patch({ alerts: { late: '太忙', stuck: '起不來' } });
      s.world(state, more);
      await s.run(['tick']);
      assert.deepEqual([s.saved().alerts.late, s.saved().alerts.stuck], [undefined, undefined], String(state));
    }
  });

  test('首頁那句起不來：起了檢查、還沒開始測就停的，中途也不消失', async () => {
    const s = site();
    // 假的 cargo 抓套件失敗，順手抄下那一刻的狀態檔。
    s.put(join(s.bin, 'cargo'), '#!/bin/sh\ncp "$FAKE/home/.local/share/foreman-batch/state.json" "$FAKE/mid"\nexit 1\n', 0o755);
    s.world();
    s.put(join(s.share, 'state.json'), JSON.stringify({ alerts: { late: '太忙' } }));
    const seen = () => JSON.parse(readFileSync(join(s.dir, 'mid'), 'utf8')).alerts;
    await s.run(['tick']);
    assert.equal(s.saved().alerts.late, '太忙'); // 還沒開始測
    await s.ticks(2);
    const { stuck, late } = s.saved().alerts;
    assert.match(stuck, /連續好幾次跑不起來/);
    assert.equal(late, undefined);
    await s.run(['tick']);
    assert.equal(seen().stuck, stuck);
    // 起不來已經亮著時，之後又一直沒空：不再加一行「太忙」。
    s.patch({ waiting: Date.now() - 13 * HOUR });
    await s.run(['tick'], crowded({ cpu: 90 }));
    assert.equal(s.saved().alerts.late, undefined);
  });

  test('開始測那一刻狀態檔寫不進去：這一輪照樣跑完、標得上', async () => {
    const file = '"$FAKE/home/.local/share/foreman-batch/state.json.new"';
    const s = site(`mkdir -p ${file}; sleep 2.5; rmdir ${file}; ${PASS}`);
    s.world();
    const r = await s.run(['round']);
    assert.equal(r.code, 0, r.out);
    assert.match(r.out, /首頁那兩句沒收成/);
    assert.equal(s.marked().state, 'SUCCESS');
  });

  test('首頁那句等太久、起不來：一開始測就收，不等跑完（定時跑的、人叫的都一樣）', async () => {
    for (const how of ['tick', 'round']) {
      const s = site(`while [ ! -e "$FAKE/go" ]; do sleep 0.05; done; ${PASS}`);
      s.world();
      s.put(join(s.share, 'state.json'), JSON.stringify({ alerts: { late: '太忙', stuck: '起不來' } }));
      let during;
      const r = await s.run([how], {}, async () => {
        for (let i = 0; i < 1200 && JSON.stringify(during) !== '{}'; i += 1) {
          await nap(25);
          during = s.saved().alerts;
        }
        s.put(join(s.dir, 'go'), '');
      });
      assert.equal(r.code, 0, r.out);
      assert.deepEqual(during, {}, how);
    }
  });

  test('首頁那句「定時連續出錯」：第 6 次才記、寫第一次的原文、沒過那句還在；成功一次就清', async () => {
    const s = site();
    s.world('FAILURE', { where: undefined });
    await s.run(['tick']);
    const red = s.saved().alerts.result;
    s.world('FAILURE', { down: true });
    await s.run(['tick']);
    writeFileSync(join(s.dir, 'world.json'), '{'); // 後面幾次錯的原因不一樣
    await s.ticks(4);
    assert.equal(s.saved().alerts.offline, undefined);
    await s.run(['tick']);
    const offline = s.saved().alerts.offline;
    assert.match(offline, /^看大檢查結果的定時連續出錯，.*第一次的錯是：連不上 api\.github\.com。/);
    await s.run(['tick']);
    assert.equal(s.saved().alerts.offline, offline);
    assert.equal(s.saved().alerts.result, red);
    s.world('FAILURE', { where: undefined });
    await s.run(['tick']);
    assert.doesNotMatch(readFileSync(join(s.share, 'state.json'), 'utf8'), /offline|error/);
  });

  test('第一次看、還在抓程式時下 off：不寫下「幾分鐘前看過」', async () => {
    const s = site();
    s.world();
    const slow = join(s.dir, 'slow');
    s.put(join(slow, 'git'), '#!/bin/sh\ncase "$*" in "fetch -q origin") echo 卡 >> "$FAKE/stuck"; while [ ! -e "$FAKE/go" ]; do sleep 0.05; done ;; esac\nexec /usr/bin/git "$@"\n', 0o755);
    await s.run(['tick'], { PATH: `${slow}:${s.bin}:/usr/bin:/bin` }, async () => {
      for (let i = 0; i < 1200 && !existsSync(join(s.dir, 'stuck')); i += 1) await nap(25);
      await s.run(['off']);
      s.put(join(s.dir, 'go'), '');
    });
    assert.equal(s.ran().length, 1);
    assert.equal(s.saved().at, undefined);
  });

  test('分鐘數：公開時的不算；一天一行不重算；月底那天在下個月補上；到八成一個月叫一次，沒叫到下次再叫', async () => {
    const s = site();
    const file = join(s.share, 'minutes.tsv');
    const lines = () => readFileSync(file, 'utf8').trim().split('\n');
    const on = (day, code = 0) => { s.teller(code); return s.run(['tick'], { BATCH_NOW: `${day}T12:00:00Z` }); };
    const repo = (more) => s.world(undefined, { where: undefined, ...more });
    repo({});
    await on('2026-12-31');
    repo({ private: true });
    await on('2027-01-01');
    assert.equal(existsSync(file), false); // 改成私人的第一天：昨天以前都是公開的
    await on('2027-01-03');
    await on('2027-01-03');
    assert.deepEqual(lines(), ['2027-01-01\t10\t10', '2027-01-02\t10\t20']);

    repo({ private: true, each: 59 });
    const used = 20 + 28 * 59;
    await on('2027-01-31', 1);
    assert.equal(lines().at(-1), `2027-01-30\t59\t${used}`);
    assert.match(s.saved().alerts.minutes, /^GitHub 自動檢查 1 月的免費分鐘用了八成以上/); // 叫不到也記
    await on('2027-01-31');
    assert.equal(s.told().length, 2); // 第一次沒叫到，再叫一次
    assert.match(s.told()[1], new RegExp(`2027-01 到昨天用了 ${used} 分鐘`));
    await on('2027-02-01');
    assert.equal(lines().at(-1), `2027-01-31\t59\t${used + 59}`);
    await on('2027-02-02');
    assert.equal(lines().at(-1), '2027-02-01\t59\t59');
    assert.equal(s.told().length, 2);
    assert.equal(s.saved().alerts.minutes, undefined);
    s.patch({ alerts: { minutes: '舊的' } });
    repo({});
    await on('2027-02-03');
    assert.equal(s.saved().alerts.minutes, undefined); // 改公開
  });

  test('on／off：寫出 systemd 認得的兩份、收得乾淨；核心寫錯、在會被刪的工作樹裡都不裝', async (t) => {
    const s = site();
    const units = join(s.home, '.config/systemd/user');
    for (const bad of ['x', '1-0', '0,', '99999']) assert.equal((await s.run(['on', '--cpus', bad])).code, 2, bad);
    s.git('worktree', 'add', '-q', '--detach', join(s.dir, 'other'));
    s.from = join(s.dir, 'other');
    const r = await s.run(['on']);
    assert.equal(r.code, 1);
    assert.match(r.out, /在主資料夾跑/);
    assert.equal(existsSync(units), false);
    s.from = undefined;

    assert.equal((await s.run(['on', '--cpus', '0,0-1'])).code, 0);
    const service = readFileSync(join(units, 'foreman-batch.service'), 'utf8');
    assert.match(service, /\nCPUAffinity=0 0-1\n/);
    assert.ok(service.includes(`\nExecStart="${process.execPath}" "${join(s.repo, 'scripts/batch-local.mjs')}" tick\n`), service);
    // 要在「在跑」失效之前先被叫停。
    assert.ok(Number(/\nTimeoutStartSec=(\d+)min\n/.exec(service)[1]) < STALE_MIN);
    assert.match(readFileSync(join(s.dir, 'systemctl'), 'utf8'), /--user enable --now foreman-batch\.timer/);
    // 不給自己的位置，它會把這台電腦共用的系統連線蓋掉，別支測試就連不上（同 service_unit.rs 的 analyze_verify）。
    // 開在暫存資料夾最上層：放在場地底下路徑會太長，它就不開連線、下面那句會冤枉紅。
    const own = mkdtempSync(join(tmpdir(), 'sa-'));
    const check = spawnSync('systemd-analyze', ['--user', 'verify', ...readdirSync(units).map((f) => join(units, f))], { encoding: 'utf8', env: { ...process.env, XDG_RUNTIME_DIR: own } });
    const used = existsSync(join(own, 'systemd'));
    rmSync(own, { recursive: true, force: true });
    if (check.error) t.diagnostic('這台沒有 systemd-analyze，沒驗兩份設定的寫法');
    else {
      assert.ok(used, '它沒用到給它的位置，可能又去蓋系統的連線');
      assert.deepEqual([check.status, check.stderr.includes('foreman-batch')], [0, false], check.stderr);
    }
    assert.equal((await s.run(['off'])).code, 0);
    assert.deepEqual(readdirSync(units), []);
  });

  test('小檢查變慢：定時那支每小時看一次、寫好整句；私人、PR_TESTS 是 no 時收掉重數；查不到不影響紅綠', async () => {
    const s = site();
    const at = (n) => Date.now() + n * 1000; // 啟用之後才開工的才算
    const rounds = (min, kind = '只改網頁', from = 1000, count = 5) => Array.from({ length: count }, (_, i) => ({ id: from + i, at: at(from - 999 + i), min, kind }));
    const look = async (more) => { s.world('SUCCESS', more); s.patch({ small: { ...s.saved().small, at: 0 } }); return s.run(['tick']); };
    s.world('SUCCESS', { ci: rounds(9).map((r) => ({ ...r, at: Date.now() - HOUR })) });
    await s.run(['tick']);
    assert.equal(s.saved().alerts.slow, undefined); // 啟用之前的不算
    assert.deepEqual(s.saved().small.rounds, []);

    const five = rounds(4.2);
    s.world('SUCCESS', { ci: five });
    await s.run(['tick']); // 不到一小時不看
    assert.deepEqual(s.saved().small.rounds, []);
    await look({ ci: five });
    const text = s.saved().alerts.slow;
    assert.match(text, /^合併前的小檢查變慢了：只改網頁的最近 5 輪都超過目標 3 分鐘（\d\d\/\d\d \d\d:\d\d 量到中位數 4\.2 分鐘），主要慢在測試：checks_script 62 秒。請編輯器裡的 AI .*batch\.mjs ci 看每一輪。$/);
    const read = () => readFileSync(join(s.dir, 'read'), 'utf8').trim().split('\n').length;
    assert.equal(read(), 10); // 每輪各問一次有哪幾台、一次紀錄
    // 查不到：印一行，亮著的不動，紅綠照看、不算定時沒做完。
    const r = await look({ ci: five, ciDown: true });
    assert.equal(r.code, 0, r.out);
    assert.match(r.out, /這次沒看成合併前的小檢查花多久，下次再看：.*HTTP 502/);
    assert.deepEqual([s.saved().alerts.slow, s.saved().errors], [text, undefined]);
    // 讀過的不重讀；有一輪回到目標內就收。
    await look({ ci: [...rounds(2.8, '只改網頁', 1005, 1), ...five] });
    assert.equal(read(), 12);
    assert.equal(s.saved().alerts.slow, undefined);

    for (const more of [{ private: true }, { prTests: 'NO' }]) {
      s.patch({ alerts: { slow: '亮著的' }, small: { since: 0, rounds: [] } });
      await look({ ci: five, ...more });
      assert.equal(s.saved().alerts.slow, undefined, JSON.stringify(more));
      await look({ ci: five.map((x) => ({ ...x, at: Date.now() - 5000 })) }); // 換回來之後才開工的才算
      assert.deepEqual([s.saved().alerts.slow, s.saved().small.rounds], [undefined, []]);
    }
    // 讀不出時間的連續 5 輪也會說；狀態檔最多記 40 輪。
    s.patch({ small: { since: 0, rounds: [] } });
    await look({ ci: rounds(3, null, 1100) });
    assert.match(s.saved().alerts.slow, /^讀不到合併前的小檢查花多久/);
    // 只改文件的那幾輪本來就不算，不是讀不出來。
    s.patch({ small: { since: 0, rounds: [] } });
    await look({ ci: rounds(1, null, 1300).map((r) => ({ ...r, docs: true })) });
    assert.equal(s.saved().alerts.slow, undefined);
    s.patch({ small: { since: 0, rounds: Array.from({ length: LOOKS }, (_, i) => ({ id: 2000 + i, at: i, kind: '一般改動', min: 1, slow: 'x' })) } });
    await look({ ci: rounds(3, '一般改動', 1200) });
    assert.equal(s.saved().small.rounds.length, LOOKS);
  });

  test('參數寫錯印用法、結束碼 2', async () => {
    const s = site();
    for (const args of [[], ['tik'], ['tick', 'x'], ['on', '--cpu', '1'], ['on', '--cpus'], ['off', 'x']]) {
      const r = await s.run(args);
      assert.equal(r.code, 2, String(args));
      assert.match(r.out, /^node scripts\/batch-local\.mjs round [^]*mjs tick [^\n]*\n$/, String(args));
    }
  });
});
