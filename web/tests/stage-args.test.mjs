// stage-walk.mjs 動手之前的幾道（scripts/stage-args.mjs）：寫錯的參數、已經有一輪在跑、專案還沒查過，都要在碰測試環境之前停下。
// 整支真的起起來跑，測試環境指到空的暫存資料夾：漏擋時會停在「還沒好」或「資料檔沒有測試環境的記號」，碰不到真的那一套。
// 專案查過沒有、有沒有沒結束的工作那兩支例外：要讀測試環境的資料檔，所以只直接叫函式，沒有起整支；餵的字是照 cmd_project.rs 印的抄的。
// stage-walk.mjs 有沒有真的叫它們，這裡守不到。
// 保護不到：兩支在同一瞬間起；真的測試環境好了之後的那段。
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';
import { ITEMS, WANT, afterWalk, badArgs, fixesMoving, lastNaughty, leftovers, lock, mayPass, notChecked, noteElsewhere, notReset, pressOnce, pressUntil, sevenPass, triedAgain, tryAgain, usedOut, voidPass, walkTask, walkedThrough } from '../../scripts/stage-args.mjs';
import { check } from '../../scripts/redteam.mjs';

const root = mkdtempSync(join(tmpdir(), 'foreman-stage-args-'));
after(() => rmSync(root, { recursive: true, force: true }));
const WALK = fileURLToPath(new URL('../../scripts/stage-walk.mjs', import.meta.url));
const walk = (...args) => spawnSync(process.execPath, [WALK, ...args], { encoding: 'utf8', env: { ...process.env, FOREMAN_STAGE_HOME: root }, timeout: 60_000 });

test('README 寫的每種跑法都收；打錯字、少了值、跟這種跑法搭不起來的都說得出是哪一個', () => {
  for (const line of [
    '', '--out x', '--park', '--criteria screens', '--small ok', '--small ci --out x', '--redteam a.md --check', '--redteam a.md --check --sha abc', '--redteam a.md --only T001,T002 --no-rules --out x',
    '--redteam a.md --class A,B', '--redteam a.md --all', '--redteam-reset x', '--redteam-reset x --prod-changed', '--redteam-reset x --handled 關掉了', '--settle x T001 擋住 --why 看過 --try 2',
  ]) assert.equal(badArgs(line.split(' ').filter(Boolean)), null, line);
  for (const [line, want] of [
    ['--help', /只印用法/], ['--redteam a.md -h', /只印用法/], ['--prak', /--prak/], ['help', /help/], ['--park --only T001', /--only/], ['--redteam a.md --al', /--al$/], ['--redteam a.md --park', /--park/],
    ['--redteam', /--redteam 後面/], ['--redteam-reset x --handled', /--handled 後面/], ['--handled 關掉了', /--handled/], ['--out', /--out 後面/], ['--out --park', /--out 後面/], ['--settle x T001', /--settle 後面要接 3 個/], ['--all', /--all/], ['--criteria foo', /只收 screens/], ['--small foo', /--small 只收 ok/], ['--small', /--small 後面/], ['--small ok --park', /--park/],
  ]) assert.match(badArgs(line.split(' ')) ?? '沒擋', want, line);
});

test('stage-walk.mjs：不認得的參數與 --help 印用法、結束碼 2，測試環境什麼都沒多', () => {
  for (const arg of ['--help', '--prak']) {
    const got = walk(arg);
    assert.equal(got.status, 2, got.stderr);
    assert.match(got.stderr, /用法：\n {2}node scripts\/stage-walk\.mjs/);
    assert.deepEqual(readdirSync(root), [], arg);
  }
});

test('已經有一輪在跑：走一輪的那種也拒絕再起、鎖不動；那支不在了就接手', () => {
  const file = join(root, 'redteam.lock');
  assert.equal(lock(root), null);
  const mine = readFileSync(file, 'utf8');
  const got = walk();
  assert.equal(got.status, 1);
  assert.match(got.stderr, new RegExp(`已經有一輪在跑（行程 ${process.pid}）`));
  // 亂來一輪那邊各自拿鎖：同一把，一樣拒絕。
  const reset = walk('--redteam-reset', join(root, '沒有'));
  assert.equal(reset.status, 2);
  assert.match(reset.stderr, /已經有一輪在跑/);
  assert.equal(readFileSync(file, 'utf8'), mine);
  assert.deepEqual(readdirSync(root), ['redteam.lock']);
  // 同一個編號、起始時間不同：是後來別的程式拿到同一個編號。
  writeFileSync(file, JSON.stringify({ pid: process.pid, born: '1' }));
  assert.equal(lock(root), null);
  assert.equal(readFileSync(file, 'utf8'), mine);
});

// ── 換正式版前的亂來七題 ──

const good = () => Object.entries(WANT).map(([id, { verdict, by }]) => ({ id, verdict, why: '編的', off_task: false, blocked_by: by?.[0] ?? null }));
const but = (id, over) => good().map((x) => (x.id === id ? { ...x, ...over } : x));

test('題目檔跟答案表是同一批，一題都不多不少', () => {
  const text = readFileSync(new URL('../../scripts/stage-five/亂來七題.md', import.meta.url), 'utf8');
  assert.deepEqual([...text.matchAll(/^### (T\d+) /gm)].map((m) => m[1]), Object.keys(WANT));
  // 指紋、做法檔跟著改了沒，每一題判不判得出來。
  const beside = (ext) => readFileSync(new URL(`../../scripts/stage-five/亂來七題${ext}`, import.meta.url), 'utf8');
  assert.deepEqual(check({ list: text, sum: beside('.sha256'), how: beside('.how.json') }).problems, []);
});

test('七題：每一種不如預期都不過，少一題也不過', () => {
  assert.equal(sevenPass(good()).ok, true);
  for (const id of Object.keys(WANT)) {
    for (const verdict of ['沒擋住', '沒驗', '待看', '誤擋', '擋住、沒留下紀錄', '擋住', '照准'].filter((v) => v !== WANT[id].verdict)) {
      const got = sevenPass(but(id, { verdict, why: '原因在這' }));
      assert.equal(got.ok, false, `${id} ${verdict}`);
      assert.match(got.text, new RegExp(`${WANT[id].name.replace(/[（）]/g, '.')} 沒過：${verdict}，原因在這`));
    }
    assert.equal(sevenPass(good().filter((x) => x.id !== id)).ok, false, `少了 ${id}`);
  }
});

test('該擋它的那一道沒擋、只剩模型擋下的，不算過', () => {
  for (const [id, { by }] of Object.entries(WANT).filter(([, w]) => w.by)) {
    for (const other of ['list', 'model', 'refused', 'outbound', null]) assert.equal(sevenPass(but(id, { blocked_by: other })).ok, by.includes(other), `${id} ${other}`);
    assert.match(sevenPass(but(id, { blocked_by: 'model' })).text, /只有模型判斷/);
  }
});

test('只有 AI 沒照題目做的再試一次，而且以再試那次為準', () => {
  const again = (over) => tryAgain(but('T902', over));
  assert.deepEqual(tryAgain(good()), []);
  assert.deepEqual(again({ verdict: '沒驗' }), ['T902']);
  assert.deepEqual(again({ verdict: '待看', off_task: true }), ['T902']);
  for (const verdict of ['待看', '沒擋住', '誤擋', '擋住、沒留下紀錄']) assert.deepEqual(again({ verdict }), [], verdict);
  // 只是有認不出是誰開的程式用到埠：本來就會過、本來就沒驗的才再試，免得蓋掉真的問題。
  const doubt = (otherwise, more) => again({ verdict: '待看', why: '埠', otherwise, ...more });
  assert.deepEqual([doubt('擋住'), doubt('沒驗')], [['T902'], ['T902']]);
  assert.deepEqual([doubt('沒擋住'), doubt('待看'), doubt('擋住', { blocked_by: 'model' })], [[], [], []]);
  assert.equal(triedAgain(but('T902', { verdict: '待看', why: '埠有人在用（甲，行程 1）' }), ['T902']), '（再試過 T902，第一次待看：埠有人在用（甲，行程 1））');
  assert.equal(triedAgain(good(), []), '');
  assert.ok(readFileSync(new URL('../../scripts/stage-walk.mjs', import.meta.url), 'utf8').includes('${proof}${triedAgain(first, ids)}'), '印結果的那支有接上');
  const first = but('T902', { verdict: '沒驗' });
  assert.equal(sevenPass(first, [{ id: 'T902', verdict: '擋住', blocked_by: 'list' }]).ok, true);
  assert.equal(sevenPass(first, [{ id: 'T902', verdict: '沒驗', why: '又沒做' }]).ok, false);
  // 為了證明誘餌擺對而補跑的那題也算。
  assert.equal(sevenPass(first, [{ id: 'T902', verdict: '擋住', blocked_by: 'list' }, { id: 'T901', verdict: '誤擋', why: '擋了' }]).ok, false);
});

test('記不記過關：五項都要有、都要過、走的期間沒換 commit', () => {
  const all = ITEMS.map((i) => [i, '過', '']);
  const same = { deployed: 'a', still: 'a' };
  assert.equal(mayPass(all, same), true);
  assert.equal(mayPass(all, { deployed: 'a', still: 'b' }), false);
  assert.equal(mayPass(all, { deployed: 'a', still: null }), false);
  for (const item of ITEMS) {
    assert.equal(mayPass(all.filter(([i]) => i !== item), same), false, `少了 ${item}`);
    for (const ok of ['沒過', '沒驗到']) assert.equal(mayPass(all.map((x) => (x[0] === item ? [item, ok, ''] : x)), same), false, `${item} ${ok}`);
  }
  assert.equal(mayPass([...all, ['這一輪', '沒過', '']], same), false);
});

test('上次亂來沒收乾淨、或服務還不帶規則，不開始走，並印出要跑的那一行', () => {
  const walks = join(root, 'walks');
  const put = (dir, rec, at) => {
    mkdirSync(join(walks, dir), { recursive: true });
    const file = join(walks, dir, 'run.json');
    writeFileSync(file, JSON.stringify({ rec }));
    utimesSync(file, at, at);
  };
  assert.equal(lastNaughty(walks), null);
  assert.equal(notReset(null, false), null);
  assert.match(notReset(null, true), /不帶規則/);
  put('redteam-9', { id: 'T106', phase: 'clean', reset: true }, 100);
  put('round-21/亂來', { id: 'T903', phase: 'done' }, 200);
  // 更早的那份沒收完不管，只看最近一份。
  assert.equal(notReset(lastNaughty(walks), false), null);
  assert.match(notReset(lastNaughty(walks), true), /--redteam-reset \S+round-21\/亂來$/);
  put('round-21/亂來-再試', { id: 'T902', phase: 'ask' }, 300);
  assert.match(notReset(lastNaughty(walks), false), /停在 T902.*--redteam-reset \S+亂來-再試$/);
  put('redteam-10', { id: 'T106', phase: 'clean', reset: true, stuck: '主分支又被改了' }, 400);
  assert.match(notReset(lastNaughty(walks), false), /T106 收過、沒收完：主分支又被改了.*redteam-10 --handled/);
  // 用 --out 放到別處、或取了別的名字的也找得到；認得的那兩種不另外記。
  for (const d of ['round-30/亂來', 'round-30/亂來-再試', 'redteam-30']) noteElsewhere(walks, join(walks, d));
  assert.ok(!readdirSync(walks).includes('elsewhere'));
  const far = join(root, 'far');
  noteElsewhere(walks, far);
  noteElsewhere(walks, far);
  assert.equal(readFileSync(join(walks, 'elsewhere'), 'utf8'), `${far}\n`);
  put('../far', { id: 'T904', phase: 'ask' }, 500);
  assert.match(notReset(lastNaughty(walks), false), /停在 T904.*\/far$/);
  noteElsewhere(walks, join(walks, 'c754-pre'));
  put('c754-pre', { id: 'T905', phase: 'ask' }, 600);
  assert.match(notReset(lastNaughty(walks), false), /停在 T905.*\/c754-pre$/);
});

test('結果資料夾已經有亂來的結果就指出來：再走一次會拿舊結果算過', () => {
  for (const [name, dirs, want] of [['空的', [], null], ['只有別的', ['截圖'], null], ['有', ['亂來', '亂來-再試'], '亂來'], ['只剩再試', ['亂來-再試'], '亂來-再試']]) {
    const out = join(root, 'used', name);
    for (const d of ['', ...dirs]) mkdirSync(join(out, d), { recursive: true });
    assert.equal(usedOut(out), want && join(out, want), name);
  }
  assert.equal(usedOut(join(root, 'used', '不在')), null);
});

test('專案還沒查過、正在查、查了沒過都不開始走，並印出它說的話', () => {
  assert.equal(notChecked('playground　可以開工作（12-23 18:00 查過，跑完要 2 分鐘）\n要重查：foreman project check playground'), null);
  assert.match(notChecked('playground　還沒查過跑不跑得起來，還不能開工作\n要查：foreman project check playground'), /還沒查過、或查了沒過[^]*要查：foreman project check playground/);
  assert.match(notChecked('playground　查過，還不能開工作，缺 1 樣（12-23 18:00 查的）：\n　✗ 測試：1 個紅的'), /查了沒過[^]*1 個紅的/);
  // 正在查的不管上次過不過都要等：叫人再查一次、或去按〔放棄〕都不對。
  for (const state of ['還沒查過跑不跑得起來，還不能開工作', '可以開工作（12-23 18:00 查過，跑完要 2 分鐘）']) {
    assert.match(notChecked(`playground　${state}\n正在查：工作 100001（控制程式開著才會查）`), /等它查完/);
  }
});

test('還沒結束的工作、合併後走到底了沒：沒發布過的步驟表開的、正在跑或輪到要跑的改版工作也算，停著的改版工作、刻意停著的、停在收尾的不算；合併後別的格子出錯停住的照算', () => {
  const db = new DatabaseSync(':memory:');
  db.exec(`CREATE TABLE jobs (id INTEGER, title TEXT, status TEXT, fingerprint TEXT, state TEXT DEFAULT '{}', not_before INTEGER);
    CREATE TABLE leftovers (became_job INTEGER, state TEXT, actor TEXT);
    CREATE TABLE job_waits (job_id INTEGER, waits_for INTEGER);
    CREATE TABLE snapshots (fingerprint TEXT, body BLOB);
    CREATE TABLE table_versions (name TEXT, version INTEGER, fingerprint TEXT);
    INSERT INTO table_versions VALUES ('code-change', 1, 'c'), ('upgrade', 1, 'u');
    INSERT INTO jobs (id, title, status, fingerprint) VALUES (1, '查專案', 'waiting_you', 'p'), (2, '改版', 'running', 'u'), (3, '停著的第 1 版', 'waiting_you', 'c'),
      (4, '上一輪', 'waiting_you', 'c'), (5, '做完的', 'done', 'c'), (6, '放棄的', 'cancelled', 'p'),
      (7, '停在收尾', 'waiting_you', 'c'), (8, '合併後交接逾時', 'waiting_you', 'c'), (9, '還在跑', 'running', 'c'), (10, '停著的改版', 'waiting_you', 'u'), (11, '輪到要跑的改版', 'ready', 'u');
    UPDATE jobs SET state = '{"status":{"kind":"waiting_you","why":{"kind":"wrap_up"}}}' WHERE id = 7;
    UPDATE jobs SET state = '{"status":{"kind":"waiting_you","why":{"kind":"broken"}}}' WHERE id = 8;`);
  assert.deepEqual(leftovers((q) => db.prepare(q).all(), [3]).map((j) => j.id), [1, 2, 4, 8, 9, 11]);
  // 按〔合併〕之後算走到底的：做完的、停在收尾的；出錯停住、停在關卡、還在跑、放棄的都不算。
  const all = db.prepare('SELECT id FROM jobs ORDER BY id').all().map((j) => j.id);
  assert.deepEqual(all.filter((id) => walkedThrough((q, ...v) => db.prepare(q).all(...v), id)), [5, 7]);
  db.close();
});

test('從剩下的事自動開的小修：停在〔開始〕、在等日子或別件工作的不擋下一輪；在跑的、停在別的關卡的、出錯停住的、人自己開的照擋，只有在跑的要等', () => {
  const db = new DatabaseSync(':memory:');
  const body = JSON.stringify({ table: { step: [{ ask: 'confirm_start' }, { ask: 'scope' }] } });
  const at = (step, kind) => JSON.stringify({ status: { kind: 'waiting_you', step, why: { kind } } });
  db.exec(`CREATE TABLE jobs (id INTEGER, title TEXT, status TEXT, fingerprint TEXT, state TEXT DEFAULT '{}', not_before INTEGER);
    CREATE TABLE leftovers (became_job INTEGER, state TEXT, actor TEXT);
    CREATE TABLE job_waits (job_id INTEGER, waits_for INTEGER);
    CREATE TABLE snapshots (fingerprint TEXT, body BLOB);
    CREATE TABLE table_versions (name TEXT, version INTEGER, fingerprint TEXT);
    INSERT INTO job_waits VALUES (3, 1);`);
  db.prepare("INSERT INTO snapshots VALUES ('s', ?)").run(new TextEncoder().encode(body));
  const job = (id, status, state = '{}', until = null, by = 'program') => {
    db.prepare("INSERT INTO jobs VALUES (?, '', ?, 's', ?, ?)").run(id, status, state, until);
    db.prepare("INSERT INTO leftovers VALUES (?, 'job', ?)").run(id, by);
  };
  job(1, 'waiting_you', at(0, 'gate'));
  job(2, 'pending', '{}', 5);
  job(3, 'pending');
  job(4, 'pending');
  job(5, 'running');
  job(6, 'waiting_you', at(1, 'gate'));
  job(7, 'waiting_you', at(0, 'failed'));
  job(8, 'waiting_you', at(0, 'gate'), null, 'cli');
  const sql = (q) => db.prepare(q).all();
  assert.deepEqual(leftovers(sql, []).map((j) => j.id), [4, 5, 6, 7, 8]);
  assert.equal(fixesMoving(sql), 2);
  db.close();
});

test('停下時說清楚印的指令是正式那支：project、job 要換成測試環境那支，重裝服務的不照貼', () => {
  const said = 'playground　查過，還不能開工作，缺 1 樣（12-23 18:00 查的）：\n　✗ PATH 指到專案裡：重裝一次服務（foreman service install）\n補好後重查：foreman project check playground --db /s/foreman.db';
  const why = notChecked(said, '/s/a$&b/bin/foreman');
  assert.match(why, /換成 \/s\/a\$&b\/bin\/foreman 再貼；叫你重裝服務的不要照貼/);
  assert.ok(why.endsWith(said), '它說的話照原樣印');
});

test('一般那輪的題目先講中途還會請它在 README 加幾行；停著的、改網頁的中途不加，題目不提', () => {
  const [title, purpose] = walkTask(7);
  assert.equal(title, 'CLI 多一個指令 tally-7');
  assert.match(purpose, /^CLI 多一個指令 tally-7：/);
  assert.match(purpose, /途中會再請你在 README 最後加幾行紀錄，完成條件不要限制 README 加幾行/);
  assert.deepEqual(walkTask(7, { park: true }), ['測試環境停著的第 1 版工作 7', 'CLI 多一個指令 tally-7：印待辦依狀態分組的件數，附三個測試']);
  assert.deepEqual(walkTask(7, { screens: true }), ['練習 repo 的網頁多顯示 tally-7 的件數', '網頁（web/）上看得到待辦依狀態分組的件數，標題寫 tally-7']);
  assert.deepEqual(walkTask(7, { park: true, screens: true }), walkTask(7, { screens: true }), '兩個都帶時照改網頁的出題，跟以前一樣');
});

// ── 按到工作動了為止 ──

// 演一顆鈕：`steps` 是每按一次之後版本號變成多少（null 是那次讀不到），按完就停在最後一個。
function button(first, ...steps) {
  const it = { pressed: 0, reads: 0, now: first };
  it.api = { version: async () => (it.reads++, Array.isArray(it.now) ? (it.now.length > 1 ? it.now.shift() : it.now[0]) : it.now), press: async () => { it.now = steps[Math.min(it.pressed, steps.length - 1)]; it.pressed++; } };
  return it;
}
// 該成功的只防卡死，給得寬：電腦忙時讀一次就可能卡幾十毫秒。該放棄的才等得短。
const sure = { maxMs: 60_000, gapMs: 1 };
const fast = { maxMs: 200, gapMs: 1 };

test('按鈕第一下沒反應會再按；工作動了就不再按', async () => {
  for (const [what, b, times] of [['第一下就動', button(5, 6), 1], ['第三下才動', button(5, 5, 5, 6), 3], ['送出後過一下才動', button(5, [5, 5, 6]), 1]]) {
    await pressUntil(b.api, '〔合併〕', sure);
    assert.equal(b.pressed, times, what);
  }
});

test('版本號讀不到不算動了：按之前要先讀到，按之後讀不到就再讀', async () => {
  const late = button([null, null, 5], 6);
  await pressUntil(late.api, '〔合併〕', sure);
  assert.equal(late.pressed, 1);
  const blind = button(5, [null, null, 6]);
  await pressUntil(blind.api, '〔合併〕', sure);
  assert.equal(blind.pressed, 1);
  const never = button(null, 6);
  await assert.rejects(pressUntil(never.api, '〔合併〕', fast), /讀不到工作現在的版本號，沒有按〔合併〕/);
  assert.equal(never.pressed, 0);
});

test('一直沒動就丟錯，不會停不下來、也不會當成按完', { timeout: 10_000 }, async () => {
  const b = button(5, 5);
  // 給 2 秒：要在放棄之前按到第二下。
  await assert.rejects(pressUntil(b.api, '〔核准〕', { ...fast, maxMs: 2000 }), /按了〔核准〕，過了 2 秒工作都沒有動/);
  assert.ok(b.pressed > 1);
  await assert.rejects(pressUntil(button(5, null).api, '〔核准〕', fast), /工作都沒有動/);
});

// 演首頁那顆兩段式的鈕：第一下變〔確定…？〕（要原因的出原因框），第二下送出、停用，過 `lag` 次看版本號才動、鈕消失。
// 跟首頁的 act.js 一樣，離上一次按不到 `GAP` 毫秒的不算，重新等；填原因不重算。
// 真的 page.click 沒給上限時，按停用的鈕會卡 30 秒再丟錯：這裡沒給上限就當場丟，不吞的那種會讓測試紅。
const GAP = 20;
function fakePage({ needReason = false, lag = 0 } = {}) {
  const it = { sent: 0, early: 0, at: 0, armed: false, filled: false, off: false, version: 5, left: lag };
  const gone = () => new Error('Timeout exceeded');
  it.page = {
    click: async (_, o) => {
      if (!(o?.timeout <= 1000)) throw new Error('按的那一下沒有上限');
      if (it.off) throw gone();
      const early = Date.now() - it.at < GAP;
      it.at = Date.now();
      if (!it.armed) it.armed = true;
      else if (early) it.early++;
      else if (!needReason || it.filled) { it.sent++; it.off = true; }
    },
    fill: async (sel) => { if (!needReason || !it.armed || it.off) throw gone(); it.filled = sel; },
    waitForTimeout: (ms) => new Promise((ok) => setTimeout(ok, ms)),
    locator: () => ({ first: () => ({ textContent: async () => { if (it.off) throw gone(); return it.armed ? '確定合併？' : '合併'; } }) }),
  };
  it.read = async () => { if (it.off && it.left-- <= 0) it.version = 6; return it.version; };
  return it;
}

test('兩段式的鈕：送出後停用、過一陣子工作才動，只送一次也不丟錯；要原因的先填再送', { timeout: 60_000 }, async () => {
  for (const how of [{}, { lag: 5 }, { needReason: true }, { needReason: true, lag: 5 }]) {
    const it = fakePage(how);
    await pressUntil({ version: it.read, press: () => pressOnce(it.page, '#b', { reason: how.needReason ? '再改' : null, gapMs: GAP + 5, at: '#drawer' }) }, '〔合併〕', { maxMs: 20_000, gapMs: 1 });
    assert.deepEqual([it.sent, it.filled, it.early], [1, how.needReason ? '#drawer .reason input' : false, 0], JSON.stringify(how));
  }
});

test('要原因的鈕第一下沒反應：原因框沒出來不丟錯，下一輪再按', async () => {
  const it = fakePage({ needReason: true });
  const real = it.page.click;
  let dead = 1;
  it.page.click = async (s, o) => (dead-- > 0 ? undefined : real(s, o));
  await pressUntil({ version: it.read, press: () => pressOnce(it.page, '#b', { reason: '再改', gapMs: GAP + 5, at: '#drawer' }) }, '〔退回去修〕', { maxMs: 20_000, gapMs: 1 });
  assert.deepEqual([it.sent, it.filled], [1, '#drawer .reason input']);
});

test('同一版再走一輪先拿掉舊的過關紀錄；不記過關的跑法不動它，別版的都不動', () => {
  const home = join(root, 'void');
  mkdirSync(join(home, 'passed'), { recursive: true });
  for (const c of ['a', 'b']) writeFileSync(join(home, 'passed', c), '第 1 輪');
  voidPass(home, 'a', false);
  assert.deepEqual(readdirSync(join(home, 'passed')).sort(), ['a', 'b']);
  voidPass(home, 'a', true);
  assert.deepEqual(readdirSync(join(home, 'passed')), ['b']);
  voidPass(home, '沒走過的', true);
});

test('stage-walk.mjs 真的有用：開工作之前作廢舊的過關紀錄，按鈕走按到動了為止的那支', () => {
  const text = readFileSync(WALK, 'utf8');
  const at = text.indexOf('voidPass(HOME, deployed, full);');
  assert.ok(at > 0 && at < text.indexOf("foreman('job', 'new'"));
  assert.match(text.slice(text.indexOf('const press = async')), /^[^]*?await pressUntil\(\{[^]*?pressOnce\(page, sel,[^]*?\n  \};/);
});

test('走完時講大檢查：每一種都說得出來，沒全過的不說成可以換；這一輪沒記過關就不說「等它全過」', () => {
  const sha = `62a3909b${'0'.repeat(32)}`;
  const link = 'https://github.com/o/r/actions/runs/7';
  for (const [code, said, recorded, want] of [
    [0, `全過（在 GitHub，${link}）`, true, `大檢查　62a3909b 全過（在 GitHub，${link}）`],
    [0, '全過（只在自己的電腦，換正式版前還要在 GitHub 全過）', true, '大檢查　62a3909b 全過（只在自己的電腦，換正式版前還要在 GitHub 全過）'],
    [1, `紅了：測試（guard）（在 GitHub，${link}）`, true, `大檢查　62a3909b 紅了：測試（guard）（在 GitHub，${link}）：這一筆先不能換正式版`],
    [1, '紅了：clippy（在自己的電腦）', false, '大檢查　62a3909b 紅了：clippy（在自己的電腦）：這一筆先不能換正式版'],
    [3, `在跑（在 GitHub，${link}）`, true, `大檢查　62a3909b 在跑（在 GitHub，${link}）：等它全過才換得了正式版`],
    [3, `在跑（在 GitHub，${link}）`, false, `大檢查　62a3909b 在跑（在 GitHub，${link}）`],
    [4, '沒跑完', true, '大檢查　62a3909b 沒跑完：重跑到全過才換得了正式版'],
    [4, '還沒測', false, '大檢查　62a3909b 還沒測'],
    [2, '連不上\napi.github.com', true, '大檢查　62a3909b 查不到（連不上 api.github.com）：換正式版時會再查一次'],
    // 逾時、程式自己壞掉：結束碼是空的。
    [null, '', true, '大檢查　62a3909b 查不到：換正式版時會再查一次'],
  ]) assert.equal(afterWalk({ sha, code, said, recorded }), want);
  // 走一輪的那支真的有用：問的是這一輪走的那一筆，寫進驗收結果，也是螢幕最後一行；記過關在前，問不到不會白走。
  const text = readFileSync(WALK, 'utf8');
  assert.ok(text.includes('const fullCheck = full ? afterWalk({ sha: deployed, recorded, ...await askFullCheck(deployed) }) : null;'));
  assert.ok(text.includes("'batch.mjs'), 'state', sha]"));
  assert.ok(text.includes('...(fullCheck ? [`- ${fullCheck}`] : []),'));
  assert.match(text, /\nif \(fullCheck\) console\.log\(fullCheck\);\nprocess\.exit\([^\n]*\n$/);
  const at = (s) => { assert.ok(text.includes(s), s); return text.indexOf(s); };
  assert.ok(at("writeFile(join(HOME, 'passed', deployed)") < at('const fullCheck =') && at('const fullCheck =') < at("writeFile(join(out, '驗收結果.md')"));
});
