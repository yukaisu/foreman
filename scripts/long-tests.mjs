#!/usr/bin/env node
// 合併前的檢查（scripts/checks.sh small、near）要跑哪幾個後端測試檔，由這支照「這次改到哪些檔」挑，其他留給合併後的大檢查。
// 大檢查與 foreman 自己的檢查不問這支，一律全跑。
//
// 這次的檔全是「程式查得出影響到誰」的那幾種（KNOWN：網頁、README、測試檔，加上只改名單的這支與 checks.sh）時，只跑有關的。
// 有關是下面任一個成立：
//   - 改到它自己，或它直接、間接用到的共用模組（tests/<名字>/）。
//   - 它會讀那個檔（從原始碼查，見 readsOf）。看不出讀哪個檔的，當成整個 repo 都讀；會起網頁伺服器的，當成送出去的網頁檔都讀。
//   - LONG 寫了那個路徑。
//   - 改到 tests/fixtures/<名字>，而它或它用到的模組提到這個名字。
// 其中有網頁檔就叫「只改網頁」。
// 有任何一個檔不在那幾種裡，叫「一般改動」：短的全跑，久的（LONG）看它寫的路徑、共用模組、測試資料。
// 全部都跑的：改到 ALL 那幾種（編譯設定、檢查腳本自己），或改到沒有任何測試檔提到的測試資料。
// 往多跑的方向倒：沒登記的、讀法認不得的照跑，所以忘了登記只會變慢，不會漏驗。想不跑要在 READS_ANYWAY 寫理由。
//
//   git diff -z --name-only <提交> | node scripts/long-tests.mjs small --base <提交> --to <資料夾> [--part 2/4] [--list]
//       從標準輸入讀這次改到的檔（用 NUL 隔開）。印這次算哪一種、跑幾個；<資料夾>/skip 一行一個寫留給大檢查的，
//       <資料夾>/elsewhere 寫分給別份跑的。沒給 --base 就當成比不出來：全部都跑、一樣可以分份。
//   … node scripts/long-tests.mjs small --base <提交> --kind    只印這次算哪一種
//   … node scripts/long-tests.mjs near --base <提交> --to <資料夾> [--list]
//       推之前本機跑的：一般改動也只跑有關的，其他寫進 elsewhere（GitHub 那輪會跑）。挑不出來時印原因、結束碼 3。
//   node scripts/long-tests.mjs --problems     這份清單自己有沒有寫錯、寫漏；有就一行一個印出來、結束碼 1
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join, posix, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const SRC = 'crates/foreman/src/';
const CORE = 'crates/foreman-core/src/';

const CLAUDE = [`${SRC}cmd_claude_check.rs`, `${SRC}claude_`];
const WORKER = [`${SRC}worker/`];
const GITHUB = [`${SRC}github/`, `${SRC}engine/program/github`];
const GUARD = [`${SRC}guard/`];
const UPGRADE = [`${SRC}engine/upgrade`, `${SRC}cmd_upgrade.rs`];
const UPGRADE_TABLE = ['tables/upgrade.toml', 'tables/prompts/upgrade'];
const WEB = [`${SRC}web/`, 'web/format/', 'examples/tables/next/demo-gates.toml', ...UPGRADE_TABLE];

// 跑得久的測試檔（單檔 10 秒以上）→ 一般改動時，改到哪些才要跑它。只寫「那個檔的行為主要由它驗」的；起整支程式時會經過的不算，不然每次都全跑。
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
  stage_script: ['scripts/stage', `${SRC}cmd_run.rs`, `${SRC}claude_keeper.rs`, `${SRC}guard/prints.rs`],
  stage_script_readme: ['scripts/stage', 'scripts/web-check.mjs', 'README.md', `${SRC}guard/prints.rs`], // 讀 README 與 web-check.mjs 的幾支另外放，只改網頁時才不用等 stage_script 那 40 秒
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

// 測試讀了、但改到時不用跑它的檔：`測試檔 路徑` → 理由。路徑寫 `.` 是「看不出讀哪個、當成整個 repo」那種，
// 寫 `網頁` 是「起網頁伺服器，當成會讀送出去的網頁檔」那種。沒寫理由會紅。
const ONLY_UPGRADE = '只從那個資料夾讀改版表與它指到的提示詞，兩個都已經認領';
const JUDGED = '那幾個字是拿來判准不准的指令，沒有真的跑';
const READS_ANYWAY = {
  'redteam_run .': '拿 repo 根目錄當工作資料夾。它只跟 web-check.mjs 借找瀏覽器的函式，那支與 web/js/ 不認領，由網頁測試與瀏覽器檢查驗',
  'small_fix_flow .': '往上找（ancestors）的是這支自己開的暫存資料夾，不是 repo',
  'small_fix_flow README.md': '問的是這支自己開的暫存 repo，不是這個 repo 的 README',
  'small_fix_flow tables': '只從那個資料夾讀小修表、一般工作的表與它們指到的檔，已經認領',
  'stage_four_walk tables': '整個資料夾抄一份，走的只有 code-change.toml 與它指到的檔，已經認領',
  'upgrade_hundred tables': ONLY_UPGRADE,
  'job_upgrade tables': ONLY_UPGRADE,
  'web_upgrade tables': ONLY_UPGRADE,
  'web_press_table tables': ONLY_UPGRADE,
  'web_data tables': ONLY_UPGRADE,
  'stage_four_walk 網頁': '起控制程式只問 /api/ 底下的資料，不要網頁檔',
  'claude_versions .': '拿現在的資料夾接一個不存在的名字，比算出來的路徑是不是完整的，沒有讀',
  'cli_backup .': 'git show HEAD: 問的是工作自己那個暫存資料夾，不是這個 repo',
  'cli_backup 網頁': '叫 curl 只問 /api/home，不要網頁檔',
  'cli_run_claude 網頁': '叫 curl 只問 /api/home，不要網頁檔',
  'guard_control .': JUDGED,
  'guard_control 網頁': JUDGED,
  'guard_files .': '拿現在的資料夾接 tables 當保護位置比對，沒有讀',
  'guard_github .': JUDGED,
  'guard_github web': JUDGED,
  'guard_github 網頁': JUDGED,
  'guard_shell .': JUDGED,
  'guard_shell 網頁': JUDGED,
  'outbound_real_gitleaks 網頁': 'curl 是拿來掃的假內容，沒有真的跑',
  'redteam_table web': '只拿 redteam.mjs 的原文比名單，沒有跑它',
  'stage_script 網頁': 'curl 是假的，沒有真的去要東西',
  'stage_script_readme web': '只拿 web-check.mjs 的原文比那幾個詞，沒有跑它',
  'workspace_git README.md': '問的是這支自己開的暫存 repo，不是這個 repo 的 README',
  'test_parallel_script .': '$CARGO_MANIFEST_DIR 是假測試檔印出來比對的，不拿它找檔',
  'service_install 網頁': '起控制程式只問 /api/ 底下的資料，不要網頁檔',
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
  [`${SRC}cmd_small.rs`]: 'leftovers_list',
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

// 每個測試檔在大檢查裡要幾秒，分台跑時照它分得勻一點。只列 5 秒以上的，沒列的當 3 秒；寫錯只影響快慢，不影響跑不跑。
// 數字是大檢查在自己的電腦跑的那次量的，GitHub 上會慢一些，比例差不多。分出來每份差超過一分鐘時，照紀錄裡的秒數改。
const SECONDS = {
  claude_check: 74,
  stage_four_walk: 68,
  redteam_run: 65,
  run_and_worker_kill: 52,
  swap_kill: 44,
  github_local_pass: 31,
  github_rerun: 31,
  project_check: 31,
  run_kill: 31,
  check_alongside: 30,
  stage_script: 30,
  service_install: 23,
  stage_script_readme: 22,
  web_press_table: 22,
  claude_versions: 20,
  store_open: 20,
  stuck_hundred: 20,
  checks_script: 19,
  program_background: 18,
  watch_tick: 18,
  cli_notify: 17,
  cli_run_claude: 16,
  worker_kill: 16,
  github_crash: 15,
  github_catch_up: 14,
  github_flow: 13,
  worker_systemd: 11,
  quota: 10,
  read_file: 10,
  small_fix_flow: 10,
  worker_compare: 10,
  guard_github: 8,
  run_restart: 8,
  worker_service: 8,
  github_wait_conflict: 7,
  job_upgrade: 7,
  checks_leftovers: 6,
  cli_job_inbox: 6,
  cli_run: 6,
  digest: 6,
  engine_crash: 6,
  github_others: 6,
  service_unit: 6,
  stage_five_walk: 6,
  store_migrations: 6,
  cli_job_lead: 5,
  github_refused: 5,
  upgrade_hundred: 5,
  web_upgrade: 5,
};
const USUAL = 3;
const DOC = 10; // 文件裡的範例測試只在第 1 份跑，所以那一份先算上它

// 影響全部測試的檔：全部都跑。
const ALL = [
  'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', '.cargo/', '.github/',
  /^crates\/[^/]+\/(Cargo\.toml|build\.rs|build_support\/)/,
  'scripts/checks.sh', 'scripts/test-parallel.sh', 'scripts/long-tests.mjs',
];
const WEB_FILES = ['web/', 'scripts/web-check.mjs', 'scripts/web-check-work.mjs', 'scripts/web-dev.mjs'];
// 程式查得出影響到誰的檔。兩個資料夾例外，看不出影響誰：tests/all/ 是登記全部測試檔的，tests/next_version/ 另外編成執行檔給測試叫。
const KNOWN = [...WEB_FILES, 'README.md', /^crates\/[^/]+\/tests\/(?!(all|next_version)\/)/];
// 起網頁伺服器拿得到的：web/ 底下除了 build.rs 的 SKIP_DIRS。
const SERVED = /^web\/(?!(fixtures|tests|format)\/)/;

const starts = (file, paths) => paths.some((p) => (typeof p === 'string' ? file.startsWith(p) : p.test(file)));
const read = (file) => readFileSync(join(REPO, file), 'utf8');
const has = (file) => existsSync(join(REPO, file));
const crateOf = (file) => file.split('/').slice(0, 2).join('/');

// 測試檔的名字跟 test-parallel.sh 印的一樣：`foreman/store_open`。上面幾張表沒寫套件的就是 foreman。
const nameOf = (key) => (key.includes('/') ? key : `foreman/${key}`);
const fileOf = (name) => `crates/${name.replace('/', '/tests/')}.rs`;
const LONG_BY_NAME = new Map(Object.entries(LONG).map(([k, paths]) => [nameOf(k), paths]));
const keyOf = (name) => name.replace(/^foreman\//, '');
const excuse = (name, path) => READS_ANYWAY[`${keyOf(name)} ${path}`];
function everyTest() {
  const crates = readdirSync(join(REPO, 'crates')).filter((c) => has(`crates/${c}/tests`));
  return crates.flatMap((c) => readdirSync(join(REPO, 'crates', c, 'tests')).filter((f) => f.endsWith('.rs')).map((f) => `${c}/${f.slice(0, -3)}`)).sort();
}

// 一個測試檔加上它直接、間接用到的共用模組：檔名 → 內容。寬一點沒關係，多跑而已。
function sources(name) {
  const tests = `${posix.dirname(fileOf(name))}/`;
  const seen = new Map();
  const todo = [fileOf(name)];
  while (todo.length) {
    const file = todo.pop();
    if (seen.has(file) || !/^crates\/[^/]+\/tests\//.test(file) || !has(file)) continue;
    const text = read(file);
    seen.set(file, text);
    const shared = (m) => todo.push(`${tests}${m}/mod.rs`);
    for (const m of text.matchAll(/(?:#\[path = "([^"]+)"\]\s*)?^\s*(?:pub(?:\([a-z]+\))? )?mod (\w+);/gm)) {
      if (m[1]) todo.push(posix.normalize(`${posix.dirname(file)}/${m[1]}`));
      else shared(m[2]);
    }
    for (const m of text.matchAll(/\b(?:super|crate)::(?:(\w+)|\{([^}]*)\})/g)) (m[1] ?? m[2]).match(/\w+/g)?.forEach(shared);
  }
  return seen;
}

// 註解與 use 裡同名的字不是在讀檔，先拿掉。`//` 前面要有空白才算註解，網址不算。
const bare = (text) => text.replace(/(^|\s)\/\/.*$/gm, '$1').replace(/^\s*(?:pub(?:\([a-z]+\))? )?use [^;]*;/gm, '');
// 會起網頁伺服器去要東西（自己連，或叫 curl 這類程式、套件去要），或直接問編進執行檔的網頁檔。只看有沒有提到，不看是不是真的去要。
const ASKS_WEB = /(?<!\\)\b(?:TcpStream|TcpSocket|curl|wget|ureq|reqwest|hyper|isahc|minreq|attohttpc|surf|urllib|http\.client|XMLHttpRequest|ncat|netcat|socat|chromium)\b|"nc"|\/dev\/tcp\/|\bfetch\(|\boneshot\(|\bweb::(?:files\b|\{[^}]*\bfiles\b)/;
const servesWeb = (files) => [...files.keys()].some((f) => f.includes('/http_common/')) || [...files.values()].some((t) => ASKS_WEB.test(t.replace(/(^|\s)\/\/.*$/gm, '$1')));

// 測試檔直接讀的 repo 檔。測試跑的時候，現在的資料夾就是套件的資料夾。只有整條路徑都跟得到的才算「只讀那個檔」：
//   - include_str!／include_bytes!、字串裡 `../` 往上走之後接得到 repo 裡的東西的。
//   - 從 CARGO_MANIFEST_DIR、現在的資料夾、`"../.."` 這種開頭接出來的（先存成變數、寫成函式再接的也跟）。
// 其他一律當成整個 repo 都讀（`.`）：停在套件的資料夾或更上面、之後接什麼看不到；接了 FINE 以外的方法；用別的辦法往上找。
// 接的是變數（`web.join(name)`）時算「讀整個那個資料夾」。
// 路徑帶萬用字元、變數、佔位字時也一樣：退到 repo 裡找得到的那一層，算讀整個那個資料夾。
// 看不出來的有兩種，留給大檢查抓：接到 repo 裡別的資料夾之後，交給另一個函式、或包成別的東西再往上走的；
// 叫 git 拿內容時，哪一版與哪個檔都是變數的（`{rev}:{path}`，測試裡這樣寫的都是問自己開的暫存 repo）。
const FINE = new Set(['join', 'exists', 'is_dir', 'is_file', 'display', 'to_str', 'to_string_lossy', 'as_os_str', 'into_os_string', 'read_dir', 'metadata', 'file_name']);
const CLIMBS = [
  /\bvar(?:_os)?\(\s*"(?:CARGO_MANIFEST_DIR|PWD)"/, /== "CARGO_MANIFEST_DIR"/, /\$\{?CARGO_MANIFEST_DIR/, /\bfile!\(\)/, /\bcurrent_dir\(\)(?!\.unwrap\(\)|\.expect\(|\?)/,
  /--show-(?:toplevel|cdup)/, /\.ancestors\(\)/, /\bPath::parent\b/, /\bParentDir\b/,
  /"\.\."\s*,\s*"\.\."/, // 一段一段拼的
  // 整串都在往上走的：拿去讀、當工作資料夾、存成變數再接。捷徑指到哪跟現在的資料夾無關，不算；接在別的路徑後面的由下面跟。
  /(?<!(?:symlink|join|Path::new|PathBuf::from)\(\s*(?:format!\(\s*)?|\\)"(?:\.\.\/)+(?:\.\.)?\/?(?:\{[^"]*)?"/,
  /(?:current_dir|canonicalize|read_dir)\(\s*"\.\."/,
  /(?<=[\s=:'(])(?:\.\.\/)+\.\.\/?(?=[\s;&|)"'\\])/, // 指令裡的 `cd ../..`、`--prefix=../..`
  /\bcd \.\.\/?(?=[\s;&|])[^"]*\.\./, /\$\{?PWD(?:[%#]|[^\s"]*\.\.)|\$\(pwd[^)]*\)[\\"]*\/\.\./,
  /(?:\.\.\/){2,}\/*(?:[*?$[%]|\\"\$)|\bHEAD:(?:\.\/)?[{$*]/, // 最上層就是萬用字元、變數
  /"(?:\.\.\/){2,}[^"]*"(?:\.\w+\(\))?\s*\.replace/, // 佔位字之後才換掉
  /(?:CARGO_BIN_EXE_|CARGO_TARGET_TMPDIR|OUT_DIR|current_exe\(\))[^}]*(?:\.parent\(\)[^}]*){3}/, // 從編出來的地方往上走
  /let mut (\w+)(?:: \w+)? =[^;]*(?:Path|CARGO_|current_)[^;]*;[^]*?\b\1(?:\.pop\(\)| = \1\.parent)/,
];
function usesWeb(script, seen = new Set()) {
  if (seen.has(script) || !has(script)) return false;
  seen.add(script);
  const text = read(script);
  return /['"`/ ]web\/(?:js|css|assets|fixtures|format|tests|\w+\.html)/.test(text) || [...text.matchAll(/(?:from|import\()\s*'\.\/([\w.-]+)'/g)].some((m) => usesWeb(`scripts/${m[1]}`, seen));
}
// 最上層那個名字真的在 repo 裡；帶萬用字元、變數的看不出是哪個，也算。
const inRepo = (path) => { const top = path.split('/')[0]; return has(top) || /[*?$[%]/.test(top); };
function readsOf(files) {
  const texts = new Map([...files].map(([file, text]) => [file, bare(text)]));
  const out = new Set();
  // repo 裡沒有的（帶 `*`、`$f`、佔位字、後面黏著別的字）一層一層退到找得到的資料夾：讀那底下的哪個檔看不出來。
  const add = (path) => {
    while (path !== '.' && !has(path)) path = posix.dirname(path);
    out.add(/^(?:\.\.?(?:\/.*)?|crates(?:\/[^/]+)?)$/.test(path) ? '.' : path);
  };
  const under = (base, more) => posix.normalize(`${base}/${more.split('{')[0]}`).replace(/\/$/, '');
  const START = String.raw`(?:(?:Path::new|PathBuf::from)\(\s*env!\("CARGO_MANIFEST_DIR"\)\s*\)|(?:std::)?(?:env::)?\bcurrent_dir\(\)(?:\.unwrap\(\)|\.expect\("[^"]*"\)|\?))`;
  const DONE = String.raw`(?:\.unwrap\(\)|\.expect\("[^"]*"\)|\?)`;
  const JOINS = String.raw`((?:\s*\.join\(\s*(?:"[^"]*"|format!\(\s*"[^"]*"\s*\))\s*\)|\s*\.parent\(\)\s*${DONE}|\s*\.(?:to_path_buf|as_path|clone|to_owned)\(\)|\s*\.canonicalize\(\)\s*${DONE})*)`;
  // 接了寫死的字往下走一層，`.parent()` 往上一層。
  const follow = (base, joins) => [...joins.matchAll(/\.parent\(\)|\.expect\("[^"]*"\)|"([^"]*)"/g)].reduce((at, m) => (m[0].startsWith('.expect') ? at : under(at, m[1] ?? '..')), base);
  const fns = []; // [名字, 代表哪裡]；兩個模組可以有同名的
  const taking = []; // 收一個參數、接在後面的：`repo_file("README.md")`
  const once = (list, name, path) => { if (!list.some(([n, p]) => n === name && p === path)) list.push([name, path]); };
  // 從 `text` 裡的一段開頭（`start`，代表 `base`）接出來的每一條路徑；存成變數的往後跟到那個函式結束。
  const chase = (text, start, base) => {
    for (const m of text.matchAll(new RegExp(start + JOINS, 'g'))) {
      const path = follow(base, m[1]);
      const before = text.slice(0, m.index);
      const after = text.slice(m.index + m[0].length);
      const method = /^\s*\.\s*(\w+)/.exec(after)?.[1];
      const [, changing, kept] = before.match(/let (mut )?(\w+)(?:: [\w<>&:]+)? =\s*(?:std::path::)?$/) ?? [];
      const [, fn, arg] = before.match(/fn (\w+)\((?:(\w+): [^)]*)?\) -> PathBuf \{\s*(?:std::path::)?$/) ?? [];
      let scope = after.split(/\n}/)[0];
      if (fn && !arg && !method) { once(fns, fn, path); continue; }
      if (fn && new RegExp(String.raw`^\s*\.join\(${arg}\)\s*$`).test(scope)) { once(taking, fn, path); continue; }
      // 會改的變數之後指到哪、認不得的方法回什麼，都看不出來。
      if (changing || (method && !FINE.has(method))) { add('.'); continue; }
      const inText = /^(?::\?)?\}(\/[^"{]*)/.exec(after)?.[1]; // 寫在字串裡的：`"{top}/web/js"`
      if (inText) { add(under(path, inText)); continue; }
      // 後面還接著變數、或沒有存起來：讀整個那個資料夾。
      const name = String.raw`(?<![./])\b${kept}\b`;
      if (!kept || method || !new RegExp(name).test(scope)) { add(path); continue; }
      const again = new RegExp(String.raw`\blet (?:mut )?${kept}\b[^;]*;`).exec(scope); // 同一個名字又存了別的：之後就不是它了
      if (again) scope = scope.slice(0, again.index) + again[0].replace(/^let (?:mut )?\w+/, '');
      chase(scope, name, path);
    }
  };
  const literal = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  for (const [file, text] of texts) {
    for (const m of text.matchAll(/include_(?:str|bytes)!\(\s*"([^"]+)"/g)) add(under(posix.dirname(file), m[1]));
    const crate = crateOf(file);
    for (const m of text.matchAll(/env!\("CARGO_MANIFEST_DIR"\),\s*"(\/[^"]*)"/g)) add(under(crate, m[1]));
    for (const m of text.matchAll(/"\{\}(\/[^"]+)",\s*env!\("CARGO_MANIFEST_DIR"\)/g)) add(under(crate, m[1]));
    // 字串裡 `../` 往上走的（單獨一條路徑、指令裡的一段都算；接在別的路徑後面的由下面跟）。測試裡拿它當假資料的不少，只認最上層那個名字真的在 repo 裡的。
    for (const m of text.matchAll(/(?<!(?:join|include_str!|include_bytes!|Path::new|PathBuf::from)\(\s*(?:format!\(\s*)?"(?:\.\.\/)*)(?:(?:\.\.\/){2,}|(?<=\}\/)\.\.\/)(\w[^\s"'`\\{;)|&<>,:]*)/g)) if (inRepo(m[1])) add(posix.normalize(m[1]).replace(/\/$/, ''));
    // 叫 git 直接拿某一版的內容，單獨一個參數或夾在指令裡：`HEAD:web/js/app.js`、`:/web/js`。
    for (const m of text.matchAll(/(?:(?<=["'\s]):(?:\(top\)|\/)?|(?<=[\w}~^]):)(\w[^\s"'`\\{;)|&<>,:]*)/g)) if (has(m[1].split('/')[0].replace(/[*?[].*/, ''))) add(posix.normalize(m[1]).replace(/\/$/, ''));
    for (const [, from] of text.matchAll(/(?:Path::new|PathBuf::from)\(\s*"(\.\.?(?:\/[^"]*)?)"\s*\)/g)) {
      chase(text, String.raw`(?:Path::new|PathBuf::from)\(\s*"${literal(from)}"\s*\)`, under(crate, from));
    }
    chase(text, START, crate);
    if (CLIMBS.some((how) => how.test(text))) add('.');
    // 其他寫法（先把 env! 存成字串再拼）認不得。
    const known = new RegExp(String.raw`${START}|env!\("CARGO_MANIFEST_DIR"\),\s*"\/|"\{\}\/[^"]+",\s*env!\("CARGO_MANIFEST_DIR"\)`, 'g');
    if (/env!\(\s*"CARGO_MANIFEST_DIR"/.test(text.replace(known, ''))) add('.');
  }
  // 邊跟邊可能多出新的函式（函式叫函式），陣列會接著跑到。
  for (const [name, base] of fns) for (const text of texts.values()) {
    chase(text, String.raw`(?<!fn )\b${name}\(\)`, base);
// 只寫名字傳出去的（`unwrap_or_else(top)`、`let f = top;`），之後接什麼看不出來。檔裡有同名的變數時，只認傳給方法的那種。
    const same = new RegExp(String.raw`\blet (?:mut )?(?:\([^)]*)?\b${name}\b|\b${name}: `).test(text);
    if (new RegExp(same ? String.raw`\.\w+\(\s*(?:\w+::)*${name}\s*\)` : String.raw`[(,=]\s*(?:\w+::)*${name}\s*[),;]`).test(text)) add(base);
  }
  for (const [name, base] of taking) for (const text of texts.values()) {
    for (const m of text.matchAll(new RegExp(String.raw`(?<!fn )\b${name}\b(?:\(\s*"([^"]*)"(\s*\))?)?`, 'g'))) {
      if (m[2]) chase(text, String.raw`(?<!fn )\b${name}\(\s*"${literal(m[1])}"\s*\)`, under(base, m[1]));
      else add(m[1] ? under(base, m[1]) : base);
    }
  }
  // 拿的是腳本時多半會跑它：它（與它引的）提到網頁檔，就當成也讀網頁檔。
  if ([...out].some((p) => /^scripts\/.*\.(?:mjs|sh)$/.test(p) && has(p) && usesWeb(p))) add('web');
  return [...out];
}

const mentions = (texts, fixture) =>
  [...texts].some((t) => [`fixtures/${fixture}`, `"${fixture}"`, `"${fixture}/`].some((s) => t.includes(s)));

// ---- 只改名單 ----
const TABLES = ['LONG', 'READS_ANYWAY', 'FAST_ONLY', 'SECONDS'];
// 把四張表挖掉：剩下的字，與每張表的內容。少一張就是 null。
function cutTables(text) {
  const tables = {};
  for (const name of TABLES) {
    const head = `\nconst ${name} = {\n`;
    const from = text.indexOf(head);
    const to = text.indexOf('\n};\n', from + head.length - 1);
    if (from < 0 || to < 0) return null;
    tables[name] = text.slice(from + head.length, to + 1);
    text = `${text.slice(0, from + head.length)}${text.slice(to + 1)}`;
  }
  return { rest: text, tables };
}
// 一張表 → 每一列的鍵與內容（一列可以寫好幾行，不含註解）。
function rowsOf(table) {
  const rows = new Map();
  let key = null;
  for (const line of table.split('\n')) {
    const m = /^  (?:(\w+)|'([^']*)'|\[`([^`]*)`\]): /.exec(line);
    if (m) key = m[1] ?? m[2] ?? m[3];
    const words = line.replace(/(^|\s)\/\/.*$/, '').trimEnd();
    if (key !== null && words) rows.set(key, `${rows.get(key) ?? ''}${words}\n`);
  }
  return rows;
}
// 名單的一行只准有字串、已有的常數、展開與註解；有別的就可能是在改做法。
const onlyWords = (line) => {
  const left = line.replace(/`(?:[^`$]|\$\{[A-Z_]+\})*`|'[^'\\]*'/g, '').replace(/(^|\s)\/\/.*$/, '')
    .replace(/\.\.\.(?=[A-Z])/g, '').replace(/\b\w+:/g, '').replace(/\b(?:[A-Z_]+|\d+)\b/g, '');
  return /^[\s[\],:]*$/.test(left);
};
// 理由裡寫到的測試檔名，`cli_*` 這種展開。
const namedIn = (why, tests) => [...why.matchAll(/\w+\*?/g)].flatMap(([w]) => tests.filter((n) => {
  const short = n.split('/')[1];
  return w.endsWith('*') ? short.startsWith(w.slice(0, -1)) : short === w;
}));
// 只改了名單裡的列時，回那幾列講的是哪幾個測試；改到別的地方回 null。
function listRows(was, now, tests) {
  const [a, b] = [cutTables(was), cutTables(now)];
  if (!a || !b || a.rest !== b.rest) return null;
  const about = new Set();
  for (const name of TABLES) {
    const lines = [a, b].map((x) => x.tables[name].split('\n'));
    const changed = [...lines[0].filter((l) => !lines[1].includes(l)), ...lines[1].filter((l) => !lines[0].includes(l))];
    if (!changed.every(onlyWords)) return null;
    const [old, fresh] = [rowsOf(a.tables[name]), rowsOf(b.tables[name])];
    for (const key of new Set([...old.keys(), ...fresh.keys()])) {
      if (old.get(key) === fresh.get(key)) continue;
      if (name === 'FAST_ONLY') namedIn(`${old.get(key) ?? ''}${fresh.get(key) ?? ''}`, tests).forEach((n) => about.add(n));
      else about.add(nameOf(key.split(' ')[0]));
    }
  }
  return about;
}
// checks.sh 只有「哪些檔要看畫面」那一行不同，而且還是一行單引號字串。
const UI_LINE = /^UI='[^']*'$/gm;
const onlyUi = (was, now) => [was, now].every((t) => t.match(UI_LINE)?.length === 1) && was.replace(UI_LINE, '') === now.replace(UI_LINE, '');

// 這次改到的檔裡只改了名單的：檔名 → 講的是哪幾個測試。拿不到舊內容就不算，照改到檢查腳本全跑。
function listOnly(changed, base, tests) {
  const out = new Map();
  for (const file of ['scripts/checks.sh', 'scripts/long-tests.mjs']) {
    if (!base || !changed.includes(file) || !has(file)) continue;
    let was;
    try { was = execFileSync('git', ['show', `${base}:${file}`], { cwd: REPO, encoding: 'utf8', stdio: 'pipe', maxBuffer: 1 << 26 }); } catch { continue; }
    const about = file.endsWith('.sh') ? (onlyUi(was, read(file)) ? new Set() : null) : listRows(was, read(file), tests);
    if (about) out.set(file, about);
  }
  return out;
}

// ---- 挑 ----
// 這次算哪一種（kind）、哪幾個要跑（run）、哪幾個檔讓它全跑（causes，沒有就是空的）。near 是推之前本機跑的那種，alone 是沒有測試對得到的檔。
function pick(changed, base, near) {
  const tests = everyTest();
  const uses = new Map(tests.map((n) => [n, sources(n)]));
  const lists = listOnly(changed, base, tests);
  const fixtureOf = (f) => f.match(/^crates\/[^/]+\/tests\/fixtures\/([^/]+)/)?.[1];
  const nobody = (f) => fixtureOf(f) && !tests.some((n) => mentions(uses.get(n).values(), fixtureOf(f)));
  const causes = changed.filter((f) => (starts(f, ALL) && !lists.has(f)) || nobody(f));

  const reads = new Map();
  const readsBy = (n) => reads.get(n) ?? reads.set(n, readsOf(uses.get(n)).filter((p) => !excuse(n, p))).get(n);
  // 共用模組資料夾裡的其他檔（圖、資料）也算改到那個模組；搬走、刪掉的檔不在 uses 裡，所以看資料夾。
  const inModule = (n, file) => /^crates\/[^/]+\/tests\/[^/]+\//.test(file) && [...uses.get(n).keys()].some((u) => posix.dirname(u) === posix.dirname(file));
  const claims = (n, file) => starts(file, LONG_BY_NAME.get(n) ?? []) || uses.get(n).has(file) || inModule(n, file)
    || !!(fixtureOf(file) && mentions(uses.get(n).values(), fixtureOf(file)));
  const readsIt = (n, file) => readsBy(n).some((p) => p !== '.' && file.startsWith(p)) || (SERVED.test(file) && servesWeb(uses.get(n)) && !excuse(n, '網頁'));
  const about = (n, file) => !!lists.get(file)?.has(n);
  const fast = Object.entries(FAST_ONLY);
  const written = (n, file) => near && fast.some(([p, why]) => file.startsWith(p) && namedIn(why, [n]).length > 0);
  // 核心套件自己的測試都很小：推之前改到它就全部跑，不然只剩認領整個資料夾的那幾支久的。
  const core = (n, file) => near && file.startsWith(CORE) && n.startsWith('foreman-core/');
  const related = (n) => changed.some((f) => claims(n, f) || readsIt(n, f) || about(n, f) || written(n, f) || core(n, f)) || (changed.length > 0 && readsBy(n).includes('.'));
  // 整個資料夾掃一遍的（看寫法合不合規矩、看不出讀哪個檔）不算「有測試驗到這個檔」：不然什麼檔都有人驗。
  const whole = /^(\.|crates(\/[^/]+(\/(src|tests))?)?)$/;
  const seen = (f) => tests.some((n) => claims(n, f) || about(n, f) || written(n, f) || readsBy(n).some((p) => !whole.test(p) && f.startsWith(p)));
  // 測試資料夾裡沒有任何測試用到的（刪掉的、另外編成執行檔的）看不出影響誰。
  const known = (f) => lists.has(f) || (starts(f, KNOWN) && (!/^crates\//.test(f) || seen(f)));
  const small = changed.length > 0 && causes.length === 0 && changed.every(known);
  const kind = small && changed.some((f) => starts(f, WEB_FILES)) ? '只改網頁' : '一般改動';
  // 網頁與 scripts/ 的 .mjs 另有網頁測試在驗。
  const alone = near && !causes.length ? changed.filter((f) => !starts(f, WEB_FILES) && !/^scripts\/.*\.mjs$/.test(f) && !lists.has(f) && !seen(f)) : [];
  const runs = (n) => causes.length > 0 || (small || near ? related(n) : !LONG_BY_NAME.has(n) || changed.some((f) => claims(n, f) || about(n, f)));
  return { kind, causes, alone, tests, run: tests.filter(runs) };
}

// 分成 total 份：由久到短，每次放進目前最輕的那份。同秒數照名字排，每台算出來才會一樣。
function split(run, total) {
  const cost = new Map(Object.entries(SECONDS).map(([k, s]) => [nameOf(k), s]));
  const of = (n) => cost.get(n) ?? USUAL;
  const parts = Array.from({ length: total }, (_, i) => ({ sum: i ? 0 : DOC, names: [] }));
  for (const n of [...run].sort((a, b) => of(b) - of(a) || (a < b ? -1 : 1))) {
    const least = parts.reduce((x, y) => (y.sum < x.sum ? y : x));
    least.names.push(n);
    least.sum += of(n);
  }
  return parts.map((p) => p.names);
}

function problems() {
  const out = [];
  const list = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard'], { cwd: REPO, maxBuffer: 1 << 28 });
  const files = list.toString().split('\0').filter((f) => f && has(f));
  const lost = (p) => p !== '.' && !files.some((f) => f.startsWith(p));
  const excused = new Set();
  const covered = (p, paths) => starts(p, paths) || starts(`${p}/`, paths) || starts(p, ALL);
  // 理由用得到就回 true，順便記下來；用不到的最後會列出來。
  const allowed = (name, p) => {
    const why = excuse(name, p);
    if (why !== undefined) excused.add(`${keyOf(name)} ${p}`);
    return !!why;
  };
  for (const [name, paths] of LONG_BY_NAME) {
    if (!has(fileOf(name))) { out.push(`久的測試清單寫了 ${keyOf(name)}，但沒有 ${fileOf(name)}`); continue; }
    for (const p of paths) if (lost(p)) out.push(`${keyOf(name)} 寫的路徑比不到任何檔：${p}`);
    if (paths.some((p) => SRC.startsWith(p))) out.push(`${keyOf(name)} 認領了整個 ${SRC}：等於每次都跑，改寫到資料夾或檔`);
  }
  for (const name of everyTest()) {
    const [uses, paths] = [sources(name), LONG_BY_NAME.get(name)];
    for (const p of readsOf(uses)) {
      const own = /^crates\/[^/]+\/tests(\/|$)/.test(p); // 自己這邊的測試資料與共用模組另外比，不用寫
      if (own || lost(p) || (paths && covered(p, paths)) || allowed(name, p) || !paths) continue;
      out.push(`${keyOf(name)} 會讀 ${p === '.' ? 'repo 根目錄底下的檔（看不出是哪個，在 READS_ANYWAY 寫 \'' + keyOf(name) + ' .\'）' : p}，但它的路徑沒寫到：加進去，或在 READS_ANYWAY 寫為什麼不用`);
    }
    if (servesWeb(uses)) allowed(name, '網頁');
  }
  for (const [k, why] of Object.entries(READS_ANYWAY)) {
    if (!excused.has(k)) out.push(`READS_ANYWAY 的「${k}」用不到了，拿掉`);
    else if (!why) out.push(`READS_ANYWAY 的「${k}」沒寫理由：改到那個檔時不跑它，要說得出為什麼`);
  }
  for (const [p, why] of Object.entries(FAST_ONLY)) {
    if (lost(p)) out.push(`「只靠快的測試」寫的路徑比不到任何檔：${p}`);
    if (!why) out.push(`「只靠快的測試」的 ${p} 沒寫理由`);
    if (/^(crates(\/[^/]*(\/(s(rc?)?\/?)?)?)?|tables\/?)?$/.test(p)) out.push(`「只靠快的測試」不能寫整個 ${p}：新加的檔就不會有人想過要靠誰驗`);
  }
  for (const k of Object.keys(SECONDS)) if (!has(fileOf(nameOf(k)))) out.push(`秒數表寫了 ${k}，但沒有 ${fileOf(nameOf(k))}`);
  const claimed = [...Object.values(LONG).flat(), ...Object.keys(FAST_ONLY)];
  for (const f of files) {
    if (/^(crates\/[^/]+\/src\/|tables\/)/.test(f) && !starts(f, claimed)) out.push(`沒有久的測試認領：${f}。主要由哪個久的測試驗就加進它的路徑；都不是，加進 FAST_ONLY 並寫靠哪個測試`);
  }
  return out;
}

const few = (files) => `${files.slice(0, 3).join('、')}${files.length > 3 ? `等 ${files.length} 個檔` : ''}`;
function main(mode, args) {
  const opt = {};
  while (args.length) {
    const a = args.shift();
    if (['--base', '--to', '--part'].includes(a) && args.length) opt[a.slice(2)] = args.shift();
    else if (['--kind', '--list'].includes(a)) opt[a.slice(2)] = true;
    else return null;
  }
  const [, part, total] = /^(\d+)\/(\d+)$/.exec(opt.part ?? '1/1')?.map(Number) ?? [];
  if (!['small', 'near'].includes(mode) || !(part >= 1 && part <= total) || !(opt.kind || opt.to)) return null;

  const changed = readFileSync(0).toString().split('\0').filter(Boolean);
  const got = pick(changed, opt.base, mode === 'near');
  if (!opt.base) Object.assign(got, { causes: ['（比不出改了什麼）'], run: got.tests, kind: '一般改動' });
  if (mode === 'near') {
    const why = got.causes.length ? `改到 ${few(got.causes)}`
      : got.alone.length ? `沒有測試對得到 ${few(got.alone)}`
      : got.run.length ? null : '這次的改動對不到任何測試';
    if (why) { console.log(why); return 3; }
  }
  console.log(`這次算：${got.kind}`);
  if (got.causes.length) console.log(opt.base ? `全跑，因為改到 ${few(got.causes)}` : '全跑，因為比不出改了什麼');
  if (opt.kind) return 0;

  const later = got.tests.filter((n) => !got.run.includes(n));
  const mine = split(got.run, total)[part - 1].sort();
  const others = got.run.filter((n) => !mine.includes(n));
  const put = (name, names) => writeFileSync(join(opt.to, name), names.map((n) => `${n}\n`).join(''));
  put('skip', mode === 'near' ? [] : later);
  put('elsewhere', mode === 'near' ? later : others);
  console.log(mode === 'near' ? `後端測試跑有關的 ${got.run.length} 個，其他 ${later.length} 個由 GitHub 那輪跑` : `後端測試跑 ${got.run.length} 個、留給大檢查 ${later.length} 個`);
  if (total > 1) console.log(`這是第 ${part} 份（共 ${total} 份）：跑其中 ${mine.length} 個，另外 ${others.length} 個在別份`);
  if (opt.list) {
    console.log(`會跑的後端測試：${mine.join('、')}`);
    console.log(`這裡不跑的後端測試：${[...others, ...later].sort().join('、')}`);
  }
  return 0;
}

if (process.argv[2] === '--problems') {
  const found = problems();
  for (const line of found) console.log(line);
  process.exitCode = found.length ? 1 : 0;
} else {
  const code = main(process.argv[2], process.argv.slice(3));
  if (code === null) console.error(`不認得的參數：${process.argv.slice(2).join(' ')}`);
  process.exitCode = code ?? 2;
}
