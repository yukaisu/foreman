#!/usr/bin/env node
// 大檢查在這台電腦跑的那一半：定時看一次，紅綠變了叫人、輪到這台跑就跑一輪、每天記 GitHub 用了幾分鐘。標結果與查結果在 batch.mjs。
//
//   node scripts/batch-local.mjs round             現在就在這台跑一輪（主分支最新那一筆），不看電腦擠不擠。結束碼同 batch.mjs local；3 也可能是這台已經有一輪在跑
//   node scripts/batch-local.mjs on [--cpus 12-19]  裝定時（systemd 使用者排程，每 10 分鐘），--cpus 是只准用哪幾顆核心
//   node scripts/batch-local.mjs off               拿掉定時
//   node scripts/batch-local.mjs tick              定時跑的就是這個
// 測試用的環境變數（平常不用給）：BATCH_NOW 今天是哪天、BATCH_MEASURED 量到多擠、BATCH_SHM 編譯放哪。
//
// 在哪裡跑只看一個開關，GitHub 那邊（full.yml）也看它：`gh variable set BATCH_WHERE --body local` 是這台，沒設或別的值是 GitHub。
// 這台自己的兩道指令，沒有就當沒設定；放 repo 外面，因為每台不一樣：
//   ~/.config/foreman/batch-tell     要叫人時執行，第一個參數是要說的話。結束碼不是 0 就當沒叫到，下次再叫
//   ~/.config/foreman/batch-may-run  要開跑前問一次，結束碼不是 0 就晚點再看
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { appendFileSync, closeSync, existsSync, mkdirSync, openSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, statfsSync, writeFileSync } from 'node:fs';
import { cpus as cores, homedir } from 'node:os';
import { delimiter, dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { BEGAN, HOME, LOGS, REPO, STALE_MIN, STATE, gh, isDue, line, recent, report, run, stateOf, why } from './batch.mjs';

const SELF = fileURLToPath(import.meta.url);
const CONFIG = join(homedir(), '.config/foreman');
const UNITS = join(homedir(), '.config/systemd/user');
const HOUR = 3_600_000;
// 兩輪至少隔 4 小時，跟 full.yml 的定時一樣：攢一批再跑。急的用 round。
const EVERY = 4 * HOUR;
// 一直沒空超過 12 小時就叫人。不硬跑：擠的時候跑出來的紅分不出真假。2026-12-23～25 的紀錄裡最久約兩小時。
const TOO_LONG = 12 * HOUR;
// 私人 repo 每月免費的分鐘數（GitHub Free）；用到八成叫一次。
const FREE = 2000;
// 一天最多 6 輪，30 份約 5 天，夠查最近幾次紅。查更早的常常找不到，再加。
const KEEP_LOGS = 30;
// 連續這麼多次沒跑起來才叫人（約半小時）：斷網這種過一會自己會好。常常叫了人才發現已經好了，再加。
const MAX_FAILED = 3;
// git fetch 平常幾秒；2 分鐘還沒好就是卡住，當成沒跑起來、下次再試。網路慢到常常碰到，再放寬。
const FETCH_MS = 120_000;

// 門檻是 2026-12 拿這台兩天的紀錄定的：平常約四分之三的時候跑得了。常常等到 12 小時就放寬；常常跑到一半因為等太久而紅就調緊。
// 現在擠不擠：回原因，不擠回 null。io、cpu 是最近一分鐘有程式在等硬碟、等處理器的時間百分比（/proc/pressure）；mem、shm 是 GB。
export function busy({ io, cpu, mem, shm }) {
  if (!(io < 20)) return `硬碟忙（${io}%）`;
  if (!(cpu < 40)) return `處理器忙（${cpu}%）`;
  if (!(mem >= 35)) return `記憶體只剩 ${Math.floor(mem)} GB`; // 一輪編譯約 10 GB，留給別人的多算一點
  if (!(shm >= 20)) return `/dev/shm 只剩 ${Math.floor(shm)} GB`; // 寫滿時測試會紅，看起來像程式壞了
  return null;
}
function measure() {
  if (process.env.BATCH_MEASURED) return JSON.parse(process.env.BATCH_MEASURED);
  const psi = (what) => Number(/^some .*?avg60=([\d.]+)/.exec(readFileSync(`/proc/pressure/${what}`, 'utf8'))?.[1] ?? NaN);
  const disk = statfsSync('/dev/shm');
  return {
    io: psi('io'), cpu: psi('cpu'),
    mem: Number(/^MemAvailable:\s+(\d+)/m.exec(readFileSync('/proc/meminfo', 'utf8'))?.[1] ?? NaN) / 1e6,
    shm: (disk.bavail * disk.bsize) / 1e9,
  };
}
// 執行這台設定的指令，回它說好不好。跑不起來（忘了 chmod +x、逾時）時印原因：不然看起來像它自己說不行。
function ask(cmd, args, timeout) {
  const { status, error } = spawnSync(cmd, args, { stdio: 'inherit', timeout });
  if (error) console.error(`${cmd} 跑不起來：${error.message}`);
  return status === 0;
}
function notNow() {
  const cmd = join(CONFIG, 'batch-may-run');
  // 只是問一句，1 分鐘沒回就當成先不要。它真的要查那麼久，再放寬。
  if (existsSync(cmd) && !ask(cmd, [], 60_000)) return '這台設定的 batch-may-run 說先不要，或跑不起來';
  return busy(measure());
}

function load() {
  // 讀不懂就當空的：最壞多叫一次人、早跑一輪。
  try { const got = JSON.parse(readFileSync(STATE, 'utf8')); return Object(got) === got ? got : {}; } catch { return {}; }
}
function save(state) {
  mkdirSync(HOME, { recursive: true });
  writeFileSync(`${STATE}.new`, JSON.stringify(state));
  renameSync(`${STATE}.new`, STATE);
}

// 叫人。叫到了才回 true：呼叫的地方靠它決定要不要記成「叫過了」。
function tell(text) {
  const cmd = join(CONFIG, 'batch-tell');
  if (!existsSync(cmd)) { console.log(`沒有 ${cmd}，沒叫人：${text}`); return false; }
  // 叫起一個 AI 要等它起來，給 2 分鐘。常常叫到了卻寫「沒叫到」，再放寬。
  const ok = ask(cmd, [text], 120_000);
  console.log(`${ok ? '叫了' : '沒叫到，下次再叫'}：${text}`);
  return ok;
}
// 跟上次叫的不一樣才叫。在跑的不算變；沒叫過當成綠，第一次看就是紅的要叫。
// 「沒跑完」跟「紅」分開記：叫過沒跑完之後真的紅了要再叫；反過來不用，已經知道壞了。
const WORD = { green: '變回綠的', red: '沒過', broken: '沒跑完' };
function tellFlip(state, commits) {
  if (report(commits).code > 1) return;
  const last = commits.find((c) => WORD[stateOf(c)]);
  if (!last) return; // 最近 100 筆都沒測過：不知道好壞，不算變
  const now = stateOf(last);
  const told = state.told ?? 'green';
  if (now === told || (told === 'red' && now === 'broken')) return;
  if (tell(`大檢查${WORD[now]}：${line(last)}${now === 'green' ? '' : `；${last.status.context.description}`}。看全部：在 ${REPO} 跑 node scripts/batch.mjs status`)) state.told = now;
}

const root = () => dirname(run('git', ['rev-parse', '--path-format=absolute', '--git-common-dir']).trim());
// 在專用工作樹跑主分支最新那一筆，回結束碼與「真的開始測了沒」。不清別人留下的改動：有就停，讓人看是誰改的。
// starting 在準備好、要起檢查的那一刻叫。
async function round(oid = recent()[0].oid, starting = () => {}) {
  const trees = join(root(), '.claude/worktrees');
  mkdirSync(trees, { recursive: true });
  const tree = join(realpathSync(trees), 'batch'); // 那一層可以是捷徑（放在別顆硬碟），git 印的是真的位置
  const git = (...args) => run('git', ['-C', tree, ...args]);
  const halt = (text) => { console.error(`停下，什麼都沒標：${text}`); return { code: 1, began: false }; };
  run('git', ['fetch', '-q', 'origin'], { timeout: FETCH_MS });
  if (!existsSync(tree)) {
    run('git', ['worktree', 'prune']); // 資料夾被人刪掉、git 還記著時，不先清會一直建不起來
    run('git', ['worktree', 'add', '-q', '--detach', tree, oid]);
  }
  // 資料夾刪到一半、裡面沒有 .git 時，git 會往上找到主資料夾，切走的就是你手上那個分支。換成捷徑的也停：指到的是別人的工作樹。
  if (git('rev-parse', '--show-toplevel').trim() !== tree) return halt(`${tree} 不是完整的工作樹，整個資料夾刪掉，下次會自己建`);
  if (git('status', '--porcelain')) return halt(`${tree} 裡有還沒提交的改動`);
  git('switch', '-q', '--detach', oid);

  mkdirSync(LOGS, { recursive: true });
  const name = `${new Date().toISOString().slice(0, 23).replace(/[:.]/g, '')}-${oid.slice(0, 8)}.log`;
  for (const old of readdirSync(LOGS).sort().slice(0, -KEEP_LOGS + 1)) rmSync(join(LOGS, old));
  const build = join(process.env.BATCH_SHM ?? '/dev/shm', 'foreman-batch-build');
  rmSync(build, { recursive: true, force: true });
  const out = openSync(join(LOGS, name), 'wx');
  console.log(`在這台跑 ${oid.slice(0, 8)}，紀錄 ${join(LOGS, name)}`);
  // 編譯設定跟 full.yml 那輪一樣；放記憶體是因為從頭編寫硬碟會拖慢整台。
  const env = { ...process.env, CARGO_BUILD_BUILD_DIR: build, CARGO_INCREMENTAL: '0', CARGO_PROFILE_DEV_DEBUG: 'line-tables-only' };
  starting();
  const child = spawn(process.execPath, [join(tree, 'scripts/batch.mjs'), 'local'], { cwd: tree, env, stdio: ['ignore', out, out] });
  for (const s of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(s, () => child.kill('SIGTERM')); // 等它標完「沒跑完」才走
  const code = await new Promise((ok) => { child.on('close', ok); child.on('error', () => ok(null)); });
  closeSync(out);
  rmSync(build, { recursive: true, force: true });
  const lines = readFileSync(join(LOGS, name), 'utf8').trimEnd().split('\n');
  const began = lines.includes(`${BEGAN}${oid}`);
  console.log(began ? lines.at(-1) : lines.join('\n'));
  if (!began) rmSync(join(LOGS, name)); // 沒開始測的不留檔：會把真的那幾輪擠掉，status 也會指到一份空的
  return { code: code ?? 1, began };
}

// 轉成小寫再比：full.yml 的條件比字串不分大小寫，這裡分的話，寫成 Local 時兩邊都不跑。
const where = () => JSON.parse(gh('repos/{owner}/{repo}/actions/variables?per_page=100')).variables.find((v) => v.name === 'BATCH_WHERE')?.value.toLowerCase() ?? 'github';

// 這個月到昨天為止用了幾分鐘。GitHub 一個工作不滿一分鐘算一分鐘，跳過的不算。只算得到這個 repo 的，同一個帳號別的私人 repo 也吃同一份。
export const billed = (jobs) => jobs.reduce((sum, j) => {
  const took = Date.parse(j.completed_at) - Date.parse(j.started_at); // 還沒開始、還沒完的讀不出時間
  return sum + (j.conclusion === 'skipped' || Number.isNaN(took) ? 0 : Math.max(1, Math.ceil(took / 60_000)));
}, 0);
const pages = (path, key) => gh('--paginate', path, '--jq', `.${key}[] | {id, conclusion, started_at, completed_at}`).split('\n').filter(Boolean).map((l) => JSON.parse(l));
function minutes(state, now = new Date(process.env.BATCH_NOW ?? Date.now())) {
  const today = now.toISOString().slice(0, 10);
  if (state.counted === today) return;
  if (JSON.parse(gh('repos/{owner}/{repo}')).private) {
    state.since ??= today; // 第一次看到是私人的那天。之前公開時跑的不算錢，補記進來會誤報快用完
    const file = join(HOME, 'minutes.tsv');
    const rows = existsSync(file) ? readFileSync(file, 'utf8').split('\n').filter(Boolean).map((l) => l.split('\t')) : [];
    const yesterday = new Date(now.getTime() - 24 * HOUR).toISOString().slice(0, 10); // 以昨天算哪個月：每月最後一天在下個月 1 日補上
    const month = yesterday.slice(0, 7);
    let used = rows.filter(([d]) => d.startsWith(month)).reduce((sum, [, n]) => sum + Number(n), 0);
    for (let d = 1; d <= Number(yesterday.slice(8)); d += 1) {
      const day = `${month}-${String(d).padStart(2, '0')}`;
      if (day < state.since || rows.some(([had]) => had === day)) continue;
      const runs = pages(`repos/{owner}/{repo}/actions/runs?created=${day}&per_page=100`, 'workflow_runs').filter((r) => r.conclusion !== 'skipped');
      const n = runs.reduce((sum, r) => sum + billed(pages(`repos/{owner}/{repo}/actions/runs/${r.id}/jobs?filter=all&per_page=100`, 'jobs')), 0);
      used += n;
      appendFileSync(file, `${day}\t${n}\t${used}\n`);
    }
    console.log(`${month} 到昨天用了 ${used} 分鐘（免費 ${FREE}）`);
    if (used >= FREE * 0.8 && state.warned !== month) {
      if (!tell(`GitHub 自動檢查 ${month} 到昨天用了 ${used} 分鐘，免費的只有 ${FREE}；每天的數字在 ${file}`)) return;
      state.warned = month;
    }
  } else state.since = undefined;
  state.counted = today;
}

// 等多久、沒跑起來幾次、叫過沒：不用這台跑時全部重算，留著的話下一次該叫的不叫、不該叫的亂叫。
const reset = (state) => Object.assign(state, { waiting: undefined, late: undefined, failed: undefined, stuck: undefined });
const SKIP = { green: '最新一筆已經全過', red: '最新一筆沒過，等修正合進來', running: '最新一筆正在跑' };
// 這次看到一半有人下了 off：它清掉的時間不要寫回去，不然 status 會一直說定時很久沒動靜。
const removed = (state) => state.at !== undefined && load().at === undefined;
async function tick() {
  const state = load();
  const now = Date.now();
  try {
    let commits = recent();
    tellFlip(state, commits);
    const newest = stateOf(commits[0]);
    const since = now - (state.began ?? 0);
    if (where() !== 'local') {
      reset(state).note = '開關在 GitHub，這台只看紅綠';
    } else if (!isDue('schedule', newest)) {
      reset(state).note = `不用跑：${SKIP[newest]}`;
    } else if (since >= 0 && since < EVERY) state.note = '還沒跑：離上一輪不到 4 小時'; // 小於 0 是時鐘調過，不算
    else {
      const no = notNow();
      if (no) {
        state.note = `還沒跑：${no}`;
        state.waiting = Math.min(state.waiting ?? now, now);
        if (now - state.waiting > TOO_LONG && !state.late) state.late = tell(`大檢查等了 12 小時還沒跑：${no}。要現在跑：在 ${REPO} 跑 node scripts/batch-local.mjs round`);
      } else await turn(state, now, commits[0]);
    }
    minutes(state);
  } catch (e) {
    state.note = `沒做完：${why(e)}`;
    console.error(state.note);
    process.exitCode = 2;
  }
  save({ ...state, at: removed(state) ? undefined : Date.now() });
  console.log(state.note);
  return process.exitCode ?? 0;
}

// 輪到這台：跑一輪，跑完馬上看紅綠。
async function turn(state, now, { oid }) {
  const before = state.began;
  Object.assign(state, { waiting: undefined, late: undefined });
  // 起檢查之前就記下：跑到一半整台被砍、或跑完查不到 GitHub，下一次都一樣隔 4 小時。還在準備時被砍的不算，下次再試。
  const starting = () => {
    const at = removed(state) ? undefined : now;
    Object.assign(state, { began: now, at: now, note: '在跑一輪' });
    save({ ...state, at });
  };
  let [began, said] = [false, ''];
  try {
    const got = await round(oid, starting);
    [began, said] = [got.began, `結束碼 ${got.code}`];
  } catch (e) {
    said = why(e);
    console.error(said);
  }
  if (began) Object.assign(state, { failed: undefined, stuck: undefined, note: `跑完一輪（${said}）` });
  else {
    // 還沒開始測就停的（工作樹髒、少工具、抓不到程式）GitHub 上看不出來：不算跑過、下次再試，連幾次就叫人。
    const failed = (state.failed ?? 0) + 1;
    Object.assign(state, { began: before, failed, note: `⚠ 連續 ${failed} 次沒跑起來（${said}）` });
    if (failed >= MAX_FAILED && !state.stuck) state.stuck = tell(`大檢查在這台連續 ${failed} 次沒跑起來：${said}。看原因：journalctl --user -u foreman-batch -n 50`);
  }
  tellFlip(state, recent());
}
// 人叫的那一輪也算「上一輪」：剛跑完，定時不用馬上再跑，等多久與沒跑起來幾次也重新算。沒開始測的不算。
async function byHand() {
  const now = Date.now();
  const { code, began } = await round();
  if (began) save({ ...reset(load()), began: now });
  return code;
}

// 定時那支找程式的地方：只放用得到的，不照抄終端機那串。
const TOOLS = ['cargo', 'jq', 'gh', 'git', 'flock'];
const found = (t) => (process.env.PATH ?? '').split(delimiter).find((d) => d.startsWith('/') && existsSync(join(d, t)));
export const unitPath = () => [...new Set([dirname(process.execPath), ...TOOLS.map(found), '/usr/local/bin', '/usr/bin', '/bin'])].filter(Boolean).join(':');

const systemctl = (...args) => run('systemctl', ['--user', ...args], { stdio: 'pipe' });
function on(cpus) {
  // 寫反或超過顆數的，systemd 只會忽略那一行，變成沒有限制。
  const fits = (part) => { const [, a, b = a] = /^(\d+)(?:-(\d+))?$/.exec(part) ?? []; return Number(a) <= Number(b) && Number(b) < cores().length; };
  if (cpus !== undefined && !cpus.split(',').every(fits)) { console.error(`--cpus 要像 12-19 或 0,2-3，這台是 0 到 ${cores().length - 1}，收到：${cpus}`); return 2; }
  if (root() !== REPO) { console.error(`在主資料夾跑（${root()}）：這裡是會被刪掉的工作樹`); return 1; }
  const lacks = TOOLS.filter((t) => !found(t));
  if (lacks.length) { console.error(`找不到 ${lacks.join('、')}`); return 1; }
  const head = '# 由 foreman 的 scripts/batch-local.mjs on 寫的；拿掉：node scripts/batch-local.mjs off\n';
  mkdirSync(UNITS, { recursive: true });
  writeFileSync(join(UNITS, 'foreman-batch.service'), `${head}[Unit]
Description=foreman 大檢查：紅綠變了叫人，輪到這台跑就跑一輪
[Service]
Type=oneshot
ExecStart="${process.execPath}" "${SELF}" tick
Environment="PATH=${unitPath()}"
${cpus ? `CPUAffinity=${cpus.replaceAll(',', ' ')}\n` : ''}Nice=10
# 比「在跑」失效的 ${STALE_MIN} 分鐘短：先被叫停、標成「沒跑完」，不會有別處以為沒人在跑。
TimeoutStartSec=${STALE_MIN - 10}min
SuccessExitStatus=3
`);
  writeFileSync(join(UNITS, 'foreman-batch.timer'), `${head}[Unit]
Description=每 10 分鐘看一次 foreman 大檢查
[Timer]
OnCalendar=*:0/10
[Install]
WantedBy=timers.target
`);
  systemctl('daemon-reload');
  systemctl('enable', '--now', 'foreman-batch.timer');
  console.log(`裝好了，每 10 分鐘看一次。看它在做什麼：journalctl --user -u foreman-batch -n 20\n叫人的指令：${join(CONFIG, 'batch-tell')}${existsSync(join(CONFIG, 'batch-tell')) ? '' : '（還沒有，紅了不會叫人）'}`);
  return 0;
}
function off() {
  if (existsSync(join(UNITS, 'foreman-batch.timer'))) systemctl('disable', '--now', 'foreman-batch.timer');
  for (const f of ['foreman-batch.timer', 'foreman-batch.service']) rmSync(join(UNITS, f), { force: true });
  systemctl('daemon-reload');
  if (existsSync(STATE)) save({ ...load(), at: undefined });
  console.log('拿掉了。GitHub 的開關如果還是 local，兩邊都不會跑：gh variable set BATCH_WHERE --body github');
  return 0;
}

// 這台一次只有一輪：定時的與手動的共用一棵工作樹。鎖由這支自己拿到結束，不在外面包一層 flock：
// 那樣 systemd 叫停時外層先走，裡面還沒標「沒跑完」就被砍，那一筆會一直寫「在跑」。
function alone() {
  mkdirSync(HOME, { recursive: true });
  const fd = openSync(join(HOME, 'lock'), 'a');
  const { status } = spawnSync('flock', ['-n', '-E', '75', '3'], { stdio: ['ignore', 'inherit', 'inherit', fd] });
  if (status === 75) console.log('這台已經有一輪在跑');
  else if (status !== 0) throw new Error('鎖拿不到：flock 跑不起來');
  return status === 0;
}

async function main([what, ...rest]) {
  if (what === 'on' && (!rest.length || (rest.length === 2 && rest[0] === '--cpus'))) return on(rest[1]);
  if (!rest.length && what === 'off') return off();
  if (!rest.length && (what === 'tick' || what === 'round')) return !alone() ? 3 : what === 'tick' ? tick() : byHand();
  console.error(readFileSync(SELF, 'utf8').split('\n').slice(3, 7).map((l) => l.slice(5)).join('\n'));
  return 2;
}
if (process.argv[1] && realpathSync(process.argv[1]) === SELF) { // 從捷徑叫的也要跑，不能什麼都沒做就結束
  main(process.argv.slice(2)).then((code) => { process.exitCode = code; }, (e) => { console.error(why(e)); process.exitCode = 2; });
}
