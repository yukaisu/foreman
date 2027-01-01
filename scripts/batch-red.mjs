// 大檢查自動跑的那輪紅了（或沒跑完）之後怎麼辦，由 scripts/batch-local.mjs 的定時每 10 分鐘叫一次 fixRed：
//   1. 先看「下一輪」：上面已經有新合併的一輪在跑或排隊就等它；沒有就重跑紅的那幾台（GitHub 上 gh run rerun --failed，這台跑的整輪再跑同一筆）。
//   2. 下一輪過了：什麼都不開。還是紅（或又沒跑完）：開一件修正工作交給 AI 查原因、修，同一筆只開一次。
//   3. 手動叫的那輪（上版前、急修）紅了不重跑、不開工作：由正在上版的人當場修（README〈測試環境〉）。
// 記在狀態檔的 fix：{ sha 第一次紅的那筆, step 走到哪, since 這一步從何時起, first 第一輪的說明與連結, ... }。step：
//   next 等下一輪、again 叫重跑沒叫成（下次再叫）、rerun 重跑了在等結果、job 開好了、unsure 開工作沒等到回覆、locked 開工作時被鎖住、failed 不再試。
// 開工作：有 ~/.config/foreman/batch-fix 就交給它（放 repo 外、每台不一樣；約定見 README〈改在自己的電腦跑〉），沒有才用 foreman job new。
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { BATCH_SIZE, HOME, LOGS, RERUN, gh, line, mark, onGitHub, pile, stateOf, why } from './batch.mjs';

const MIN = 60_000;
// 等下一輪、等重跑開始，各等這麼久。跟 batch.mjs 的 STALE_MIN 一樣：過了這麼久還寫「在跑」的本來就會被當成沒跑。
// GitHub 常常排隊超過這麼久、被誤判成「一直沒開始」時再加。
const WAIT = 90 * MIN;
// 重跑在跑時，A 的「在跑」這麼久重標一次：排隊加實跑可能超過 STALE_MIN，不重標會被當成沒跑完。要比 STALE_MIN 短。
const REMARK = 30 * MIN;
// 重跑那輪結束了、A 卻還寫「在跑」（end 沒標到）：等這麼久還沒標就當成沒跑完。end 平常結束後幾秒就標好。
const SETTLE = 10 * MIN;
// 重跑那輪結束了卻沒標、上面又有新合併時，改等新合併那輪最多這麼多次；再來一次就當成沒跑完、開工作，免得重跑、等待一直輪流。
// 常常第二次就真的等到了結果、卻已經開了工作，再加。
const BOUNCES = 1;
// 叫重跑、開工作連續這麼多次不成（約半小時），首頁才寫原因：斷網這種過一會自己會好。常常寫了又自己好，再加。
const TRIES = 3;
// 開工作的說明裡放紀錄的最後幾行：夠看到紅在哪個測試與錯誤訊息，又不會把說明撐爆。常常要另外去翻紀錄才看得懂，再加。
const TAIL = 80;
const FIX_CMD = () => join(homedir(), '.config/foreman/batch-fix');
export const RERUN_WORDS = `${RERUN}沒過的那幾台）`;

export const fixTitle = (sha) => `fix(full): 大檢查在 ${sha.slice(0, 8)} 沒過`;
const runId = (c) => /\/actions\/runs\/(\d+)/.exec(c?.status?.context?.targetUrl ?? '')?.[1];
const at = (c) => Date.parse(c.status.context.createdAt);
const httpCode = (e) => Number(/HTTP (\d{3})/.exec(why(e))?.[1] ?? 0);

// 真的去問、去做的那幾樣；測試換成假的。
export const realIo = {
  runOf: (id) => JSON.parse(gh(`repos/{owner}/{repo}/actions/runs/${id}`)),
  // 主分支上合進來自動跑（push）的最近幾輪：看上面有沒有新的一輪在跑或排隊。
  pushRuns: () => JSON.parse(gh('repos/{owner}/{repo}/actions/workflows/full.yml/runs?branch=main&event=push&per_page=30')).workflow_runs,
  // 只是叫 GitHub 排一輪，平常幾秒就回；常常逾時而 GitHub 其實有排上，再放寬。
  rerun: (id) => spawnOut('gh', ['run', 'rerun', String(id), '--failed'], 60_000, true),
  mark: (sha, state, description, url) => mark(sha, { state, description }, undefined, url),
  tail: (commit) => tailOf(commit),
  open: (title, purpose, about) => openFix(title, purpose, about),
};

// 跑一支指令拿結束碼與輸出。stdout 另外回：編號、紀錄只從它讀，警告（stderr）不能混進去；out 是兩個接起來，給人看原因用。
// strict：結束碼不是 0 就丟出去（錯誤訊息帶它印的字）。
function spawnOut(cmd, args, timeout, strict = false) {
  const r = spawnSync(cmd, args, { encoding: 'utf8', timeout, stdio: ['ignore', 'pipe', 'pipe'] });
  const out = `${r.stdout ?? ''}${r.stderr ?? ''}`.trim();
  if (strict && (r.error || r.status !== 0)) throw Object.assign(new Error(out || r.error?.message || `結束碼 ${r.status}`), { stderr: out });
  return { code: r.error ? null : r.status, out, stdout: (r.stdout ?? '').trim(), error: r.error };
}
const lastOf = (text) => text.split('\n').at(-1)?.trim() ?? '';

// 那一輪沒過的紀錄最後 TAIL 行：GitHub 上的用 gh run view --log-failed，這台跑的讀紀錄檔。拿不到寫原因，照樣開工作。
function tailOf(commit) {
  try {
    const id = runId(commit);
    let text;
    // 紀錄要整份下載，平常十幾秒；常常逾時拿不到（紀錄很大、GitHub 慢），再放寬。拿不到照樣開工作，只是說明裡少了紀錄。
    if (id) text = spawnOut('gh', ['run', 'view', id, '--log-failed'], 120_000, true).stdout;
    else {
      const log = existsSync(LOGS) && readdirSync(LOGS).sort().findLast((f) => f.endsWith(`-${commit.oid.slice(0, 8)}.log`));
      if (!log) return '（這台跑的紀錄檔找不到，可能已經被新的擠掉）';
      text = readFileSync(join(LOGS, log), 'utf8');
    }
    return text.trimEnd().split('\n').slice(-TAIL).join('\n');
  } catch (e) { return `（紀錄拿不到：${why(e).split('\n')[0]}）`; }
}

// 開修正工作，回 { step: 'job' | 'unsure' | 'locked' | 'failed', job?, idle?, why? }。
export function openFix(title, purpose, about, cmd = FIX_CMD()) {
  if (existsSync(cmd)) {
    mkdirSync(HOME, { recursive: true });
    const file = join(HOME, 'fix.md');
    writeFileSync(file, `# 目標\n${purpose}\n\n# 說明\n${about}\n`);
    // 開線加派 AI 平常一兩分鐘；5 分鐘沒回當成不知道開了沒，下次再叫一次（它自己認得同一件）。常常開好了卻被當成沒回，再放寬。
    const r = spawnOut(cmd, [title, file], 5 * MIN);
    const last = lastOf(r.out);
    if (r.code === 0 || r.code === 5) {
      // 編號是 stdout 的最後一行（README〈改在自己的電腦跑〉）。沒印就不知道開了哪件：當成沒開成，首頁請人去看。
      const job = lastOf(r.stdout);
      return job ? { step: 'job', job, idle: r.code === 5 } : { step: 'failed', why: 'batch-fix 沒印編號' };
    }
    if (r.code === 3) return { step: 'locked', why: last || 'batch-fix 說先不要' };
    if (r.code === null) return { step: r.error?.code === 'ETIMEDOUT' ? 'unsure' : 'failed', why: `batch-fix 跑不起來：${r.error?.message}` };
    return { step: 'failed', why: last || `batch-fix 結束碼 ${r.code}` };
  }
  const had = findJob(title);
  if (had) return { step: 'job', job: had };
  const r = spawnOut('foreman', ['job', 'new', 'code-change', '--project', 'foreman', '--title', title, '--purpose', purpose, '--about', about,
    '--given', 'touches_ui=false', '--given', 'risk=high', '--no-issue', '--now'], 5 * MIN);
  const last = lastOf(r.out);
  if (r.code === 0) return { step: 'job', job: /工作 (\S+)「/.exec(r.stdout)?.[1] ?? '（編號讀不出來）' };
  if (r.code === 4) return { step: 'unsure' };
  if (r.code === 3) return { step: 'locked', why: last || 'foreman 的資料檔被鎖住' };
  if (r.error?.code === 'ENOENT') return { step: 'failed', why: '找不到 foreman 指令' };
  return { step: 'failed', why: last || `foreman 結束碼 ${r.code}` };
}
// foreman job list 一件一行：「編號  去處 · 狀態 · 專案 · 標題 · 第 N 版 · 多久前」（crates/foreman/tests/cli_job.rs 釘著這個格式）。
// 找標題一樣、還沒做完也沒放棄的那件。
// 只讀本機的資料檔，平常一秒內；常常逾時（資料檔很大、電腦很忙），再放寬。
export function findJob(title, list = () => spawnOut('foreman', ['job', 'list'], MIN, true).stdout) {
  let text;
  try { text = list(); } catch { return null; }
  for (const row of text.split('\n')) {
    const [head, status, , ...rest] = row.split(' · ');
    if (rest.slice(0, -2).join(' · ') !== title) continue;
    const place = head.trim().split(/\s+/).slice(1).join(' ');
    if (/^(做完|放棄)/.test(place) || /^(走完了|取消了)/.test(status)) continue;
    return head.trim().split(/\s+/)[0];
  }
  return null;
}

// 首頁「大檢查沒過」那句的後半，看 fix 走到哪。沒有 fix（手動叫的、還沒輪到看）照舊叫 AI 修。
export function fixWords(fix, sha) {
  const mine = fix && (!sha || fix.sha === sha || ['job', 'unsure', 'failed'].includes(fix.step));
  const ask = '請編輯器裡的 AI 照 README〈大檢查〉修。';
  if (!mine) return ask;
  const stuck = (fix.tries ?? 0) >= TRIES;
  switch (fix.step) {
    case 'next': return '等下一輪的結果，還是沒過就自動開修正工作。';
    case 'again': return stuck ? `重跑叫不起來（${fix.why}）：${ask}` : '正在重跑沒過的那幾台，還是沒過就自動開修正工作。';
    case 'rerun': return '正在重跑沒過的那幾台，還是沒過就自動開修正工作。';
    case 'job': return fix.idle ? `再跑一次還是沒過，已開修正工作 ${fix.job}，但沒派出 AI，請到看板按開始。` : `再跑一次還是沒過，已開修正工作 ${fix.job} 查原因。`;
    case 'unsure': return `開修正工作時沒等到回覆，可能已經開了：先看有沒有「大檢查在 ${fix.sha.slice(0, 8)} 沒過」那件。`;
    case 'locked': return stuck ? `修正工作一直開不了（${fix.why}）：${ask}` : '再跑一次還是沒過，正在開修正工作。';
    case 'failed': return `修正工作沒開成（${fix.why}）：${ask}`;
    default: return ask;
  }
}

// 這一筆是合進來自動跑的嗎。GitHub 的看那一輪的觸發事件（重跑照樣是 push）；這台跑的看 tick 開跑時記下的 state.auto。問不到回 null，下次再看。
function autoOf(state, c, io, cache) {
  const id = runId(c);
  if (!onGitHub(c) || !id) return state.auto === c.oid;
  if (!cache.has(id)) {
    try { cache.set(id, io.runOf(id)); } catch (e) { console.error(`問不到那一輪是怎麼叫的，下次再看：${why(e)}`); return null; }
  }
  return cache.get(id).event === 'push';
}

// commits 新的在前。local 是開關在這台。回要印的一句（沒事回 undefined）。
export function fixRed(state, commits, { local = false, io = realIo, now = Date.now() } = {}) {
  const cache = new Map();
  const st = (c) => stateOf(c, now);
  const top = commits.findIndex((c) => st(c) !== 'none');
  const c = commits[top];
  const fix = state.fix;
  const ai = fix ? commits.findIndex((x) => x.oid === fix.sha) : -1;
  // A 的「在跑」過期了（重跑中這台當機、定時停了、一直問不到 GitHub）：下面那筆舊的綠不算變回綠，紅的事不能就這樣不見。
  if (ai >= 0 && (top < 0 || top > ai)) return faded(state, commits, commits[ai], io, now);
  if (!c) return undefined;
  // 上面那筆綠了就清掉，手動叫的那輪綠了也算：最新的都過了，A 的紅已經不要緊（手動叫的紅了才不算下一輪，見下面）。
  if (st(c) === 'green') { state.fix = undefined; return fix ? '大檢查變回綠的，不用開修正工作' : undefined; }
  if (!fix) {
    if (st(c) === 'running') return undefined;
    const auto = autoOf(state, c, io, cache);
    if (!auto) return auto === false ? '手動叫的那輪沒過：不重跑、不開工作' : undefined;
    // 先問完有沒有下一輪才記：問到一半丟出去時什麼都不記，下次從頭再看。
    const wait = local ? top > 0 && st(c) === 'red' : newerRound(commits, top, io, now);
    const first = { state: st(c), description: c.status.context.description ?? '', url: c.status.context.targetUrl ?? null, run: runId(c) };
    state.fix = { sha: c.oid, step: 'next', since: now, first };
    if (wait) return `${line(c)} 沒過，等上面那一輪的結果`;
    return rerun(state, c, io, now);
  }
  const mine = c.oid === fix.sha;
  const fresh = ['red', 'broken'].includes(st(c)) && at(c) > fix.since;
  // 上面那筆跑出結果了（不是手動叫的）：它就是下一輪。
  if (!mine && ['red', 'broken'].includes(st(c)) && ['next', 'again', 'rerun'].includes(fix.step)) {
    const auto = autoOf(state, c, io, cache);
    if (auto) return open(state, commits, c, io, now);
  }
  switch (fix.step) {
    case 'next':
      if (mine && now - fix.since > WAIT) return rerun(state, c, io, now);
      return undefined;
    case 'again':
      return mine ? rerun(state, c, io, now) : undefined;
    case 'rerun':
      if (!mine) return undefined;
      if (fresh) return open(state, commits, c, io, now);
      return local ? undefined : watch(state, commits, c, io, now);
    case 'unsure':
    case 'locked':
      return open(state, commits, commits.find((x) => x.oid === fix.sha) ?? c, io, now);
    default:
      return undefined; // job、failed：同一件不再開；變回綠才清掉
  }
}

// 上面（比第 top 筆新）有沒有合進來自動跑、而且會真的跑出結果的一輪在跑或排隊。只算主分支的 push，急修與手動叫的不算。
// 會不會真的跑照 full.yml 的 due（isDue）：從那一筆往下攢滿 BATCH_SIZE 件、或停在紅的（含正在重跑紅的）才跑。
// A 只是沒跑完時不算紅，上面那輪件數不夠就只會判成不用跑，不能拿它當下一輪。
function newerRound(commits, top, io, now) {
  const newer = new Map(commits.slice(0, top).map((c, i) => [c.oid, i]));
  if (newer.size === 0) return false;
  return io.pushRuns().some((r) => {
    if (r.status === 'completed' || !newer.has(r.head_sha)) return false;
    const { count, lastRed } = pile(commits, newer.get(r.head_sha), now);
    return count >= BATCH_SIZE || lastRed;
  });
}

// A 的結果不見了（見 fixRed 開頭）。已經開過工作的不再開；開工作沒等到回覆、被鎖住的照樣再試。
// 這一輪後面的首頁與叫人（batch-local.mjs 的 note、tellFlip）照 commits 裡 A 的樣子看，所以 A 也在這裡改成新的樣子，
// 不然它們會拿下面那筆舊的綠，先說一次「變回綠的」、把首頁「沒過」那句拿掉。
function faded(state, commits, a, io, now) {
  const fix = state.fix;
  const looks = (state, description) => { a.status = { context: { state, description, targetUrl: fix.first.url, createdAt: new Date(now).toISOString() } }; };
  if (['unsure', 'locked'].includes(fix.step)) return open(state, commits, a, io, now);
  if (!['next', 'again', 'rerun'].includes(fix.step)) return undefined;
  // GitHub 上重跑中、一直沒重標（定時停過、問不到 GitHub）：照舊交給 watch 問那一輪現在怎樣（在跑就重標、沒開始就等滿再開工作）。
  if (fix.step === 'rerun' && fix.run) {
    looks('PENDING', RERUN_WORDS);
    return watch(state, commits, a, io, now);
  }
  // 其他（這台重跑到一半當機）：A 標回第一輪的樣子，當成重跑沒有結果、開工作。
  const back = fix.first.state === 'red' ? 'failure' : 'error';
  io.mark(a.oid, back, fix.first.description, fix.first.url);
  looks(back.toUpperCase(), fix.first.description);
  fix.lost = true;
  return open(state, commits, a, io, now);
}

function rerun(state, c, io, now) {
  const fix = state.fix;
  if (!onGitHub(c)) {
    // 這台跑的：tick 下一次輪得到（不擠）時叫 round 再跑同一筆，跑完 ran 變 true。
    Object.assign(fix, { step: 'rerun', since: now, ran: false });
    return `${line(c)} 沒過，下次輪得到時在這台再跑一次`;
  }
  const id = runId(c);
  try {
    io.rerun(id);
  } catch (e) {
    const code = httpCode(e);
    const text = why(e).split('\n')[0];
    if (code >= 400 && code < 500) Object.assign(fix, { step: 'failed', why: `重跑叫不起來：${text}` });
    else Object.assign(fix, { step: 'again', tries: (fix.tries ?? 0) + 1, why: text });
    return `重跑沒叫成：${text}`;
  }
  Object.assign(fix, { step: 'rerun', since: now, run: id, tries: undefined, why: undefined, marked: now });
  try { io.mark(c.oid, 'pending', RERUN_WORDS, c.status.context.targetUrl); } catch (e) { fix.marked = 0; console.error(`重跑叫了，「在跑」沒標上，下次再標：${why(e)}`); }
  return `重跑 ${line(c)} 沒過的那幾台`;
}

// GitHub 上叫了重跑、還沒標出結果：沒開始、跑完了卻沒標、被新合併擠掉，各自怎麼收。
function watch(state, commits, c, io, now) {
  const fix = state.fix;
  const run = io.runOf(fix.run);
  const url = fix.first.url;
  if (run.status === 'completed') {
    if (now - fix.since < SETTLE) return undefined;
    // 上面有還沒測的合併、它那輪還在排隊或在跑：重跑多半是被它擠掉了，那輪就是下一輪。A 標回原本的樣子，免得一直寫「在跑」。
    // 只輪流 BOUNCES 次：再來一次（或上面根本沒有會跑的那輪）就照下面當成沒跑完。
    if ((fix.bounces ?? 0) < BOUNCES && newerRound(commits, commits.indexOf(c), io, now)) {
      io.mark(c.oid, fix.first.state === 'red' ? 'failure' : 'error', fix.first.description, url);
      Object.assign(fix, { step: 'next', since: now, bounces: (fix.bounces ?? 0) + 1 });
      return '重跑沒標出結果，上面有新的合併，等它那輪';
    }
    io.mark(c.oid, 'error', '沒跑完：重跑那輪沒有標出結果', url);
    return '重跑那輪沒有標出結果，下次當成沒跑完';
  }
  if (run.status !== 'in_progress' && now - fix.since > WAIT) {
    // 一直沒開始：標回紅，不然「在跑」過了 STALE_MIN 會被當成還沒測，紅的事就不見了。
    io.mark(c.oid, 'failure', `紅：重跑一直沒開始（原本：${fix.first.description.replace(/^紅：/, '')}）`, url);
    fix.never = true;
    return open(state, commits, c, io, now);
  }
  if (now - (fix.marked ?? 0) > REMARK) {
    io.mark(c.oid, 'pending', RERUN_WORDS, url);
    fix.marked = now;
  }
  return undefined;
}

// 再跑那一輪記成 fix.second：開工作沒等到回覆、被鎖住時再開，說明照第一次的寫，不拿當下傳進來的那筆。重跑沒開始、沒有結果的是 null。
const secondOf = (fix, next) => (next.oid === fix.sha && (fix.never || fix.lost) ? null
  : { oid: next.oid, messageHeadline: next.messageHeadline, status: { context: { description: next.status?.context?.description ?? '', targetUrl: next.status?.context?.targetUrl ?? null } } });
const WHY = (fix) => (fix.never ? '重跑一直沒開始' : fix.lost ? '重跑沒有標出結果' : '再跑一次還是沒過');

function open(state, commits, next, io, now) {
  const fix = state.fix;
  const a = commits.find((x) => x.oid === fix.sha) ?? { oid: fix.sha, messageHeadline: '' };
  if (fix.second === undefined) fix.second = secondOf(fix, next);
  const second = fix.second;
  const urls = [fix.first.url ?? '（這台跑的）', second && (second.status.context.targetUrl ?? '（這台跑的）')].filter(Boolean);
  const purpose = `大檢查（合併後把全部測試跑一遍）在 ${line(a)} 這一版沒過，${WHY(fix)}。查原因並修：先看是不是各自都對、合起來才紅；真的壞了就修好合進去。`;
  const about = [
    `第一輪沒過的是：${fix.first.description}`,
    second ? `再跑那一輪（${second.oid === fix.sha ? '同一筆重跑' : `跑到 ${line(second)}`}）：${second.status.context.description}` : '',
    `網址：${urls.join('　')}`,
    '怎麼重現：在 foreman 資料夾 bash scripts/checks.sh full（GitHub 上分 9 台，只重跑一台照 .github/workflows/full.yml 那台的指令）。',
    `紀錄最後 ${TAIL} 行：`,
    '```',
    io.tail(second ?? a),
    '```',
    '本機路徑與看板代號不要寫進 PR。',
  ].filter(Boolean).join('\n');
  const got = io.open(fixTitle(fix.sha), purpose, about);
  const tries = got.step === 'locked' ? (fix.tries ?? 0) + 1 : undefined;
  Object.assign(fix, { step: got.step, job: got.job, idle: got.idle, why: got.why, tries, since: now });
  return got.step === 'job' ? `開了修正工作 ${got.job}` : `修正工作：${got.step}${got.why ? `（${got.why}）` : ''}`;
}
