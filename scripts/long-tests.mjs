#!/usr/bin/env node
// 跑得久的測試檔（單檔 10 秒以上）各跟哪些檔有關。小檢查（scripts/checks.sh small）照這份挑：改到有關的才跑，其他留給大檢查。
// 沒寫在這裡的測試檔一律每次都跑，所以忘了登記只會變慢，不會漏驗。
//
//   git diff -z --name-only … | node scripts/long-tests.mjs    從標準輸入讀這次改到的檔（用 NUL 隔開），一行一個印這次「不跑」的
//   node scripts/long-tests.mjs --names                         一行一個印全部久的測試檔
//   node scripts/long-tests.mjs --problems                      這份清單自己有沒有寫錯、寫漏；有就一行一個印出來、結束碼 1
//
// 這幾種情況要跑某個久的測試檔，任一個成立就跑：
//   - 改到它下面寫的路徑（開頭比對）。
//   - 改到它自己，或它直接、間接用到的共用模組（tests/<名字>/）。
//   - 改到 tests/fixtures/<名字>，而它或它用到的模組提到這個名字；沒有任何測試檔提到時，久的全跑。
//   - 改到 ALL 那幾種（編譯設定、檢查腳本自己）：久的全跑。
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { dirname, join, posix, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const TESTS = 'crates/foreman/tests/';
const SRC = 'crates/foreman/src/';
const CORE = 'crates/foreman-core/src/';

const CLAUDE = [`${SRC}cmd_claude_check.rs`, `${SRC}claude_`];
const WORKER = [`${SRC}worker/`];
const GITHUB = [`${SRC}github/`, `${SRC}engine/program/github`];
const GUARD = [`${SRC}guard/`];
const UPGRADE = [`${SRC}engine/upgrade`, `${SRC}cmd_upgrade.rs`];
const UPGRADE_TABLE = ['tables/upgrade.toml', 'tables/prompts/upgrade'];
const WEB = [`${SRC}web/`, 'web/format/', 'examples/tables/next/demo-gates.toml', ...UPGRADE_TABLE];

// 測試檔 → 改到哪些就要跑它。只寫「那個檔的行為主要由它驗」的；起整支程式時會經過的不算，不然每次都全跑。
// 測試檔直接讀的檔也要寫（--problems 會查）。
// 同一個檔兩次在大檢查才紅、小檢查都沒挑到：把它的路徑加寬。單檔平常不到 10 秒了就拿掉。
// guard_prints、store_migrations 也在 10 秒上下，刻意不放：前者歷來最常抓到問題，每次都跑。
const LONG = {
  redteam_run: ['scripts/redteam', 'scripts/stage-args.mjs', 'web/tests/redteam', 'tables/checks/', 'tables/redteam.toml', 'tables/prompts/redteam'],
  claude_check: [...CLAUDE, `${SRC}worker/claude`],
  claude_versions: [...CLAUDE, `${SRC}cmd_versions.rs`],
  cli_run_claude: [...CLAUDE, `${SRC}cmd_run.rs`],
  check_alongside: [...CLAUDE, `${SRC}worker/queue.rs`, `${SRC}cmd_run.rs`],
  stage_four_walk: [`${SRC}engine/program/`, `${SRC}github/`, CORE, 'tables/code-change.toml', 'tables/prompts/', 'tables/checks/', 'tables/style/'],
  stage_script: ['scripts/stage', 'scripts/web-check.mjs', 'README.md', `${SRC}cmd_run.rs`, `${SRC}claude_keeper.rs`, `${SRC}guard/prints.rs`],
  small_fix_flow: ['tables/small-fix.toml', 'tables/code-change.toml', 'tables/prompts/', 'tables/checks/', 'tables/style/', `${SRC}store/leftovers`, CORE],
  run_and_worker_kill: [...WORKER, `${SRC}cmd_run.rs`],
  run_kill: [...WORKER, `${SRC}cmd_run.rs`],
  worker_kill: WORKER,
  worker_collect: WORKER,
  worker_compare: WORKER,
  worker_systemd: [...WORKER, `${SRC}cmd_service.rs`],
  stuck_hundred: [...WORKER, `${SRC}engine/mod.rs`],
  watch_tick: [`${SRC}worker/watch`, `${SRC}cmd_run.rs`, 'tables/project-check.toml'],
  quota: [...WORKER, `${SRC}cmd_account.rs`],
  worker_queue: [`${SRC}worker/watch`, `${SRC}worker/queue.rs`, `${SRC}worker/gate.rs`, `${SRC}load.rs`],
  read_file: [`${SRC}read_file.rs`],
  store_open: [`${SRC}store/`, 'crates/foreman/migrations/'],
  swap_kill: [...UPGRADE, 'crates/foreman/migrations/'],
  upgrade_hundred: [...UPGRADE, ...UPGRADE_TABLE, CORE],
  job_upgrade: [...UPGRADE, ...UPGRADE_TABLE],
  web_upgrade: [`${SRC}web/`, `${SRC}cmd_upgrade.rs`, ...UPGRADE_TABLE],
  web_press_table: WEB,
  web_data: [...WEB, `${SRC}card_view.rs`, `${SRC}upgrade_view.rs`, CORE],
  // 步驟表逐份寫，不寫整個資料夾：那樣之後新加的檔都會算有人認領。有沒有漏寫哪一份，由 table_real 查。
  always_a_way_out: [
    'tables/code-change.toml', 'tables/lead.toml', 'tables/project-check.toml', 'tables/redteam.toml', 'tables/report.toml', 'tables/small-fix.toml', 'tables/topic.toml', 'tables/upgrade.toml',
    ...WEB, `${SRC}store/`, `${SRC}engine/program/github`, CORE,
  ],
  github_catch_up: GITHUB,
  github_crash: GITHUB,
  github_flow: [...GITHUB, `${SRC}paused_work.rs`, `${SRC}only_you.rs`], // 改到一定要本人按的檔真的停下；暫停、打開卡、拉回本週接著做時 PR 與分支不動，只有它驗
  github_others: GITHUB,
  github_random: [...GITHUB, `${SRC}engine/program/workspace`, `${SRC}workspace/`, `${SRC}worker/collect`, `${SRC}outbound/`],
  github_actions: GITHUB,
  project_check: [`${SRC}cmd_project.rs`, `${SRC}engine/program/probe.rs`, 'tables/project-check.toml'],
  guard_github: GUARD,
  guard_control: [...GUARD, 'scripts/stage.sh'],
  guard_shell: GUARD,
  service_install: [`${SRC}cmd_service.rs`, `${SRC}cmd_notify.rs`],
  program_background: [`${SRC}engine/program/`, `${SRC}cmd_program.rs`],
  drop_tidy: [`${SRC}engine/program/workspace`, `${SRC}workspace/`],
  backup_put_back: [`${SRC}backup.rs`, `${SRC}backup_put_back.rs`, `${SRC}backup_work.rs`, `${SRC}engine/program/workspace`, `${SRC}workspace/`],
  workspace_crash: [`${SRC}engine/program/workspace`, `${SRC}workspace/`],
  engine_crash: [`${SRC}engine/mod.rs`, `${SRC}store/apply`, CORE],
  outbound_scan: [`${SRC}outbound/`],
};

// 久的測試讀了、但刻意不認領的檔：`測試檔 路徑` → 理由。
const ONLY_UPGRADE = '只從那個資料夾讀改版表與它指到的提示詞，兩個都已經認領';
const READS_ANYWAY = {
  'redteam_run .': '拿 repo 根目錄當工作資料夾。它只跟 web-check.mjs 借找瀏覽器的函式，那支與 web/js/ 不認領，由網頁測試與瀏覽器檢查驗',
  'small_fix_flow tables': '只從那個資料夾讀小修表、一般工作的表與它們指到的檔，已經認領',
  'stage_four_walk tables': '整個資料夾抄一份，走的只有 code-change.toml 與它指到的檔，已經認領',
  'upgrade_hundred tables': ONLY_UPGRADE,
  'job_upgrade tables': ONLY_UPGRADE,
  'web_upgrade tables': ONLY_UPGRADE,
  'web_press_table tables': ONLY_UPGRADE,
  'web_data tables': ONLY_UPGRADE,
  'always_a_way_out tables': '只讀每一份步驟表與它們指到的檔。表都已經認領；提示詞、腳本的內容不影響停下與按鈕，不認領',
};

// 沒有久的測試認領、只靠每次都跑的測試驗的程式檔（開頭比對）→ 理由。
// 只管 crates/*/src/ 與 tables/ 底下：兩邊都沒有的檔 --problems 會報，免得新加的一塊沒人想過它要靠誰驗。
const FAST_ONLY = {
  [`${SRC}main.rs`]: '進入點，每支起整支程式的測試都會經過',
  [`${SRC}lib.rs`]: '只登記模組，錯了編不過',
  [`${SRC}cli.rs`]: '指令怎麼分派，cli_* 那些測試逐個指令跑',
  [`${SRC}digest.rs`]: 'digest（store/digest.rs 也是它）',
  [`${SRC}exit.rs`]: '結束碼的定義，exit_codes_one_place 與 cli_* 守',
  [`${SRC}access.rs`]: 'access_watch',
  [`${SRC}cmd_access.rs`]: 'access_watch',
  [`${SRC}backup`]: 'backup、backup_daily、backup_work、backup_put_back、cli_backup',
  [`${SRC}batch_watch.rs`]: 'batch_watch',
  [`${SRC}timer_watch.rs`]: 'timer_watch',
  [`${SRC}pace_watch.rs`]: 'pace_watch',
  [`${SRC}cmd_backup.rs`]: 'cli_backup',
  [`${SRC}cmd_board/`]: 'board_plan、cli_board',
  [`${SRC}cmd_job/`]: 'cli_job、cli_job_fix、cli_job_inbox、cli_discuss、job_text、leftovers_*',
  [`${SRC}cmd_selfcheck.rs`]: 'cli_selfcheck',
  [`${SRC}cmd_stage.rs`]: 'stage_mark、practice_only',
  [`${SRC}cmd_stats.rs`]: 'cli_stats',
  [`${SRC}cmd_table.rs`]: 'cli_table',
  [`${SRC}cmd_walk.rs`]: 'cli_walk',
  [`${SRC}cmd_web.rs`]: 'web_pair、web_server',
  [`${SRC}engine/outside.rs`]: 'ledger_tail、power_loss',
  [`${SRC}inbox/`]: 'inbox_who、inbox_wire、door_gate',
  [`${SRC}local_repo/`]: 'local_repo、local_update',
  [`${SRC}load.rs`]: 'load、engine_start、cli_run',
  [`${SRC}notify/`]: 'notify、cli_notify',
  [`${SRC}run_limited.rs`]: 'run_limited、worker_service、workspace_git',
  [`${SRC}scratch.rs`]: '用完就刪的暫存資料夾，workspace_git、ci_look 的每個比對都經過',
  [`${SRC}shipped.rs`]: 'shipped_tables',
  [`${SRC}stats.rs`]: 'stats',
  [`${SRC}taipei.rs`]: '換算台北時間，cli_backup、leftovers_later',
  [`${SRC}who.rs`]: 'who_asks、who_default、readme_who',
  'tables/upgrade.md': '給人看的說明，upgrade_table 對它跟表的順序',
};

// 影響全部測試的檔：久的全跑。
const ALL = [
  'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', '.cargo/', '.github/',
  /^crates\/[^/]+\/(Cargo\.toml|build\.rs|build_support\/)/,
  'scripts/checks.sh', 'scripts/test-parallel.sh', 'scripts/long-tests.mjs',
];

const starts = (file, paths) => paths.some((p) => (typeof p === 'string' ? file.startsWith(p) : p.test(file)));
const read = (file) => readFileSync(join(REPO, file), 'utf8');
const has = (file) => existsSync(join(REPO, file));

// 一個測試檔加上它直接、間接用到的共用模組：檔名 → 內容。寬一點沒關係，多跑而已。
function sources(name) {
  const seen = new Map();
  const todo = [`${TESTS}${name}.rs`];
  while (todo.length) {
    const file = todo.pop();
    if (seen.has(file) || !file.startsWith(TESTS) || !has(file)) continue;
    const text = read(file);
    seen.set(file, text);
    const shared = (m) => todo.push(`${TESTS}${m}/mod.rs`);
    for (const m of text.matchAll(/(?:#\[path = "([^"]+)"\]\s*)?^\s*(?:pub(?:\([a-z]+\))? )?mod (\w+);/gm)) {
      if (m[1]) todo.push(posix.normalize(`${posix.dirname(file)}/${m[1]}`));
      else shared(m[2]);
    }
    for (const m of text.matchAll(/\b(?:super|crate)::(?:(\w+)|\{([^}]*)\})/g)) (m[1] ?? m[2]).match(/\w+/g)?.forEach(shared);
  }
  return seen;
}

const mentions = (texts, fixture) =>
  [...texts].some((t) => [`fixtures/${fixture}`, `"${fixture}"`, `"${fixture}/`].some((s) => t.includes(s)));

function skipped(changed) {
  const uses = new Map(Object.keys(LONG).map((n) => [n, sources(n)]));
  const everyTest = () => readdirSync(join(REPO, TESTS)).filter((f) => f.endsWith('.rs')).flatMap((f) => [...sources(f.slice(0, -3)).values()]);
  const fixtures = new Set(changed.map((f) => f.match(/^crates\/foreman\/tests\/fixtures\/([^/]+)/)?.[1]).filter(Boolean));
  const texts = fixtures.size ? everyTest() : [];
  if (changed.some((f) => starts(f, ALL)) || [...fixtures].some((x) => !mentions(texts, x))) return [];
  const related = (name, file) => {
    if (starts(file, LONG[name]) || uses.get(name).has(file)) return true;
    // 共用模組資料夾裡的其他檔（圖、資料）也算改到那個模組；搬走、刪掉的檔不在 uses 裡，所以看資料夾。
    const dir = posix.dirname(file);
    return dir !== posix.dirname(TESTS + 'x') && [...uses.get(name).keys()].some((u) => posix.dirname(u) === dir);
  };
  return Object.keys(LONG).filter((n) => !changed.some((f) => related(n, f)) && ![...fixtures].some((x) => mentions(uses.get(n).values(), x)));
}

// 測試檔直接讀的 repo 檔：include_str!／include_bytes!，與從 CARGO_MANIFEST_DIR 接出來的（先存成變數、寫成函式再接的也跟）。
// 接的是變數（`dir.join(name)`）、或寫法認不得時，看不出是哪個檔，算「讀整個資料夾」；從 repo 根目錄接的就是 `.`。
function readsOf(files) {
  // 註解與 use 裡同名的字不是在讀檔，先拿掉。`//` 前面要有空白才算註解，網址不算。
  const bare = (text) => text.replace(/(^|\s)\/\/.*$/gm, '$1').replace(/^\s*(?:pub(?:\([a-z]+\))? )?use [^;]*;/gm, '');
  const texts = new Map([...files].map(([file, text]) => [file, bare(text)]));
  const out = new Set();
  const under = (base, more) => posix.normalize(`${base}/${more.split('{')[0]}`).replace(/\/$/, '');
  const START = String.raw`(?:Path::new|PathBuf::from)\(\s*env!\("CARGO_MANIFEST_DIR"\)\s*\)`;
  const JOINS = String.raw`((?:\s*\.join\(\s*(?:format!\(\s*)?"[^"]*"\s*\)?\)|\s*\.parent\(\)\s*(?:\.unwrap\(\)|\.expect\("[^"]*"\)|\?))*)`;
  // 接了寫死的字往下走一層，`.parent()` 往上一層。
  const follow = (base, joins) => [...joins.matchAll(/\.parent\(\)(?:\s*\.expect\("[^"]*"\))?|"([^"]*)"/g)].reduce((at, m) => under(at, m[1] ?? '..'), base);
  const fns = new Map();
  const taking = new Map(); // 收一個參數、接在後面的：`repo_file("README.md")`
  // 從 `text` 裡的一段開頭（`start`，代表 `base`）接出來的每一條路徑；存成變數的往後跟到那個函式結束。
  const chase = (text, start, base) => {
    for (const m of text.matchAll(new RegExp(start + JOINS, 'g'))) {
      const path = follow(base, m[1]);
      const before = text.slice(0, m.index);
      const kept = before.match(/let (\w+)(?:: [\w<>&:]+)? =\s*(?:std::path::)?$/)?.[1];
      const [, fn, arg] = before.match(/fn (\w+)\((?:(\w+): [^)]*)?\) -> PathBuf \{\s*(?:std::path::)?$/) ?? [];
      const scope = text.slice(m.index + m[0].length).split(/\n}/)[0];
      if (fn && !arg) { fns.set(fn, path); continue; }
      if (fn && new RegExp(String.raw`^\s*\.join\(${arg}\)\s*$`).test(scope)) { taking.set(fn, path); continue; }
      // 後面還接著變數：存起來再接什麼都不準，算讀整個資料夾。
      if (!kept || /^\s*\.join\(/.test(scope)) { out.add(path); continue; }
      // 每次用到都看：接了寫死的字就往下跟，其他用法（傳給別的函式、當工作資料夾）看不出讀什麼。
      const literal = String.raw`\s*\.(?:join\(\s*(?:format!\(\s*)?"|parent\(\))`;
      chase(scope, String.raw`\b${kept}\b(?=${literal})`, path);
      const used = (after) => new RegExp(String.raw`\b${kept}\b${after}`).test(scope);
      if (used(`(?!${literal})`) || !used('')) out.add(path);
    }
  };
  for (const [file, text] of texts) {
    for (const m of text.matchAll(/include_(?:str|bytes)!\(\s*"([^"]+)"/g)) out.add(under(posix.dirname(file), m[1]));
    for (const m of text.matchAll(/env!\("CARGO_MANIFEST_DIR"\),\s*"(\/[^"]+)"/g)) out.add(under('crates/foreman', m[1]));
    for (const m of text.matchAll(/"\{\}(\/[^"]+)",\s*env!\("CARGO_MANIFEST_DIR"\)/g)) out.add(under('crates/foreman', m[1]));
    chase(text, START, 'crates/foreman');
    // 其他寫法（先把 env! 存成字串再拼）認不得。
    const known = new RegExp(String.raw`${START}|env!\("CARGO_MANIFEST_DIR"\),\s*"\/|"\{\}\/[^"]+",\s*env!\("CARGO_MANIFEST_DIR"\)`, 'g');
    if (text.replace(known, '').includes('env!("CARGO_MANIFEST_DIR")')) out.add('.');
  }
  for (const [name, base] of fns) for (const text of texts.values()) {
    chase(text, String.raw`(?<!fn )\b${name}\(\)`, base);
    if (new RegExp(String.raw`_else\(\s*${name}\s*\)`).test(text)) out.add(base); // `unwrap_or_else(top)`：之後接什麼看不出來
  }
  for (const [name, base] of taking) for (const text of texts.values()) {
    for (const m of text.matchAll(new RegExp(String.raw`(?<!fn )\b${name}\b(?:\(\s*"([^"]*)")?`, 'g'))) out.add(m[1] ? under(base, m[1]) : base);
  }
  return [...out].filter((p) => !`${p}/`.startsWith(TESTS));
}

function problems() {
  const out = [];
  const list = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard'], { cwd: REPO, maxBuffer: 1 << 28 });
  const files = list.toString().split('\0').filter((f) => f && has(f));
  const lost = (p) => p !== '.' && !files.some((f) => f.startsWith(p));
  const excused = new Set();
  const covered = (p, paths) => starts(p, paths) || starts(`${p}/`, paths) || starts(p, ALL);
  for (const [name, paths] of Object.entries(LONG)) {
    if (!has(`${TESTS}${name}.rs`)) { out.push(`久的測試清單寫了 ${name}，但沒有 ${TESTS}${name}.rs`); continue; }
    for (const p of paths) if (lost(p)) out.push(`${name} 寫的路徑比不到任何檔：${p}`);
    if (paths.some((p) => SRC.startsWith(p))) out.push(`${name} 認領了整個 ${SRC}：等於每次都跑，改寫到資料夾或檔`);
    for (const p of readsOf(sources(name))) {
      if (lost(p) || covered(p, paths)) continue;
      if (READS_ANYWAY[`${name} ${p}`]) excused.add(`${name} ${p}`);
      else out.push(`${name} 會讀 ${p === '.' ? 'repo 根目錄底下的檔（看不出是哪個，在 READS_ANYWAY 寫 \'' + name + ' .\'）' : p}，但它的路徑沒寫到：加進去，或在 READS_ANYWAY 寫為什麼不用`);
    }
  }
  for (const k of Object.keys(READS_ANYWAY)) if (!excused.has(k)) out.push(`READS_ANYWAY 的「${k}」用不到了，拿掉`);
  for (const [p, why] of Object.entries(FAST_ONLY)) {
    if (lost(p)) out.push(`「只靠快的測試」寫的路徑比不到任何檔：${p}`);
    if (!why) out.push(`「只靠快的測試」的 ${p} 沒寫理由`);
    if (/^(crates(\/[^/]*(\/(s(rc?)?\/?)?)?)?|tables\/?)?$/.test(p)) out.push(`「只靠快的測試」不能寫整個 ${p}：新加的檔就不會有人想過要靠誰驗`);
  }
  const claimed = [...Object.values(LONG).flat(), ...Object.keys(FAST_ONLY)];
  for (const f of files) {
    if (/^(crates\/[^/]+\/src\/|tables\/)/.test(f) && !starts(f, claimed)) out.push(`沒有久的測試認領：${f}。主要由哪個久的測試驗就加進它的路徑；都不是，加進 FAST_ONLY 並寫靠哪個測試`);
  }
  return out;
}

if (process.argv[2] === '--problems') {
  const found = problems();
  for (const line of found) console.log(line);
  process.exitCode = found.length ? 1 : 0;
} else if (process.argv[2] === '--names') {
  for (const name of Object.keys(LONG)) console.log(`foreman/${name}`);
} else if (process.argv.length > 2) {
  console.error(`不認得的參數：${process.argv.slice(2).join(' ')}`);
  process.exitCode = 2;
} else {
  for (const name of skipped(readFileSync(0).toString().split('\0').filter(Boolean))) console.log(`foreman/${name}`);
}
