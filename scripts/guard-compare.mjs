#!/usr/bin/env node
// 拿同一份指令清單問兩個版本的擋法，印出判得不一樣的。
// 用法：node scripts/guard-compare.mjs [<舊版> [<新版>]] [--lines <清單>]
//   沒給舊版：這條分支從 origin/main 分出來的那一點（跟最新的主分支比的話，別人後來收緊的規則會被看成放行）。
//   沒給新版：現在這份，含還沒提交的。
//   清單預設是 guard-commands.mjs 抽的那份。
// 兩版各編一支 crates/foreman/examples/guard_ask.rs（用現在這份的），問的是真的規則，不是抄一份。
// 判得不一樣也算跑成功（結束碼 0）；編不過、判到一半壞掉、清單不能用是 2。
import { execFileSync, spawn } from 'node:child_process';
import { closeSync, copyFileSync, existsSync, lstatSync, mkdirSync, openSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { dataDir, inGit, writePrivate } from './guard-commands.mjs';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const ASK = 'crates/foreman/examples/guard_ask.rs';
const WORK = join(REPO, 'target/guard-compare');

export function compare(before, after, count) {
  if (before.length !== count || after.length !== count) {
    throw new Error(`清單 ${count} 種，兩版各回 ${before.length}、${after.length} 種，不能比`);
  }
  const out = { freed: [], caught: [], reworded: [], passed: 0, denied: 0 };
  before.forEach((a, i) => {
    const b = after[i];
    if (a.rule && !b.rule) out.freed.push({ cmd: b.cmd, rule: a.rule, why: a.why });
    else if (!a.rule && b.rule) out.caught.push({ cmd: b.cmd, rule: b.rule, why: b.why });
    else if (!a.rule) out.passed++;
    else {
      out.denied++;
      if (a.rule !== b.rule || a.why !== b.why) out.reworded.push({ cmd: b.cmd, rule: a.rule, why: a.why, nowRule: b.rule, nowWhy: b.why });
    }
  });
  return out;
}

const n = (x) => x.toLocaleString('en-US');
const flat = (s) => s.replaceAll('\n', '⏎');
const short = (s) => (s.length > 160 ? `${flat(s.slice(0, 160))}…` : flat(s));

// 畫面上每類最多 max 種；max 給 Infinity 就是寫進檔的全文，連只有原因不同的也列。
export function report(names, r, { count, at, max = 20 }) {
  const full = max === Infinity;
  const cut = full ? flat : short;
  const part = (title, rows, was) => [
    `${title} ${n(rows.length)} 種`,
    ...rows.slice(0, max).flatMap((x) => [`  ${cut(x.cmd)}`, `      ${was}：${x.rule}，${cut(x.why)}`]),
    ...(rows.length > max ? [`  …還有 ${n(rows.length - max)} 種，看下面那個檔`] : []),
    '',
  ];
  return [
    `${names[0]} → ${names[1]}，抽樣 ${n(count)} 種指令（${at} 抽的），沒列出來的寫法不代表沒變`,
    '',
    ...part(r.freed.length ? '!!!! 變成放行' : '變成放行', r.freed, '原本擋的原因'),
    ...part('變成擋下', r.caught, '現在擋的原因'),
    `兩邊一樣：准 ${n(r.passed)} 種、擋 ${n(r.denied)} 種（其中 ${n(r.reworded.length)} 種只有原因的字不同）`,
    ...(full
      ? ['', `只有原因不同 ${n(r.reworded.length)} 種`, ...r.reworded.flatMap((x) => [`  ${flat(x.cmd)}`, `      原本：${x.rule}，${flat(x.why)}`, `      現在：${x.nowRule}，${flat(x.nowWhy)}`])]
      : []),
  ].join('\n');
}

// 占住一個資料夾，結束時（含編不過、Ctrl-C）自己放掉；已經有人占回 false。
export function hold(dir) {
  mkdirSync(dirname(dir), { recursive: true });
  try {
    mkdirSync(dir);
  } catch (e) {
    if (e.code === 'EEXIST') return false;
    throw e;
  }
  process.on('exit', () => rmSync(dir, { recursive: true, force: true }));
  // SIGHUP 是跑到一半關掉終端機。
  for (const [signal, code] of [['SIGHUP', 129], ['SIGINT', 130], ['SIGTERM', 143]]) process.on(signal, () => process.exit(code));
  return true;
}

// 把一版程式碼放進空資料夾；rev 給 null 是現在這份（含還沒提交、沒加進 git 的檔）。
// 每個檔的修改時間都用現在（tar 的 -m）：cargo 認檔案時間、分不出是哪個資料夾的，照原本的時間放，
// 它會以為沒變、拿上一版編好的來用，印成「沒有差別」。現在這份也要複製一次再編，不能在原資料夾編。
export function unpack(repo, rev, dir) {
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  const run = (cmd, args, input) => execFileSync(cmd, args, { cwd: repo, input, maxBuffer: 1 << 30 });
  const there = (f) => {
    try {
      return !!lstatSync(join(repo, f));
    } catch {
      return false; // 刪掉了還沒提交
    }
  };
  // 現在這份裡巢狀的另一份 repo（例如沒排除掉的工作樹）git 只列成 `夾/`，交給 tar 會整個打包，略過。
  const tar = rev
    ? run('git', ['archive', rev])
    : run('tar', ['-c', '-f', '-', '--null', '-T', '-'], run('git', ['ls-files', '-z', '-co', '--exclude-standard']).toString().split('\0').filter((f) => f && !f.endsWith('/') && there(f)).join('\0'));
  run('tar', ['-x', '-m', '-f', '-', '-C', dir], tar);
}

// 回傳那一版的判定程式。提交的內容不會變，編好的留著下次用；判定程式改了就重編。
function build(rev, label) {
  const source = readFileSync(join(REPO, ASK));
  const print = createHash('sha256').update(source).digest('hex').slice(0, 12);
  const to = join(WORK, rev ? `ask-${rev}-${print}` : 'ask-now');
  if (rev && existsSync(to)) return to;
  const dir = join(WORK, 'src');
  unpack(REPO, rev, dir);
  mkdirSync(dirname(join(dir, ASK)), { recursive: true });
  writeFileSync(join(dir, ASK), source);
  const out = join(WORK, 'build');
  console.error(`編 ${label}…（第一次要一兩分鐘）`);
  try {
    // 中間檔也指到自己這裡：外面設了 CARGO_BUILD_BUILD_DIR 的話，舊版的東西會混進平常那份編譯。
    // 開一級最佳化：判 3 萬種快約三倍、結果逐位元組一樣（12-26 量）。
    execFileSync('cargo', ['build', '-q', '--locked', '-p', 'foreman', '--example', 'guard_ask', '--target-dir', out], {
      cwd: dir,
      stdio: 'inherit',
      env: { ...process.env, CARGO_BUILD_BUILD_DIR: out, CARGO_PROFILE_DEV_OPT_LEVEL: '1' },
    });
  } catch (e) {
    if (e.code === 'ENOENT') throw new Error('找不到 cargo');
    if (e.signal) throw new Error(`編譯被中斷了（${e.signal}）`);
    throw new Error(rev ? `${label} 編不過：那一版的判定介面可能不一樣` : '現在這份編不過，看上面的錯');
  }
  copyFileSync(join(out, 'debug/examples/guard_ask'), `${to}.tmp`);
  renameSync(`${to}.tmp`, to);
  return to;
}

// 兩版給同一個步驟表資料夾（比的是規則，不是它放哪）：主工作樹那份。控制程式用的是那裡的，整份原始碼都不准 AI 改；
// 給自己這個工作樹的話，只跟主工作樹有關的變化看不出來。
export function tables(repo = REPO) {
  const common = execFileSync('git', ['rev-parse', '--path-format=absolute', '--git-common-dir'], { cwd: repo, encoding: 'utf8' });
  return join(dirname(common.trim()), 'tables');
}

export const ask = (bin, file, name, at) =>
  new Promise((ok, no) => {
    const input = openSync(file, 'r');
    const child = spawn(bin, [], { stdio: [input, 'pipe', 'inherit'], env: { ...process.env, ...(at && { GUARD_TABLES: at }) } });
    closeSync(input);
    const got = [];
    child.on('error', (e) => no(new Error(`${name} 的判定程式起不來：${e.message}`)));
    child.stdout.on('data', (d) => got.push(d));
    child.on('close', (code, signal) => {
      if (code !== 0) return no(new Error(`${name} 判到一半停了（${signal ?? `結束碼 ${code}`}），不能比`));
      try {
        ok(Buffer.concat(got).toString().split('\n').filter(Boolean).map((l) => JSON.parse(l)));
      } catch {
        no(new Error(`${name} 的判定程式回的看不懂，不能比`));
      }
    });
  });

const tilde = (path) => (path.startsWith(`${homedir()}/`) ? `~${path.slice(homedir().length)}` : path);
const two = (x) => String(x).padStart(2, '0');
const when = (d) => `${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}:${two(d.getMinutes())}`;

function list(file) {
  let text = '';
  try {
    text = readFileSync(file, 'utf8');
  } catch (e) {
    if (e.code !== 'ENOENT') throw e;
  }
  const count = text.split('\n').filter((l) => l.trim()).length;
  if (!count) throw new Error(`沒有清單，或清單是空的（${file}）：先跑 node scripts/guard-commands.mjs`);
  return { count, at: when(statSync(file).mtime) };
}

const git = (...args) => execFileSync('git', args, { cwd: REPO, encoding: 'utf8' }).trim();
function commit(rev) {
  try {
    return git('rev-parse', '--verify', `${rev}^{commit}`);
  } catch {
    throw new Error(`沒有這個版本：${rev}`);
  }
}

async function main() {
  const { values, positionals } = parseArgs({ allowPositionals: true, options: { lines: { type: 'string' } } });
  if (positionals.length > 2) throw new Error('最多給兩個版本');
  const file = resolve(values.lines ?? join(dataDir(), 'commands.jsonl'));
  const { count, at } = list(file);
  const result = join(dataDir(), 'last-diff.txt');
  if (inGit(result)) throw new Error(`${result} 在 git 資料夾裡，不寫：裡面是指令原句，可能有金鑰`);
  const lock = join(WORK, 'lock');
  // 兩個同時跑會把對方放程式碼的資料夾換掉，編出錯的那一版還存起來。
  if (!hold(lock)) throw new Error(`另一個比較在跑；確定沒有的話刪掉 ${lock}`);

  const [from, to] = positionals;
  const base = from ? commit(from) : git('merge-base', 'origin/main', 'HEAD');
  const names = [from ?? `分岔點 ${base.slice(0, 8)}`, to ?? '現在這份'];
  const bins = [base, to ? commit(to) : null].map((rev, i) => build(rev, names[i]));
  const shared = tables();
  const [before, after] = await Promise.all(bins.map((bin, i) => ask(bin, file, names[i], shared)));
  const diff = compare(before, after, count);
  // 結果檔全機共用一份、後跑的蓋掉前面的：寫上是哪個資料夾比的。
  writePrivate(result, `在 ${REPO} 比的\n${report(names, diff, { count, at, max: Infinity })}\n`);
  console.log(report(names, diff, { count, at }));
  console.log(`有差別的全部寫在 ${tilde(result)}（長金鑰遮過，只有你讀得到）`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  main().catch((e) => {
    console.error(e.message);
    process.exitCode = 2;
  });
}
