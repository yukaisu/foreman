#!/usr/bin/env node
// 測試名單：拿掉、改名或改成不跑一支既有的測試，要在 scripts/test-removals.txt 寫一行理由才放行。
// 防的是看到測試紅了，圖省事把那支刪掉或標成不跑，檢查卻照樣全綠。
//
//   node scripts/test-guard.mjs --base <提交>
//
// 在 repo 裡跑，比「那個提交」跟「現在的工作資料夾」（含沒提交的、沒被 git 管的新檔），只看這次改到的測試檔：
//   後端測試 crates/<crate>/tests/**/*.rs 裡的 #[test]、#[tokio::test…]；網頁測試 web/tests/*.test.mjs 裡的 test(…)。
// 名單從原始碼讀，不編譯：先把註解與字串換成空白（scripts/test-seconds.mjs 的讀法），再找測試。
//
// 什麼算紅：
//   少了         後端測試：主分支那版有、現在沒有（改名也算）。同一次改動裡別的檔多出同名的，算搬到別檔，不紅。
//                網頁測試：同一個檔淨少了幾支（名字常帶數字、改來改去，所以不照名字比），先扣掉同名搬到別檔的。
//   新跳過       現在標成不跑，主分支那版沒有、或那版是會跑的：#[ignore…]（寫在 #[test] 上面或下面都算）、
//                test.skip、test.todo、第二個參數寫 skip:／todo:、describe.skip 或 describe(…, { skip… }) 整組。
//   放行檔不對   scripts/test-removals.txt 這次新加的行（主分支那版已有的舊行不算數），每行「<檔>::<測試名>、一個 tab、
//                為什麼」，# 開頭是註解；理由不到 6 個字元、或寫了這次沒拿掉也沒改成不跑的測試，都紅。
// 結束碼：0 過；1 紅（印少了哪些、怎麼放行）；2 參數錯或比不出（提交不存在、git 失敗、檔案讀不懂），不當成過。
//
// 保護不到：巨集產生的測試；測試還在、內容被掏空（含開頭直接 return、執行時才 t.skip()）；網頁測試同一個檔換掉一支
// （淨支數不變）；靠設定讓測試編不進去或不跑（#[cfg(…)]、cfg_attr(…, ignore)、if (false) test(…)）；
// 網頁測試的選項寫成變數（test(名, OPTS, fn)）、搬進原本就 describe.skip 的組；
// 後端測試檔搬進 crates/<crate>/tests/ 的子資料夾、又沒被 mod 收進去（不會編，照樣算搬到別檔）；
// 把測試加進 scripts/checks-leave.txt。理由合不合理由審程式的人看。
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, realpathSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

// 讀法另外載入：主分支那份 test-seconds.mjs 壞了（載入不到、語法錯）時也要回 2、不是 node 預設的 1，
// checks.sh 才認得出「讀不懂」，改到比對程式的那次才能改用自己的（見 checks.sh 的 test_names）。
let stripJs;
let stripRust;
let broken = null;
try {
  ({ stripJs, stripRust } = await import('./test-seconds.mjs'));
} catch (e) {
  broken = e;
}

export const REMOVALS = 'scripts/test-removals.txt';
// 理由至少 6 個字元：擋「ok」「改名」這種等於沒寫的，跟 test-seconds.txt 的註明同一個門檻；要調就兩邊一起調。
const MIN_REASON = 6;
// 只看可能會跑的位置：後端測試只寫在各 crate 的 tests/ 底下（src/ 不准寫測試，src_has_no_inline_tests.rs 守），
// 網頁測試只有 web/tests/ 第一層會跑（checks.sh 的 web/tests/*.test.mjs）。整個檔搬出這兩處就算少了；
// 搬進 tests/ 的子資料夾卻沒被 mod 收進去（不會編）看不出來，見檔頭「保護不到」。
const RUST = /^crates\/[^/]+\/tests\/.+\.rs$/;
const WEB = /^web\/tests\/[^/]+\.test\.mjs$/;

class Unreadable extends Error {}

// ---- 讀測試 ----

// 屬性 `#[…]` 的 `[` 之後，找配對的 `]`。code 已去掉註解與字串。
function closing(code, from) {
  let depth = 1;
  for (let i = from; i < code.length; i++) {
    if (code[i] === '[') depth += 1;
    else if (code[i] === ']' && --depth === 0) return i;
  }
  throw new Unreadable('屬性的 [ 沒有收尾');
}

const ATTR = /#\s*\[/y;
const SPACE = /\s*/y;
const FN = /(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:const|async|unsafe)\s+)*(?:extern\s+"[^"]*"\s+)?fn\s+(?:r#)?([A-Za-z_][A-Za-z0-9_]*)/y;
const TEST_ATTR = /^(?:[A-Za-z_]\w*\s*::\s*)*test\s*(?:\(|$)/;
const IGNORE_ATTR = /^ignore\b/;

// 回 [{ name, skip }]：一串連續屬性裡有 #[test]（或 xxx::test）就是測試，同一串裡有 #[ignore…] 就是不跑。
export function rustTests(text) {
  const { code } = stripRust(text);
  const found = [];
  const start = /#\s*\[/g;
  for (let m; (m = start.exec(code)); ) {
    let at = m.index;
    let test = false;
    let skip = false;
    for (;;) {
      ATTR.lastIndex = at;
      const a = ATTR.exec(code);
      if (!a) break;
      const end = closing(code, at + a[0].length);
      const body = code.slice(at + a[0].length, end).trim();
      if (TEST_ATTR.test(body)) test = true;
      if (IGNORE_ATTR.test(body)) skip = true;
      SPACE.lastIndex = end + 1;
      SPACE.exec(code);
      at = SPACE.lastIndex;
    }
    start.lastIndex = at;
    if (!test) continue;
    FN.lastIndex = at;
    const f = FN.exec(code);
    if (f) found.push({ name: f[1], skip }); // 後面不是 fn（巨集裡的 fn $name）：讀不到，見檔頭「保護不到」
  }
  return found;
}

const OPEN = { '(': ')', '[': ']', '{': '}' };

// `(` 之後，切出最外層的每個參數，回 [[開頭, 結尾]]；到配對的 `)` 為止。
function args(code, from) {
  const spans = [];
  const stack = [];
  let begin = from;
  for (let i = from; i < code.length; i++) {
    const c = code[i];
    if (OPEN[c]) stack.push(OPEN[c]);
    else if (c === ')' || c === ']' || c === '}') {
      if (stack.length) {
        if (stack.pop() !== c) throw new Unreadable('括號對不上');
      } else if (c === ')') {
        spans.push([begin, i]);
        return spans.filter(([s, e]) => code.slice(s, e).trim());
      } else throw new Unreadable('括號對不上');
    } else if (c === ',' && !stack.length) {
      spans.push([begin, i]);
      begin = i + 1;
    }
  }
  throw new Unreadable('( 沒有收尾');
}

// 選項物件裡的 skip／todo：值剛好是 false（後面直接接 , 或 }）的不算不跑，false || x 這種照樣算。
const SKIP_KEY = /[{,]\s*(?:skip|todo)\s*(?::(?!\s*false\s*[,}])|[,}])/;

// 回 [{ name, skip, group }]：name 是第一個參數的原文（空白縮成一格）。describe 只記整組不跑的那種。
// 前面是 `.` 的不算（/re/.test(s)、t.test），it(…) 不收。
export function jsTests(text) {
  const { code } = stripJs(text);
  const found = [];
  const call = /(?<![\p{L}\p{N}_$.])(test|describe)\s*(?:\.\s*(skip|todo|only)\s*)?\(/gu;
  for (let m; (m = call.exec(code)); ) {
    const spans = args(code, m.index + m[0].length);
    if (!spans.length) continue;
    const name = text.slice(...spans[0]).trim().replace(/\s+/g, ' ');
    let skip = m[2] === 'skip' || m[2] === 'todo';
    const options = spans.length > 1 ? code.slice(...spans[1]).trim() : '';
    if (options.startsWith('{') && SKIP_KEY.test(options)) skip = true;
    if (m[1] === 'test') found.push({ name, skip, group: false });
    else if (skip) found.push({ name, skip, group: true });
  }
  return found;
}

export function testsOf(file, text) {
  if (!text.includes('test')) return [];
  try {
    return file.endsWith('.rs') ? rustTests(text) : jsTests(text);
  } catch (e) {
    if (e instanceof Error && e.constructor.name === 'Unreadable') throw new Unreadable(`${file}：${e.message}`);
    throw e;
  }
}

// ---- 判定 ----

const tally = (items) => {
  const m = new Map();
  for (const x of items) m.set(x, (m.get(x) ?? 0) + 1);
  return m;
};

// 放行檔裡有效的行：去掉註解與空白行，留行號。
function lines(text) {
  return text.split('\n').map((line, i) => ({ line: line.replace(/\r$/, ''), no: i + 1 })).filter(({ line }) => line.trim() && !line.startsWith('#'));
}

// files：[{ file, was: [...], is: [...] }]（was 是主分支那版，is 是現在）；removals：{ was, is } 放行檔兩版的全文。
export function judge(files, removals) {
  const id = (file, name) => `${file}::${name}`;
  const kind = (file) => (RUST.test(file) ? 'rs' : 'js');
  const real = (list) => list.filter((t) => !t.group);
  const stat = { files: 0, was: 0, is: 0, moved: 0, released: 0 };

  // 每個檔少了、多了哪些名字（同名逐次算）。
  const gone = [];
  const added = new Map(); // 種類 + 名字 → [{ file, left }]
  for (const f of files) {
    const was = tally(real(f.was).map((t) => t.name));
    const is = tally(real(f.is).map((t) => t.name));
    if (f.was.length || f.is.length) stat.files += 1;
    stat.was += real(f.was).length;
    stat.is += real(f.is).length;
    for (const name of new Set([...was.keys(), ...is.keys()])) {
      const d = (was.get(name) ?? 0) - (is.get(name) ?? 0);
      for (let i = 0; i < d; i++) gone.push({ file: f.file, name });
      if (d < 0) {
        const key = `${kind(f.file)}\0${name}`;
        added.set(key, [...(added.get(key) ?? []), { file: f.file, left: -d }]);
      }
    }
  }
  // 同名搬到別檔的不算少。
  const movedIn = new Map();
  const movedName = new Map(); // 檔 + 名字 → 從這個檔搬走幾支
  const movedOut = new Map();
  const bump = (m, k) => m.set(k, (m.get(k) ?? 0) + 1);
  for (const g of gone) {
    const to = (added.get(`${kind(g.file)}\0${g.name}`) ?? []).find((a) => a.file !== g.file && a.left > 0);
    if (!to) continue;
    to.left -= 1;
    g.moved = true;
    stat.moved += 1;
    bump(movedOut, g.file);
    bump(movedIn, to.file);
    bump(movedName, `${g.file}\0${g.name}`);
  }

  const needMissing = new Map(); // 識別字 → 還要幾行
  const needSkip = new Map();
  const missing = [];
  const pools = []; // 網頁測試淨少了：{ file, was, is, names, left }
  for (const g of gone) {
    if (g.moved || kind(g.file) !== 'rs') continue;
    missing.push(id(g.file, g.name));
    bump(needMissing, id(g.file, g.name));
  }
  for (const f of files) {
    if (kind(f.file) !== 'js') continue;
    const was = real(f.was).length;
    const is = real(f.is).length;
    const net = was - is - (movedOut.get(f.file) ?? 0) + (movedIn.get(f.file) ?? 0);
    if (net <= 0) continue;
    const names = [...new Set(gone.filter((g) => g.file === f.file && !g.moved).map((g) => id(g.file, g.name)))];
    pools.push({ file: f.file, was, is, names, left: net });
  }

  // 新跳過：每個檔不跑的比主分支多幾支。同名從別的檔搬走、原本就不跑的可以抵掉（搬了檔照樣不跑的不算）；
  // 別的檔只是拿掉 ignore、測試還在原地的不能抵。多出來的算在「不跑的比主分支多」的那幾個檔上。
  const skipped = [];
  const skipKey = (file, t) => `${kind(file)}\0${t.group ? '組' : '支'}\0${t.name}`;
  const perKey = new Map(); // key → Map(file → 現在減主分支)
  for (const f of files) {
    for (const [list, sign] of [[f.is, 1], [f.was, -1]]) {
      for (const t of list) {
        if (!t.skip) continue;
        const key = skipKey(f.file, t);
        const m = perKey.get(key) ?? new Map();
        m.set(f.file, (m.get(f.file) ?? 0) + sign);
        perKey.set(key, m);
      }
    }
  }
  // 這個檔裡這個名字有幾筆可以拿來抵：測試只算判成搬到別檔的（刪掉的不算，不然 A 檔刪一支不跑的、
  // B 檔新加一支同名不跑的就不用寫）；整組不跑的沒有搬檔判定，算這個檔少了幾組。
  const leftFile = (f, key) => {
    const [, group, name] = key.split('\0');
    if (group !== '組') return movedName.get(`${f.file}\0${name}`) ?? 0;
    const count = (list) => list.filter((t) => t.name === name && t.group).length;
    return Math.max(0, count(f.was) - count(f.is));
  };
  for (const [key, m] of perKey) {
    const name = key.split('\0')[2];
    let extra = 0;
    for (const [file, d] of m) {
      if (d > 0) extra += d;
      else if (d < 0) extra -= Math.min(-d, leftFile(files.find((f) => f.file === file), key));
    }
    for (const [file, d] of m) {
      for (let i = 0; i < d && extra > 0; i++, extra--) {
        skipped.push(id(file, name));
        bump(needSkip, id(file, name));
      }
    }
  }

  // 放行檔：只有這次新加的行算數。
  const old = tally(lines(removals.was).map((l) => l.line));
  const bad = [];
  const fresh = [];
  for (const l of lines(removals.is)) {
    if (old.get(l.line) > 0) old.set(l.line, old.get(l.line) - 1);
    else fresh.push(l);
  }
  const known = new Set([...needMissing.keys(), ...needSkip.keys(), ...pools.flatMap((p) => p.names)]);
  for (const { line, no } of fresh) {
    const tab = line.indexOf('\t');
    if (tab < 0) { bad.push(`第 ${no} 行：${line}：名字後面要接一個 tab 再寫為什麼`); continue; }
    const what = line.slice(0, tab).trim();
    const why = line.slice(tab + 1).trim();
    if ([...why].length < MIN_REASON) { bad.push(`第 ${no} 行：${line}：理由不到 ${MIN_REASON} 個字元`); continue; }
    if (!known.has(what)) { bad.push(`第 ${no} 行：${what}：這次沒有拿掉、改名或改成不跑這支（名字要跟紅的訊息一字不差）`); continue; }
    stat.released += 1;
    if (needMissing.get(what) > 0) needMissing.set(what, needMissing.get(what) - 1);
    else if (needSkip.get(what) > 0) needSkip.set(what, needSkip.get(what) - 1);
    else {
      const pool = pools.find((p) => p.left > 0 && p.names.includes(what));
      if (pool) pool.left -= 1;
    }
  }
  // 還沒放行的：每個識別字留「還要幾行」那麼多筆。
  const left = (list, need) => list.filter((x) => {
    if (!(need.get(x) > 0)) return false;
    need.set(x, need.get(x) - 1);
    return true;
  });
  const oldIds = new Set(lines(removals.was).map((l) => l.line.split('\t')[0].trim()));
  return { stat, missing: left(missing, needMissing), skipped: left(skipped, needSkip), pools: pools.filter((p) => p.left > 0), bad, oldIds };
}

export function report({ stat, missing, skipped, pools, bad, oldIds }) {
  const out = [];
  const short = missing.length + pools.reduce((n, p) => n + p.left, 0);
  if (stat.files) {
    out.push(`比了 ${stat.files} 個改到的測試檔：原本 ${stat.was} 支、現在 ${stat.is} 支；少了 ${short}、新跳過 ${skipped.length}、搬到別檔 ${stat.moved}、照名單放行 ${stat.released}`);
  } else out.push('這次沒改到測試檔');
  if (missing.length) out.push(`少了 ${missing.length} 支（主分支有、這次沒有）：`, ...missing.map((x) => `  ${x}`));
  for (const p of pools) {
    out.push(`${p.file} 淨少了 ${p.left} 支（主分支 ${p.was} 支、這次 ${p.is} 支），不見的是下面這幾支，要寫 ${p.left} 行（寫其中任幾支都行）：`, ...p.names.map((x) => `  ${x}`));
  }
  if (skipped.length) out.push(`新跳過 ${skipped.length} 支（改成不跑，或新加就不跑）：`, ...skipped.map((x) => `  ${x}`));
  if (bad.length) out.push(`${REMOVALS} 這次新加的這幾行不對：`, ...bad.map((x) => `  ${x}`));
  const red = short + skipped.length + bad.length > 0;
  if (short + skipped.length) {
    out.push(`真的要拿掉、改名或改成不跑，在 ${REMOVALS} 加一行：<上面那串>、一個 tab、為什麼（至少 ${MIN_REASON} 個字元）`);
    const again = [...missing, ...skipped, ...pools.flatMap((p) => p.names)].filter((x) => oldIds.has(x));
    if (again.length) out.push(`主分支的放行檔裡已經有這幾支的舊行（以前放行的，不算這次）：${[...new Set(again)].join('、')}。再寫一行一樣的，或換個理由`);
  }
  return { red, text: out.join('\n') };
}

// ---- 讀兩版的檔 ----

// 一次讀整個檔的內容：git 預設只收 1 MB，最大的測試檔已有數百 KB，給 256 MB 不會因檔案變大而被當成「比不出」。
function git(top, args) {
  return execFileSync('git', args, { cwd: top, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024, stdio: ['ignore', 'pipe', 'pipe'] });
}

function current(top, file) {
  const path = join(top, file);
  if (!existsSync(path) || !statSync(path).isFile()) return '';
  return readFileSync(path, 'utf8');
}

class Usage extends Error {}

function main(argv) {
  if (argv.length !== 2 || argv[0] !== '--base' || !argv[1]) throw new Usage('用法：node scripts/test-guard.mjs --base <提交>');
  let top;
  let base;
  try {
    top = git(process.cwd(), ['rev-parse', '--show-toplevel']).trim();
    base = git(top, ['rev-parse', '--verify', '--quiet', `${argv[1]}^{commit}`]).trim();
  } catch {
    throw new Usage(`比不出：沒有這個提交，或這裡不是 git repo：${argv[1]}`);
  }
  const split = (s) => s.split('\0').filter(Boolean);
  const changed = [...split(git(top, ['diff', '--no-renames', '-z', '--name-only', base])), ...split(git(top, ['ls-files', '-z', '--others', '--exclude-standard']))];
  const files = [...new Set(changed)].filter((f) => RUST.test(f) || WEB.test(f)).sort();
  const wanted = [...files, REMOVALS];
  const there = new Set(split(git(top, ['ls-tree', '-r', '-z', '--name-only', base, '--', ...wanted])));
  const before = (file) => (there.has(file) ? git(top, ['show', `${base}:${file}`]) : '');
  const compared = files.map((file) => ({ file, was: testsOf(file, before(file)), is: testsOf(file, current(top, file)) }));
  const { red, text } = report(judge(compared, { was: before(REMOVALS), is: current(top, REMOVALS) }));
  console.log(text);
  return red ? 1 : 0;
}

// 判定結果以外的例外（程式自己出錯、讀不懂）一律 2，不跟「紅」混在一起。
function guarded(argv) {
  if (broken) {
    console.error(`比不出，載入不了讀法 scripts/test-seconds.mjs：${broken?.stack ?? broken}`);
    return 2;
  }
  try {
    return main(argv);
  } catch (e) {
    if (e instanceof Usage) console.error(e.message);
    else if (e instanceof Unreadable) console.error(`比不出，讀不懂這個檔：${e.message}`);
    else console.error(`比不出，比對程式出錯：${e?.stack ?? e}`);
    return 2;
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) process.exitCode = guarded(process.argv.slice(2));
