// scripts/batch.mjs（大檢查的結果標在哪、什麼時候跑、怎麼查）。最要防的是沒測過的被當成測過：
// 結果檔不在或讀不懂、跑到一半被停、測的不是這一筆，都不能標綠；查不到 GitHub 時不能說「有綠點」；只在自己的電腦綠過的不能說「在 GitHub 上也綠」；叫完一輪接著等時，不能拿上一輪的結果交差。
// 急修（rc/ 分支）另外防兩件：混進不是從主分支挑過來的，就不跑、不標綠；正式版急修過的，換上去的版本少了要說得出是哪幾筆。
//
// 合併前的小檢查花多久（ci）：時間要從第一台算到最後一台，沒跑後端測試的那幾輪不能算進來拉低。
//
// 做法：判斷的函式直接叫；子指令起真的那支，複製到暫存 repo（另建一個光禿 repo 當 origin），PATH 前面放假的 gh、cargo、jq。
// 假的 gh 照 GitHub 原本的格式回，寫進去的狀態記在檔案裡、下一次問得到。
// 保護不到：GitHub 真的回的格式變了；工作流程設定有沒有照順序叫它（在 crates/foreman/tests/ci_files.rs）；誰定時叫 local（batch-local.test.mjs）；大檢查裡跑哪些（checks_script.rs）；
// end 讀的資料夾是測試自己擺的：GitHub 下載下來真的長這樣、重跑一台時 end 拿不拿得到前幾次交的，只在分支上實跑一輪與重跑一台時驗（full.yml）。
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { BATCH_SIZE, MACHINES, combine, isDue, median, pile, readLog, report, stateOf, verdict } from '../../scripts/batch.mjs';

const SCRIPT = fileURLToPath(new URL('../../scripts/batch.mjs', import.meta.url));
const root = mkdtempSync(join(tmpdir(), 'foreman-batch-'));
after(() => rmSync(root, { recursive: true, force: true }));

const NOW = Date.parse('2026-12-25T08:00:00Z');
const ago = (min) => new Date(NOW - min * 60_000).toISOString();
// 一筆提交，GitHub 原本的樣子。state 沒給就是沒標過。
const commit = (oid, state, more = {}) => ({
  oid: oid.repeat(40).slice(0, 40), messageHeadline: `第 ${oid} 張`,
  status: state ? { context: { state, description: '說明', targetUrl: 'https://x/runs/1', createdAt: ago(10), ...more } } : null,
});

test('狀態 × 觸發的事件：合進來自動看的只跑不知道好壞又攢滿的，手動的除了綠的都跑；「在跑」過了 90 分鐘不算', () => {
  const full = { count: BATCH_SIZE, lastRed: false };
  for (const [c, state, push, manual] of [
    [commit('a', 'SUCCESS'), 'green', false, false],
    [commit('a', 'SUCCESS', { createdAt: ago(9999) }), 'green', false, false],
    [commit('a', 'FAILURE'), 'red', false, true],
    [commit('a', 'ERROR'), 'broken', true, true],
    [commit('a', 'PENDING', { createdAt: ago(89) }), 'running', false, true],
    [commit('a', 'PENDING', { createdAt: ago(90) }), 'none', true, true],
    [commit('a'), 'none', true, true],
    [null, 'none', true, true],
  ]) {
    const got = stateOf(c, NOW);
    assert.equal(got, state);
    assert.equal(isDue('push', got, true, full), push, `合進來 ${state}`);
    assert.equal(isDue('workflow_dispatch', got), manual, `手動 ${state}`);
  }
  // 件數：不滿不跑（拿掉件數判斷這列會紅），剛好滿、最近一輪紅時一件就跑。手動叫的不看件數。
  for (const [piled, push] of [
    [{ count: BATCH_SIZE - 1, lastRed: false }, false],
    [{ count: BATCH_SIZE, lastRed: false }, true],
    [{ count: 1, lastRed: true }, true],
    [{}, false],
  ]) {
    assert.equal(isDue('push', 'none', true, piled), push, JSON.stringify(piled));
    assert.equal(isDue('push', 'broken', true, piled), push, JSON.stringify(piled));
    assert.equal(isDue('push', 'running', true, piled), false, JSON.stringify(piled));
    assert.equal(isDue('workflow_dispatch', 'none', true, { count: 0 }), true);
  }
});

test('件數：從那一筆往下數到有結果或在跑的；沒跑完接著數；重跑中算紅；一筆結果都沒有當成 100 件', () => {
  const rerun = commit('r', 'PENDING', { description: '在跑（重跑沒過的那幾台）' });
  for (const [commits, at, want] of [
    [[commit('3'), commit('2'), commit('1', 'SUCCESS')], 0, { count: 2, lastRed: false }],
    [[commit('3'), commit('2'), commit('1', 'SUCCESS')], 1, { count: 1, lastRed: false }],
    [[commit('3'), commit('2', 'ERROR'), commit('1', 'FAILURE')], 0, { count: 2, lastRed: true }],
    [[commit('3'), commit('2', 'PENDING'), commit('1', 'FAILURE')], 0, { count: 1, lastRed: false }],
    [[commit('3'), rerun, commit('1', 'SUCCESS')], 0, { count: 1, lastRed: true }],
    [[commit('3', 'SUCCESS')], 0, { count: 0, lastRed: false }],
    [[commit('3'), commit('2', 'PENDING', { createdAt: ago(90) })], 0, { count: 100, lastRed: false }],
    [[commit('3'), commit('2')], 0, { count: 100, lastRed: false }],
  ]) assert.deepEqual(pile(commits, at, NOW), want, commits.map((c) => c.status?.context.state ?? '-').join(' '));
});

test('README 寫的「現在 N 件」跟 BATCH_SIZE 一樣', () => {
  const readme = readFileSync(new URL('../../README.md', import.meta.url), 'utf8');
  assert.ok(readme.includes(`攢滿 \`BATCH_SIZE\` 件（\`scripts/batch.mjs\`，現在 ${BATCH_SIZE}）`), '改了 BATCH_SIZE，README〈大檢查〉那句一起改');
});

test('9 台合起來：都過才全過；一台紅就紅、說得出是哪台；少一台或讀不懂是沒跑完；重跑取最後一次，先紅後過寫「重跑才過」', () => {
  const pass = (machine) => ({ machine, attempt: 1, text: machine.startsWith('rust') ? `測試：過\n第 ${machine[6]} 份過（共 4 份）\n` : machine.startsWith('browser') ? `瀏覽器這一種過（${machine.slice(9, -1)}）\n` : '排版：過\n全過\n' });
  const all = MACHINES.map(pass);
  const last = (entries) => combine(entries).trimEnd().split('\n').at(-1);
  assert.equal(MACHINES.length, 9);
  assert.equal(last(all), '全過');
  assert.equal(verdict(combine(all)).state, 'success');
  assert.match(combine(all), /^basic：全過\nrust \(1\)：第 1 份過（共 4 份）\n/);
  const red = all.map((e) => (e.machine === 'rust (2)' ? { ...e, text: '測試：紅\n紅：測試（foreman/guard_github）\n' } : e));
  assert.equal(last(red), '紅：rust (2)：測試（foreman/guard_github）');
  assert.equal(verdict(combine(red)).state, 'failure');
  // 少一台、那台沒有結果檔、最後一行讀不懂：都不能標綠。
  for (const broken of [all.slice(1), all.map((e, i) => (i === 4 ? { ...e, text: null } : e)), all.map((e, i) => (i === 8 ? { ...e, text: '瀏覽器配假資料：過\n' } : e))]) {
    assert.equal(verdict(combine(broken)).state, 'error', combine(broken));
    assert.match(last(broken), /^沒跑完：/);
  }
  assert.equal(last(all.slice(1)), '沒跑完：basic');
  // 又紅又少：紅的一定要修，標紅，另寫少了哪台。
  assert.equal(last(red.slice(1)), '紅：rust (2)：測試（foreman/guard_github）；沒跑完：basic');
  // 同一台跑兩次取後面那次：先紅後過是綠的、寫出是哪台重跑才過；先過後紅是紅的。
  const flaky = [...red.filter((e) => e.machine === 'rust (2)'), ...all.map((e) => (e.machine === 'rust (2)' ? { ...e, attempt: 2 } : e))];
  assert.equal(last(flaky), '全過（rust (2) 重跑才過）');
  assert.deepEqual(verdict(combine(flaky)), { state: 'success', description: '全過（rust (2) 重跑才過）' });
  const worse = [...all, { ...red.find((e) => e.machine === 'rust (2)'), attempt: 2 }];
  assert.equal(verdict(combine(worse)).state, 'failure');
  // 過了的那行要跟台名對得上：指令接錯、4 台都跑第 1 份時，有幾份根本沒跑。
  for (const [machine, text] of [['rust (3)', '第 1 份過（共 4 份）\n'], ['rust (3)', '全過\n'], ['rust (3)', '第 3 份過（共 5 份）\n'], ['basic', '第 1 份過（共 4 份）\n'], ['browser (real)', '瀏覽器這一種過（fake 1/3）\n']]) {
    const wrong = all.map((e) => (e.machine === machine ? { ...e, text } : e));
    assert.equal(last(wrong), `沒跑完：${machine}`, `${machine} 印 ${text}`);
  }
  // 不在名單上的台不算數：它過了也補不了少的那台。
  assert.equal(verdict(combine([...all.slice(1), { machine: 'test', attempt: 1, text: '全過\n' }])).state, 'error');
});

test('結果檔：最後一行是「全過」才綠、「紅：」開頭才紅，其他都是沒跑完', () => {
  for (const [text, state, description] of [
    ['排版：過，1 秒\n全過\n', 'success', '全過'],
    ['測試：紅\n紅：測試（store_open）\n', 'failure', '紅：測試（store_open）'],
    ['全過\n測試：過，3 秒\n', 'error', '沒跑完，沒有結果'],
    ['', 'error', '沒跑完，沒有結果'],
    [null, 'error', '沒跑完，沒有結果'],
    // 只有 end 合出來的兩種新寫法：重跑才過算綠，說得出少了哪台的是沒跑完。一台自己的「第 N 份過」不算整輪過。
    ['a：全過\n全過（rust (2) 重跑才過）\n', 'success', '全過（rust (2) 重跑才過）'],
    ['全過（）\n', 'error', '沒跑完，沒有結果'],
    ['沒跑完：basic\n', 'error', '沒跑完：basic'],
    ['第 1 份過（共 4 份）\n', 'error', '沒跑完，沒有結果'],
  ]) assert.deepEqual(verdict(text), { state, description }, String(text));
});

test('印出來的清單與結束碼', () => {
  const green = commit('1', 'SUCCESS');
  const red = commit('4', 'FAILURE', { description: '紅：測試（guard）' });
  const list = report([commit('5'), red, commit('3'), commit('2'), green, commit('0', 'FAILURE')], [['正式版', 'a'.repeat(40)]], NOW);
  assert.equal(list.text, [
    '最新的綠點：11111111  第 1 張（12/25 15:50 測完）',
    '之後合進來、還沒有綠的 4 筆（新的在上面；標紅的那輪測到的是它與它下面全部）：',
    '  　　　55555555  第 5 張', '  紅　　44444444  第 4 張', '  　　　33333333  第 3 張', '  　　　22222222  第 2 張',
    '最近跑完的一輪：紅：測試（guard）　https://x/runs/1',
    `上一輪之後又合了 1 件，滿 ${BATCH_SIZE} 件會自己跑；最近一輪是紅的，下一件合進來就跑`,
    '正式版：aaaaaaaa',
  ].join('\n'));
  // 急修的 rc 不數件數；最新一筆測過的不印那行。
  assert.doesNotMatch(report([commit('5'), red], [], NOW, false).text, /又合了/);
  assert.doesNotMatch(report([red, commit('5')], [], NOW).text, /又合了/);
  assert.match(report([commit('6'), commit('5'), green], [], NOW).text, /\n上一輪之後又合了 2 件，滿 10 件會自己跑$/);
  // 已經滿了（GitHub 還沒開始、這台太忙）不能寫成還沒滿；一筆結果都沒有時說不出確切件數。
  assert.match(report([...Array(12).fill(commit('5')), red], [], NOW).text, /\n上一輪之後又合了 12 件，已滿 10 件，該跑了$/);
  assert.match(report([commit('5'), commit('6')], [], NOW).text, /\n最近 100 筆都沒有結果，該跑了$/);
  for (const [commits, code, word] of [
    [[red, green], 1, /紅：測試/],
    [[commit('5', 'ERROR'), green], 1, /沒跑完55555555/],
    [[commit('5', 'PENDING'), red, green], 3, /正在跑：55555555/],
    [[commit('5'), green, red], 0, /之後合進來、還沒有綠的 1 筆/],
    [[green, red], 0, /^最新的綠點：1{8} [^\n]*\n最近跑完/],
    [[commit('5'), commit('6')], 0, /最近 2 筆裡沒有綠點\n還沒有綠的 2 筆/],
    [[...Array(25).fill(commit('5')), green], 0, /…另外 5 筆/],
  ]) {
    const got = report(commits, [], NOW);
    assert.equal(got.code, code, got.text);
    assert.match(got.text, word);
  }
});

// 假的 gh：把參數記進 calls；問狀態就照 plan.json 回（第幾次問回第幾份，用完一直回最後一份），標過的蓋上去；"down" 是連不上。
const GH = `#!${process.execPath}
const fs = require('node:fs');
const [dir, args] = [process.env.FAKE, process.argv.slice(2)];
const field = (k) => args.find((a) => a.startsWith(k + '='))?.slice(k.length + 1);
fs.appendFileSync(dir + '/calls', JSON.stringify(args) + '\\n');
const down = () => { console.error('連不上 api.github.com'); process.exit(1); };
if (args[1] !== 'graphql') {
  if (process.env.NO_MARK) down();
  fs.appendFileSync(dir + '/marks', [args[1].split('/').at(-1), field('state'), field('description'), field('context'), field('target_url')].join('|') + '\\n');
  process.exit(0);
}
const plan = JSON.parse(fs.readFileSync(dir + '/plan.json', 'utf8'));
const n = fs.existsSync(dir + '/asked') ? Number(fs.readFileSync(dir + '/asked', 'utf8')) : 0;
fs.writeFileSync(dir + '/asked', String(n + 1));
const now = plan[Math.min(n, plan.length - 1)];
if (now === 'down') down();
const sha = field('sha');
const repository = sha ? { object: now.find((c) => c.oid === sha) ?? null } : { ref: now && { target: { history: { nodes: now } } } };
console.log(JSON.stringify({ data: { repository } }));
`;

let sites = 0;
// 暫存 repo：batch.mjs、假的 checks.sh 與 web-check.mjs（local 用它找 playwright），一筆提交已推上 origin/main。
function site(checks = 'mkdir -p target/checks; echo 全過 > target/checks/result.txt') {
  const dir = join(root, String((sites += 1)));
  const [repo, bin] = [join(dir, 'repo'), join(dir, 'bin')];
  const put = (file, text, mode) => { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, text); if (mode) chmodSync(file, mode); };
  put(join(repo, '.gitignore'), '/target/\n');
  put(join(repo, 'scripts/checks.sh'), `echo "checks $*" >> "$FAKE/ran"\n${checks}\n`);
  put(join(repo, 'scripts/web-check.mjs'), 'export async function loadPlaywright() { if (process.env.NO_PLAYWRIGHT) process.exit(2); }\n');
  copyFileSync(SCRIPT, join(repo, 'scripts/batch.mjs'));
  put(join(bin, 'gh'), GH, 0o755);
  put(join(bin, 'cargo'), '#!/bin/sh\necho "cargo $*" >> "$FAKE/ran"\n[ -z "$NO_CARGO_NET" ]\n', 0o755);
  put(join(bin, 'jq'), '#!/bin/sh\n', 0o755);
  const git = (...args) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...args], { cwd: repo, encoding: 'utf8' }).trim();
  git('init', '-q', '-b', 'main');
  git('add', '-A');
  git('commit', '-q', '-m', '第一張');
  execFileSync('git', ['init', '-q', '--bare', join(dir, 'origin.git')]);
  git('remote', 'add', 'origin', join(dir, 'origin.git'));
  git('push', '-q', 'origin', 'main');
  const read = (name) => (existsSync(join(dir, name)) ? readFileSync(join(dir, name), 'utf8').trim().split('\n') : []);
  // 只給假工具與系統的：這台裝的 cargo 不能讓「找不到 cargo」那列過。
  const env = (vars) => {
    const e = { ...process.env, PATH: `${bin}:/usr/bin:/bin`, HOME: join(dir, 'home'), FAKE: dir, BATCH_TICK_MS: '5', ...vars };
    for (const k of ['XDG_DATA_HOME', 'GITHUB_REF', 'GITHUB_RUN_ID', 'FOREMAN_STAGE_HOME', 'NODE_OPTIONS', 'NODE_TEST_CONTEXT']) if (!(k in vars)) delete e[k];
    return e;
  };
  return {
    dir, repo, bin, git, put, read,
    head: () => git('rev-parse', 'HEAD'),
    // plan：第 1、2… 次問 GitHub 時回什麼。during 拿得到跑著的那支。
    async run(args, plan, vars = {}, during) {
      for (const f of ['calls', 'marks', 'ran', 'asked']) rmSync(join(dir, f), { force: true });
      writeFileSync(join(dir, 'plan.json'), JSON.stringify(plan));
      const child = spawn(process.execPath, [join(repo, 'scripts/batch.mjs'), ...args], { cwd: root, env: env(vars), timeout: 60_000 });
      let [out, err] = ['', ''];
      child.stdout.on('data', (d) => { out += d; });
      child.stderr.on('data', (d) => { err += d; });
      const closed = new Promise((ok) => { child.on('close', ok); });
      await during?.(child);
      const code = await closed;
      return { code, out, err, marks: read('marks').map((l) => l.split('|').slice(0, 3).join('|')), ran: read('ran'), asked: Number(read('asked')[0] ?? 0) };
    },
  };
}
const RUN = 'https://github.com/o/r/actions/runs/7';
const live = (oid, state, minutesAgo = 10) => ({ ...commit(oid[0], state), oid, ...(state ? { status: { context: { state, description: '說明', targetUrl: null, createdAt: new Date(Date.now() - minutesAgo * 60_000).toISOString() } } } : {}) });

test('due：該跑就先標「在跑」；查不到、標不上去都照跑', async () => {
  const s = site();
  const sha = s.head();
  const vars = { GITHUB_SHA: sha, GITHUB_RUN_ID: '7', GITHUB_SERVER_URL: 'https://gh', GITHUB_REPOSITORY: 'o/r' };
  const went = [`${sha}|pending|在跑`];
  const below = (n, last) => [...Array.from({ length: n }, (_, i) => commit(String(i + 1))), ...(last ? [last] : [])];
  for (const [event, plan, more, out, marks] of [
    ['push', [[live(sha)]], {}, 'run=yes\n', went],
    ['push', [[live(sha, 'FAILURE')]], {}, 'run=no\n', []],
    // 合進來自動看的數件數：上一輪之後（含這一筆）不滿 BATCH_SIZE 件不跑、剛好滿就跑；上一輪紅了一件就跑；上一輪在跑的不跑。
    ['push', [[live(sha), ...below(BATCH_SIZE - 2, commit('g', 'SUCCESS'))]], {}, 'run=no\n', []],
    ['push', [[live(sha), ...below(BATCH_SIZE - 1, commit('g', 'SUCCESS'))]], {}, 'run=yes\n', went],
    ['push', [[live(sha), commit('r', 'FAILURE')]], {}, 'run=yes\n', went],
    ['push', [[live(sha), commit('r', 'PENDING', { createdAt: new Date(Date.now() - 60_000).toISOString() })]], {}, 'run=no\n', []],
    // 這一筆不在主分支最近那幾筆裡：數不出來，照跑。
    ['push', [[commit('o')]], {}, 'run=yes\n', went],
    ['workflow_dispatch', [[live(sha, 'FAILURE')]], {}, 'run=yes\n', went],
    ['workflow_dispatch', [[commit(sha[0], 'SUCCESS', { targetUrl: RUN })].map((c) => ({ ...c, oid: sha }))], {}, 'run=no\n', []],
    // 只在自己的電腦綠過的（沒有連結）：手動叫照跑，換正式版要兩邊都過；定時的不用。
    ['workflow_dispatch', [[live(sha, 'SUCCESS')]], {}, 'run=yes\n', went],
    ['push', [[live(sha, 'SUCCESS')]], {}, 'run=no\n', []],
    ['push', ['down'], {}, 'run=yes\n', went],
    ['push', [[live(sha)]], { NO_MARK: '1' }, 'run=yes\n', []],
  ]) {
    const r = await s.run(['due', event], plan, { ...vars, ...more });
    assert.deepEqual([r.code, r.out, r.marks], [0, out, marks], `${event} ${r.err}`);
  }
  await s.run(['due', 'push'], [[live(sha)]], vars);
  assert.match(s.read('marks')[0], /\|大檢查\|https:\/\/gh\/o\/r\/actions\/runs\/7$/);
});

test('end：收下載下來的 9 台結果合起來標；收不到標沒跑完；合起來的寫進 result.txt；標不上去這一輪就是紅的', async () => {
  const s = site();
  const all = join(s.repo, 'target/checks/all');
  const file = join(s.repo, 'target/checks/result.txt');
  // 一台一個資料夾，名字 GitHub 取的，內容才算數。text 是 null 的只交了 who.txt（檢查沒跑完）。
  const hand = (machine, attempt, text) => {
    const at = join(all, `result-${machine.replace(/\W+/g, '-')}-${attempt}`);
    s.put(join(at, 'who.txt'), `${attempt}\n${machine}\n`);
    if (text !== null) s.put(join(at, 'result.txt'), text);
  };
  const each = (first) => MACHINES.forEach((m, i) => hand(m, 1, i === 0 ? first : m.startsWith('rust') ? `第 ${m[6]} 份過（共 4 份）\n` : m.startsWith('browser') ? `瀏覽器這一種過（${m.slice(9, -1)}）\n` : '全過\n'));
  for (const [setup, mark] of [
    [() => {}, 'error|沒跑完：basic、rust (1)、rust (2)、rust (3)、rust (4)、browser (fake 1/3)、browser (fake 2/3)、browser (fake 3/3)、browser (real)'],
    [() => each('測試：過\n全過\n'), 'success|全過'],
    [() => each('紅：clippy\n'), 'failure|紅：basic：clippy'],
    [() => each(null), 'error|沒跑完：basic'],
    [() => { each('紅：clippy\n'); hand('basic', 2, '全過\n'); }, 'success|全過（basic 重跑才過）'],
  ]) {
    rmSync(all, { recursive: true, force: true });
    setup();
    const r = await s.run(['end'], [[]]);
    assert.deepEqual([r.code, r.marks], [0, [`${s.head()}|${mark}`]], r.err);
    assert.equal(readFileSync(file, 'utf8').trimEnd().split('\n').at(-1), mark.split('|')[1]);
  }
  // 沒有 who.txt 的說不出是哪台，不算。
  rmSync(all, { recursive: true, force: true });
  each('全過\n');
  rmSync(join(all, 'result-basic-1', 'who.txt'));
  assert.deepEqual((await s.run(['end'], [[]])).marks, [`${s.head()}|error|沒跑完：basic`]);
  rmSync(all, { recursive: true, force: true });
  each(`紅：${'測'.repeat(200)}\n`);
  const long = [...(await s.run(['end'], [[]])).marks[0].split('|')[2]];
  assert.deepEqual([long.length, long.at(-1)], [140, '…']); // GitHub 超過就不收
  const r = await s.run(['end'], [[]], { NO_MARK: '1' });
  assert.equal(r.code, 2);
  assert.match(r.err, /連不上 api\.github\.com/);
});

test('green：有沒有綠點、問某一筆、查不到，結束碼分得開', async () => {
  const s = site();
  const [a, b] = ['a'.repeat(40), 'b'.repeat(40)];
  const list = [live(b, 'FAILURE'), live(a, 'SUCCESS')];
  for (const [args, plan, code, out] of [
    [[], [list], 0, `${a}\n`], [[a], [list], 0, `${a}\n`], [[b], [list], 1, ''], [['c'.repeat(40)], [list], 1, ''],
    [[], [[live(b, 'PENDING')]], 1, ''], [[], ['down'], 2, ''], [[a], ['down'], 2, ''],
  ]) {
    const r = await s.run(['green', ...args], plan);
    assert.deepEqual([r.code, r.out], [code, out], `${args} ${r.err}`);
  }
});

test('green：從捷徑路徑叫也真的去查，不能什麼都沒問就回 0（scripts/stage.sh 靠它擋沒測過的）', async () => {
  const s = site();
  const a = 'a'.repeat(40);
  symlinkSync(s.repo, join(s.dir, 'link'));
  writeFileSync(join(s.dir, 'plan.json'), JSON.stringify([[live(a)]]));
  const child = spawn(process.execPath, [join(s.dir, 'link/scripts/batch.mjs'), 'green', a], { cwd: root, env: { ...process.env, PATH: `${s.bin}:/usr/bin:/bin`, FAKE: s.dir }, timeout: 60_000 });
  assert.equal(await new Promise((ok) => { child.on('close', ok); }), 1);
});

test('green --github：只認在 GitHub 上綠的；在自己的電腦綠的不算，查不到分得開', async () => {
  const s = site();
  const a = 'a'.repeat(40);
  const by = (state, targetUrl) => [[{ ...commit('a', state, { targetUrl }), oid: a }]];
  for (const [plan, code, out] of [
    [by('SUCCESS', RUN), 0, `${a}\n`], [by('SUCCESS', null), 1, ''], [by('FAILURE', RUN), 1, ''], [by('SUCCESS', 'https://x/other'), 1, ''], [['down'], 2, ''],
  ]) {
    const r = await s.run(['green', '--github', a], plan);
    assert.deepEqual([r.code, r.out], [code, out], r.err);
  }
});

test('state：那一筆到哪了，每一種的結束碼與印的字；在哪裡跑的分得出來，查不到不說成別種', async () => {
  const s = site();
  const a = 'a'.repeat(40);
  const by = (state, targetUrl, description = '說明', min = 1) => [[live('b'.repeat(40), 'PENDING'), { ...live(a, state, min), status: { context: { ...live(a, state, min).status.context, targetUrl, description } } }]];
  for (const [plan, code, out] of [
    [by('SUCCESS', RUN), 0, `全過（在 GitHub，${RUN}）\n`],
    [by('SUCCESS', null), 0, '全過（只在自己的電腦，換正式版前還要在 GitHub 全過）\n'],
    [by('FAILURE', RUN, '紅：測試（guard）'), 1, `紅了：測試（guard）（在 GitHub，${RUN}）\n`],
    [by('FAILURE', null, '在自己的電腦跑：紅：測試（guard）'), 1, '紅了：測試（guard）（在自己的電腦）\n'],
    [by('PENDING', RUN), 3, `在跑（在 GitHub，${RUN}）\n`],
    [by('PENDING', null), 3, '在跑（在自己的電腦）\n'],
    [by('PENDING', RUN, '在跑', 91), 4, '還沒測\n'],
    [by('ERROR', RUN), 4, '沒跑完\n'],
    // 別筆在跑、它自己沒標過：不能說成在跑。
    [[[live('b'.repeat(40), 'PENDING'), live(a)]], 4, '還沒測\n'],
    [['down'], 2, ''],
  ]) {
    const r = await s.run(['state', a], plan);
    assert.deepEqual([r.code, r.out, r.asked], [code, out, 1], r.err);
  }
});

test('state --wait-start：等剛叫的那一輪開始；綠的、紅的馬上回，等不到照現在的說', async () => {
  const s = site();
  const a = 'a'.repeat(40);
  const [none, runs, green, red, broken] = [undefined, 'PENDING', 'SUCCESS', 'FAILURE', 'ERROR'].map((x) => [live(a, x)]);
  const many = (n, x) => Array(n).fill(x);
  for (const [name, plan, code, asked, waited] of [
    ['已經在跑', [runs], 3, 1, false],
    ['已經全過', [green], 0, 1, false],
    ['已經紅了：不等', [red], 1, 1, false],
    ['還沒測，後來在跑', [none, none, runs], 3, 3, true],
    ['上次沒跑完，重叫後在跑', [broken, runs], 3, 2, true],
    ['等的時候紅了', [none, red], 1, 2, true],
    ['一直沒開始', [none], 4, 7, true],
    ['中間斷線幾次照等，不算它沒開始', [none, ...many(5, 'down'), ...many(5, none), runs], 3, 12, true],
    ['第一次就查不到', ['down'], 2, 1, false],
    ['等的時候一直斷線', [none, 'down'], 2, 7, true],
  ]) {
    const r = await s.run(['state', a, '--wait-start'], plan, { BATCH_TICK_MS: '1' });
    assert.deepEqual([r.code, r.asked], [code, asked], `${name}：${r.out}${r.err}`);
    // 等之前說一句，免得看起來像卡住；只說一次，而且不混進給 stage.sh 讀的那一行。
    assert.equal(r.err.split('最多等約 3 分鐘').length - 1, waited ? 1 : 0, name);
    assert.equal(r.out.split('\n').length, code === 2 ? 1 : 2, name);
  }
  // 沒帶就只問一次。
  assert.equal((await s.run(['state', a], [none, runs])).asked, 1);
});

test('參數寫錯印用法、結束碼 2，什麼都沒問', async () => {
  const s = site();
  for (const args of [
    [], ['stauts'], ['status', '--wiat'], ['status', 'main'], ['status', '--wait', 'rc/x'], ['due'], ['local', 'x'], ['green', 'a', 'b'], ['green', ''], ['green', '--github'], ['green', '--github', ''], ['green', '--github', 'a', 'b'],
    ['state'], ['state', '--wait-start'], ['state', 'a', 'b'], ['state', 'a', '--wait-start', 'b'], ['picked'], ['picked', 'a', 'b'], ['keeps', 'a'], ['keeps', 'a', 'b', 'c'], ['ci', 'x'],
  ]) {
    const r = await s.run(args, [[]]);
    assert.equal(r.code, 2, String(args));
    assert.match(r.err, /^node scripts\/batch\.mjs due [^]*batch\.mjs status \[rc\/<名字>\] \[--wait\]\n[^]*batch\.mjs keeps [^\n]*\n[^\n]*2 查不出\n[^\n]*batch\.mjs ci [^\n]*\n$/, String(args));
    assert.deepEqual(s.read('calls'), [], String(args));
  }
});

test('status：印得出正式版與測試環境裝著哪一筆；沒有紀錄的不印', async () => {
  const s = site();
  const list = [[live('a'.repeat(40), 'SUCCESS')]];
  let r = await s.run(['status'], list);
  assert.equal(r.code, 0, r.err);
  assert.doesNotMatch(r.out, /正式版|測試環境/);
  s.put(join(s.dir, 'home/.local/share/foreman/installed-commit'), `${'c'.repeat(40)}\n`);
  s.put(join(s.dir, 'home/.local/share/foreman-stage/deployed'), `${'d'.repeat(40)}\n`);
  r = await s.run(['status'], list);
  assert.match(r.out, /\n正式版：cccccccc\n測試環境：dddddddd\n$/);
  assert.equal((await s.run(['status'], ['down'])).code, 2);
});

test('status：在自己的電腦跑的印紀錄檔與定時上次看的時間；太久沒動靜印 ⚠；GitHub 跑的不印紀錄', async () => {
  const s = site();
  const a = 'a'.repeat(40);
  const share = join(s.dir, 'home/.local/share/foreman-batch');
  const state = (minutesAgo) => s.put(join(share, 'state.json'), JSON.stringify({ at: Date.now() - minutesAgo * 60_000, note: '不用跑：最新一筆已經全過' }));
  const log = (day, oid) => { const f = join(share, 'logs', `2027-01-0${day}T000000000-${oid.repeat(8)}.log`); s.put(f, ''); return f; };
  const status = async (plan) => (await s.run(['status'], [plan])).out;
  assert.doesNotMatch(await status([live(a, 'SUCCESS')]), /紀錄|定時/);
  log(1, 'a');
  const last = log(2, 'a');
  log(3, 'b');
  state(4);
  let out = await status([live(a, 'SUCCESS', 0)]);
  assert.ok(out.endsWith(`\n那一輪的紀錄：${last}\n這台的定時：4 分鐘前，不用跑：最新一筆已經全過\n`), out);
  // 同一筆又用 local 重跑過（不留紀錄檔）：不能指到前一輪的檔。
  utimesSync(last, new Date(), new Date(Date.now() - 6 * 60_000));
  assert.doesNotMatch(await status([live(a, 'SUCCESS', 0)]), /那一輪的紀錄/);
  state(89);
  assert.doesNotMatch(await status([live(a, 'SUCCESS')]), /⚠/);
  state(91);
  assert.match(await status([live(a, 'SUCCESS')]), /\n⚠ 這台的定時很久沒動靜[^\n]*上次是 91 分鐘前/);
  log(4, 'a');
  out = await status([{ ...commit('a', 'SUCCESS', { targetUrl: RUN, createdAt: new Date().toISOString() }), oid: a }]);
  assert.doesNotMatch(out, /紀錄/);
  for (const bad of ['{', 'null']) {
    s.put(join(share, 'state.json'), bad);
    assert.doesNotMatch(await status([live(a, 'SUCCESS')]), /定時/);
  }
});

test('status --wait：只認剛叫的那一輪自己的結果；沒開始、沒有結果都明說、結束碼 3', async () => {
  const s = site();
  const [a, b] = ['a'.repeat(40), 'b'.repeat(40)];
  const old = live(b, 'SUCCESS', 300);
  const stale = live(a, 'FAILURE', 300); // 上一輪的紅
  const runs = live(a, 'PENDING', 1);
  const other = live(b, 'PENDING', 1);
  const many = (n, x) => Array(n).fill(x);
  for (const [name, plan, code, word, asked] of [
    ['前一筆是綠的，這一輪一直沒開始', [[live(a), old]], 3, /等的那一輪還沒開始：aaaaaaaa/, 7],
    ['自己是上一輪的紅，這一輪一直沒開始', [[stale, old]], 3, /等的那一輪還沒開始：aaaaaaaa/, 7],
    ['上一輪的紅，跑起來後變綠', [[stale], [runs], [live(a, 'SUCCESS', 0)]], 0, /最新的綠點：aaaaaaaa/, 3],
    ['跑起來後紅了', [[live(a)], [runs], [live(a, 'FAILURE', 0)]], 1, /紅　　aaaaaaaa/, 3],
    ['跑起來後沒跑完', [[runs], [live(a, 'ERROR', 0)]], 1, /沒跑完aaaaaaaa/, 2],
    ['別輪先在跑超過上限：不算這一輪的時間，也不算它沒開始', [...many(50, [live(a), other]), [runs], [live(a, 'SUCCESS', 0)]], 0, /最新的綠點：aaaaaaaa/, 52],
    ['等的時候又合進一張：照樣等原本那筆', [[live(a)], [live('e'.repeat(40)), runs], [live('e'.repeat(40)), live(a, 'SUCCESS', 0)]], 0, /最新的綠點：aaaaaaaa/, 3],
    ['開始了，記號失效還沒有結果', [[live(a)], [runs], [live(a, 'PENDING', 91)]], 3, /開始了，但一直沒有結果：aaaaaaaa/, 3],
    ['開始了，等到上限還沒有結果', [[runs]], 3, /開始了，但一直沒有結果：aaaaaaaa/, 21],
    ['中間斷線幾次照等', [[runs], ...many(5, 'down'), [live(a, 'SUCCESS', 0)]], 0, /最新的綠點：aaaaaaaa/, 7],
    ['斷線幾次、好了、又斷幾次：各算各的', [[runs], ...many(5, 'down'), [runs], ...many(5, 'down'), [live(a, 'SUCCESS', 0)]], 0, /最新的綠點：aaaaaaaa/, 13],
    ['還沒開始時斷線幾次：不算它沒開始', [...many(4, [live(a)]), ...many(4, 'down'), [live(a)], [runs], [live(a, 'SUCCESS', 0)]], 0, /最新的綠點：aaaaaaaa/, 11],
    ['還沒開始就一直斷線：是查不到，不是沒開始', [...many(3, [live(a)]), 'down'], 2, /^$/, 9],
    ['一直斷線', [[runs], 'down'], 2, /^$/, 7],
  ]) {
    const r = await s.run(['status', '--wait'], plan, { BATCH_TICK_MS: '1', BATCH_MAX_TICKS: '20' });
    assert.deepEqual([r.code, r.asked], [code, asked], `${name}：${r.out}${r.err}`);
    assert.match(r.out, word, name);
  }
});

test('local：跑完照結果標；已經綠的、在跑的、查不到的一次都不標', async () => {
  const s = site();
  const sha = s.head();
  const began = `${sha}|pending|在跑（本機）`;
  const full = ['cargo fetch --locked', 'checks full'];
  for (const [plan, code, marks, ran, word] of [
    [[[live(sha)]], 0, [began, `${sha}|success|在自己的電腦跑：全過`], full, /標成：在自己的電腦跑：全過/],
    [[[live(sha, 'FAILURE')]], 0, [began, `${sha}|success|在自己的電腦跑：全過`], full, /標成：在自己的電腦跑：全過/],
    [[[live(sha, 'SUCCESS')]], 0, [], full.slice(0, 1), /已經是綠的/],
    [[[live(sha, 'PENDING')]], 3, [], full.slice(0, 1), /正在別處跑/],
    [['down'], 2, [], full.slice(0, 1), /連不上 api/],
  ]) {
    const r = await s.run(['local'], plan);
    assert.deepEqual([r.code, r.marks, r.ran], [code, marks, ran], r.out + r.err);
    assert.match(r.out + r.err, word);
  }
  // 環境裡剛好有 GitHub 那一輪的編號也不帶連結：帶了會被當成在 GitHub 上跑過。
  await s.run(['local'], [[live(sha)]], { GITHUB_RUN_ID: '7' });
  assert.deepEqual(s.read('marks').map((l) => l.split('|')[4]), ['', '']);
  const red = site('mkdir -p target/checks; echo 紅：clippy > target/checks/result.txt; exit 1');
  const r = await red.run(['local'], [[live(red.head())]]);
  assert.deepEqual([r.code, r.marks.at(-1)], [1, `${red.head()}|failure|在自己的電腦跑：紅：clippy`]);
});

test('local：檢查那支沒跑起來、沒跑完，不能照上一次留下的「全過」標綠', async () => {
  const old = '排版：過，1 秒\n全過\n';
  for (const [name, checks] of [['什麼都沒做就結束', 'exit 0'], ['中途被砍', 'kill -9 $$'], ['寫了全過卻回 2', 'mkdir -p target/checks; echo 全過 > target/checks/result.txt; exit 2'], ['找不到 bash', '']]) {
    const s = site(checks);
    s.put(join(s.repo, 'target/checks/result.txt'), old);
    for (const tool of ['git', 'sh']) symlinkSync(`/usr/bin/${tool}`, join(s.bin, tool));
    const r = await s.run(['local'], [[live(s.head())]], name === '找不到 bash' ? { PATH: s.bin } : {});
    assert.deepEqual([r.code, r.marks.at(-1)], [1, `${s.head()}|error|在自己的電腦跑：沒跑完，沒有結果`], name + r.out + r.err);
    assert.equal(r.ran.includes('checks full'), name !== '找不到 bash', name);
  }
});

test('local：上一次的結果刪不掉就停，什麼都沒標', async () => {
  const s = site();
  mkdirSync(join(s.repo, 'target/checks/result.txt'), { recursive: true });
  const r = await s.run(['local'], [[live(s.head())]]);
  assert.deepEqual([r.code, r.marks, r.ran.includes('checks full')], [1, [], false], r.out + r.err);
  assert.match(r.err, /什麼都沒標：上一次的結果刪不掉/);
});

test('local：會測錯或跑不動的先停，還沒標任何東西', async () => {
  const s = site();
  const plan = () => [[live(s.head())]];
  const stops = async (word, vars) => {
    const r = await s.run(['local'], plan(), vars);
    assert.deepEqual([r.code, r.marks, r.ran.filter((l) => l.startsWith('checks'))], [1, [], []], r.out + r.err);
    assert.match(r.err, word);
  };
  await stops(/找不到 playwright/, { NO_PLAYWRIGHT: '1' });
  await stops(/外部套件抓不下來/, { NO_CARGO_NET: '1' });
  rmSync(join(s.bin, 'cargo'));
  await stops(/找不到 cargo$/m);
  s.put(join(s.repo, 'new.txt'), '還沒提交');
  await stops(/還沒提交的改動/);
  s.git('add', '-A');
  s.git('commit', '-q', '-m', '還沒推');
  await stops(/不在主分支/);
  s.git('remote', 'set-url', 'origin', join(s.dir, 'nowhere.git'));
  await stops(/連不上 GitHub/);
});

test('local：跑的時候版本或檔案變了、被停掉，就算結果檔寫全過也標沒跑完', async () => {
  const pass = 'mkdir -p target/checks; echo 全過 > target/checks/result.txt';
  const broken = (s, sha, r) => assert.deepEqual([r.code, r.marks.at(-1)], [1, `${sha}|error|在自己的電腦跑：沒跑完，沒有結果`], r.out + r.err);
  for (const change of ['echo x > new.txt', 'git -c user.name=t -c user.email=t@t commit -q --allow-empty -m 又一張']) {
    const s = site(`${pass}; ${change}`);
    const sha = s.head();
    broken(s, sha, await s.run(['local'], [[live(sha)]]));
  }
  // 假的那支收到 TERM 就停，停之前留下「全過」、結束碼還是 0（真的是 143）：只靠「被叫停過」這一項也不能標綠。
  const s = site(`${pass}; trap 'echo 停了 >> "$FAKE/ran"; exit 0' TERM; echo 準備好了 >> "$FAKE/ran"; for i in $(seq 200); do sleep 0.1; done`);
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
    const r = await s.run(['local'], [[live(s.head())]], {}, async (child) => {
      // 等到它裝好 trap 才送：機器忙時，早一步送到的話它會直接被砍，不會留下「停了」。
      for (let i = 0; i < 1200 && !s.read('ran').includes('準備好了'); i += 1) await new Promise((ok) => setTimeout(ok, 25));
      child.kill(signal);
    });
    broken(s, s.head(), r);
    assert.equal(r.ran.at(-1), '停了', signal);
  }
});

// 急修用的提交，真的用 git 做：主分支是 第一張 → 功能 → 修正 → 另一筆修正；急修都從第一張（當成正式版）長出來。
function hotfixes() {
  const s = site();
  const { git, repo } = s;
  const save = (file, message) => { s.put(join(repo, file), `${message}\n`); git('add', '-A'); git('commit', '-q', '-m', message); return s.head(); };
  const base = s.head();
  const feature = save('b.txt', 'feat: 還沒測完的功能');
  const fix = save('c.txt', 'fix: 修正');
  const fix2 = save('d.txt', 'fix: 另一筆修正');
  git('push', '-q', 'origin', 'main');
  const from = (sha) => git('switch', '-q', '--detach', sha);
  const pick = (at, ...shas) => { from(at); git('cherry-pick', '-x', ...shas); return s.head(); };
  // 說明自己寫的一筆：body 是第二行以後。
  let n = 0;
  const forge = (at, body) => { from(at); return save(`forged-${(n += 1)}.txt`, `fix: 寫的 ${n}\n\n${body}`); };
  const said = (sha) => `(cherry picked from commit ${sha})`;
  return { ...s, base, feature, fix, fix2, from, pick, forge, said };
}
const short = (sha) => sha.slice(0, 8);

test('picked：不在主分支上的每一筆都要是從主分支挑過來的，不是的逐筆印出來', async () => {
  const s = hotfixes();
  const { base, fix, fix2, said } = s;
  const picked = s.pick(base, fix);
  const hand = s.forge(picked, '沒寫從哪來');
  const [stray, unknown] = [s.forge(base, said(hand)), s.forge(base, said('1'.repeat(40)))];
  s.from(picked);
  // 連說明都寫了來源的合併提交也不算：它把主分支還沒測完的整個帶進來。
  s.git('merge', '-q', '--no-ff', '-m', `併主分支\n\n${said(fix)}`, 'origin/main');
  const merged = s.head();
  for (const [name, sha, bad] of [
    ['主分支上的', fix2, []],
    ['挑過來的', picked, []],
    ['挑兩筆', s.pick(base, fix, fix2), []],
    ['兩筆壓成一筆，兩個來源都在', s.forge(base, `${said(fix)}\n${said(fix2)}`), []],
    ['挑過來的上面疊一筆手寫的，只列手寫的', hand, [hand]],
    ['來源編號不在主分支上', stray, [stray]],
    ['來源編號根本沒有這筆', unknown, [unknown]],
    ['把主分支整個併進來', merged, [merged]],
  ]) {
    const r = await s.run(['picked', sha], [[]]);
    assert.deepEqual([r.code, r.out.split('\n').filter(Boolean).map((l) => l.slice(0, 8)), r.asked], [bad.length ? 1 : 0, bad.map(short), 0], `${name}：${r.out}${r.err}`);
  }
  for (const [name, body] of [['兩個來源一好一壞', `${said(fix)}\n${said(hand)}`], ['內文提到那句、不是自己一行', `跟 ${said(fix)} 一樣的改法`], ['編號沒寫全', said(fix.slice(0, 12))]]) {
    const sha = s.forge(base, body);
    const r = await s.run(['picked', sha], [[]]);
    assert.deepEqual([r.code, r.out.slice(0, 8)], [1, short(sha)], name);
  }
  const r = await s.run(['picked', '1'.repeat(40)], [[]]);
  assert.deepEqual([r.code, r.out], [2, ''], r.err);
});

test('keeps：正式版急修過的，換上去的那一筆少了哪幾筆', async () => {
  const s = hotfixes();
  const { base, feature, fix, fix2, said } = s;
  const picked = s.pick(base, fix);
  const both = s.forge(base, `${said(fix)}\n${said(fix2)}`);
  const hand = s.forge(base, '沒寫從哪來');
  for (const [name, was, sha, lost] of [
    ['正式版沒急修過', base, feature, []],
    ['主分支上比修正早的', picked, feature, [picked]],
    ['主分支上有修正的', picked, fix, []],
    ['另一條急修也挑了同一筆', picked, s.pick(base, fix2, fix), []],
    ['另一條急修沒挑這一筆', picked, s.pick(base, fix2), [picked]],
    ['兩個來源只有一個在', both, fix, [both]],
    ['沒有來源編號的，疊在它上面就有', hand, s.pick(hand, fix), []],
    ['沒有來源編號的，主分支上認不出來', hand, fix2, [hand]],
  ]) {
    const r = await s.run(['keeps', was, sha], [[]]);
    assert.deepEqual([r.code, r.out.split('\n').filter(Boolean).map((l) => l.slice(0, 8))], [lost.length ? 1 : 0, lost.map(short)], `${name}：${r.out}${r.err}`);
  }
  for (const args of [[picked, '1'.repeat(40)], ['1'.repeat(40), picked]]) assert.equal((await s.run(['keeps', ...args], [[]])).code, 2, String(args));
});

test('due：rc 分支上混進不是挑過來的，標紅、不跑；查不出來、標不上去也不跑。別的分支照舊', async () => {
  const s = hotfixes();
  const picked = s.pick(s.base, s.fix);
  const hand = s.forge(picked, '沒寫從哪來');
  const red = [`${hand}|failure|紅：不是從主分支挑過來的：${short(hand)}`];
  const rc = 'refs/heads/rc/2026-12-28';
  const due = (sha, ref, more = {}) => s.run(['due', 'workflow_dispatch'], [[live(sha)]], { GITHUB_SHA: sha, GITHUB_REF: ref, ...more });
  for (const [name, sha, ref, more, out, marks] of [
    ['合規矩', picked, rc, {}, 'run=yes\n', [`${picked}|pending|在跑`]],
    ['混進手寫的', hand, rc, {}, 'run=no\n', red],
    ['混進手寫的、又標不上去', hand, rc, { NO_MARK: '1' }, 'run=no\n', []],
    ['不是 rc 的分支', hand, 'refs/heads/measure/rc/x', {}, 'run=yes\n', [`${hand}|pending|在跑`]],
  ]) {
    const r = await due(sha, ref, more);
    assert.deepEqual([r.code, r.out, r.marks], [0, out, marks], `${name}：${r.err}`);
  }
  // 急修照 README 在 GitHub 上跑的那一輪，標的就帶那輪的連結：換正式版前「在 GitHub 上也全過」直接成立，不用再叫一輪。
  const on = { GITHUB_RUN_ID: '7', GITHUB_SERVER_URL: 'https://github.com', GITHUB_REPOSITORY: 'o/r' };
  await due(picked, rc, on);
  const link = s.read('marks')[0].split('|').at(-1);
  assert.equal((await s.run(['green', '--github', picked], [[{ ...live(picked), status: { context: { ...live(picked, 'SUCCESS').status.context, targetUrl: link } } }]])).code, 0, link);
  // 只在自己的電腦綠過的急修，手動叫照樣在 GitHub 再跑一輪。
  const local = { ...live(picked), status: { context: { ...live(picked, 'SUCCESS').status.context, targetUrl: null } } };
  assert.equal((await s.run(['due', 'workflow_dispatch'], [[local]], { GITHUB_SHA: picked, GITHUB_REF: rc, ...on })).out, 'run=yes\n');
  s.git('update-ref', '-d', 'refs/remotes/origin/main');
  const r = await due(picked, rc);
  assert.deepEqual([r.code, r.out, r.marks], [0, 'run=no\n', [`${picked}|error|沒跑完，沒有結果`]], r.err);
  assert.match(r.err, /查不出每一筆從哪來/);
});

test('local：挑過來的照跑、混進手寫的停下，還沒標任何東西', async () => {
  const s = hotfixes();
  const picked = s.pick(s.base, s.fix);
  let r = await s.run(['local'], [[live(picked)]]);
  assert.deepEqual([r.code, r.marks.at(-1)], [0, `${picked}|success|在自己的電腦跑：全過`], r.out + r.err);
  const hand = s.forge(picked, '沒寫從哪來');
  r = await s.run(['local'], [[live(hand)]]);
  assert.deepEqual([r.code, r.marks, r.ran], [1, [], []], r.out + r.err);
  assert.match(r.err, new RegExp(`也不是從那裡挑過來的：\\n${short(hand)}  fix: `));
  assert.doesNotMatch(r.err, new RegExp(short(picked)));
});

test('status：沒給分支問主分支，給了 rc/ 就問那條；沒有那條分支要說', async () => {
  const s = site();
  const a = 'a'.repeat(40);
  const plan = [[live(a)], [live(a, 'PENDING', 1)], [live(a, 'SUCCESS', 0)]];
  const refs = () => new Set(s.read('calls').map((l) => JSON.parse(l).find((x) => x.startsWith('ref='))));
  for (const [args, ref] of [[['status'], 'main'], [['status', '--wait'], 'main'], [['status', 'rc/x'], 'rc/x'], [['status', 'rc/x', '--wait'], 'rc/x'], [['green'], 'main']]) {
    await s.run(args, plan);
    assert.deepEqual(refs(), new Set([`ref=refs/heads/${ref}`]), String(args));
  }
  const r = await s.run(['status', 'rc/x'], [null]);
  assert.deepEqual([r.code, r.out], [2, '']);
  assert.match(r.err, /沒有 rc\/x 這條分支/);
});

// 一台的紀錄，GitHub 原本的樣子：每行前面有時間。steps 是每一步的那行，files 是測試檔的那幾行。
const ciLog = (kind, lines) => [`這次算：${kind}`, '後端測試跑 40 個、留給大檢查 220 個', ...lines].map((l) => `2026-12-30T02:20:11.1234567Z ${l}`).join('\n');
const testsLog = (kind, build, tests, files) => ciLog(kind, [
  '==== 測試', ...files.map(([n, name]) => `過    ${n} 秒  foreman/${name}`), `43 個測試檔：43 過、0 不過；跑了 ${tests} 秒（最多同時 6 個）`, `---- 測試：過，${build + tests} 秒`, '==== 結果', `測試：過，${build + tests} 秒`, '第 2 份過（共 4 份）',
]);

test('小檢查花多久：從紀錄讀出這次算哪一種、慢在編譯還是測試、最久的 3 個檔', () => {
  const files = [['6.1', 'a'], ['61.7', 'checks_script'], ['48.0', 'stage_script_readme'], ['7.0', 'b']];
  assert.deepEqual(readLog(testsLog('只改網頁', 95, 62, files), 187), {
    kind: '只改網頁',
    steps: [['編譯測試', 95], ['測試', 62], ['準備機器', 30]],
    files: [['checks_script', 62], ['stage_script_readme', 48], ['b', 7]],
  });
  assert.deepEqual(readLog(ciLog('一般改動', ['---- 排版：過，2 秒', '---- clippy：過，64 秒', '---- 網頁測試：過，24 秒']), 100).steps, [['clippy', 64], ['網頁測試', 24], ['準備機器', 10], ['排版', 2]]);
  // 舊的那版、不認得的字、還沒跑到任何一步、整份是空的：都是讀不出來，不能猜一種。
  for (const text of ['---- clippy：過，64 秒', ciLog('不認得', ['---- clippy：過，64 秒']), ciLog('constructor', ['---- clippy：過，64 秒']), ciLog('只改網頁', []), '']) assert.equal(readLog(text, 100).kind, null, text);
  // 只改文件：哪一台最後結束都一樣不算。
  for (const lines of [[], ['---- 測試分類：過，1 秒', '---- 排版：過，0 秒']]) assert.deepEqual(readLog(ciLog('一般改動', ['只改文件，不跑測試', ...lines]), 40), { skip: true });
  assert.deepEqual([[3], [1, 9, 2], [2, 3], [2.6, 2.7, 9, 1]].map(median), [3, 2, 2.5, 2.7]);
});

test('小檢查花多久：測試跑完另列的「最慢的十個測試檔」不會把同一個檔多算一次', () => {
  const files = [['61.7', 'checks_script'], ['48.0', 'stage_script_readme'], ['7.0', 'b']];
  // test-parallel.sh 印的樣子：每行空白開頭，排在總結那行前面。
  const slowest = ['最慢的十個測試檔（只列、不擋）：', '     61.7 秒  foreman/checks_script', '     48.0 秒  foreman/stage_script_readme', '      7.0 秒  foreman/b'];
  const log = ciLog('只改網頁', [
    '==== 測試', ...files.map(([n, name]) => `過    ${n} 秒  foreman/${name}`), ...slowest,
    '43 個測試檔：43 過、0 不過；跑了 62 秒（最多同時 6 個）', '---- 測試：過，157 秒', '第 2 份過（共 4 份）',
  ]);
  assert.deepEqual(readLog(log, 187).files, [['checks_script', 62], ['stage_script_readme', 48], ['b', 7]]);
});

// 假的 gh：照 ci.json 回。每一輪有 test 那台與 4 台 rust；最後結束的是第 4 台，只有它的紀錄拿得到。
// browser 是瀏覽器那幾台 [第幾秒結束, 紀錄]，比 rust 晚結束。沒帶 --allow-escape-sequences 就不給看紀錄，跟真的 gh 一樣。
const GH_CI = `#!${process.execPath}
const w = JSON.parse(require('node:fs').readFileSync(process.env.FAKE + '/ci.json', 'utf8'));
const path = process.argv.slice(2).find((a) => a.startsWith('repos'));
const say = (x) => console.log(JSON.stringify(x));
const at = (r, s) => new Date(r.at + s * 1000).toISOString();
if (w.down) { console.error('連不上 api.github.com'); process.exit(1); }
const id = Number(/\\/(?:runs|jobs)\\/(\\d+)/.exec(path)?.[1]);
if (path.includes('/variables')) say({ variables: w.prTests ? [{ name: 'PR_TESTS', value: w.prTests }] : [] });
else if (path.includes('/workflows/ci.yml/runs?status=success')) say({ workflow_runs: w.rounds.map((r) => ({ id: r.id, created_at: at(r, -99), run_started_at: at(r, 0), run_attempt: r.again ? 2 : 1, html_url: 'https://x/runs/' + r.id })) });
else if (path.endsWith('/logs')) {
  if (!process.argv.includes('--allow-escape-sequences')) { console.error('refusing to print: response contains escape sequences'); process.exit(1); }
  const web = w.rounds.flatMap((x) => (x.browser ?? []).map(([, log], i) => [x.id * 10 + 5 + i, log])).find(([n]) => n === id);
  if (web) { console.log(web[1]); process.exit(0); }
  const r = w.rounds.find((x) => x.id * 10 + 4 === id);
  if (!r || r.gone) { console.error('gh: Not Found (HTTP 404)'); process.exit(1); }
  console.log(r.log);
} else if (path.includes('/jobs')) {
  const r = w.rounds.find((x) => x.id === id);
  const job = (n, name, from, to, conclusion = 'success') => ({ id: r.id * 10 + n, name, conclusion, started_at: at(r, from), completed_at: at(r, to) });
  // 開工時間錯開：從第一台開工（test，第 5 秒）算到最後一台結束，不是最久那台自己花的。
  say({ jobs: [job(0, 'test', 5, 60), ...(r.noRust ? [job(9, 'rust', 0, 0, 'skipped')] : [1, 2, 3, 4].map((n) => job(n, 'rust (' + n + ')', 20, n === 4 ? 5 + r.min * 60 : 70))), ...(r.browser ?? []).map(([end], i) => job(5 + i, 'browser (' + i + ')', 20, end))] });
} else say({ private: !!w.private });
`;

test('小檢查花多久：兩類各印量了幾輪、中位數、目標、最近一輪慢在哪；沒跑後端測試、讀不出來、只改文件、按過重跑的不算', async () => {
  const s = site();
  s.put(join(s.bin, 'gh'), GH_CI, 0o755);
  const T = Date.parse('2026-12-30T02:20:00Z');
  const round = (id, min, kind, more = {}) => ({ id, at: T - id * 3_600_000, min, log: testsLog(kind, 95, 30, [[`${10 + id}.0`, 'checks_script'], ['5.0', 'web_pair']]), ...more });
  const see = async (rounds, more = {}) => { writeFileSync(join(s.dir, 'ci.json'), JSON.stringify({ rounds, ...more })); return s.run(['ci'], [[]]); };
  const web = [2.5, 2.9, 3.4, 2.6, 2.7].map((min, i) => round(i + 1, min, '只改網頁'));
  const rest = [5, 9, 4].map((min, i) => round(i + 11, min, '一般改動'));
  const odd = [round(21, 0.9, '只改網頁', { noRust: true }), round(22, 0.8, '只改網頁', { gone: true }), round(23, 0.7, '舊的'), round(24, 99, '只改網頁', { again: true }), round(25, 0.6, '一般改動', { log: ciLog('一般改動', ['只改文件，不跑測試', '---- 測試分類：過，1 秒', '---- 排版：過，0 秒']) })];
  let r = await see([...web, ...rest, ...odd]);
  assert.equal(r.code, 0, r.err);
  const lines = r.out.split('\n');
  assert.equal(lines[0], '只改網頁：量了 5 輪，中位數 2.7 分鐘（目標 3 分鐘，達到）');
  assert.equal(lines[1], '  最近一輪主要慢在編譯測試（95 秒）');
  assert.equal(lines[2], '  12/30 09:20  2.5 分鐘　慢在編譯測試（95 秒）　https://x/runs/1');
  assert.equal(lines[7], '一般改動：量了 3 輪，中位數 5.0 分鐘（目標 6 分鐘，還不到 5 輪，先不下結論）');
  assert.equal(lines.length, 7 + 2 + 3 + 1, r.out);

  // 最後結束的是瀏覽器那台：讀得出類別與最慢的一步。那幾台什麼都沒跑時，慢在哪看前一台，分鐘數照舊算到真正最後結束的。
  const none = ciLog('一般改動', ['==== 結果', '沒跑：瀏覽器，沒改到畫面與送給它的資料', '瀏覽器這一種過（real）']);
  r = await see([
    round(1, 2, '一般改動', { browser: [[245, ciLog('只改網頁', ['==== 瀏覽器配假資料', '---- 瀏覽器配假資料：過，180 秒'])], [125, none]] }),
    round(2, 2, '一般改動', { browser: [[185, none], [184, none]] }),
  ]);
  assert.match(r.out, /^只改網頁：量了 1 輪，中位數 4\.0 分鐘.*\n  最近一輪主要慢在瀏覽器配假資料（180 秒）\n/);
  assert.match(r.out, /\n一般改動：量了 1 輪，中位數 3\.0 分鐘.*\n  最近一輪主要慢在編譯測試（95 秒）\n/);

  // 超過目標：結束碼 1、寫差多少。慢在測試時寫得出是哪幾個檔。
  const slow = web.map((x) => ({ ...x, min: x.min + 1, log: testsLog('只改網頁', 20, 130, [['62.1', 'checks_script'], ['48.2', 'stage_script_readme']]) }));
  r = await see(slow);
  assert.equal(r.code, 1);
  assert.match(r.out, /^只改網頁：量了 5 輪，中位數 3\.7 分鐘（目標 3 分鐘，超過 0\.7 分鐘）\n  最近一輪主要慢在測試：checks_script 62 秒、stage_script_readme 48 秒\n/);
  assert.match(r.out, /\n一般改動：最近 40 輪裡沒有（目標 6 分鐘）\n$/);

  for (const more of [{ private: true }, { prTests: 'No' }, { private: true, prTests: 'yes' }]) {
    r = await see(slow, more);
    assert.deepEqual([r.code, /^GitHub 現在不跑後端測試/.test(r.out)], [0, true], JSON.stringify(more));
  }
  r = await see(slow, { down: true });
  assert.deepEqual([r.code, r.out], [2, '']);
});
