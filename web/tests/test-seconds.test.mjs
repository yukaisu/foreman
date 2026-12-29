// 新寫的「拿秒數判斷測試過不過」會被擋下：scripts/test-seconds.mjs 掃得到、放得過該放的、名單只減不增。
// 第一支掃這個 repo 現在的程式，紅了就照它印的改；其他都在暫存資料夾寫小檔再掃。
//
// 保護不到：註明的原因是不是真的、取名叫 fake 的是不是真的在扮演別的東西（人看），
// 還有跨函式的繞彎寫法：花的時間在別的函式裡量好或比大小、等一則不會來的訊息等到時限。
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { check, scan } from '../../scripts/test-seconds.mjs';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const TOOL = join(REPO, 'scripts/test-seconds.mjs');
const LIST = 'scripts/test-seconds.txt';
const RS = 'crates/foreman/tests/a.rs';
const JS = 'web/tests/a.test.mjs';
const SH = 'scripts/a.sh';

function repo(t, files) {
  const dir = mkdtempSync(join(tmpdir(), 'test-seconds-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const put = (file, text) => {
    mkdirSync(dirname(join(dir, file)), { recursive: true });
    writeFileSync(join(dir, file), text);
  };
  for (const [file, text] of Object.entries(files)) put(file, text);
  return { dir, put, list: () => readFileSync(join(dir, LIST), 'utf8') };
}

// 掃一小段程式，回「第幾行 種類」。
function seen(t, file, code) {
  const { hits, broken } = scan(repo(t, { [file]: code }).dir);
  assert.deepEqual(broken, [], code);
  return hits.map((h) => `${h.line} ${h.kind}`);
}
const rs = (body) => `#[test]\nfn a() {\n${body}\n}\n`;
const js = (body) => `test('a', async () => {\n${body}\n});\n`;
const each = (t, file, rows) => { for (const [what, code, want] of rows) assert.deepEqual(seen(t, file, code), want, `${what}：\n${code}`); };

const run = (dir, ...args) => spawnSync(process.execPath, [TOOL, '--root', dir, ...args], { encoding: 'utf8' });

test('現在的測試與檢查腳本沒有新的秒數判斷', () => {
  const { problems } = check(REPO);
  if (!problems.length) return;
  // 只印要改哪裡：後面接呼叫位置的話，會把檔名擠出最後 16 行，接手的 AI 就看不到。
  const e = new Error(problems.join('\n'));
  e.stack = e.message;
  throw e;
});

test('真的犯過的例子會紅', (t) => {
  const { dir } = repo(t, {
    [LIST]: '最多 0 筆\n',
    'crates/foreman/tests/guard_github.rs': rs('    let started = Instant::now();\n    let got = judge(&line);\n    let took = started.elapsed();\n    assert!(took < Duration::from_secs(3), "{took:?}");'),
    'crates/foreman/tests/cli_job_inbox.rs': rs('    s.drop_job(1);\n    std::thread::sleep(Duration::from_millis(300));\n    assert_eq!(runs(&s).len(), 1, "放棄之後不能再派：{:#?}", runs(&s));'),
    'scripts/web-check-work.mjs': `const DRAW_MS = 400;
async function fixture(page, r) {
  const ms = await page.evaluate(() => Math.min(...Array.from({ length: 5 }, () => { const t = performance.now(); document.querySelector('[data-go="1"]').click(); return performance.now() - t; })));
  if (ms > DRAW_MS) r.bad.push(\`重畫最快 \${Math.round(ms)} 毫秒，超過 \${DRAW_MS}\`);
}
`,
  });
  const got = run(dir);
  assert.equal(got.status, 1);
  assert.match(got.stderr, /有 3 處新的秒數判斷/);
  assert.match(got.stderr, /guard_github\.rs:6 比時間：assert!\(took < Duration::from_secs\(3\)/);
  assert.match(got.stderr, /cli_job_inbox\.rs:4 固定睡：std::thread::sleep\(Duration::from_millis\(300\)\);/);
  assert.match(got.stderr, /scripts\/web-check-work\.mjs:4 比時間：if \(ms > DRAW_MS\)/);
  assert.match(got.stderr, /等到事情發生/);
  assert.match(got.stderr, /數次數/);
  assert.match(got.stderr, /秒數只防卡死：/);
  assert.match(got.stderr, /秒數證明沒發生：/);
});

test('比時間的各種寫法都認得', (t) => {
  each(t, RS, [
    ['直接比', rs('    assert!(began.elapsed() < LIMIT);'), ['3 比時間']],
    ['排版換行', rs('    assert!(\n        began.elapsed()\n            < LIMIT,\n        "太久"\n    );'), ['5 比時間']],
    ['從時間算出來的再算一次', rs('    let took = t.elapsed();\n    let ms = took.as_millis();\n    assert!(ms <= 5);'), ['5 比時間']],
    ['先宣告、後面才量', rs('    let took;\n    took = t.elapsed();\n    assert!(took < LIMIT);'), ['5 比時間']],
    ['別的大括號裡的同名變數不算', rs('    {\n        let n = t.elapsed();\n    }\n    let n = rows.len();\n    assert!(n < 3);'), []],
    ['欄位、型別、存成函式的不算', rs('    let took = t.elapsed();\n    let late = || t.elapsed();\n    let v: Vec<u8> = Vec::<u8>::new();\n    assert!(ran.took < 3 && v.len() < 3);'), []],
  ]);
  each(t, JS, [
    ['直接比', js("  assert.ok(performance.now() - t0 < 3000, '超過 3 秒');"), ['2 比時間']],
    ['存進變數', js('  const ms = Date.now() - t0;\n  if (ms >= 3000) throw new Error();'), ['3 比時間']],
    ['等太久就放棄', js('  await Promise.race([stopped, new Promise((ok) => setTimeout(ok, 2000))]);'), ['2 比時間']],
    ['等訊息、太久就算失敗', js("  await new Promise((ok, fail) => {\n    const timer = setTimeout(() => fail(new Error('太久')), 10_000);\n    child.on('exit', ok);\n  });"), ['3 比時間']],
    ['箭頭與一般的比大小不算', js('  const big = (n) => n > 3;\n  assert.ok(rows.length > 2);'), []],
  ]);
  each(t, SH, [
    ['方括號', 'while [ "$SECONDS" -lt "$until" ]; do\n  look\ndone\n', ['1 比時間']],
    ['沒寫 $ 的算式', '[ $((SECONDS - start)) -lt 3 ]\n', ['1 比時間']],
    ['雙括號', 'if ((SECONDS > 3)); then no; fi\n', ['1 比時間']],
    ['只印出來', 'echo "花了 $((SECONDS - start)) 秒"\n', []],
  ]);
});

test('該掃的地方都掃到', (t) => {
  const bad = { rs: rs('    std::thread::sleep(Duration::from_secs(1));'), mjs: js('  await page.waitForTimeout(300);'), js: js('  await page.waitForTimeout(300);'), sh: 'start\nsleep 1\n' };
  const want = ['crates/foreman/tests/a.rs', 'crates/foreman/tests/deep/mod.rs', 'crates/foreman-core/tests/a.rs'];
  for (const dir of ['web/tests', 'web/tests/deep', 'scripts', 'scripts/deep']) for (const ext of ['mjs', 'js', 'sh']) want.push(`${dir}/a.${ext}`);
  const no = ['crates/foreman/src/a.rs', 'crates/foreman-core/src/a.rs', 'web/js/a.js'];
  const { dir } = repo(t, Object.fromEntries([...want, ...no].map((f) => [f, bad[f.split('.').pop()]])));
  assert.deepEqual(scan(dir).hits.map((h) => h.file).sort(), want.sort());
});

test('換個寫法的固定睡也會紅', (t) => {
  each(t, RS, [
    ['只有睡的小函式：算在叫它的那一行', `/// 等一下。\nfn quiet() {\n    std::thread::sleep(Duration::from_secs(4));\n}\n${rs('    quiet();\n    assert_eq!(sent(), 0);')}`, ['7 固定睡']],
    ['小函式再包一層', `fn nap(ms: u64) {\n    sleep(Duration::from_millis(ms));\n}\nfn quiet() {\n    nap(500);\n}\n${rs('    quiet();')}`, ['9 固定睡']],
    ['存成變數的', rs('    let nap = |ms| sleep(Duration::from_millis(ms));\n    nap(50);'), ['4 固定睡']],
    ['共用的小函式：算在定義', 'pub fn quiet() {\n    std::thread::sleep(Duration::from_secs(4));\n}\n', ['2 固定睡']],
    ['park_timeout', rs('    std::thread::park_timeout(Duration::from_secs(1));'), ['3 固定睡']],
    ['沒寫全名', rs('    sleep(Duration::from_secs(1));'), ['3 固定睡']],
    ['只跑固定幾圈', rs('    for _ in 0..3 {\n        sleep(Duration::from_secs(1));\n    }'), ['4 固定睡']],
  ]);
  each(t, JS, [
    ['包成小函式', `const nap = (ms) => new Promise((ok) => setTimeout(ok, ms));\n${js('  await nap(50);')}`, ['3 固定睡']],
    ['小函式有大括號', `async function nap(ms) {\n  await new Promise((ok) => setTimeout(ok, ms));\n}\n${js('  await nap(50);')}`, ['5 固定睡']],
    ['共用的小函式：算在定義', 'export const nap = (ms) => new Promise((ok) => setTimeout(ok, ms));\n', ['1 固定睡']],
    ['同名、參數個數不一樣的不算', `const nap = (ms) => new Promise((ok) => setTimeout(ok, ms));\n${js('  await nap(50);\n  await nap(1, 2);')}`, ['3 固定睡']],
    ['node:timers/promises', `import { setTimeout } from 'node:timers/promises';\n${js('  await setTimeout(50);')}`, ['3 固定睡']],
    ['node:timers/promises 換名字', `import { setTimeout as rest } from 'timers/promises';\n${js('  await rest(50);')}`, ['3 固定睡']],
    ['promisify', `const rest = promisify(setTimeout);\n${js('  await rest(50);')}`, ['3 固定睡']],
    ['沒有大括號', js('  await new Promise((ok) => setTimeout(ok, 50));'), ['2 固定睡']],
    ['有大括號', js('  await new Promise((ok) => { setTimeout(ok, 50); });'), ['2 固定睡']],
    ['再包一層', js('  await new Promise((ok) => setTimeout(() => ok(), 50));'), ['2 固定睡']],
    ['page.waitForTimeout', js('  await page.waitForTimeout(300);'), ['2 固定睡']],
    ['原地睡', `const nap = (ms) => Atomics.wait(cell, 0, 0, ms);\n${js('  nap(50);')}`, ['3 固定睡']],
  ]);
  each(t, SH, [['一行', 'start &\nsleep 0.3\nlook\n', ['2 固定睡']], ['接在後面', 'start && sleep 1\n', ['1 固定睡']], ['case 裡', 'case $x in\n  up) sleep 2 ;;\nesac\n', ['2 固定睡']]]);
});

test('加上註明就會過', (t) => {
  each(t, RS, [
    ['比時間的上一行', rs('    // 秒數只防卡死：等控制程式印出網址\n    assert!(began.elapsed() < LIMIT);'), []],
    ['比時間也收證明沒發生', rs('    // 秒數證明沒發生：這段時間內不會多派一次\n    while began.elapsed() < LIMIT {\n        look();\n    }'), []],
    ['固定睡的上一行', rs('    // 秒數證明沒發生：卡住期間不會自己往前走\n    std::thread::sleep(Duration::from_secs(3));'), []],
    ['同一行後面', rs('    std::thread::sleep(Duration::from_secs(3)); // 秒數證明沒發生：卡住期間不會自己往前走'), []],
    ['拆成好幾行的一句，寫在這句上面', rs('    // 秒數只防卡死：等控制程式印出網址\n    assert!(\n        began.elapsed() < LIMIT,\n        "還沒印"\n    );'), []],
    ['拆成好幾行的一句，寫在那一行後面', rs('    assert!(\n        began.elapsed() < LIMIT, // 秒數只防卡死：等控制程式印出網址\n        "還沒印"\n    );'), []],
    ['註明下面還有別的註解', rs('    // 秒數證明沒發生：卡住期間不會自己往前走\n    // 三秒比巡查一輪長。\n    std::thread::sleep(Duration::from_secs(3));'), []],
    ['只管一處：下一句照樣紅', rs('    std::thread::sleep(A); // 秒數證明沒發生：卡住期間不會自己往前走\n    std::thread::sleep(B);'), ['4 固定睡']],
  ]);
  each(t, JS, [
    ['比時間的上一行', js('  // 秒數只防卡死：等控制程式印出網址\n  if (Date.now() - t0 > 5000) throw new Error();'), []],
    ['固定睡的上一行', js('  // 秒數證明沒發生：按住的時候畫面不會重畫\n  await page.waitForTimeout(300);'), []],
    ['同一行後面', js('  await page.waitForTimeout(300); // 秒數證明沒發生：按住的時候畫面不會重畫'), []],
  ]);
  each(t, SH, [
    ['比時間的上一行', '# 秒數只防卡死：等控制程式印出網址\nwhile [ "$SECONDS" -lt 9 ]; do\n  look\ndone\n', []],
    ['固定睡的上一行', '# 秒數證明沒發生：放開之前不會有人接手\nsleep 1\n', []],
    ['同一行後面', 'sleep 1 # 秒數證明沒發生：放開之前不會有人接手\n', []],
  ]);
});

test('註明不完整不算', (t) => {
  const sleep = (note) => rs(`    ${note}\n    std::thread::sleep(Duration::from_secs(3));`);
  for (const [code, why] of [
    [sleep('// 秒數證明沒發生：'), /沒寫原因/],
    [sleep('// 秒數證明沒發生'), /沒寫原因/],
    [sleep('// 秒數證明沒發生：<什麼事不會發生>'), /沒寫原因/],
    [sleep('// 秒數證明沒發生：要 等 一 下'), /不到 6 個字/],
    [sleep('// 秒數只防卡死：等控制程式印出網址'), /固定睡不能用「秒數只防卡死」/],
    [rs('    // 秒數只防卡死：\n    assert!(began.elapsed() < LIMIT);'), /沒寫原因/],
  ]) {
    const got = run(repo(t, { [LIST]: '最多 0 筆\n', [RS]: code }).dir);
    assert.equal(got.status, 1, code);
    assert.match(got.stderr, new RegExp(`a\\.rs:4 .*← .*${why.source}`), code);
  }
});

test('名單只准變少', (t) => {
  const one = 'std::thread::sleep(Duration::from_secs(1));';
  const two = 'std::thread::sleep(Duration::from_secs(2));';
  const row = (file, code) => `${file}\t固定睡\t${code}\n`;
  const B = 'crates/foreman/tests/b.rs';
  const r = repo(t, { [LIST]: `最多 1 筆\n${row(RS, one)}`, [RS]: rs(`    ${one}`) });
  const ok = run(r.dir);
  assert.equal(ok.status, 0, ok.stderr);
  assert.match(ok.stdout, /^沒有新的秒數判斷/);

  // 名單多一筆、數字沒跟著改
  r.put(RS, rs(`    ${one}\n    ${two}`));
  r.put(LIST, `最多 1 筆\n${row(RS, one)}${row(RS, two)}`);
  assert.match(run(r.dir).stderr, /有 2 筆，第一行寫最多 1 筆：名單只減不增/);

  // 同樣的寫法多一處
  r.put(RS, rs(`    ${one}\n    ${one}`));
  r.put(LIST, `最多 1 筆\n${row(RS, one)}`);
  assert.match(run(r.dir).stderr, /a\.rs:3、4 固定睡：.*名單上只有 1 處/);

  // 新的違規不會被 --shrink 加進名單
  r.put(RS, rs(`    ${one}\n    ${two}`));
  const kept = run(r.dir, '--shrink');
  assert.equal(kept.status, 1);
  assert.match(kept.stderr, /a\.rs:4 固定睡/);
  assert.equal(r.list(), `最多 1 筆\n${row(RS, one)}`);

  // 程式裡已經沒有了：紅，改短之後過，數字跟著調低
  r.put(LIST, `最多 5 筆\n${row(RS, one)}${row(RS, two)}`);
  r.put(RS, rs(`    ${one}`));
  const gone = run(r.dir);
  assert.equal(gone.status, 1);
  assert.match(gone.stderr, /名單上有 1 筆在程式裡已經沒有了，跑 node scripts\/test-seconds\.mjs --shrink/);
  assert.equal(run(r.dir, '--shrink').status, 0);
  assert.equal(r.list(), `最多 1 筆\n${row(RS, one)}`);

  // 同樣的寫法少了一處、還有剩的：只提醒，改短之後數字跟著調低
  r.put(LIST, `最多 3 筆\n${row(RS, one)}${row(RS, one)}${row(RS, one)}`);
  r.put(RS, rs(`    ${one}\n    ${one}`));
  const fewer = run(r.dir);
  assert.equal(fewer.status, 0, fewer.stderr);
  assert.match(fewer.stdout, /還有 2 處舊的，第一行可以從 3 調成 2/);
  r.put(RS, rs(`    ${one}`));
  assert.equal(run(r.dir, '--shrink').status, 0);
  assert.equal(r.list(), `最多 1 筆\n${row(RS, one)}`);

  // 搬到別的檔：改檔名，不增加筆數
  r.put(RS, rs(''));
  r.put(B, rs(`    ${one}`));
  assert.match(run(r.dir).stderr, /1 處像是搬過來的.*b\.rs:3 從 .*a\.rs/);
  assert.equal(run(r.dir, '--shrink').status, 0);
  assert.equal(r.list(), `最多 1 筆\n${row(B, one)}`);

  // 忘了調低數字只提醒，不紅
  r.put(LIST, `最多 3 筆\n${row(B, one)}`);
  const room = run(r.dir);
  assert.equal(room.status, 0);
  assert.match(room.stdout, /可以從 3 調成 1/);

  // 名單不見、看不懂都要紅，不能當成空的
  for (const text of ['', '隨便寫\n', `最多 1 筆\n${B} 固定睡 ${one}\n`]) {
    r.put(LIST, text);
    assert.match(run(r.dir).stderr, /讀不到或看不懂/);
  }
  rmSync(join(r.dir, LIST));
  assert.match(run(r.dir).stderr, /讀不到或看不懂/);
  assert.equal(run(r.dir, '--add').status, 2);
});

test('假的東西演慢不擋', (t) => {
  each(t, RS, [
    ['假程式的腳本', rs('    put("gh", "#!/bin/sh\\nsleep 5\\n");\n    put("ai", r#"while [ $SECONDS -lt 3 ]; do sleep 1; done"#);'), []],
    ['名字有 fake 的函式', 'fn fake_disk(wait: Duration) {\n    std::thread::sleep(wait);\n    done();\n}\n', []],
    ['名字有 fake 的型別', 'impl FakeClock {\n    fn read(&self) -> u64 {\n        std::thread::sleep(self.wait);\n        3\n    }\n}\n', []],
    ['寫成替身的方法', 'impl Hand for ScriptHand {\n    fn press(&self) {\n        std::thread::sleep(self.delay.get());\n    }\n}\n', []],
    ['假磁碟', rs('    let disk = Disk {\n        sync: Box::new(move |_| {\n            std::thread::sleep(wait);\n            Ok(())\n        }),\n    };'), []],
    ['假收訊端', rs('    let end = std::thread::spawn(move || {\n        std::thread::sleep(Duration::from_secs(25));\n        drop(stream);\n    });\n    assert!(ok);'), []],
    ['借出去給別人叫的', rs('    r.each(&mut |m| std::thread::sleep(m.wait));'), []],
    // 反例：不是在演，照樣紅
    ['睡完在同一段裡接著檢查', rs('    std::thread::spawn(move || {\n        std::thread::sleep(Duration::from_secs(1));\n        assert_eq!(runs(), 1);\n    });'), ['4 固定睡']],
    ['名字有 fake，但本身是測試', '#[test]\nfn fake_ai_is_quiet() {\n    std::thread::sleep(Duration::from_secs(1));\n}\n', ['3 固定睡']],
    ['thread::scope 裡測試自己睡的', rs('    std::thread::scope(|t| {\n        std::thread::sleep(Duration::from_secs(1));\n        t.join();\n    });'), ['4 固定睡']],
    ['收拾用的 Drop 不是替身', 'impl Drop for Stage {\n    fn drop(&mut self) {\n        std::thread::sleep(Duration::from_secs(1));\n    }\n}\n', ['3 固定睡']],
  ]);
  each(t, JS, [
    ['假程式的腳本', js("  put('gh', `#!/bin/sh\nsleep 5\necho ${name}\n`);\n  put('ai', 'await new Promise((ok) => setTimeout(ok, 900))');"), []],
    ['名字有 fake 的函式', 'async function fakeAi() {\n  await new Promise((ok) => setTimeout(ok, 50));\n  return 1;\n}\n', []],
    ['名字有 fake 的物件', js('  const fakePage = {\n    waitForTimeout: (ms) => new Promise((ok) => setTimeout(ok, ms)),\n  };'), []],
    ['假後端', js("  await page.route('**/api/act', async (route) => {\n    await new Promise((ok) => setTimeout(ok, 500));\n    await route.fulfill({});\n  });"), []],
    ['換掉現成物件的方法', js('  env.gh.state = async () => {\n    await new Promise((ok) => setTimeout(ok, 300));\n    return real();\n  };'), []],
    ['換掉現成物件的好幾個方法', js('  Object.assign(env.gh, {\n    state: async () => { await new Promise((ok) => setTimeout(ok, 300)); return 1; },\n  });'), []],
    ['假後端裡接著檢查', js("  await page.route('**/api/act', async (route) => {\n    await new Promise((ok) => setTimeout(ok, 500));\n    assert.equal(sent, 1);\n  });"), ['3 固定睡']],
    ['自己宣告的小工具不是替身', js('  const at = {\n    see: async (id) => { await click(id); await page.waitForTimeout(350); },\n  };'), ['3 固定睡']],
    ['交給 page.evaluate 的不是替身', js('  await page.evaluate(() => new Promise((ok) => { setTimeout(ok, 50); }));'), ['2 固定睡']],
  ]);
});

test('等到事情發生的寫法不擋', (t) => {
  const nap = '        std::thread::sleep(Duration::from_millis(20));';
  each(t, RS, [
    ['while', rs(`    while !ready() {\n${nap}\n    }`), []],
    ['loop 看到就走', rs(`    loop {\n        if ready() {\n            break;\n        }\n${nap}\n    }`), []],
    ['數次數', rs(`    for _ in 0..500 {\n        if ready() {\n            return;\n        }\n${nap}\n    }`), []],
    ['any', rs(`    let ok = (0..50).any(|_| {\n${nap}\n        ready()\n    });`), []],
    ['等 0 毫秒', rs('    std::thread::sleep(Duration::from_millis(0));'), []],
    ['註解與字串裡提到的', rs('    // std::thread::sleep(Duration::from_secs(3)); 以前這樣寫\n    /* took.elapsed() < 3 /* 包一層 */ sleep(x) */\n    let s = "sleep(3) t.elapsed() < 3";\n    let r = r#"sleep(3) "t.elapsed() < 3" "#;\n    let c = (\'"\', \'\\\'\');'), []],
    ['只印出來', rs('    println!("花了 {:?}", began.elapsed());'), []],
    ['迴圈裡交出去的那段自己沒有在等', rs(`    while !ready() {\n        run(|| {\n${nap}\n        });\n    }`), ['5 固定睡']],
  ]);
  each(t, JS, [
    ['while 一行寫完', js('  while (!ready()) await new Promise((ok) => setTimeout(ok, 10));'), []],
    ['for 裡看有沒有發生', js('  for (let i = 0; i < 100 && !ready(); i += 1) await page.waitForTimeout(50);'), []],
    ['睡寫在 for 的括號裡', js('  for (let i = 0; i < 100; await page.waitForTimeout(50), i += 1) if (await ready()) return;'), []],
    ['do', js('  do { await page.waitForTimeout(50); if (ready()) break; } while (true);'), []],
    ['每圈最多停一下', js('  while (!ready()) await Promise.race([told, new Promise((ok) => setTimeout(ok, 50))]);'), []],
    ['等 0 毫秒', js('  await new Promise((ok) => setTimeout(ok, 0));\n  await page.waitForTimeout(0);'), []],
    ['註解、字串、樣板、正規表示式裡提到的', js("  // await page.waitForTimeout(300)\n  /* Date.now() - t < 3 */\n  const s = 'page.waitForTimeout(300)' + `Date.now() - t < 3 ${`${1} page.waitForTimeout(3)`}`;\n  const r = /[/'\"`] page.waitForTimeout(3)/;"), []],
    ['一個一個跑過去不是在等', js('  for (const x of all) { await page.waitForTimeout(50); if (!x) break; }'), ['2 固定睡']],
    ['只數圈數、看都不看', js('  for (let i = 0; i < 3; i += 1) await page.waitForTimeout(50);'), ['2 固定睡']],
  ]);
  each(t, SH, [
    ['until', 'until ready; do\n  sleep 0.1\ndone\n', []],
    ['數次數', 'for _ in $(seq 200); do\n  if ready; then break; fi\n  sleep 0.05\ndone\n', []],
    ['註解與字串', '# sleep 3\necho "先 sleep 3"\ncat > gh <<\'EOF\'\nsleep 3\nEOF\n', []],
    ['只跑固定幾圈', 'for _ in 1 2 3; do\n  sleep 1\ndone\n', ['2 固定睡']],
  ]);
});

test('看不懂的檔會紅', (t) => {
  for (const [file, code] of [[RS, 'fn a() {\n    b((1);\n}\n'], [RS, 'fn a() {}\n}\n'], [JS, 'a((1], 2);\n'], [RS, 'fn a() {\n    let s = "沒收尾;\n}\n'], [JS, 'const a = [1, 2;\n'], [JS, 'const a = `沒收尾 ${1};\n'], [SH, "echo '沒收尾\nsleep 1\n"]]) {
    const row = `${file}\t固定睡\t原本就在的一行\n`;
    const r = repo(t, { [LIST]: `最多 1 筆\n${row}`, [file]: code });
    const got = run(r.dir);
    assert.equal(got.status, 1, code);
    assert.ok(got.stderr.includes(`${file} 看不懂`), got.stderr);
    // 不知道裡面還有沒有，名單不能跟著刪
    assert.equal(run(r.dir, '--shrink').status, 1);
    assert.equal(r.list(), `最多 1 筆\n${row}`);
  }
});

test('紅的時候最後 16 行看得到是哪個檔、怎麼改', (t) => {
  const files = { [LIST]: '最多 1 筆\ncrates/foreman/tests/none.rs\t固定睡\tgone();\n' };
  for (let i = 0; i < 9; i += 1) files[`crates/foreman/tests/f${i}.rs`] = rs(`    sleep(Duration::from_secs(${i + 1}));`);
  files['scripts/a.sh'] = 'sleep 1\n';
  const { dir } = repo(t, files);
  const { problems } = check(dir);
  assert.ok(problems.length <= 14, problems.join('\n')); // foreman 只留最後 16 行，前面還有一行測試名
  assert.match(problems.join('\n'), /f0\.rs:3 固定睡/);
  assert.match(problems.join('\n'), /還有 6 處/);
});
