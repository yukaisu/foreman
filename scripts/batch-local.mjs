#!/usr/bin/env node
// 大檢查在這台電腦跑的那一半：定時看一次，紅綠變了叫人、輪到這台跑就跑一輪、每天記 GitHub 用了幾分鐘、每小時看一次合併前的小檢查有沒有變慢。標結果與查結果在 batch.mjs。
//
//   node scripts/batch-local.mjs round             現在就在這台跑一輪（主分支最新那一筆），不看電腦擠不擠。結束碼同 batch.mjs local；3 也可能是這台已經有一輪在跑
//   node scripts/batch-local.mjs on [--cpus 12-19]  裝定時（systemd 使用者排程，每 10 分鐘），--cpus 是只准用哪幾顆核心
//   node scripts/batch-local.mjs off               拿掉定時
//   node scripts/batch-local.mjs tick              定時跑的就是這個
// 要讓使用者看到的事，整句寫在狀態檔的 `alerts`，控制程式讀了放到首頁（crates/foreman/src/batch_watch.rs），跟叫人叫不叫得到無關。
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
import { fixRed, fixWords } from './batch-red.mjs';
import { BATCH_SIZE, BEGAN, ENOUGH, GOALS, HOME, LOGS, LOOKS, REPO, STALE_MIN, STATE, clock, gh, greenRuns, isDue, line, measured, median, pile, recent, report, run, stateOf, timeOf, why } from './batch.mjs';

const SELF = fileURLToPath(import.meta.url);
const CONFIG = join(homedir(), '.config/foreman');
const UNITS = join(homedir(), '.config/systemd/user');
const HOUR = 3_600_000;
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
// 連續這麼多次定時沒做完（約 1 小時）首頁才寫。2026-12-24 起約 200 次定時沒有一次沒做完；常常寫了又自己好，再加。
const MAX_ERRORS = 6;
// 攢滿 BATCH_SIZE 件（或最近一輪是紅的）該跑了、這麼久都沒有新結果，首頁就寫；不滿時本來就不跑，不算。
// 一輪最慢約 1 小時，加上這台太忙時最多等 12 小時（TOO_LONG）；常常亮了又自己好，再加。
const NO_RESULT = 24 * HOUR;
// 首頁那幾句：`alerts` 的鍵只有這些，控制程式照同一份名單讀（batch_watch.rs 的 KEYS 多一個 quiet）。
// 句子裡不放一直在變的次數、百分比：字一變，使用者收起的那行會又冒出來。`slow` 的分鐘數是亮起那一刻量的，收掉之前不換。
export const ALERTS = ['result', 'untested', 'late', 'stuck', 'offline', 'minutes', 'slow'];
// 夾在句子中間的提交標題、錯誤原文最多留 200 字，後面「請 AI 做什麼」一定留著。
const short = (text) => { const chars = [...text.replace(/\s+/g, ' ')]; return chars.length > 200 ? `${chars.slice(0, 199).join('')}…` : chars.join(''); };
const alertsOf = (state) => (state.alerts ??= {});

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
// 首頁跟紅綠有關的兩句。commits 新的在前；「有結果」是全過或沒過，沒跑完不算。
export function note(state, commits, now = Date.now()) {
  const alerts = alertsOf(state);
  const done = (c) => ['green', 'red'].includes(stateOf(c, now));
  const last = commits.find(done);
  // 有任何一筆在跑就不換前半：上版步驟會重跑主分支上較舊的一筆，這時拿它下面的舊結果來講會講錯。
  // 後半照紅了之後走到哪（batch-red.mjs 的 fixWords）隨時換：重跑時那一筆就是「在跑」。
  const running = commits.some((c) => stateOf(c, now) === 'running');
  // 紅了之後在管的那筆（batch-red.mjs 的 fix）是沒跑完的、又比最近的結果新：首頁講它，不然開了修正工作也看不到。
  const at = state.fix ? commits.findIndex((c) => c.oid === state.fix.sha) : -1;
  const broken = at >= 0 && stateOf(commits[at], now) === 'broken' && (!last || commits.indexOf(last) > at) ? commits[at] : undefined;
  const what = (c) => short((c.status.context.description ?? '沒寫是哪一步').replace(/^(在自己的電腦跑：)?(紅：|沒跑完：)?/, ''));
  const which = (c) => `${c.oid.slice(0, 8)} ${short(c.messageHeadline)}`;
  if (broken && !running) {
    state.red = { sha: broken.oid, head: `大檢查沒跑完（合併後把全部測試跑一遍的那一輪）。跑到 ${which(broken)} 這一版時沒跑完，還不知道這幾件改動好不好；原因：${what(broken)}。正式版照常能用，但有結果之前換不了新版。` };
  } else if (last && !running) {
    state.red = stateOf(last, now) === 'red'
      ? { sha: last.oid, head: `大檢查沒過（合併後把全部測試跑一遍的那一輪）。跑到 ${which(last)} 這一版時沒過，不一定是它弄壞的；沒過的是：${what(last)}。正式版照常能用，但修好之前換不了新版。` }
      : undefined;
  }
  if (state.red) alerts.result = `${state.red.head}${fixWords(state.fix, state.red.sha)}`;
  else if (!running) alerts.result = undefined;
  const { count, lastRed } = pile(commits, 0, now);
  if (done(commits[0]) || (count < BATCH_SIZE && !lastRed)) {
    state.untested = alerts.untested = undefined;
    return;
  }
  // 結果的時間比記著的晚才算有新結果。變早、一筆都沒有是舊的那筆在補跑，或掉出了最近 100 筆。
  const after = last ? Date.parse(last.status.context.createdAt) : 0;
  if (!state.untested || after > state.untested.after) {
    state.untested = { after, since: now };
    alerts.untested = undefined;
  } else if (now - state.untested.since > NO_RESULT) {
    alerts.untested = '大檢查超過一天沒有新結果，新合進來的改動不知道好壞。請編輯器裡的 AI 在 foreman 資料夾跑 node scripts/batch.mjs status 看卡在哪。';
  }
}

// 跟上次叫的不一樣才叫。在跑的不算變；沒叫過當成綠，第一次看就是紅的要叫。
// 「沒跑完」跟「紅」分開記：叫過沒跑完之後真的紅了要再叫；反過來不用，已經知道壞了。
const WORD = { green: '變回綠的', red: '沒過', broken: '沒跑完' };
function tellFlip(state, commits) {
  note(state, commits); // 首頁那幾句：不管傳話傳到了沒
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
// starting 在準備好、要起檢查的那一刻叫；begun 在它真的開始測了才叫：少套件、抓不到程式是起來之後才停的。
async function round(oid = recent()[0].oid, starting = () => {}, begun = () => {}) {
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
  const said = () => readFileSync(join(LOGS, name), 'utf8').trimEnd().split('\n');
  const started = () => said().includes(`${BEGAN}${oid}`);
  // 一秒看一次紀錄檔就夠：控制程式 30 秒才讀一次狀態檔。
  const watch = setInterval(() => {
    // 這裡丟出去整支會直接結束、檢查卻還在跑（鎖提早放掉）：記不下就算了，跑完會再收一次。
    try { if (started()) { clearInterval(watch); begun(); } } catch (e) { console.error(`開始測了，首頁那兩句沒收成：${why(e)}`); }
  }, 1000);
  const code = await new Promise((ok) => { child.on('close', ok); child.on('error', () => ok(null)); });
  clearInterval(watch);
  closeSync(out);
  rmSync(build, { recursive: true, force: true });
  const lines = said();
  const began = started();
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
    const near = used >= FREE * 0.8;
    alertsOf(state).minutes = near
      ? `GitHub 自動檢查 ${Number(month.slice(5))} 月的免費分鐘用了八成以上，用完之後檢查跑不了、也換不了正式版。請編輯器裡的 AI 照 README〈改在自己的電腦跑〉處理。`
      : undefined;
    if (near && state.warned !== month) {
      if (!tell(`GitHub 自動檢查 ${month} 到昨天用了 ${used} 分鐘，免費的只有 ${FREE}；每天的數字在 ${file}`)) return;
      state.warned = month;
    }
  } else state.since = alertsOf(state).minutes = undefined;
  state.counted = today;
}

// ---- 合併前的小檢查變慢 ----
const NO_TIME = '讀不到';
// rounds 舊到新，每筆 { at, kind, min, slow }，kind 是 null 的是讀不出時間。lit 是現在亮著的：哪一類 → 那一段話，亮起時寫定、收掉之前不換。
// 同一類連續 ENOUGH 輪超過目標才亮，有一輪回到目標內就收。
export function judge(rounds, lit = {}, now = Date.now()) {
  const next = { ...lit };
  const last = (list) => (list.length >= ENOUGH ? list.slice(-ENOUGH) : null);
  if (rounds.at(-1)?.kind) delete next[NO_TIME];
  else if (last(rounds)?.every((r) => !r.kind)) next[NO_TIME] ??= `讀不到合併前的小檢查花多久：最近 ${ENOUGH} 輪都讀不出時間，現在不知道有沒有變慢。`;
  for (const [kind, goal] of Object.entries(GOALS)) {
    const mine = rounds.filter((r) => r.kind === kind);
    const five = last(mine);
    if (mine.length && mine.at(-1).min <= goal) delete next[kind];
    else if (five?.every((r) => r.min > goal)) {
      next[kind] ??= `${kind}的最近 ${ENOUGH} 輪都超過目標 ${goal} 分鐘（${clock(now)} 量到中位數 ${median(five.map((r) => r.min)).toFixed(1)} 分鐘），主要慢在${five.at(-1).slow}。`;
    }
  }
  return next;
}
const SEE_ROUNDS = '請編輯器裡的 AI 在 foreman 資料夾跑 node scripts/batch.mjs ci 看每一輪。';
export function slowText(lit) {
  if (lit[NO_TIME]) return `${lit[NO_TIME]}${SEE_ROUNDS}`;
  const kinds = Object.keys(GOALS).filter((k) => lit[k]);
  return kinds.length ? `合併前的小檢查變慢了：${kinds.map((k) => lit[k]).join('')}${SEE_ROUNDS}` : undefined;
}
// 每小時看一次。查不到只印一行、下一次定時再看，不動紅綠那幾則，也不算「定時沒做完」。
function smallChecks(state, now) {
  const seen = state.small ?? {};
  if (now - (seen.at ?? 0) >= 0 && now - (seen.at ?? 0) < HOUR) return;
  try {
    // GitHub 不跑後端測試時沒有時間可看：收掉，換回來之後從那一刻重新數。
    if (!measured()) {
      state.small = { at: now };
      alertsOf(state).slow = undefined;
      return;
    }
    const since = seen.since ?? now; // 第一次看：之前的輪次是舊的樣子，不算
    const had = new Map((seen.rounds ?? []).map((r) => [r.id, r]));
    const fresh = greenRuns().filter((r) => !had.has(r.id) && Date.parse(r.run_started_at ?? r.created_at) >= since).map(timeOf);
    const rounds = [...had.values(), ...fresh].sort((a, b) => a.at - b.at).slice(-LOOKS);
    const lit = judge(rounds.filter((r) => !r.skip), seen.lit, now);
    state.small = { at: now, since, rounds, lit };
    alertsOf(state).slow = slowText(lit);
  } catch (e) { console.error(`這次沒看成合併前的小檢查花多久，下次再看：${why(e)}`); }
}

// 最新那筆自動跑的沒跑完，有沒有人管：紅了那段在管它（fix 記的就是它，或它是更早那筆紅的「下一輪」、已經拿它開了工作），
// 或這裡已經補跑過它一次。都不是（更早那筆的工作早就開了，它是後來才沒跑完的）就照件數再跑一次。
const handled = (state, oid) => state.fix?.sha === oid || state.fix?.second?.oid === oid || state.retried === oid;
// 首頁「等太久」「起不來」兩句：真的開始測了、或不用這台跑了才收。
const unstick = (state) => Object.assign(alertsOf(state), { late: undefined, stuck: undefined });
// 等多久、沒跑起來幾次、叫過沒：不用這台跑時全部重算，留著的話下一次該叫的不叫、不該叫的亂叫。
const reset = (state) => {
  unstick(state);
  return Object.assign(state, { waiting: undefined, late: undefined, failed: undefined, stuck: undefined });
};
const SKIP = { green: '最新一筆已經全過', red: '最新一筆沒過，等修正合進來', running: '最新一筆正在跑' }; // 其他（還沒測、沒跑完）是件數不夠
// 開關在 GitHub、這台替它補跑的門檻：讓件數滿了的那一筆合進來這麼久，GitHub 那輪還沒開始（GitHub 故障或排隊）。
// GitHub 平常幾十秒內開始；常常補跑了 GitHub 才開始、白跑一輪，再加。
const GITHUB_LATE = HOUR;
// 開關在 GitHub 時，這台要不要補跑：最新那筆還沒測（GitHub 從沒開始）、件數已滿，而且讓它滿的那一筆合進來超過 GITHUB_LATE。
// 開始了沒跑完（broken）的不補：交給 redOnes 先在 GitHub 重跑一次。
export function behind(commits, { count, lastRed }, now = Date.now()) {
  if (stateOf(commits[0], now) !== 'none' || !(count >= BATCH_SIZE || lastRed)) return false;
  const filled = commits[Math.max(0, Math.min(count, commits.length) - (count >= BATCH_SIZE ? BATCH_SIZE : 1))];
  const when = Date.parse(filled?.committedDate ?? '');
  return now - when > GITHUB_LATE;
}
// 自動跑的那輪紅了：看下一輪、重跑、開修正工作（batch-red.mjs）。查不到只印一行、下次再看，不算「定時沒做完」。
function redOnes(state, commits, local) {
  try {
    const said = fixRed(state, commits, { local });
    if (said) console.log(said);
  } catch (e) { console.error(`這次沒看紅了要不要重跑、開工作，下次再看：${why(e)}`); }
}
// 這次看到一半有人下了 off：它清掉的時間不要寫回去，不然 status 與首頁會一直說定時很久沒動靜。
// 第一次看（還沒有時間可清）就下的，看 off 記的那一刻變了沒。
const removed = (state) => { const now = load(); return (state.at !== undefined && now.at === undefined) || now.off !== state.off; };
async function tick() {
  const state = load();
  const now = Date.now();
  try {
    const commits = recent();
    const local = where() === 'local';
    redOnes(state, commits, local);
    tellFlip(state, commits);
    smallChecks(state, now);
    const newest = stateOf(commits[0]);
    // 跟 full.yml 合進來自動看的同一條判斷（batch.mjs 的 isDue、pile）：攢滿 BATCH_SIZE 件、或最近一輪是紅的才跑。急的用 round。
    const piled = pile(commits);
    // 這台跑的那輪紅了、要在這台再跑同一筆（開關在 GitHub 時補跑的那種也是）。
    const again = state.fix?.step === 'rerun' && state.fix.ran === false ? commits.find((c) => c.oid === state.fix.sha) : undefined;
    const late = !local && behind(commits, piled, now);
    if (!local && !late && !again) {
      reset(state).note = '開關在 GitHub，這台只看紅綠';
    } else if (!again && newest === 'broken' && local && state.auto === commits[0].oid && handled(state, commits[0].oid)) {
      // 自動跑的沒跑完、已經有人管：照件數判斷的話它一定又要跑，一輪固定會卡住時會每 10 分鐘連環跑。
      reset(state).note = state.retried === commits[0].oid && !handled({ ...state, retried: undefined }, commits[0].oid)
        ? '最新一筆補跑一次還是沒跑完，不再自動跑；要再跑用 node scripts/batch-local.mjs round'
        : '最新一筆沒跑完，紅了那段在管，不再跑';
    } else if (!again && !late && !isDue('push', newest, true, piled)) {
      reset(state).note = `不用跑：${SKIP[newest] ?? `上一輪之後又合了 ${piled.count} 件，滿 ${BATCH_SIZE} 件才跑`}`;
    } else {
      const no = notNow();
      if (no) {
        state.note = `還沒跑：${no}`;
        state.waiting = Math.min(state.waiting ?? now, now);
        if (now - state.waiting > TOO_LONG) {
          if (!alertsOf(state).stuck) alertsOf(state).late ??= '大檢查等了 12 小時，這台電腦一直太忙、還沒跑。要現在跑，請編輯器裡的 AI 在 foreman 資料夾跑 node scripts/batch-local.mjs round。';
          if (!state.late) state.late = tell(`大檢查等了 12 小時還沒跑：${no}。要現在跑：在 ${REPO} 跑 node scripts/batch-local.mjs round`);
        }
      } else {
        const what = again ?? commits[0];
        // 沒人管的沒跑完這裡補跑一次，再沒跑完就不再跑（handled）。開跑前就記：跑到一半被砍的那輪也要算，不然一輪固定卡住時會連環跑。
        const retried = state.retried;
        if (!again && newest === 'broken') state.retried = what.oid;
        state.auto = what.oid; // 自動跑的：紅了才重跑、開修正工作（batch-red.mjs）
        // 真的開始測了才算重跑過、補跑過；沒跑起來（「在跑」標不上、資料夾髒、少工具）下次再試。
        // 放 finally：turn 最後看紅綠時連不上 GitHub 會丟出去，跳過的話沒跑起來的也被記成補跑過。
        try {
          await turn(state, now, what);
        } finally {
          if (state.began !== now) state.retried = retried;
          else if (again) state.fix.ran = true;
        }
      }
    }
    minutes(state);
    state.errors = state.error = alertsOf(state).offline = undefined;
  } catch (e) {
    state.note = `沒做完：${why(e)}`;
    console.error(state.note);
    process.exitCode = 2;
    state.errors = (state.errors ?? 0) + 1;
    state.error ??= short(why(e)); // 留第一次的原文：後面幾次常常只是它的結果
    if (state.errors >= MAX_ERRORS) alertsOf(state).offline ??= `看大檢查結果的定時連續出錯，現在不知道大檢查好不好。第一次的錯是：${state.error}。請編輯器裡的 AI 看 journalctl --user -u foreman-batch -n 50。`;
  }
  save({ ...state, at: removed(state) ? undefined : Date.now() });
  console.log(state.note);
  return process.exitCode ?? 0;
}

// 輪到這台：跑一輪，跑完馬上看紅綠。
async function turn(state, now, { oid }) {
  const before = state.began;
  Object.assign(state, { waiting: undefined, late: undefined });
  // 起檢查之前就記下上一輪何時開始（給人看）。還在準備時被砍的不算，下次再試。
  const starting = () => {
    const at = removed(state) ? undefined : now;
    Object.assign(state, { began: now, at: now, note: '在跑一輪' });
    save({ ...state, at });
  };
  const begun = () => {
    unstick(state);
    save({ ...state, at: removed(state) ? undefined : now });
  };
  let [began, said] = [false, ''];
  try {
    const got = await round(oid, starting, begun);
    [began, said] = [got.began, `結束碼 ${got.code}`];
  } catch (e) {
    said = why(e);
    console.error(said);
  }
  if (began) {
    unstick(state); // 一秒內就跑完的，上面那支還沒看到
    Object.assign(state, { failed: undefined, stuck: undefined, note: `跑完一輪（${said}）` });
  } else {
    // 還沒開始測就停的（工作樹髒、少工具、抓不到程式）GitHub 上看不出來：不算跑過、下次再試，連幾次就叫人。
    const failed = (state.failed ?? 0) + 1;
    Object.assign(state, { began: before, failed, note: `⚠ 連續 ${failed} 次沒跑起來（${said}）` });
    if (failed >= MAX_FAILED) {
      alertsOf(state).late = undefined; // 起不來蓋掉「太忙」：兩行一起亮，講的是兩個原因
      alertsOf(state).stuck ??= '大檢查在這台電腦連續好幾次跑不起來。請編輯器裡的 AI 看 journalctl --user -u foreman-batch -n 50。';
      if (!state.stuck) state.stuck = tell(`大檢查在這台連續 ${failed} 次沒跑起來：${said}。看原因：journalctl --user -u foreman-batch -n 50`);
    }
  }
  tellFlip(state, recent());
}
// 人叫的那一輪也算「上一輪」：等多久與沒跑起來幾次重新算。沒開始測的不算。
async function byHand() {
  const now = Date.now();
  const { code, began } = await round(undefined, undefined, () => { const state = load(); unstick(state); save(state); });
  if (began) save({ ...reset(load()), began: now, auto: undefined }); // 人叫的紅了不重跑、不開工作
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
  // 沒有狀態檔也寫：第一次定時正在看的時候下 off，它靠這一筆知道不要把時間寫回去。
  save({ ...load(), at: undefined, off: Date.now() });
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
