#!/usr/bin/env node
// 從這台電腦的 Claude Code 對話紀錄抽 AI 下過的指令，給 guard-compare.mjs 拿兩版擋法來問。
// 用法：node scripts/guard-commands.mjs [--out <檔>] [--days 7] [--seconds 60]
// 清單是原句（遮過的拿來判會不準），可能有金鑰：只給本人讀，輸出位置在 git 資料夾裡就不寫。
// 只讀對話紀錄：foreman 的執行紀錄裡的指令這裡全都有，那邊只留前 300 字、還遮過字。
import { chmodSync, closeSync, existsSync, mkdirSync, openSync, readdirSync, readSync, realpathSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { homedir, setPriority } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

export const AI_DIR = '/AIDIR';
// 清單上限：3 萬種兩版一起判約一分鐘；8 萬種在機器忙時兩分鐘還跑不完（12-26 量）。抽到更多時隔著取。
export const MOST = 30000;
// 預設讀幾天內的對話、最多讀幾秒：三天的對話約 5.5 GB、45 秒讀得完（12-26 量），超過就停並說還有幾個沒讀。
// 天數只是上限（平常先被秒數停下），秒數一分鐘是肯等的長度；想抽更早的，兩個一起調大。
const DAYS = '7';
const SECONDS = '60';
export const dataDir = () => join(process.env.XDG_DATA_HOME || join(homedir(), '.local/share'), 'foreman-guard');

// 這個位置在不在 git 資料夾裡：從最近一層已經有的地方（照它真正指到哪）往上找 .git，還沒建的資料夾也看得出來。
export function inGit(path) {
  let d = resolve(path);
  while (!existsSync(d) && d !== dirname(d)) d = dirname(d);
  for (d = realpathSync(d); ; d = dirname(d)) {
    if (existsSync(join(d, '.git'))) return true;
    if (d === dirname(d)) return false;
  }
}

// 只給本人讀得到地寫一個檔：先寫暫存檔再改名；會進版本控制的位置不寫。
export function writePrivate(file, text) {
  if (inGit(file)) throw new Error(`${file} 在 git 資料夾裡，不寫：裡面是指令原句，可能有金鑰`);
  mkdirSync(dirname(file), { recursive: true, mode: 0o700 });
  // 自己那個資料夾本來就在、權限比較鬆的話收緊；`--out` 指的別處資料夾不是我們的，不動。
  if (dirname(file) === dataDir()) chmodSync(dataDir(), 0o700);
  const tmp = `${file}.${process.pid}.tmp`;
  try {
    writeFileSync(tmp, text, { mode: 0o600, flag: 'wx' });
    renameSync(tmp, file);
  } finally {
    rmSync(tmp, { force: true });
  }
}

// 專案資料夾：在工作樹（`.claude/worktrees/<名>`、`foreman.db-work/<名>`）底下就取到那一層。
export const rootOf = (cwd) => cwd.match(/^.*?\/(?:\.claude\/worktrees|foreman\.db-work)\/[^/]+/)?.[0] ?? cwd;

// 專案資料夾換成代號；是家目錄或它的上層時不換，那樣會把不是專案裡的路徑也換掉。
export function toAi(text, root, home) {
  if (!root || root === '/' || home === root || home.startsWith(`${root}/`)) return text;
  const esc = root.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  // 前面接著另一段路徑的字（`/備份/home/…`、`$HOME/tmp`）不是這個資料夾；`-I/路徑` 這種單字母選項是。
  return text.replace(new RegExp(`(?:(?<![\\w.}])|(?<=(?:^|\\s)-[A-Za-z]))${esc}(?![\\w.-])`, 'g'), AI_DIR);
}

// foreman 派的全留，其他照讀到的順序隔幾種取一種，合起來不超過 most（own 比 most 多時也全留）。
export function pick(own, rest, most) {
  const room = Math.max(0, most - own.length);
  if (rest.length <= room) return [...own, ...rest];
  return [...own, ...Array.from({ length: room }, (_, i) => rest[Math.floor((i * rest.length) / room)])];
}

function* lines(file) {
  const fd = openSync(file, 'r');
  try {
    let left = Buffer.alloc(0);
    const buf = Buffer.alloc(1 << 22);
    for (let n; (n = readSync(fd, buf)); ) {
      const all = Buffer.concat([left, buf.subarray(0, n)]);
      let from = 0;
      for (let at; (at = all.indexOf(10, from)) >= 0; from = at + 1) yield all.subarray(from, at);
      left = Buffer.from(all.subarray(from));
    }
    if (left.length) yield left;
  } finally {
    closeSync(fd);
  }
}

// foreman 派的 AI 排最前面、不看天數；其他的照修改時間新到舊。
function transcripts(dir, since) {
  let names;
  try {
    names = readdirSync(dir, { recursive: true });
  } catch (e) {
    throw new Error(`讀不到對話紀錄 ${dir}：${e.message}`);
  }
  const found = [];
  let skipped = 0;
  for (const name of names) {
    if (!name.endsWith('.jsonl')) continue;
    const file = join(dir, name);
    const own = name.includes('foreman-db-work');
    try {
      const at = statSync(file).mtimeMs;
      if (own || at >= since) found.push({ file, at, own });
    } catch {
      skipped++;
    }
  }
  found.sort((a, b) => b.own - a.own || b.at - a.at);
  return { found, skipped };
}

export function collect({ dir, home, days, seconds, now = Date.now() }) {
  const started = Date.now();
  const { found, skipped } = transcripts(dir, now - days * 864e5);
  const own = new Set();
  const rest = new Set();
  let read = 0;
  let badFiles = skipped;
  let badLines = 0;
  for (const t of found) {
    if (Date.now() - started >= seconds * 1000) break;
    let root;
    try {
      for (const raw of lines(t.file)) {
        const hasBash = raw.includes('"name":"Bash"');
        if (root === undefined && raw.includes('"cwd"')) {
          try {
            const cwd = JSON.parse(raw).cwd;
            if (typeof cwd === 'string') root = rootOf(cwd);
          } catch {
            // 下面要用到這行時會再算一次壞行，這裡不重複算。
          }
        }
        if (!hasBash) continue;
        let o;
        try {
          o = JSON.parse(raw);
        } catch {
          badLines++;
          continue;
        }
        // 只收 AI 真的下的：`api-request-blob` 那種行會把同一個指令再列一次，又沒有 cwd。
        if (o.type !== 'assistant' || typeof o.cwd !== 'string' || !Array.isArray(o.message?.content)) continue;
        for (const c of o.message.content) {
          if (c.name !== 'Bash' || typeof c.input?.command !== 'string') continue;
          const top = root ?? o.cwd;
          const line = JSON.stringify({ cmd: toAi(c.input.command, top, home), cwd: toAi(o.cwd, top, home) });
          (t.own ? own : rest).add(line);
        }
      }
      read++;
    } catch {
      badFiles++;
    }
  }
  for (const line of own) rest.delete(line);
  return { own: [...own], rest: [...rest], read, left: found.length - read, badFiles, badLines };
}

const n = (x) => x.toLocaleString('en-US');

function main() {
  const { values } = parseArgs({
    options: { out: { type: 'string' }, days: { type: 'string', default: DAYS }, seconds: { type: 'string', default: SECONDS } },
  });
  const days = Number(values.days);
  const seconds = Number(values.seconds);
  if (!(days >= 0 && seconds >= 0)) throw new Error('--days、--seconds 要是 0 以上的數字');
  const out = resolve(values.out ?? join(dataDir(), 'commands.jsonl'));
  if (inGit(out)) throw new Error(`${out} 在 git 資料夾裡，不寫：裡面是指令原句，可能有金鑰`);
  setPriority(19);
  const home = homedir();
  const got = collect({ dir: join(home, '.claude/projects'), home, days, seconds });
  const list = pick(got.own, got.rest, MOST);
  console.log(`讀了 ${n(got.read)} 個對話檔${got.left ? `（時間到，更早的 ${n(got.left)} 個沒讀）` : ''}，抽到 ${n(got.own.length + got.rest.length)} 種指令，留 ${n(list.length)} 種`);
  if (got.badFiles || got.badLines) console.log(`略過讀不到的檔 ${n(got.badFiles)} 個、壞掉的行 ${n(got.badLines)} 行`);
  if (!list.length) throw new Error('一種指令都沒抽到，清單不動');
  writePrivate(out, `${list.join('\n')}\n`);
  console.log(`寫進 ${out}（原句，可能有金鑰；只有你讀得到，不要放進 repo）`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  try {
    main();
  } catch (e) {
    console.error(e.message);
    process.exitCode = 2;
  }
}
