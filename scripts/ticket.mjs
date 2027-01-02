#!/usr/bin/env node
// 號碼牌：這台電腦同時最多 N 件重活（編譯、跑測試、完整檢查、截圖），拿不到牌的排隊，輪到才跑。
//
//   node scripts/ticket.mjs status               現在誰拿著、誰在排、最近出錯的幾筆
//   node scripts/ticket.mjs set <張數>           改張數（全機一份，下一次拿牌就照新的算）；set 0 是關掉排隊
//   node scripts/ticket.mjs set-psi <百分比>      改 CPU 太擠的門檻（全機一份，0 到 100）；set-psi 0 是再擠也照發
//   node scripts/ticket.mjs take --for <程序編號> [--what <做什麼>] [--wait-free <鎖檔>]
//                                                替那支程序拿一張。結束碼 0：這次拿到了（呼叫的一方 export FOREMAN_TICKET_HELD_BY）；
//                                                3：不用拿（外層已經有、外層說不排、張數 0、GitHub 上、主人已經不在），環境照舊；
//                                                1：排滿上限或出錯，呼叫的一方照跑（export FOREMAN_TICKET_SKIP 叫裡面的別再排）
//   node scripts/ticket.mjs run -- <指令…>       自己拿一張再起那個指令，照它的結束碼結束（給別的專案包重活用）
//
// 誰會來拿：scripts/cargo-ticket（.cargo/config.toml 設成 cargo 的 rustc-wrapper 與 runner，AI 下的 cargo 一定經過）、
// checks.sh、test-parallel.sh、stage.sh promote、web-check.mjs 的 takeTurn。只有 AI 與 foreman 下的才排，由 cargo-ticket 與
// 各腳本自己判斷；這支只管發牌。GitHub 上（GITHUB_ACTIONS=true）、張數 0、外層說不排（FOREMAN_TICKET_SKIP）一律直接回。
//
// 牌放在 /tmp/foreman-tickets（FOREMAN_TICKETS 可以換，測試用）：
//   slots             張數，沒有或讀不懂是 3；重開機 /tmp 清掉就回到 3
//   psi-max           CPU 太擠的門檻（百分比），沒有或讀不懂是 30；0 是不看。重開機回到 30
//   slot-<i>          第 i 張的鎖檔（flock）；slot-<i>.who 寫拿著的是誰（一行一欄 名=值：owner、owner_start、holder、what、dir、since）
//   wait/<毫秒>-<程序編號>-<起始時間>   一個排隊的一個檔，照檔名的毫秒先來先拿；內容寫做什麼、哪個資料夾
//   for-<程序編號>     cargo-ticket 讓同一個 cargo 同時叫起的好幾個 rustc 一個一個問的小鎖
//   skip-<程序編號>-<起始時間>        那支先前排滿或出錯沒拿到：同一支後面再來問就直接照跑，不再各排一次
//   errors.log        號碼牌自己出錯的紀錄，status 印最後幾筆
// 這幾個名字、資料夾、預設張數在 scripts/cargo-ticket 與 crates/foreman/src/ticket.rs 也有一份，tests/checks_queue.rs 比對三份一樣。
//
// 鎖在誰手上：拿到牌的那刻起一支拿牌小程式（sh：timeout <上限> tail --pid=<主人> -f /dev/null），只有它開著那張牌的鎖檔。
// 主人結束（含被 kill -9）後 tail 一秒內發現、整串結束，系統放開鎖；拿滿 FOREMAN_TICKET_HOLD 秒（5400，90 分鐘）先結束，
// 牌放出來但主人照跑。主人留在背景的程式手上沒有那個檔，不會把牌帶走。
// 「已經有牌」：owner 是 --for 那支或它往上任何一層、起始時間對得上、拿牌小程式還鎖著；或 FOREMAN_TICKET_HELD_BY 指到的那支
// 是某張牌的 owner（隔著 systemd 往上找不到時用）。已經有牌就不再拿，不然會等自己。
//
// CPU 太擠先不發：壓力檔（/proc/pressure/cpu）最近一分鐘「有程式在等處理器」的時間比例超過門檻、而且已經有人拿著牌時，
// 排第一的先不拿、繼續排（照算進排隊上限）。沒人拿著牌照發，隊伍才不會整個停住；壓力檔讀不到、看不懂當成不擠。
// 看這個比例不看平均負載：平均負載常被一閃就結束的小程式撐高。它是一分鐘平均，忙起來那一刻可能多發一兩張。
// crates/foreman/src/ticket.rs 的 crowded 照同一套判（foreman 起檢查前看）。
//
// 寧可多跑，也不讓工作停住：排滿 FOREMAN_TICKET_MAX_WAIT 秒（1800）、出例外、找不到 flock，都印原因、結束碼 1，呼叫的一方照跑。
// 先後（不互等）：本機檢查鎖 → 號碼牌 → 截圖鎖 → 整套測試鎖。後兩把一律在拿到牌之後才拿；--wait-free 先等那把鎖空了才進隊伍，
// 免得拿著牌空等。那把鎖握在主人自己或它往上哪一層手上（外面先拿著再叫進來）時不等：等它空了就是等自己。
// 紀錄：${XDG_STATE_HOME:-~/.local/state}/foreman/tickets.log（FOREMAN_TICKET_LOG 可以換）一次一行：時間、資料夾、做什麼、
// 等了幾秒、拿了幾秒、怎麼結束、其中因為 CPU 太擠多等幾秒（cpu_wait）、拿到（或放棄）那刻的比例（psi，讀不到是 -）。
// FOREMAN_TICKET_MAX_WAIT 外層可以設。FOREMAN_TICKET_PSI_MAX 蓋過 psi-max 檔（測試用、臨時用）。
// FOREMAN_TICKET_HOLD、FOREMAN_TICKET_TICK（60，幾秒印一次排第幾）只給測試縮短用；FOREMAN_TICKET_PRESSURE_FILE 換壓力檔，也只給測試。
import { spawn } from 'node:child_process';
import { appendFileSync, closeSync, mkdirSync, openSync, readFileSync, readdirSync, readlinkSync, realpathSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { constants, homedir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

export const DIR = '/tmp/foreman-tickets';
export const SLOTS_DEFAULT = 3;
export const WHO_FIELDS = ['owner', 'owner_start', 'holder', 'what', 'dir', 'since'];
export const PSI_FILE = '/proc/pressure/cpu';
// 三成是使用者指定給發牌用的；foreman 判「電腦忙」的四成（load.rs 的 CPU_BUSY）是另一件事。
// 紀錄裡「沒拿到照跑」一天超過 10 筆時調高或設 0。
export const PSI_MAX = 30;
export const PSI_MAX_FILE = 'psi-max';
// 每半秒看一次輪到沒：排在第一個的才去試鎖，一張放出來後一秒內就有人接上。排隊的人常多到十幾個、這裡吃掉可見的處理器時加長。
const POLL_MS = 500;
// 張數上限：打錯成 300 時不會去開 300 個鎖檔。這台 20 核，真要超過再改。
const SLOTS_MAX = 64;

const num = (v, d) => (/^\d+$/.test(v ?? '') ? Number(v) : d);
const nowS = () => Math.floor(Date.now() / 1000);
// 排隊檔的名字：<毫秒>-<自己的程序編號>-<起始時間>，照毫秒先來先拿。
const waitName = () => `${Date.now()}-${process.pid}-${startOf(process.pid)}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const span = (s) => (s >= 3600 ? `${Math.floor(s / 3600)} 小時 ${Math.floor((s % 3600) / 60)} 分鐘` : s >= 60 ? `${Math.floor(s / 60)} 分${s % 60 ? ` ${s % 60} 秒` : '鐘'}` : `${s} 秒`);

export const ticketDir = (env = process.env) => resolve(env.FOREMAN_TICKETS || DIR);
export const logFile = (env = process.env) => env.FOREMAN_TICKET_LOG || join(env.XDG_STATE_HOME || join(homedir(), '.local', 'state'), 'foreman', 'tickets.log');

// 張數：沒有、讀不懂都是預設。
export function slots(dir) {
  try {
    const n = readFileSync(join(dir, 'slots'), 'utf8').trim();
    return /^\d+$/.test(n) ? Math.min(Number(n), SLOTS_MAX) : SLOTS_DEFAULT;
  } catch {
    return SLOTS_DEFAULT;
  }
}

// 壓力檔 some 那行的 avg60（百分比）。讀不到、看不懂回 null。
export function pressure(env = process.env) {
  try {
    const line = readFileSync(env.FOREMAN_TICKET_PRESSURE_FILE || PSI_FILE, 'utf8').split('\n').find((l) => l.startsWith('some '));
    const n = / avg60=(\d+(?:\.\d+)?)(?: |$)/.exec(line ?? '')?.[1];
    return n !== undefined && Number(n) <= 100 ? Number(n) : null;
  } catch {
    return null;
  }
}

// 現在的門檻：環境變數 → 牌資料夾的 psi-max 檔 → PSI_MAX。
export function psiMax(dir, env = process.env) {
  let file = '';
  try {
    file = readFileSync(join(dir, PSI_MAX_FILE), 'utf8').trim();
  } catch {}
  return num(env.FOREMAN_TICKET_PSI_MAX, num(file, PSI_MAX));
}

// CPU 太擠、現在不發新牌時回 { share, max, held（幾張有人拿）}；照發回 null。
export function crowded(dir, env = process.env) {
  const max = psiMax(dir, env);
  if (max === 0) return null;
  const share = pressure(env);
  if (share === null || share <= max) return null;
  const held = holders(dir).length;
  return held >= 1 ? { share, max, held } : null;
}

// 百分比講成「幾成」。往上取整數百分比：30.2 要印 3.1 成，不能印成「3 成，降到三成以下再發」。
const tenths = (percent) => Math.ceil(percent) / 10;
const limitText = (max) => (max === PSI_MAX ? '三成' : ` ${max / 10} 成`);

// /proc/<pid>/stat 第 3 欄起（第二欄是程式名，裡面可能有空白與括號：從最後一個「) 」之後才切）。讀不到回 null。
function procStat(pid) {
  try {
    const text = readFileSync(`/proc/${pid}/stat`, 'utf8');
    return text.slice(text.lastIndexOf(') ') + 2).split(' ');
  } catch {
    return null;
  }
}
// 起始時間（第 22 欄，開機後第幾個時脈）：程序編號被重複使用時靠它分辨。
export const startOf = (pid) => procStat(pid)?.[19] ?? null;
const parentOf = (pid) => procStat(pid)?.[1] ?? null;
const alive = (pid, start) => /^\d+$/.test(String(pid)) && start !== null && startOf(pid) === String(start);

// 程序 pid 有沒有握著 file（實際路徑）：有開著它、而且系統記它拿到了。跟 web-check.mjs 的 holds 一樣。
function holds(pid, file) {
  let fds;
  try {
    fds = readdirSync(`/proc/${pid}/fd`);
  } catch {
    return false;
  }
  return fds.some((fd) => {
    try {
      return readlinkSync(`/proc/${pid}/fd/${fd}`) === file && /^lock:/m.test(readFileSync(`/proc/${pid}/fdinfo/${fd}`, 'utf8'));
    } catch {
      return false;
    }
  });
}

// file 握在 pid 自己或它往上哪一層手上（外面先拿著那把鎖再叫進來）。
function heldAbove(file, pid) {
  let real;
  try {
    real = realpathSync(file);
  } catch {
    return false;
  }
  for (let p = String(pid); p && p !== '0'; p = parentOf(p)) if (holds(p, real)) return true;
  return false;
}

function readKv(file) {
  try {
    const lines = readFileSync(file, 'utf8').split('\n').filter((l) => l.includes('='));
    return Object.fromEntries(lines.map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));
  } catch {
    return {};
  }
}
const kvText = (o) => Object.entries(o).map(([k, v]) => `${k}=${String(v ?? '').replaceAll('\n', ' ')}\n`).join('');

// 先寫暫存檔再換上去，讀的人不會讀到寫一半的。
function writeAtomic(file, text) {
  const tmp = `${file}.${process.pid}.tmp`;
  try {
    writeFileSync(tmp, text);
    renameSync(tmp, file);
  } catch (e) {
    rmSync(tmp, { force: true });
    throw e;
  }
}

// 真的拿著的幾張：.who 寫的拿牌小程式還鎖著那張牌、主人起始時間對得上。回 [{ i, who }]。
export function holders(dir) {
  let real;
  try {
    real = realpathSync(dir);
  } catch {
    return [];
  }
  const out = [];
  let names = [];
  try {
    names = readdirSync(real);
  } catch {}
  for (const name of names) {
    const m = /^slot-(\d+)\.who$/.exec(name);
    if (!m) continue;
    const who = readKv(join(real, name));
    if (/^\d+$/.test(who.holder ?? '') && alive(who.owner, who.owner_start) && holds(who.holder, join(real, `slot-${m[1]}`))) out.push({ i: Number(m[1]), who });
  }
  return out.sort((a, b) => a.i - b.i);
}

// pid 往上一層一層（含自己）有沒有哪一支拿著牌；或 FOREMAN_TICKET_HELD_BY 指到的那支拿著。
export function heldBy(dir, pid, env = process.env) {
  const owners = new Set(holders(dir).map((h) => h.who.owner));
  if (owners.size === 0) return false;
  for (let p = String(pid); p && p !== '0'; p = parentOf(p)) if (owners.has(p)) return true;
  const by = env.FOREMAN_TICKET_HELD_BY ?? '';
  return /^\d+$/.test(by) && owners.has(by);
}

// 還在排的：排隊程式本身已經不在（程序編號不在、或起始時間對不上）的順手刪掉。照檔名的毫秒先後排好。
export function waiters(dir) {
  const wait = join(dir, 'wait');
  let names = [];
  try {
    names = readdirSync(wait);
  } catch {
    return [];
  }
  const out = [];
  for (const name of names) {
    const m = /^(\d+)-(\d+)-(\d+)$/.exec(name);
    if (name.endsWith('.tmp')) continue; // 別人正在寫的排隊檔（writeAtomic 的暫存檔），不是壞檔
    if (m && alive(m[2], m[3])) out.push({ name, ms: Number(m[1]), pid: m[2], ...readKv(join(wait, name)) });
    else rmSync(join(wait, name), { force: true });
  }
  return out.sort((a, b) => a.ms - b.ms || a.name.localeCompare(b.name));
}

// cargo-ticket 的小鎖與沒拿到的記號：那支程序已經不在就刪掉。
function sweep(dir) {
  let names = [];
  try {
    names = readdirSync(dir);
  } catch {}
  for (const name of names) {
    let m = /^for-(\d+)$/.exec(name);
    if (m && !procStat(m[1])) rmSync(join(dir, name), { force: true });
    m = /^skip-(\d+)-(\d+)$/.exec(name);
    if (m && !alive(m[1], m[2])) rmSync(join(dir, name), { force: true });
  }
}

// 起一支 flock 鎖代號 fd 那份檔（跟 web-check.mjs 一樣交給 flock 指令鎖）。回 0 拿到、1 沒拿到，找不到 flock 丟錯。
function flock(fd, args) {
  return new Promise((done, fail) => {
    const kid = spawn('flock', [...args, '3'], { stdio: ['ignore', 'ignore', 'inherit', fd] });
    kid.once('error', () => fail(new Error('找不到 flock 指令')));
    kid.once('exit', (code, signal) => (code === 0 || code === 1 ? done(code) : fail(new Error(`flock 結束碼 ${code ?? signal}`))));
  });
}

// 試鎖 file，拿到回開著的代號、沒拿到回 null（代號已關）。
async function tryLock(file) {
  const fd = openSync(file, 'a');
  try {
    if ((await flock(fd, ['-n'])) === 0) return fd;
  } catch (e) {
    closeSync(fd);
    throw e;
  }
  closeSync(fd);
  return null;
}

// 起拿牌小程式，把開著的鎖檔交給它。它結束前把自己寫的 .who 刪掉（還握著鎖時刪，不會刪到下一個人的），再記一行紀錄。
function handOver(fd, { file, owner, hold, log, what, where, waited, load }) {
  const script = [
    'timeout "$HOLD" tail --pid="$OWNER" -f /dev/null',
    'rc=$?',
    'held=$(( $(date +%s) - SINCE ))',
    'if [ "$rc" -eq 124 ]; then end=拿滿上限; else end=主人結束; fi',
    'grep -qx "holder=$$" "$WHO" 2>/dev/null && rm -f "$WHO"',
    'exec 3>&-',
    'printf "at=%s\\tdir=%s\\twhat=%s\\twaited=%s\\theld=%s\\tend=%s\\tcpu_wait=%s\\tpsi=%s\\n" "$(date "+%F %T")" "$WHERE" "$WHAT" "$WAITED" "$held" "$end" "$CPU_WAIT" "$PSI" >> "$LOG" 2>/dev/null',
  ].join('\n');
  const kid = spawn('sh', ['-c', script], {
    detached: true,
    stdio: ['ignore', 'ignore', 'ignore', fd],
    // TZ 照帶（空字串也帶：node 與 date 都把空的當 UTC）：結束那行的 date 要跟 localStamp 用同一個時區，同一份紀錄的時間才對得上。
    env: { PATH: process.env.PATH ?? '/usr/bin:/bin', ...(process.env.TZ !== undefined ? { TZ: process.env.TZ } : {}), HOLD: String(hold), OWNER: owner, SINCE: String(nowS()), WHO: `${file}.who`, LOG: log, WHERE: oneField(where), WHAT: oneField(what), WAITED: String(waited), CPU_WAIT: String(load.cpu_wait), PSI: String(load.psi) },
  });
  // 起不來（找不到 sh、系統不給開程式）時 node 丟的是事件：不接的話整支當掉。起不來的後果由 take 看鎖有沒有被握住判。
  kid.once('error', () => {});
  kid.unref();
  return kid;
}

// 紀錄一筆一行、一欄一格：欄位裡的 tab 與換行換成空白（run 用整道指令當「做什麼」，裡面可能有）。
const oneField = (v) => String(v ?? '').replace(/[\t\r\n]/g, ' ');

// 紀錄的時間用這台的當地時間、寫成「2027-01-01 15:55:32」，跟拿牌小程式那行（date "+%F %T"）同一種，同一份紀錄才比得起來。
function localStamp() {
  const d = new Date();
  const two = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`;
}

function logLine(env, fields) {
  try {
    const log = logFile(env);
    mkdirSync(dirname(log), { recursive: true });
    appendFileSync(log, `${Object.entries(fields).map(([k, v]) => `${k}=${oneField(v)}`).join('\t')}\n`);
  } catch {}
}

function logError(dir, text) {
  try {
    appendFileSync(join(dir, 'errors.log'), `${new Date().toISOString()} ${text.replaceAll('\n', ' ')}\n`);
  } catch {}
}

const describe = (who) => `${basename(who.dir ?? '') || '看不到資料夾'} ${who.what || '看不出在做什麼'}（${span(Math.max(0, nowS() - num(who.since, nowS())))}）`;

// 排隊中被停掉（訊號、process.exit）也要刪掉自己的排隊檔：記在這裡，結束時統一收。
const myWaits = new Set();
process.on('exit', () => {
  for (const f of myWaits) rmSync(f, { force: true });
});

// 先等 file 那把鎖空了（試鎖、馬上放）。等滿 limit 秒就不等了（照樣去排牌）。
async function untilFree(file, limit, tick, say) {
  const start = nowS();
  let said = 0;
  for (;;) {
    const fd = await tryLock(file);
    if (fd !== null) {
      closeSync(fd);
      return;
    }
    const waited = nowS() - start;
    if (waited >= limit) return;
    if (waited >= said) {
      say(`排號碼牌之前先等 ${basename(file)} 空出來：前面那份在跑，它放開才排牌（不是卡住）`);
      said = waited + tick;
    }
    await sleep(POLL_MS);
  }
}

// pid 這次要不要自己拿牌：GitHub 上、外層說不排、張數 0、往上已經有牌都不用。讀不到當成要（take 自己會再判、出錯照跑）。
export function needed(pid, env = process.env) {
  if (env.GITHUB_ACTIONS === 'true' || env.FOREMAN_TICKET_SKIP) return false;
  const dir = ticketDir(env);
  return slots(dir) !== 0 && !heldBy(dir, String(pid), env);
}

// 替 forPid 拿一張。回 true：這次拿到了；null：不用拿（外層已經有、外層說不排、張數 0、GitHub 上、主人已經不在）；
// false：排滿上限或出錯，呼叫的一方照跑（也叫裡面的別再排）。
export async function take({ forPid, what = '', waitFree = '', viaRun = false, env = process.env, say = (t) => console.error(t) }) {
  if (env.GITHUB_ACTIONS === 'true' || env.FOREMAN_TICKET_SKIP) return null;
  const dir = ticketDir(env);
  const owner = String(forPid);
  // 排滿 30 分鐘就照跑：最慢的一次完整檢查約 40 分鐘，排滿多半是前面好幾件一起慢；寧可多跑一件，也不讓 AI 的指令停半小時以上。
  // 紀錄裡「沒拿到照跑」常出現、一分鐘平均又不高時加長。
  const maxWait = num(env.FOREMAN_TICKET_MAX_WAIT, 1800);
  const tick = num(env.FOREMAN_TICKET_TICK, 60) || 60;
  // 寫主人所在的資料夾：rustc 的資料夾常是套件原始碼那層，看不出是哪份工作樹。
  let where = process.cwd();
  try {
    where = readlinkSync(`/proc/${owner}/cwd`);
  } catch {}
  let mine = null;
  let ownerStart = null;
  const start = nowS();
  // 因為 CPU 太擠多等的時間：只算「排第一、明明有空牌、太擠所以不拿」那幾段。
  let heldBack = 0;
  let heldSince = null;
  const load = () => ({ cpu_wait: Math.round((heldBack + (heldSince === null ? 0 : Date.now() - heldSince)) / 1000), psi: pressure(env) ?? '-' });
  try {
    mkdirSync(join(dir, 'wait'), { recursive: true });
    const n = slots(dir);
    if (n === 0) return null;
    if (heldBy(dir, owner, env)) return null;
    ownerStart = startOf(owner);
    if (ownerStart === null) return null; // 主人已經不在：沒東西要跑
    sweep(dir);
    if (readdirSync(dir).includes(`skip-${owner}-${ownerStart}`)) return false;
    if (waitFree && !heldAbove(resolve(waitFree), owner)) await untilFree(resolve(waitFree), maxWait, tick, say);
    try {
      mkdirSync(dirname(logFile(env)), { recursive: true }); // 拿牌小程式結束時往這裡記一行
    } catch {}
    const real = realpathSync(dir);
    mine = join(real, 'wait', waitName());
    writeAtomic(mine, kvText({ owner, what, dir: where }));
    myWaits.add(mine);
    let said = -1;
    for (;;) {
      if (!alive(owner, ownerStart)) return null; // 排隊時主人結束了（例如被自己的 timeout 砍掉）
      const queue = waiters(dir);
      const pos = queue.findIndex((w) => join(real, 'wait', w.name) === mine);
      if (pos === -1) writeAtomic(mine, kvText({ owner, what, dir: where })); // 被誤刪（不該發生）：寫回去，照原本的先後
      const total = slots(dir);
      const busy = pos <= 0 ? crowded(real, env) : null;
      const cpuOnly = busy && busy.held < total ? busy : null; // 有空牌、只因為太擠才拿不到；牌全滿時照一般排隊算
      if (cpuOnly) heldSince ??= Date.now();
      else if (heldSince !== null) {
        heldBack += Date.now() - heldSince;
        heldSince = null;
      }
      if (pos <= 0) {
        if (total === 0) return null;
        for (let i = 0; !busy && i < total; i++) {
          const file = join(real, `slot-${i}`);
          const fd = await tryLock(file);
          if (fd === null) continue;
          const waited = nowS() - start;
          let kid;
          try {
            // 拿滿 90 分鐘先放：最慢的完整檢查約 40 分鐘、機器忙時再慢一倍；主人照跑，只是不再佔著牌。
            // 紀錄裡「拿滿上限」出現在沒卡住的工作上時加長。
            kid = handOver(fd, { file, owner, hold: num(env.FOREMAN_TICKET_HOLD, 5400), log: logFile(env), what, where, waited, load: load() });
            const who = { owner, owner_start: ownerStart, holder: kid.pid, what, dir: where, since: nowS() };
            writeAtomic(`${file}.who`, kvText(Object.fromEntries(WHO_FIELDS.map((k) => [k, who[k]]))));
          } finally {
            closeSync(fd);
          }
          // 小程式馬上就結束（沒有 tail --pid、timeout 這類）時鎖跟著放掉：當成出錯照跑，不假裝有牌。等 150 毫秒是給它起來、
          // 讓一起來就結束的有時間結束；機器很忙時可能還沒結束就看，那時照有牌算，拿牌小程式一結束牌就放出來，不會多佔。
          await sleep(150);
          if (!holds(String(kid.pid), realpathSync(file)) && alive(owner, ownerStart)) throw new Error('拿牌小程式一起來就結束了（沒有 timeout 或 tail --pid？）');
          if (said >= 0) say(`拿到號碼牌（等了 ${span(waited)}），開始`);
          return true;
        }
      }
      const waited = nowS() - start;
      if (waited >= maxWait) {
        say(`排號碼牌排滿 ${span(maxWait)} 還沒輪到，這次不排了、直接跑（會跟拿著牌的幾件同時用處理器）`);
        logLine(env, { at: localStamp(), dir: where, what, waited, held: 0, end: '沒拿到照跑', ...load() });
        writeFileSync(join(real, `skip-${owner}-${ownerStart}`), '');
        return false;
      }
      // 前一個剛拿走、下一秒就輪到的那種不印：等滿 2 秒還沒輪到才開始說，之後每 tick 秒說一次。
      if ((said < 0 && waited >= 2) || (said >= 0 && waited - said >= tick)) {
        const held = holders(dir);
        const head = `排號碼牌：${held.length}/${slots(dir)} 張有人拿，你排第 ${Math.max(pos, 0) + 1} 個${waited > 0 ? `，已等 ${span(waited)}` : ''}`;
        // 經 run 起的是別的專案用 hook 自動包的指令：排隊不在它們自己寫的 timeout 裡，算在叫它的 Bash 工具那層。
        const limit = viaRun ? '排隊的時間算進 Bash 工具的逾時' : '排隊的時間會算進你自己套的 timeout';
        say(cpuOnly ? `${head}；CPU 排隊 ${tenths(cpuOnly.share)} 成，降到${limitText(cpuOnly.max)}以下再發（不是卡住）` : `${head}（不是卡住，輪到會自己開始；${limit}）`);
        if (held.length) say(`  拿著的：${held.map((h) => describe(h.who)).join('、')}`);
        said = waited;
      }
      await sleep(POLL_MS);
    }
  } catch (e) {
    say(`號碼牌出錯，這次直接跑（${e.message}）`);
    logError(dir, `${what || '?'} 在 ${where}：${e.stack ?? e.message}`);
    try {
      if (ownerStart !== null) writeFileSync(join(dir, `skip-${owner}-${ownerStart}`), '');
    } catch {}
    return false;
  } finally {
    if (mine) {
      rmSync(mine, { force: true });
      myWaits.delete(mine);
    }
  }
}

// 給人看的現況：誰拿著、誰在排、最近出錯。
export function status(env = process.env) {
  const dir = ticketDir(env);
  const n = slots(dir);
  const lines = [];
  const held = holders(dir);
  if (n === 0) lines.push('號碼牌關著（set 0）：編譯、測試、檢查都不排隊');
  else lines.push(`號碼牌 ${held.length}/${n} 有人拿${held.length ? `：${held.map((h) => describe(h.who)).join('、')}` : ''}`);
  if (n === 0 && held.length) lines.push(`  關之前拿走的還有 ${held.length} 張：${held.map((h) => describe(h.who)).join('、')}`);
  const share = n === 0 ? null : pressure(env);
  if (share !== null) {
    const max = psiMax(dir, env);
    lines.push(`CPU 排隊 ${tenths(share)} 成（${max === 0 ? '門檻設 0：再擠也照發' : `超過${limitText(max)}先不發新牌`}）`);
  }
  const queue = waiters(dir);
  if (queue.length) lines.push(`排隊 ${queue.length} 個：${queue.map((w) => `${basename(w.dir ?? '') || '看不到資料夾'} ${w.what || '看不出在做什麼'}（等了 ${span(Math.max(0, Math.floor((Date.now() - w.ms) / 1000)))}）`).join('、')}`);
  try {
    const errs = readFileSync(join(dir, 'errors.log'), 'utf8').trim().split('\n').filter(Boolean).slice(-3);
    if (errs.length) lines.push('最近出錯：', ...errs.map((l) => `  ${l.slice(0, 300)}`));
  } catch {}
  return lines.join('\n');
}

export function setSlots(n, env = process.env) {
  const dir = ticketDir(env);
  mkdirSync(dir, { recursive: true });
  writeAtomic(join(dir, 'slots'), `${n}\n`);
}

export function setPsiMax(percent, env = process.env) {
  const dir = ticketDir(env);
  mkdirSync(dir, { recursive: true });
  writeAtomic(join(dir, PSI_MAX_FILE), `${percent}\n`);
}

const SIGNALS = { SIGTERM: 143, SIGINT: 130, SIGHUP: 129 };

// 自己拿一張再起那個指令：帶 FOREMAN_TICKET_HELD_BY（拿到）或 FOREMAN_TICKET_SKIP（沒拿到）往下傳，訊號轉給它，照它的結束碼結束。
async function run(cmd) {
  for (const [name, code] of Object.entries(SIGNALS)) process.on(name, () => process.exit(code));
  const got = await take({ forPid: process.pid, what: cmd.join(' ').slice(0, 80), viaRun: true });
  const env = { ...process.env, ...(got === true ? { FOREMAN_TICKET_HELD_BY: String(process.pid) } : got === false ? { FOREMAN_TICKET_SKIP: '1' } : {}) };
  const kid = spawn(cmd[0], cmd.slice(1), { stdio: 'inherit', env });
  for (const name of Object.keys(SIGNALS)) {
    process.removeAllListeners(name);
    process.on(name, () => kid.kill(name));
  }
  kid.once('error', (e) => {
    console.error(`起不了 ${cmd[0]}：${e.message}`);
    process.exit(127);
  });
  kid.once('exit', (code, signal) => process.exit(code ?? 128 + (constants.signals[signal] ?? 1)));
}

function usage(text) {
  console.error(text);
  console.error('用法：node scripts/ticket.mjs status | set <張數> | set-psi <百分比> | take --for <程序編號> [--what <做什麼>] [--wait-free <鎖檔>] | run -- <指令…>');
  process.exit(2);
}

async function main(argv) {
  const [cmd, ...rest] = argv;
  if (cmd === 'status') {
    console.log(status());
    return;
  }
  if (cmd === 'set') {
    if (rest.length !== 1 || !/^\d+$/.test(rest[0]) || Number(rest[0]) > SLOTS_MAX) usage(`set 後面接 0 到 ${SLOTS_MAX} 的整數，收到：${rest.join(' ')}`);
    setSlots(Number(rest[0]));
    console.log(Number(rest[0]) === 0 ? '號碼牌關掉了：之後編譯、測試、檢查都不排隊（set 3 打開）' : `號碼牌改成 ${Number(rest[0])} 張，下一次拿牌就照這個算`);
    return;
  }
  if (cmd === 'set-psi') {
    if (rest.length !== 1 || !/^\d+$/.test(rest[0]) || Number(rest[0]) > 100) usage(`set-psi 後面接 0 到 100 的整數，收到：${rest.join(' ')}`);
    const percent = Number(rest[0]);
    setPsiMax(percent);
    console.log(percent === 0 ? `CPU 再擠也照發牌了（set-psi ${PSI_MAX} 打開）` : `CPU 排隊超過 ${percent}% 而且有人拿著牌時，先不發新牌`);
    return;
  }
  if (cmd === 'run') {
    const cmdline = rest[0] === '--' ? rest.slice(1) : rest;
    if (cmdline.length === 0) usage('run 後面要接指令');
    await run(cmdline);
    return;
  }
  if (cmd === 'take') {
    const opts = {};
    for (let i = 0; i < rest.length; i += 2) {
      const [k, v] = [rest[i], rest[i + 1]];
      if (v === undefined) usage(`${k} 後面要接值`);
      if (k === '--for') opts.forPid = v;
      else if (k === '--what') opts.what = v;
      else if (k === '--wait-free') opts.waitFree = v;
      else usage(`看不懂的參數：${k}`);
    }
    if (!/^\d+$/.test(opts.forPid ?? '')) usage('take 要帶 --for <程序編號>');
    for (const [name, code] of Object.entries(SIGNALS)) process.on(name, () => process.exit(code));
    const got = await take(opts);
    process.exit(got === true ? 0 : got === null ? 3 : 1);
  }
  usage(cmd ? `看不懂的指令：${cmd}` : '要接指令');
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main(process.argv.slice(2));
