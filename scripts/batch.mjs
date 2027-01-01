#!/usr/bin/env node
// 大檢查（scripts/checks.sh full）的結果記在 GitHub 那筆提交的狀態上，這支負責標與查。全過的那一筆叫綠點，正式版只換得上綠點；測試環境另外收大檢查還在跑的（scripts/stage.sh）。
//
//   node scripts/batch.mjs due <觸發的事件>   full.yml 用：這一筆（GITHUB_SHA）要不要跑，印 run=yes 或 run=no；要跑就先標「在跑」。
//                                             合進來自動看的（push）攢滿 BATCH_SIZE 件還沒測過、或最近一輪是紅的才跑
//   node scripts/batch.mjs end                full.yml 用：收 9 台各自的結果（target/checks/all），合成一份寫進 target/checks/result.txt，標綠、紅或沒跑完
//   node scripts/batch.mjs local              在這台電腦、現在這個資料夾跑一輪，結果標到現在這一筆（定時跑與專用資料夾在 batch-local.mjs）。0 綠、1 紅或停下、2 查不到、3 別處正在跑
//   node scripts/batch.mjs green [[--github] <提交>]  印主分支最新的綠點；給了完整的提交編號就只問那一筆，--github 只認在 GitHub 上綠的。0 是、1 不是或還沒有、2 查不到
//   node scripts/batch.mjs status [rc/<名字>] [--wait]
//                                             現在測到哪、紅在哪、裝著哪一筆。沒給分支看主分支。0 沒有紅的、1 紅或沒跑完、2 查不到、3 有一輪在跑
//                                             --wait 用在剛叫完一輪之後：等那條分支最新那一筆跑完才印；一直沒開始、沒有結果是 3
//   node scripts/batch.mjs state <提交> [--wait-start]  只問那一筆測到哪，印一句。0 全過、1 紅、2 查不到、3 在跑、4 沒跑完或還沒測。--wait-start：還沒測、沒跑完時最多等約 3 分鐘，看它開始了沒
//   node scripts/batch.mjs picked <提交>      急修用：不在主分支上的每一筆，都是從主分支挑過來的嗎。0 是、1 不是（印哪幾筆）、2 查不出
//   node scripts/batch.mjs keeps <正式版那筆> <要裝的>
//                                             正式版急修過的，要裝的這一筆都有嗎。0 有、1 少了（印哪幾筆）、2 查不出
//   node scripts/batch.mjs ci                 合併前的小檢查（ci.yml）最近每一輪花幾分鐘、慢在哪、有沒有超過目標。0 沒超過或還不到 5 輪、1 有一類的中位數超過、2 查不到
//
// 測試用的環境變數（平常不用給）：BATCH_TICK_MS --wait、--wait-start 每隔多久看一次（預設 30 秒）；BATCH_MAX_TICKS 最多看幾次（預設 200）。
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, readdirSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

export const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const NAME = '大檢查';
const RESULT = join(REPO, 'target/checks/result.txt');
// full.yml 的 end 把每台的結果下載到這裡：一台一個資料夾，裡面 who.txt（第幾次跑、台名）與 result.txt（沒跑完就沒有）。
const ALL = join(REPO, 'target/checks/all');
// full.yml 分的 9 台，台名照 GitHub 上顯示的。改 full.yml 的關名或份數時一起改，不一樣的話 tests/ci_files.rs 會紅。
export const MACHINES = ['basic', 'rust (1)', 'rust (2)', 'rust (3)', 'rust (4)', 'browser (fake 1/3)', 'browser (fake 2/3)', 'browser (fake 3/3)', 'browser (real)'];
// 攢滿幾件還沒測過的合併才自動跑。2026-12-30 估的，調只改這裡（文件寫「BATCH_SIZE 件」，README 寫的「現在 N」有測試比對）。
// 壞掉常常到上版那輪才發現、而且一輪裡混了好幾件分不出是誰，就調小；PR 的檢查常常因為大檢查佔著機器要排隊（排進去到開始超過 2 分鐘），就調大。
export const BATCH_SIZE = 10;
// 自動跑的那輪紅了、重跑沒過的那幾台時，那一筆標的「在跑」說明用這個開頭（batch-local.mjs 標）：數件數時它算紅，下一件合進來照樣跑。
export const RERUN = '在跑（重跑';
// 這台電腦自己跑時記東西的地方（scripts/batch-local.mjs 寫，status 讀）。
export const HOME = join(process.env.XDG_DATA_HOME ?? join(homedir(), '.local/share'), 'foreman-batch');
export const STATE = join(HOME, 'state.json');
export const LOGS = join(HOME, 'logs');
// 過了這麼久還寫「在跑」的當成沒跑（整台機器被砍掉時沒人來標結果）：full.yml 一輪最多 60 分鐘，多的是排隊等機器。那邊的上限改了，這裡跟著改；batch-local.mjs 的定時跑到這之前 10 分鐘會被叫停。
export const STALE_MIN = 90;
// --wait 每 30 秒看一次。沒有任何一輪在跑、等的那一筆也沒動靜，看滿 6 次（3 分鐘）就不等：GitHub 平常幾十秒內會開始。常常印「還沒開始」、過一會其實開始了，再加。
const IDLE_TICKS = 6;
// 連續查不到 6 次（約 3 分鐘）才放棄：短暫斷線不要白等一輪。GitHub 常常斷更久再加。
const MAX_MISSED = 6;
// 最多等 200 次（100 分鐘）：比 STALE_MIN 長一點，記號失效的那種先被認出來。STALE_MIN 調高時跟著調。
const MAX_TICKS = Number(process.env.BATCH_MAX_TICKS ?? 200);

export const run = (cmd, args, more = {}) => execFileSync(cmd, args, { cwd: REPO, encoding: 'utf8', maxBuffer: 1 << 26, ...more });
// 問一次平常一兩秒；60 秒還沒回就是卡住了，不要拖住整輪。常常因為這個查不到，再放寬。
export const gh = (...args) => run('gh', ['api', ...args], { timeout: 60_000, stdio: 'pipe' });
const STATUS = `oid messageHeadline committedDate status{context(name:"${NAME}"){state description targetUrl createdAt}}`;
const ask = (body, ...more) =>
  JSON.parse(gh('graphql', '-F', 'owner={owner}', '-F', 'name={repo}', ...more, '-f', `query=${body}`)).data.repository;
const one = (sha) =>
  ask(`query($owner:String!,$name:String!,$sha:GitObjectID!){repository(owner:$owner,name:$name){object(oid:$sha){... on Commit{${STATUS}}}}}`, '-f', `sha=${sha}`).object;
// 那條分支最近 100 筆（GitHub 一次給的上限），新的在前。
export function recent(branch = 'main') {
  const { ref } = ask(`query($owner:String!,$name:String!,$ref:String!){repository(owner:$owner,name:$name){ref(qualifiedName:$ref){target{... on Commit{history(first:100){nodes{${STATUS}}}}}}}}`, '-f', `ref=refs/heads/${branch}`);
  if (!ref) throw new Error(`沒有 ${branch} 這條分支`);
  return ref.target.history.nodes;
}

// 一筆提交現在算什麼：green 全過、red 沒過、broken 沒跑完（不知道好壞）、running 在跑、none 還沒測。
export function stateOf(commit, now = Date.now()) {
  const c = commit?.status?.context;
  const ended = { SUCCESS: 'green', FAILURE: 'red', ERROR: 'broken' }[c?.state];
  if (ended) return ended;
  return c && now - Date.parse(c.createdAt) < STALE_MIN * 60_000 ? 'running' : 'none';
}
const done = (state) => ['green', 'red', 'broken'].includes(state);

// 從第 at 筆往下（新的在前，主分支上一件合併一筆）數到第一筆有結果或在跑的為止：count 是中間幾筆（含第 at 筆），
// lastRed 是停下的那筆紅了、或正在重跑紅的那幾台。沒跑完（broken）不知道好壞，接著往下數。
// 一筆都沒有結果就當成 100 件（GitHub 一次最多給 100 筆，再往前看不到）：比 BATCH_SIZE 多，一定跑。
export function pile(commits, at = 0, now = Date.now()) {
  let count = 0;
  for (const c of commits.slice(at)) {
    const state = stateOf(c, now);
    if (state === 'green' || state === 'red' || state === 'running') {
      return { count, lastRed: state === 'red' || (state === 'running' && (c.status.context.description ?? '').startsWith(RERUN)) };
    }
    count += 1;
  }
  return { count: 100, lastRed: false };
}

// 合進來自動看的（push）：還不知道好壞，而且攢滿了、或最近一輪是紅的（修正一合進來就要知道好了沒）。pile 見 pile()。
// 其他（手動叫）除了已經綠的都跑。只在這台電腦綠過的，手動叫照樣在 GitHub 再跑一次：換正式版要兩邊都過（scripts/stage.sh 的 need_github）。
export const isDue = (event, state, onGitHub = true, { count = 0, lastRed = false } = {}) =>
  event === 'push'
    ? ['none', 'broken'].includes(state) && (count >= BATCH_SIZE || lastRed)
    : state !== 'green' || !onGitHub;
// 本機標的沒有連結，GitHub 標的一定有。
export const onGitHub = (commit) => /\/actions\/runs\/\d/.test(commit?.status?.context?.targetUrl ?? '');

const lastLine = (text) => text?.trimEnd().split('\n').at(-1) ?? '';
// result.txt 的內容 → 要標的狀態與說明。只認最後一行是「全過」（或 end 合出來的「全過（… 重跑才過）」）或「紅：…」；
// 「沒跑完：…」是 end 說得出少了哪幾台；檔不在、讀不懂都是沒跑完，不能當成測過。
export function verdict(text) {
  const last = lastLine(text);
  if (last === '全過' || /^全過（.+ 重跑才過）$/.test(last)) return { state: 'success', description: last };
  if (last.startsWith('紅：')) return { state: 'failure', description: last };
  return { state: 'error', description: last.startsWith('沒跑完：') ? last : '沒跑完，沒有結果' };
}

// 一台過了時最後一行該寫什麼（scripts/checks.sh），由台名推：basic 是「全過」、rust (N) 是「第 N 份過（共 M 份）」、browser (X) 是「瀏覽器這一種過（X）」。
// 要跟台名對得上才算過：指令接錯（例如 4 台都帶 --part 1/4）時，有幾份根本沒跑，不能合成全過。
function passLine(machine, machines) {
  const rust = /^rust \((\d+)\)$/.exec(machine);
  if (rust) return `第 ${rust[1]} 份過（共 ${machines.filter((m) => m.startsWith('rust (')).length} 份）`;
  const browser = /^browser \((.+)\)$/.exec(machine);
  return browser ? `瀏覽器這一種過（${browser[1]}）` : '全過';
}
// 9 台的結果 → 合起來的 result.txt。entries 每筆 { machine, attempt, text }，text 是那台的 result.txt（沒有就是 null）。
// 每台取最後一次跑的；9 台都過才「全過」，更早一次紅、最後一次過的寫「重跑才過」；有一台紅就紅（少的另外寫）；只少不紅是沒跑完。
export function combine(entries, machines = MACHINES) {
  const out = [];
  const [reds, missing, flaky] = [[], [], []];
  for (const machine of machines) {
    const mine = entries.filter((e) => e.machine === machine).sort((a, b) => a.attempt - b.attempt);
    const last = lastLine(mine.at(-1)?.text);
    out.push(`${machine}：${last || '沒有結果'}`);
    if (last.startsWith('紅：')) reds.push(`${machine}：${last.slice(2)}`);
    else if (last !== passLine(machine, machines)) missing.push(machine);
    else if (mine.slice(0, -1).some((e) => lastLine(e.text).startsWith('紅：'))) flaky.push(machine);
  }
  const lacks = missing.length ? `沒跑完：${missing.join('、')}` : '';
  if (reds.length) out.push(`紅：${reds.join('；')}${lacks && `；${lacks}`}`);
  else if (lacks) out.push(lacks);
  else out.push(flaky.length ? `全過（${flaky.join('、')} 重跑才過）` : '全過');
  return `${out.join('\n')}\n`;
}
// 下載下來的每台結果。沒有 who.txt 的說不出是哪一台，不算。
function gather(dir = ALL) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir).flatMap((name) => {
    const at = join(dir, name);
    if (!existsSync(join(at, 'who.txt'))) return [];
    const [attempt, machine] = readFileSync(join(at, 'who.txt'), 'utf8').trim().split('\n');
    const text = existsSync(join(at, 'result.txt')) ? readFileSync(join(at, 'result.txt'), 'utf8') : null;
    return [{ machine: machine?.trim(), attempt: Number(attempt), text }];
  });
}
const cut = (text) => { const chars = [...text]; return chars.length > 140 ? `${chars.slice(0, 139).join('')}…` : text; }; // GitHub 的說明欄最多 140 字
const result = () => verdict(existsSync(RESULT) ? readFileSync(RESULT, 'utf8') : null);

// id 是 GitHub 那一輪的編號，有才帶連結。url 是在 GitHub 外面標時（batch-red.mjs）直接給的完整連結。
export function mark(sha, { state, description }, id = process.env.GITHUB_RUN_ID, url = undefined) {
  const { GITHUB_SERVER_URL: server, GITHUB_REPOSITORY: repo } = process.env;
  const to = url ?? (id ? `${server}/${repo}/actions/runs/${id}` : undefined);
  const link = to ? ['-f', `target_url=${to}`] : [];
  gh(`repos/{owner}/{repo}/statuses/${sha}`, '-f', `state=${state}`, '-f', `context=${NAME}`, '-f', `description=${cut(description)}`, ...link);
}

export const clock = (t) => new Date(t).toLocaleString('zh-TW', { timeZone: 'Asia/Taipei', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hour12: false }).replace(/\s+/g, ' '); // 有的 node 在日期與時間中間放特殊的空白
export const line = (c) => `${c.oid.slice(0, 8)}  ${c.messageHeadline}`;
const WORD = { red: '紅　　', broken: '沒跑完', running: '在跑　', none: '　　　' };

// 主分支那幾筆（新的在前）→ 要印的字與結束碼。installed 是 [哪一套, 提交編號]，沒有紀錄的不給。main 是不是主分支：急修的 rc 不數件數。
export function report(commits, installed = [], now = Date.now(), main = true) {
  const state = (c) => stateOf(c, now);
  const at = commits.findIndex((c) => state(c) === 'green');
  const newer = at < 0 ? commits : commits.slice(0, at);
  const out = [at < 0 ? `最近 ${commits.length} 筆裡沒有綠點` : `最新的綠點：${line(commits[at])}（${clock(commits[at].status.context.createdAt)} 測完）`];
  if (newer.length) {
    out.push(`${at < 0 ? '' : '之後合進來、'}還沒有綠的 ${newer.length} 筆（新的在上面；標紅的那輪測到的是它與它下面全部）：`);
    out.push(...newer.slice(0, 20).map((c) => `  ${WORD[state(c)]}${line(c)}`));
    if (newer.length > 20) out.push(`  …另外 ${newer.length - 20} 筆`);
  }
  const last = commits.find((c) => done(state(c)));
  const running = commits.find((c) => state(c) === 'running');
  if (last) out.push(`最近跑完的一輪：${last.status.context.description}${last.status.context.targetUrl ? `　${last.status.context.targetUrl}` : ''}`);
  if (running) out.push(`正在跑：${line(running)}　${running.status.context.targetUrl ?? '（在本機跑）'}`);
  const { count, lastRed } = pile(commits, 0, now);
  if (main && count) {
    const piled = count >= 100 ? `最近 ${count} 筆都沒有結果，該跑了` : count >= BATCH_SIZE ? `上一輪之後又合了 ${count} 件，已滿 ${BATCH_SIZE} 件，該跑了` : `上一輪之後又合了 ${count} 件，滿 ${BATCH_SIZE} 件會自己跑`;
    out.push(`${piled}${lastRed && count < BATCH_SIZE ? '；最近一輪是紅的，下一件合進來就跑' : ''}`);
  }
  out.push(...installed.map(([which, sha]) => `${which}：${sha.slice(0, 8)}`));
  return { text: out.join('\n'), code: running ? 3 : last && state(last) !== 'green' ? 1 : 0 };
}

function installed() {
  const share = join(homedir(), '.local/share');
  return [
    ['正式版', join(share, 'foreman/installed-commit')],
    ['測試環境', join(process.env.FOREMAN_STAGE_HOME ?? join(share, 'foreman-stage'), 'deployed')],
  ].flatMap(([which, file]) => (existsSync(file) ? [[which, readFileSync(file, 'utf8').trim()]] : []));
}
// 這台電腦自己跑的：紀錄檔在哪、定時還有沒有在看。沒跑過、沒裝定時的不印。
function here(commits) {
  const out = [];
  const last = commits.find((c) => done(stateOf(c)));
  const log = last && !onGitHub(last) && existsSync(LOGS) && readdirSync(LOGS).sort().findLast((f) => f.endsWith(`-${last.oid.slice(0, 8)}.log`));
  // 紀錄檔最後寫入的時間要跟標記差不多（一輪至少好幾分鐘，差 5 分鐘以上就是別輪的）：同一筆又用 local 重跑過時，不能指到前一輪的檔。
  if (log && Math.abs(statSync(join(LOGS, log)).mtimeMs - Date.parse(last.status.context.createdAt)) < 5 * 60_000) out.push(`那一輪的紀錄：${join(LOGS, log)}`);
  let state = {};
  try { state = JSON.parse(readFileSync(STATE, 'utf8')) ?? {}; } catch { /* 沒裝過 */ }
  const min = Math.round((Date.now() - state.at) / 60_000);
  // 平常每 10 分鐘看一次；跑一輪時會停著，但一定在 STALE_MIN 之前結束。
  if (state.at) out.push(`${min > STALE_MIN ? '⚠ 這台的定時很久沒動靜，去看 systemctl --user status foreman-batch.timer；上次是 ' : '這台的定時：'}${min} 分鐘前，${state.note}`);
  return out;
}
function show(commits, main = true) {
  const { text, code } = report(commits, installed(), Date.now(), main);
  console.log([text, ...here(commits)].join('\n'));
  return code;
}

// 等那條分支最新那一筆跑完。只認它自己新標上去的結果：前一筆的、它上一輪的，都不是剛叫的這一輪。
async function wait(branch) {
  const tick = Number(process.env.BATCH_TICK_MS ?? 30_000);
  let commits = recent(branch);
  const { oid } = commits[0];
  const stamp = (c) => c?.status?.context?.createdAt;
  const old = stateOf(commits[0]) === 'running' ? null : stamp(commits[0]);
  for (let ticks = 0, idle = 0; ; ) {
    const mine = commits.find((c) => c.oid === oid);
    const state = stateOf(mine);
    const started = stamp(mine) !== undefined && stamp(mine) !== old;
    if (state === 'green' || (started && done(state))) {
      show(commits);
      return state === 'green' ? 0 : 1;
    }
    const others = !started && commits.some((c) => stateOf(c) === 'running');
    if (!others) ticks += 1; // 別輪在跑時它在排隊，不算它的時間
    idle = started || others ? 0 : idle + 1;
    if (idle > IDLE_TICKS || ticks > MAX_TICKS || (started && state === 'none')) {
      show(commits);
      console.log(`等的那一輪${started ? '開始了，但一直沒有結果' : '還沒開始'}：${line(mine ?? { oid, messageHeadline: '' })}`);
      return 3;
    }
    // 查不到的那幾次不算「沒開始」：不知道開始了沒。
    for (let missed = 0; ; ) {
      await new Promise((ok) => setTimeout(ok, tick));
      try { commits = recent(branch); break; } catch (e) { if (++missed >= MAX_MISSED) throw e; }
    }
  }
}

// 那一筆現在到哪：印的一句與結束碼。只有 0 與 3 能裝進測試環境，所以沒跑完跟紅分開。
function tell(commit) {
  const { targetUrl, description } = commit?.status?.context ?? {};
  const where = onGitHub(commit) ? `在 GitHub，${targetUrl}` : '在自己的電腦';
  return {
    green: [0, onGitHub(commit) ? `全過（${where}）` : '全過（只在自己的電腦，換正式版前還要在 GitHub 全過）'],
    red: [1, `紅了：${(description ?? '').replace(/^在自己的電腦跑：/, '').replace(/^紅：/, '')}（${where}）`],
    running: [3, `在跑（${where}）`],
    broken: [4, '沒跑完'],
    none: [4, '還沒測'],
  }[stateOf(commit)];
}
// 剛叫的那一輪，GitHub 要過幾十秒才標「在跑」：waitStart 就等它標，看滿 IDLE_TICKS 次還沒有就照現在的說。
async function state(sha, waitStart) {
  const tick = Number(process.env.BATCH_TICK_MS ?? 30_000);
  let got = tell(one(sha));
  for (let n = 0; waitStart && got[0] === 4 && n < IDLE_TICKS; n += 1) {
    if (n === 0) console.error('大檢查還沒顯示在跑，最多等約 3 分鐘');
    // 查不到的那幾次不算「沒開始」：不知道開始了沒。
    for (let missed = 0; ; ) {
      await new Promise((ok) => setTimeout(ok, tick));
      try { got = tell(one(sha)); break; } catch (e) { if (++missed >= MAX_MISSED) throw e; }
    }
  }
  console.log(got[1]);
  return got[0];
}

function due(event) {
  const sha = process.env.GITHUB_SHA;
  if (process.env.GITHUB_REF?.startsWith('refs/heads/rc/')) {
    let got = null;
    try {
      const bad = strays(sha);
      if (bad.length) got = verdict(`紅：不是從主分支挑過來的：${bad.map((c) => c.oid.slice(0, 8)).join('、')}`);
    } catch (e) { console.error(`查不出每一筆從哪來：${why(e)}`); got = verdict(null); }
    if (got) {
      console.log('run=no');
      try { mark(sha, got); } catch (e) { console.error(`沒標上去（一樣不跑）：${why(e)}`); }
      return 0;
    }
  }
  let yes = true;
  try {
    if (event === 'push') {
      // 合進來自動看的要數件數：拿主分支最近那幾筆，從這一筆往下數。
      const commits = recent();
      const at = commits.findIndex((c) => c.oid === sha);
      if (at < 0) throw new Error('主分支最近 100 筆裡沒有這一筆');
      const got = pile(commits, at);
      yes = isDue(event, stateOf(commits[at]), onGitHub(commits[at]), got);
      if (!yes) console.error(done(stateOf(commits[at])) || stateOf(commits[at]) === 'running' ? '這一筆已經有結果或在跑' : `上一輪之後合了 ${got.count} 件，滿 ${BATCH_SIZE} 件才跑`);
    } else {
      const c = one(sha);
      yes = isDue(event, stateOf(c), onGitHub(c));
    }
  } catch (e) { console.error(`查不到這一筆測過沒，當成要跑：${why(e)}`); }
  if (yes) {
    try { mark(sha, { state: 'pending', description: '在跑' }); } catch (e) { console.error(`「在跑」沒標上去，照樣跑：${why(e)}`); }
  }
  console.log(`run=${yes ? 'yes' : 'no'}`);
  return 0;
}

function end() {
  // 先寫下合起來的結果：那一輪的摘要頁照它寫，標不上去也看得到紅在哪一台。
  const text = combine(gather());
  mkdirSync(dirname(RESULT), { recursive: true });
  writeFileSync(RESULT, text);
  const got = verdict(text);
  mark(head(), got);
  console.log(`標成：${got.description}`);
  return 0;
}

// 急修的 rc 上只准有「主分支某一筆用 git cherry-pick -x 挑過來」的提交：那個指令會在說明最後留這一行。
const PICKED = /^\(cherry picked from commit ([0-9a-f]{40})\)$/gm;
// 編號寫錯、根本沒有這筆時 git 會印一行 fatal：那也是「不在」，不印出來。
const isIn = (sha, tip) => works('git', ['merge-base', '--is-ancestor', sha, tip], { stdio: 'ignore' });
// sha 有、主分支沒有的每一筆，新的在前。from 是它標的來源。
const offMain = (sha) =>
  run('git', ['log', '--format=%H%x1f%P%x1f%B%x1e', `origin/main..${sha}`]).split('\x1e').slice(0, -1).map((text) => {
    const [oid, parents, body] = text.trimStart().split('\x1f');
    return { oid, parents: parents.split(' ').length, messageHeadline: body.split('\n')[0], from: [...body.matchAll(PICKED)].map((m) => m[1]) };
  });
// 不是挑過來的那幾筆。合併提交一律算：把主分支整個併進來，等於把還沒測完的都帶上。
// 只看標的來源、不比內容：旁邊幾行先被改過時，正常挑過來的內容本來就會不一樣。
const strays = (sha) => offMain(sha).filter((c) => c.parents !== 1 || !c.from.length || !c.from.every((id) => isIn(id, 'origin/main')));
// 正式版 was 上急修過、換成 sha 會不見的那幾筆。
function lost(was, sha) {
  const again = new Set(offMain(sha).flatMap((c) => c.from));
  return offMain(was).filter((c) => !isIn(c.oid, sha) && !(c.from.length && c.from.every((id) => isIn(id, sha) || again.has(id))));
}
const list = (commits) => {
  if (commits.length) console.log(commits.map(line).join('\n'));
  return commits.length ? 1 : 0;
};

const head = () => run('git', ['rev-parse', 'HEAD']).trim();
const clean = () => run('git', ['status', '--porcelain']) === '';
const works = (cmd, args, more) => { try { run(cmd, args, more); return true; } catch { return false; } };

// local 標好「在跑」才印這句：batch-local.mjs 靠它分得出「真的開始測了」與「還沒開始就停」。
export const BEGAN = '開始測：';
async function local() {
  const halt = (text) => { console.error(`停下，什麼都沒標：${text}`); return 1; };
  const sha = head();
  if (!clean()) return halt('有還沒提交的改動，測的會跟這一筆對不上');
  if (!works('git', ['fetch', '-q', 'origin'])) return halt('連不上 GitHub');
  const bad = strays(sha);
  if (bad.length) return halt(`這幾筆不在主分支（origin/main）上，也不是從那裡挑過來的：\n${bad.map(line).join('\n')}`);
  // 少了工具會一路紅下去，看起來像這一筆壞了。
  const lacks = ['cargo', 'jq'].filter((t) => !works('sh', ['-c', `command -v ${t}`]));
  if (lacks.length) return halt(`找不到 ${lacks.join('、')}`);
  const find = `import(${JSON.stringify(new URL('./web-check.mjs', import.meta.url).href)}).then((m) => m.loadPlaywright())`;
  if (!works(process.execPath, ['--input-type=module', '-e', `await ${find}`])) return halt('找不到 playwright（真瀏覽器檢查要用）');
  if (!works('cargo', ['fetch', '--locked'])) return halt('外部套件抓不下來');

  const was = stateOf(one(sha)); // 查不到就丟出去、結束碼 2：不知道原本是什麼，不蓋掉
  if (was === 'green') { console.log('這一筆已經是綠的，不用跑'); return 0; }
  if (was === 'running') { console.log('這一筆正在別處跑，等它跑完'); return 3; }

  // 檢查那支沒起來、或還沒走到刪舊檔就死掉時，不能照上一次的「全過」標綠。
  try { rmSync(RESULT, { force: true }); } catch (e) { return halt(`上一次的結果刪不掉：${why(e)}`); }

  let child = null;
  let stopped = false;
  for (const s of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(s, () => { stopped = true; child?.kill('SIGTERM'); });
  // 一律不帶連結：有連結的會被當成在 GitHub 上跑過（onGitHub），換正式版就放行了。
  mark(sha, { state: 'pending', description: '在跑（本機）' }, null);
  console.log(`${BEGAN}${sha}`);
  child = spawn('bash', ['scripts/checks.sh', 'full'], { cwd: REPO, stdio: 'inherit' });
  const code = await new Promise((ok) => { child.on('close', ok); child.on('error', () => ok(null)); });
  const same = !stopped && head() === sha && clean();
  if (!same) console.error(stopped ? '中途被叫停' : '跑的時候版本或檔案變了，結果不算這一筆的');
  let got = same ? result() : verdict(null);
  if (got.state === 'success' && code !== 0) got = verdict(null);
  got.description = `在自己的電腦跑：${got.description}`;
  mark(sha, got, null);
  console.log(`標成：${got.description}`);
  return got.state === 'success' ? 0 : 1;
}

function green(sha, github) {
  const found = (sha ? [one(sha)] : recent()).find((c) => stateOf(c) === 'green' && (!github || onGitHub(c)));
  if (found) console.log(found.oid);
  return found ? 0 : 1;
}

// ---- 合併前的小檢查花多久 ----
// 目標幾分鐘。使用者訂的，不自己放寬：做不到就照 README〈小檢查花多久〉先拆慢的，再不行停下來問。
export const GOALS = { 只改網頁: 3, 一般改動: 6 };
// 連續幾輪才算數：一兩輪慢多半是那台機器剛好慢。
export const ENOUGH = 5;
// 一次看最近幾輪成功的：平常一天十幾輪，夠看兩三天。只改網頁的一直湊不滿 5 輪時再加，最多 100。
export const LOOKS = 40;

// GitHub 那輪會跑後端測試嗎。private 之外的條件跟 ci.yml 的 rust 那關同一個意思；私人的機器只有 2 核、目標不適用，一律不看。
export function measured() {
  if (JSON.parse(gh('repos/{owner}/{repo}')).private) return false;
  const vars = JSON.parse(gh('repos/{owner}/{repo}/actions/variables?per_page=100')).variables;
  return vars.find((v) => v.name === 'PR_TESTS')?.value.toLowerCase() !== 'no';
}
// 最近成功的幾輪，新的在前。草稿那種整輪跳過的，結論是 skipped，不在裡面。
export const greenRuns = () => JSON.parse(gh(`repos/{owner}/{repo}/actions/workflows/ci.yml/runs?status=success&per_page=${LOOKS}`)).workflow_runs;

// 一台的紀錄 → 這次算哪一種、每一步幾秒（由久到短）、最久的 3 個測試檔；只改文件的回 { skip: true }。secs 是那台從頭到尾幾秒。
export function readLog(text, secs) {
  const lines = text.split('\n').map((l) => l.replace(/^\uFEFF?\d{4}-\d\d-\d\dT\S+Z /, '').trimEnd());
  const all = (re) => lines.map((l) => re.exec(l)).filter(Boolean);
  const kind = all(/^這次算：(\S+)$/)[0]?.[1];
  // 只改文件的那一輪不跑測試，一分鐘就完：算進去會把中位數拉低、把「變慢」的提醒收掉。
  if (all(/^只改文件，不跑測試$/).length) return { skip: true };
  const ran = all(/^\d+ 個測試檔：.*；跑了 (\d+) 秒/).at(-1);
  const steps = all(/^---- (\S+?)：(?:過|第一次紅，再跑過了).*，(\d+) 秒$/).flatMap(([, name, n]) => (
    // 測試那步包含編譯，分開才看得出慢在哪。
    name === '測試' && ran ? [['編譯測試', n - ran[1]], ['測試', Number(ran[1])]] : [[name, Number(n)]]));
  const known = steps.reduce((sum, [, n]) => sum + n, 0);
  steps.push(['準備機器', Math.max(0, Math.round(secs - known))]);
  const files = all(/^過 +([\d.]+) 秒 +\S+?\/(\S+)$/).map(([, n, name]) => [name, Math.round(n)]);
  const longest = (rows) => rows.sort((a, b) => b[1] - a[1]);
  return { kind: Object.hasOwn(GOALS, kind) && steps.length > 1 ? kind : null, steps: longest(steps), files: longest(files).slice(0, 3) };
}
// 一句「慢在哪」：最慢那台裡最久的一步；是測試就說最久的那幾個檔。
const slowest = ({ steps: [[name, secs]], files }) => (name === '測試' && files.length ? `測試：${files.map(([f, n]) => `${f} ${n} 秒`).join('、')}` : `${name}（${secs} 秒）`);

// 一輪花幾分鐘：第一台開工到最後一台結束。後端測試整關跳過的、只改文件的、按過重跑的（沒重跑的那幾台還是上次的時間）回 { skip: true }；讀不出類別或時間的 kind 是 null。
export function timeOf(run) {
  const at = Date.parse(run.run_started_at ?? run.created_at);
  const row = { id: run.id, at, url: run.html_url };
  if (run.run_attempt > 1) return { ...row, skip: true };
  const jobs = JSON.parse(gh(`repos/{owner}/{repo}/actions/runs/${run.id}/jobs?per_page=100`)).jobs.filter((j) => j.conclusion !== 'skipped');
  if (!jobs.some((j) => j.name.startsWith('rust'))) return { ...row, skip: true };
  const [from, to] = [(j) => Date.parse(j.started_at), (j) => Date.parse(j.completed_at)];
  jobs.sort((a, b) => to(b) - to(a));
  // 小數一位：跟印出來的、目標用同一種寫法比。
  const min = Math.round((to(jobs[0]) - Math.min(...jobs.map(from))) / 6000) / 10;
  const read = (job) => {
    // 紀錄裡有顏色控制字，新版的 gh 沒帶這個就不給看。
    try { return gh('--allow-escape-sequences', `repos/{owner}/{repo}/actions/jobs/${job.id}/logs`); } catch (e) {
      // 紀錄過期、不給看是這一輪讀不出來；連不上、太多次是這次沒問到，丟出去下次再問。
      if (!/HTTP (403|404|410)/.test(why(e)) || /rate limit/i.test(why(e))) throw e;
      return '';
    }
  };
  // 慢在哪看最後結束的那台。沒改到畫面時瀏覽器那幾台什麼都沒跑，看不出慢在哪：往前看，直到有跑的那台。
  let last = jobs[0];
  let log = read(last);
  for (const next of jobs.slice(1)) {
    if (!last.name.startsWith('browser') || !log || / ---- \S+：/.test(log)) break;
    last = next;
    log = read(last);
  }
  const got = readLog(log, (to(last) - from(last)) / 1000);
  if (got.skip) return { ...row, skip: true };
  return Number.isNaN(min) || !got.kind ? { ...row, kind: null } : { ...row, kind: got.kind, min, slow: slowest(got) };
}
export const median = (list) => { const s = [...list].sort((a, b) => a - b); return Math.round((s[(s.length - 1) >> 1] + s[s.length >> 1]) * 5) / 10; };

function ci() {
  if (!measured()) { console.log('GitHub 現在不跑後端測試（專案是私人的，或變數 PR_TESTS 是 no），沒有時間可看'); return 0; }
  const rounds = greenRuns().map(timeOf).filter((r) => r.kind);
  let over = false;
  for (const [kind, goal] of Object.entries(GOALS)) {
    const mine = rounds.filter((r) => r.kind === kind);
    if (!mine.length) { console.log(`${kind}：最近 ${LOOKS} 輪裡沒有（目標 ${goal} 分鐘）`); continue; }
    const mid = median(mine.map((r) => r.min));
    const few = mine.length < ENOUGH;
    if (!few && mid > goal) over = true;
    const how = few ? `還不到 ${ENOUGH} 輪，先不下結論` : mid > goal ? `超過 ${(mid - goal).toFixed(1)} 分鐘` : '達到';
    console.log(`${kind}：量了 ${mine.length} 輪，中位數 ${mid.toFixed(1)} 分鐘（目標 ${goal} 分鐘，${how}）`);
    console.log(`  最近一輪主要慢在${mine[0].slow}`);
    for (const r of mine) console.log(`  ${clock(r.at)}  ${r.min.toFixed(1)} 分鐘　慢在${r.slow}　${r.url}`);
  }
  return over ? 1 : 0;
}

export const why = (e) => String(e.stderr || e.message).trim();
async function main([what, arg, ...rest]) {
  if (what === 'due' && arg && !rest.length) return due(arg);
  if (what === 'end' && !arg) return end();
  if (what === 'local' && !arg) return local();
  if (what === 'ci' && !arg) return ci();
  if (what === 'green' && arg === '--github' && rest.length === 1 && rest[0]) return green(rest[0], true);
  if (what === 'green' && arg !== '' && arg !== '--github' && !rest.length) return green(arg);
  if (what === 'state' && arg && !arg.startsWith('--') && (!rest.length || (rest.length === 1 && rest[0] === '--wait-start'))) return state(arg, rest.length === 1);
  if (what === 'picked' && arg && !rest.length) return list(strays(arg));
  if (what === 'keeps' && arg && rest.length === 1) return list(lost(arg, rest[0]));
  if (what === 'status') {
    const all = arg === undefined ? [] : [arg, ...rest];
    const branch = all[0]?.startsWith('rc/') ? all.shift() : undefined;
    if (!all.length) return show(recent(branch), !branch);
    if (all.length === 1 && all[0] === '--wait') return wait(branch);
  }
  console.error(readFileSync(fileURLToPath(import.meta.url), 'utf8').split('\n').slice(3, 16).map((l) => l.slice(5)).join('\n'));
  return 2;
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) { // 從捷徑叫的也要跑
  // 用 exitCode 不用 exit()：輸出接管線時，馬上結束會把還沒寫完的字截掉。
  main(process.argv.slice(2)).then(
    (code) => { process.exitCode = code; },
    (e) => { console.error(`查不到：${why(e)}`); process.exitCode = 2; },
  );
}
