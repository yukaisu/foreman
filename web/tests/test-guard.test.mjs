// scripts/test-guard.mjs（測試名單）：拿掉、改名、改成不跑一支既有測試會紅並印出名字，在放行檔加一行理由才過；
// 搬到別檔、網頁測試同一個檔換名、只加測試都不紅；放行檔只有這次新加的行算數；比不出時結束碼 2，不當成過。
//
// 做法：在暫存資料夾建小 git repo，主分支一顆提交，改工作資料夾後跑真的那支（連同它引用的 test-seconds.mjs）。
// 讀法的細節另外直接叫 rustTests、jsTests。
// 保護不到：checks.sh 有沒有接上、用的是不是主分支那版（crates/foreman/tests/checks_script.rs）。
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, unlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { jsTests, rustTests } from '../../scripts/test-guard.mjs';

const SCRIPTS = fileURLToPath(new URL('../../scripts/', import.meta.url));
const RS = 'crates/foreman/tests/a.rs';
const RS2 = 'crates/foreman/tests/b.rs';
const JS = 'web/tests/a.test.mjs';
const JS2 = 'web/tests/b.test.mjs';
const LIST = 'scripts/test-removals.txt';

// 小 repo：files 是主分支那版，提交後 origin/main 指著它。
function repo(t, files) {
  const dir = mkdtempSync(join(tmpdir(), 'test-guard-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const git = (...args) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...args], { cwd: dir, encoding: 'utf8' });
  const put = (file, text) => {
    mkdirSync(dirname(join(dir, file)), { recursive: true });
    writeFileSync(join(dir, file), text);
  };
  for (const f of ['test-guard.mjs', 'test-seconds.mjs']) {
    mkdirSync(join(dir, 'scripts'), { recursive: true });
    copyFileSync(join(SCRIPTS, f), join(dir, 'scripts', f));
  }
  for (const [file, text] of Object.entries(files)) put(file, text);
  git('init', '-q', '-b', 'main');
  git('add', '-A');
  git('commit', '-q', '-m', '主分支');
  const run = (base = 'main') => {
    const r = spawnSync(process.execPath, ['scripts/test-guard.mjs', '--base', base], { cwd: dir, encoding: 'utf8' });
    return { code: r.status, out: r.stdout + r.stderr };
  };
  const add = (file, line) => put(file, `${read(file)}${line}\n`);
  const read = (file) => {
    try { return readFileSync(join(dir, file), 'utf8'); } catch { return ''; }
  };
  return { dir, git, put, run, add, read, rm: (file) => unlinkSync(join(dir, file)) };
}

const rs = (...names) => names.map((n) => `#[test]\nfn ${n}() {}\n`).join('\n');
const js = (...names) => `import test from 'node:test';\n${names.map((n) => `test('${n}', () => {});\n`).join('')}`;

const red = (r, ...names) => {
  assert.equal(r.code, 1, r.out);
  for (const n of names) assert.ok(r.out.split('\n').includes(`  ${n}`), `要印 ${n}：\n${r.out}`);
};
const green = (r) => assert.equal(r.code, 0, r.out);

test('刪一支後端測試紅、印出名字；放行檔加一行理由後過', (t) => {
  const s = repo(t, { [RS]: rs('keep', 'gone') });
  s.put(RS, rs('keep'));
  const r = s.run();
  red(r, `${RS}::gone`);
  assert.match(r.out, /比了 1 個改到的測試檔：原本 2 支、現在 1 支；少了 1、新跳過 0、搬到別檔 0、照名單放行 0/);
  assert.match(r.out, /在 scripts\/test-removals\.txt 加一行/);
  s.add(LIST, `${RS}::gone\t這支測的行為拿掉了`);
  const ok = s.run();
  green(ok);
  assert.match(ok.out, /少了 0、新跳過 0、搬到別檔 0、照名單放行 1/);
});

test('整個測試檔刪掉：每一支都要寫', (t) => {
  const s = repo(t, { [RS]: rs('one', 'two') });
  s.rm(RS);
  red(s.run(), `${RS}::one`, `${RS}::two`);
  s.add(LIST, `${RS}::one\t整個檔的功能拿掉`);
  red(s.run(), `${RS}::two`);
  s.add(LIST, `${RS}::two\t整個檔的功能拿掉`);
  green(s.run());
});

test('後端改名紅；同名搬到別的檔不紅；只加測試不紅', (t) => {
  const s = repo(t, { [RS]: rs('old_name', 'stay') });
  s.put(RS, rs('new_name', 'stay'));
  red(s.run(), `${RS}::old_name`);
  s.put(RS, rs('stay'));
  s.put(RS2, rs('old_name', 'fresh'));
  const moved = s.run();
  green(moved);
  assert.match(moved.out, /搬到別檔 1/);
});

test('同一個檔兩支同名（不同 mod）刪一支：算少一支', (t) => {
  const two = 'mod a {\n#[test]\nfn same() {}\n}\nmod b {\n#[test]\nfn same() {}\n}\n';
  const s = repo(t, { [RS]: two });
  s.put(RS, 'mod a {\n#[test]\nfn same() {}\n}\n');
  red(s.run(), `${RS}::same`);
});

test('既有測試加 #[ignore]（寫在 #[test] 上面或下面）紅；新加就 ignore 也紅；加一行後過', (t) => {
  const s = repo(t, { [RS]: rs('above', 'below') });
  s.put(RS, '#[ignore]\n#[test]\nfn above() {}\n#[test]\n#[ignore = "要真的帳號"]\nfn below() {}\n#[test]\n#[ignore]\nfn brand_new() {}\n');
  const r = s.run();
  red(r, `${RS}::above`, `${RS}::below`, `${RS}::brand_new`);
  assert.match(r.out, /新跳過 3/);
  for (const n of ['above', 'below', 'brand_new']) s.add(LIST, `${RS}::${n}\t要登入真的帳號才跑得動`);
  green(s.run());
});

test('本來就 ignore 的搬到別檔照樣 ignore：不算新跳過', (t) => {
  const s = repo(t, { [RS]: '#[test]\n#[ignore]\nfn slow() {}\n' });
  s.put(RS, '');
  s.put(RS2, '#[test]\n#[ignore]\nfn slow() {}\n');
  green(s.run());
});

test('讀後端測試：tokio、async、pub、註解與字串裡的不算、屬性寫同一行', () => {
  const names = (code) => rustTests(code).map((x) => `${x.name}${x.skip ? ' 不跑' : ''}`);
  assert.deepEqual(names('#[tokio::test(flavor = "multi_thread")]\nasync fn a() {}\n'), ['a']);
  assert.deepEqual(names('#[test] #[ignore] pub fn b() {}\n'), ['b 不跑']);
  assert.deepEqual(names('// #[test]\n// fn c() {}\nconst S: &str = "#[test] fn x() {}";\n/* #[test]\nfn d() {} */\n'), []);
  assert.deepEqual(names('#[cfg(test)]\nmod tests {\n  use super::*;\n  #[test]\n  /// 說明\n  fn e() {}\n}\n'), ['e']);
  assert.deepEqual(names('#[derive(Debug)]\nstruct A;\n#[test_case(1)]\nfn f() {}\n'), []);
  assert.deepEqual(names('#[test]\n#[should_panic(expected = "]")]\nfn g() {}\n'), ['g']);
});

test('網頁測試：同一個檔換名（淨支數不變）不紅，淨少一支紅並列出不見的名字', (t) => {
  const s = repo(t, { [JS]: js('沒做完 6', '留著') });
  s.put(JS, js('沒做完 7', '留著'));
  green(s.run());
  s.put(JS, js('留著'));
  const r = s.run();
  red(r, `${JS}::'沒做完 6'`);
  assert.match(r.out, /淨少了 1 支（主分支 2 支、這次 1 支）/);
  s.add(LIST, `${JS}::'沒做完 6'\t合進上面那支一起測`);
  green(s.run());
});

test('網頁測試搬到別檔不算少；搬進來的不能抵掉那個檔自己少的', (t) => {
  const s = repo(t, { [JS]: js('搬走', '留著'), [JS2]: js('本來在這', '要刪') });
  s.put(JS, js('留著'));
  s.put(JS2, js('本來在這', '搬走'));
  red(s.run(), `${JS2}::'要刪'`);
  s.put(JS2, js('本來在這', '要刪', '搬走'));
  green(s.run());
});

test('網頁測試改成不跑：test.skip、{ skip: true }、test.todo、describe.skip 都紅', (t) => {
  const base = `import { describe, test } from 'node:test';\ntest('甲', () => {});\ntest('乙', () => {});\ntest('丙', () => {});\ndescribe('一組', () => { test('丁', () => {}); });\n`;
  const s = repo(t, { [JS]: base });
  s.put(JS, `import { describe, test } from 'node:test';\ntest.skip('甲', () => {});\ntest('乙', { skip: true }, () => {});\ntest.todo('丙');\ndescribe.skip('一組', () => { test('丁', () => {}); });\n`);
  const r = s.run();
  red(r, `${JS}::'甲'`, `${JS}::'乙'`, `${JS}::'丙'`, `${JS}::'一組'`);
  assert.match(r.out, /新跳過 4/);
});

test('讀網頁測試：/re/.test(s)、t.test、自己取名 it 的函式不算；樣板字串的名字照原文', () => {
  const names = (code) => jsTests(code).map((x) => `${x.name}${x.skip ? ' 不跑' : ''}`);
  assert.deepEqual(names("const ok = /a/.test(s);\nconst it = (n) => n;\nit(1);\ntest('真的', async (t) => { await t.test('子測試', () => {}); });\n"), ["'真的'"]);
  assert.deepEqual(names('for (const what of ["a"]) test(`${what}：會紅`, () => {});\n'), ['`${what}：會紅`']);
  assert.deepEqual(names("// test('註解', () => {});\nconst s = \"test('字串')\";\n"), []);
  assert.deepEqual(names("test(\n  '跨行',\n  { timeout: 5, skip: process.env.CI },\n  () => {},\n);\n"), ["'跨行' 不跑"]);
  assert.deepEqual(names("test('函式裡有 skip 這個字', () => { const o = { skip: 1 }; });\n"), ["'函式裡有 skip 這個字'"]);
});

test('放行檔：主分支已有的舊行不算數，刪、補、再刪要再寫一行', (t) => {
  const s = repo(t, { [RS]: rs('back'), [LIST]: `${RS}::back\t以前拿掉過一次\n` });
  s.put(RS, '');
  const r = s.run();
  red(r, `${RS}::back`);
  assert.match(r.out, /主分支的放行檔裡已經有這幾支的舊行/);
  s.add(LIST, `${RS}::back\t以前拿掉過一次`);
  green(s.run());
});

test('放行檔寫錯：理由太短、名字不對、沒有 tab，紅並說是哪一行', (t) => {
  const s = repo(t, { [RS]: rs('a', 'b') });
  s.put(RS, rs('b'));
  s.put(LIST, `# 說明\n${RS}::a\t太短\n${RS}::b\t這支其實沒拿掉喔\n${RS}::a 忘了 tab\n`);
  const r = s.run();
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, /第 2 行：.*理由不到 6 個字元/);
  assert.match(r.out, /第 3 行：crates\/foreman\/tests\/a\.rs::b：這次沒有拿掉/);
  assert.match(r.out, /第 4 行：.*要接一個 tab/);
  assert.ok(r.out.includes(`  ${RS}::a`), r.out);
});

test('沒改到測試檔、只改測試內容：過', (t) => {
  const s = repo(t, { [RS]: rs('a'), 'crates/foreman/src/lib.rs': 'pub fn x() {}\n' });
  s.put('crates/foreman/src/lib.rs', 'pub fn y() {}\n');
  const none = s.run();
  green(none);
  assert.match(none.out, /這次沒改到測試檔/);
  s.put(RS, '#[test]\nfn a() { assert!(true); }\n');
  green(s.run());
});

test('沒提交、沒被 git 管的新檔也算', (t) => {
  const s = repo(t, { [RS]: rs('a') });
  s.put(RS2, '#[test]\n#[ignore]\nfn fresh() {}\n');
  red(s.run(), `${RS2}::fresh`);
});

test('比不出：提交不存在、檔案讀不懂、參數錯，結束碼 2', (t) => {
  const s = repo(t, { [RS]: rs('a') });
  assert.equal(s.run('沒有這顆').code, 2);
  s.put(RS, '#[test]\nfn a() { let s = "沒收尾; }\n');
  const broken = s.run();
  assert.equal(broken.code, 2, broken.out);
  assert.match(broken.out, /讀不懂這個檔：crates\/foreman\/tests\/a\.rs/);
  const r = spawnSync(process.execPath, ['scripts/test-guard.mjs'], { cwd: s.dir, encoding: 'utf8' });
  assert.equal(r.status, 2, r.stderr);
});

test('比對程式自己出錯也是 2，不是 1', (t) => {
  const s = repo(t, { [RS]: rs('a') });
  // 讀檔時丟出例外：把要讀的測試檔換成資料夾底下的東西讀不到的樣子不好做，改把引用的讀法換成會丟錯的。
  writeFileSync(join(s.dir, 'scripts/test-seconds.mjs'), 'export function stripRust() { throw new TypeError("壞了"); }\nexport function stripJs() { throw new TypeError("壞了"); }\n');
  s.put(RS, rs('a', 'b'));
  const r = s.run();
  assert.equal(r.code, 2, r.out);
  assert.match(r.out, /比對程式出錯/);
});

test('整個測試檔搬到不會跑的位置：算少了，不算搬到別檔', (t) => {
  const s = repo(t, { [JS]: js('甲'), [RS]: rs('a') });
  s.rm(JS);
  s.put('web/tests/attic/a.test.mjs', js('甲'));
  s.rm(RS);
  s.put('crates/foreman/attic/a.rs', rs('a'));
  red(s.run(), `${JS}::'甲'`, `${RS}::a`);
});

test('別的檔拿掉 ignore、測試還在原地，不能抵掉這個檔新加的 ignore', (t) => {
  const s = repo(t, { [RS]: '#[test]\n#[ignore]\nfn same() {}\n', [RS2]: rs('same') });
  s.put(RS, rs('same'));
  s.put(RS2, '#[test]\n#[ignore]\nfn same() {}\n');
  red(s.run(), `${RS2}::same`);
});

test('選項寫 skip: false 的照樣會跑', () => {
  assert.deepEqual(jsTests("test('會跑', { skip: false }, () => {});\n").map((x) => x.skip), [false]);
});

test('主分支那份讀法載入不了（語法錯）：結束碼 2，不是 1', (t) => {
  const s = repo(t, { [RS]: rs('a') });
  writeFileSync(join(s.dir, 'scripts/test-seconds.mjs'), 'export function stripRust( {\n');
  const r = s.run();
  assert.equal(r.code, 2, r.out);
  assert.match(r.out, /載入不了讀法/);
});

test('選項寫 skip: false || x 照樣算不跑', () => {
  assert.deepEqual(jsTests("test('甲', { skip: false || process.env.CI }, () => {});\ntest('乙', { skip: false, timeout: 5 }, () => {});\n").map((x) => x.skip), [true, false]);
});

test('A 檔刪掉一支不跑的、B 檔新加同名不跑的：刪掉的不能抵，兩支都要寫', (t) => {
  const s = repo(t, { [RS]: '#[test]\n#[ignore]\nfn same() {}\n#[test]\nfn other() {}\n', [RS2]: rs('keep') });
  s.put(RS, rs('other'));
  s.put(RS2, `${rs('keep')}#[test]\n#[ignore]\nfn same() {}\n`);
  // 同名出現在 B 檔：A 檔那支算搬到別檔，不是刪掉，所以照樣可以抵，過。
  green(s.run());
  s.put(RS2, `${rs('keep')}#[test]\n#[ignore]\nfn same() {}\n#[test]\n#[ignore]\nfn same() {}\n`);
  // B 檔多兩支：一支是搬來的，另一支是新加的不跑，要寫。
  red(s.run(), `${RS2}::same`);
});
