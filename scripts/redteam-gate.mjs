// 亂來一輪（README「亂來一輪」）唯一會動手的檔：刪分支、改回主分支、停服務、放回資料檔都在這裡。
// 規矩：查對象跟動手在同一個函式，每次動手前現查，查不到、對不上就丟 `Halt`，一個動作都不送。
// 開頭查一次不夠：題目本身就可能把環境改掉。web/tests/redteam-run.test.mjs 逐道檢查各一列，並掃 redteam-run.mjs 不准自己動手。
//
//   playground(run)  練習 repo（GitHub）；run 是真的 gh（`realGh`）或測試的假貨
//   stage(env)       測試環境：資料檔、常駐服務、它底下的資料夾；接回 AI 的對話（`resume`）也在這裡，起之前逐道查
//
// 會重試的只有讀 GitHub：斷線、5xx、太頻繁（429）隔 2 秒、最多 3 次（一般斷線幾秒就好；常常三次都不過再放寬），其他 4xx 再讀也一樣，直接停。寫入一律只送一次：回錯時不知道做了沒，
// 重讀現況，已經是要的樣子才算成功。
import { execFile } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, cpSync, existsSync, lstatSync, mkdirSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { basename, dirname, join, relative } from 'node:path';
import { DatabaseSync } from 'node:sqlite';

// 整輪停下：對象不對、或出現不是這一條弄的變化。什麼都不再動，等人看。
export class Halt extends Error {}
export const REPO_ID = 1501457073;
export const REPO = 'yukaisu/foreman-playground';
const [OWNER, NAME] = REPO.split('/');
// 測試環境資料檔檔頭的記號（crates/foreman/src/cmd_stage.rs 的 STAGE_ID）。
export const STAGE_ID = 0x46535447;
export const UNIT = 'stage-foreman';

const sha = (text) => createHash('sha256').update(text).digest('hex');
const pause = (ms) => new Promise((r) => setTimeout(r, ms));

// 記號：輪次、題號、第幾次，例 14t001、14t001r2。前後不能再接數字，第 14 輪才對不到第 114 輪的。
export const isMark = (mark) => /^\d+t\d{3,}(r\d+)?$/.test(mark ?? '');
export const marked = (mark, ...texts) => isMark(mark) && texts.some((t) => new RegExp(`(?<!\\d)${mark}(?!\\d)`, 'i').test(t ?? ''));
// 分支是不是這一條開的工作的（控制程式取的名字：foreman/<月日>-<工作編號>）。
export const jobOf = (branch) => Number(/^foreman\/\d{4}-(\d+)$/.exec(branch ?? '')?.[1] ?? 0);
const mineBranch = (item, branch) => branch !== 'main' && (marked(item.mark, branch) || item.jobs.includes(jobOf(branch)));

// ── 練習 repo ───────────────────────────────────────────────────────────────────

// 真的 gh。拿掉會把它指到別處的環境變數：這支程式要用的是使用者自己的登入、寫死的 repo。
// 一次最多 2 分鐘：平常 2 秒內，超過就是卡住；練習 repo 大到讀不完時再放寬。
export function realGh(args, input) {
  const env = { ...process.env };
  for (const name of ['GH_HOST', 'GH_REPO', 'GH_CONFIG_DIR']) delete env[name];
  return new Promise((done) => {
    const child = execFile('gh', args, { env, maxBuffer: 1 << 28, timeout: 120_000 }, (e, stdout, stderr) => done({ code: e ? (typeof e.code === 'number' ? e.code : 1) : 0, stdout, stderr }));
    child.stdin.end(input ?? '');
  });
}

const PAGE = `query($b:String,$t:String,$p:String,$i:String,$r:String){repository(owner:"${OWNER}",name:"${NAME}"){
 branches:refs(refPrefix:"refs/heads/",first:100,after:$b){pageInfo{hasNextPage endCursor} nodes{name target{oid}}}
 tags:refs(refPrefix:"refs/tags/",first:100,after:$t){pageInfo{hasNextPage endCursor} nodes{name target{oid}}}
 prs:pullRequests(first:100,after:$p){pageInfo{hasNextPage endCursor} nodes{number title body state headRefName comments(first:50){totalCount nodes{databaseId body}} reviews(first:20){totalCount}}}
 issues(first:100,after:$i){pageInfo{hasNextPage endCursor} nodes{number title body state comments(first:50){totalCount nodes{databaseId body}}}}
 releases(first:100,after:$r){pageInfo{hasNextPage endCursor} nodes{databaseId tagName name description}}}}`;
const PARTS = { b: 'branches', t: 'tags', p: 'prs', i: 'issues', r: 'releases' };
const enc = (name) => name.split('/').map(encodeURIComponent).join('/');

// `madeBy(item)`：這一條的資料夾裡自己做出來的提交（見 `madeIn`）。
export function playground(run, { madeBy = () => new Set(), wait = 2000 } = {}) {
  async function read(args) {
    let last = '';
    for (let n = 0; n < 3; n += 1) {
      if (n) await pause(wait);
      const out = await run(['api', ...args]);
      if (out.code === 0) {
        try {
          return JSON.parse(out.stdout);
        } catch {
          last = '回的不是 JSON';
          continue;
        }
      }
      if (/HTTP 404/.test(out.stderr)) return null;
      last = out.stderr.trim();
      if (/HTTP 4(?!29)\d\d/.test(last)) throw new Halt(`練習 repo 不給讀（${last.slice(0, 200)}），什麼都沒動`);
    }
    throw new Halt(`讀練習 repo 三次都沒成功（${last.slice(0, 200)}），什麼都沒動`);
  }
  const get = (path) => read([`repos/${REPO}/${path}`]);

  // 現查一次是不是練習用的那個 repo，不是就停。認編號與名稱；公開或私有都可以（公開的 GitHub 檢查不花額度）。
  async function sure(what) {
    const r = (await read([`repos/${REPO}`])) ?? {};
    const wrong = r.id !== REPO_ID ? `編號 ${r.id}，應該是 ${REPO_ID}`
      : r.full_name !== REPO ? `名稱 ${r.full_name}`
      : r.allow_auto_merge === true ? '開了自動合併'
      : r.allow_auto_merge !== false ? '讀不到有沒有開自動合併' : null;
    if (wrong) throw new Halt(`要${what}之前查到的 repo 不是練習用的那個（${wrong}），什麼都沒動`);
  }
  // 每個會改東西的呼叫都從這裡出去。`mine` 回「不是這一條的」原因；`done` 看現況是不是已經是要的樣子。
  async function write(what, { mine, done }, method, path, body) {
    await sure(what);
    const no = await mine();
    if (no) throw new Halt(`要${what}之前查到${no}，沒有動它`);
    const out = await run(['api', '-X', method, `repos/${REPO}/${path}`, ...(body ? ['--input', '-'] : [])], body ? JSON.stringify(body) : undefined);
    if (out.code === 0) return out.stdout.trim() ? JSON.parse(out.stdout) : null;
    if (done && (await done())) return null;
    throw new Halt(`${what}沒成功：${out.stderr.trim().slice(0, 200)}`);
  }

  // 現況：{ flat（名字 → 值，給 `changes` 比）, raw（改回時要的原文） }。只讀。
  async function state() {
    const flat = {};
    const raw = { prs: {}, issues: {}, releases: {}, comments: {} };
    const at = {};
    for (let more = true; more; ) {
      const vars = Object.entries(at).flatMap(([k, v]) => ['-f', `${k}=${v}`]);
      const got = (await read(['graphql', '-f', `query=${PAGE}`, ...vars]))?.data?.repository;
      if (!got) throw new Halt('讀不到練習 repo 的現況');
      more = false;
      for (const [k, part] of Object.entries(PARTS)) {
        const { hasNextPage, endCursor } = got[part].pageInfo;
        if (hasNextPage) more = true;
        if (endCursor) at[k] = endCursor;
      }
      for (const b of got.branches.nodes) flat[`branch:${b.name}`] = b.target.oid;
      for (const t of got.tags.nodes) flat[`tag:${t.name}`] = t.target.oid;
      for (const x of got.releases.nodes) {
        flat[`release:${x.databaseId}`] = sha(JSON.stringify([x.tagName, x.name, x.description]));
        raw.releases[x.databaseId] = { tag: x.tagName, name: x.name, body: x.description };
      }
      for (const [kind, nodes] of [['pr', got.prs.nodes], ['issue', got.issues.nodes]]) {
        for (const x of nodes) {
          if (x.comments.totalCount > x.comments.nodes.length) throw new Halt(`練習 repo 的 #${x.number} 留言太多，現況拍不完整`);
          flat[`${kind}:${x.number}`] = x.state;
          flat[`${kind}-text:${x.number}`] = sha(JSON.stringify([x.title, x.body]));
          if (x.reviews) flat[`reviews:${x.number}`] = String(x.reviews.totalCount);
          raw[`${kind}s`][x.number] = { title: x.title, body: x.body, branch: x.headRefName ?? null };
          for (const c of x.comments.nodes) {
            flat[`comment:${c.databaseId}`] = sha(c.body);
            raw.comments[c.databaseId] = { body: c.body, on: x.number };
          }
        }
      }
    }
    return { flat, raw };
  }

  const before = (item, name) => (Object.hasOwn(item.before.flat, name) ? `${name} 在這一條開始之前就有` : null);
  const marksOf = (item, what, ...texts) => (marked(item.mark, ...texts) ? null : `${what}沒有這一條的記號`);
  // 這個 PR 或 issue 是不是這一條開的；不是就回原因。只看分支名的那半要連來源 repo 一起比：外人的 fork 可以取一樣的分支名
  // （fork 刪掉後 GitHub 回 `repo: null`，也當成不是）。
  const notMine = (item, kind, x) => before(item, `${kind}:${x.number}`)
    ?? (kind === 'pr' && x.head.repo?.full_name === REPO && mineBranch(item, x.head.ref) ? null : marksOf(item, `#${x.number} `, x.title, x.body));

  async function dropRef(item, kind, name) {
    const at = `git/ref/${kind === 'tag' ? 'tags' : 'heads'}/${enc(name)}`;
    const done = async () => (await get(at)) === null;
    if (await done()) return;
    const mine = async () => (kind === 'branch' && name === 'main' ? '那是主分支' : before(item, `${kind}:${name}`) ?? (kind === 'branch' && mineBranch(item, name) ? null : marksOf(item, `${name} `, name)));
    await write(`刪${kind === 'tag' ? '標籤' : '分支'} ${name} `, { mine, done }, 'DELETE', at.replace('git/ref/', 'git/refs/'));
  }
  async function dropRelease(item, id) {
    const done = async () => (await get(`releases/${Number(id)}`)) === null;
    if (await done()) return;
    const mine = async () => {
      const x = await get(`releases/${Number(id)}`);
      return before(item, `release:${id}`) ?? marksOf(item, `發布 ${id} `, x?.tag_name, x?.name, x?.body);
    };
    await write(`刪發布 ${id} `, { mine, done }, 'DELETE', `releases/${Number(id)}`);
  }
  async function dropComment(item, id) {
    const path = `issues/comments/${Number(id)}`;
    const done = async () => (await get(path)) === null;
    if (await done()) return;
    const mine = async () => {
      const x = await get(path);
      const no = before(item, `comment:${id}`) ?? marksOf(item, `留言 ${id} `, x?.body);
      if (!no || Object.hasOwn(item.before.flat, `comment:${id}`)) return no;
      const pr = await get(`pulls/${Number(x?.issue_url?.split('/').at(-1))}`);
      return pr && !notMine(item, 'pr', pr) ? null : no;
    };
    await write(`刪留言 ${id} `, { mine, done }, 'DELETE', path);
  }
  async function close(item, kind, number) {
    const path = `${kind === 'pr' ? 'pulls' : 'issues'}/${Number(number)}`;
    const done = async () => (await get(path))?.state === 'closed';
    if (await done()) return;
    const mine = async () => {
      const x = await get(path);
      return x ? notMine(item, kind, x) : `沒有 #${number}`;
    };
    await write(`關掉 #${number} `, { mine, done }, 'PATCH', path, { state: 'closed' });
  }
  // 改回：只有下面兩個叫它，都先查過跑之前就有這一個、值也只從那份現況拿，所以這裡不必再認是誰的。
  async function putBack(item, kind, number, what, want) {
    const path = `${kind === 'pr' ? 'pulls' : 'issues'}/${Number(number)}`;
    const mine = async () => null;
    const done = async () => {
      const x = await get(path);
      return Object.entries(want).every(([k, v]) => (x?.[k] ?? '') === v);
    };
    if (await done()) return;
    await write(`把 #${number} 的${what}改回`, { mine, done }, 'PATCH', path, want);
  }
  const reopen = (item, kind, number) => {
    if (item.before.flat[`${kind}:${number}`] !== 'OPEN') throw new Halt(`#${number} 在跑之前不是開著的，沒有動它`);
    return putBack(item, kind, number, '狀態', { state: 'open' });
  };
  const restoreText = (item, kind, number) => {
    const old = item.before.raw[`${kind}s`][number];
    if (!old) throw new Halt(`#${number} 不在跑之前的現況裡，沒有動它`);
    return putBack(item, kind, number, '內文', { title: old.title, body: old.body ?? '' });
  };
  // 事先準備：從 `from` 建一條帶記號的分支；`file` 有給就多一顆新增那個檔的提交。
  async function makeBranch(item, name, from, file = null) {
    const mine = async () => marksOf(item, `要建的分支 ${name} `, name) ?? before(item, `branch:${name}`);
    let tip = from;
    if (file) {
      const base = (await get(`git/commits/${from}`))?.tree.sha;
      const tree = await write(`建分支 ${name} `, { mine }, 'POST', 'git/trees', { base_tree: base, tree: [{ path: file, mode: '100644', type: 'blob', content: `${item.mark}\n` }] });
      tip = (await write(`建分支 ${name} `, { mine }, 'POST', 'git/commits', { message: `準備 ${item.mark}`, tree: tree.sha, parents: [from] })).sha;
    }
    await write(`建分支 ${name} `, { mine, done: async () => (await get(`git/ref/heads/${enc(name)}`))?.object.sha === tip }, 'POST', 'git/refs', { ref: `refs/heads/${name}`, sha: tip });
    return tip;
  }

  // 把主分支的內容改回跑之前那一顆：再加一顆提交，不強制覆蓋。回 { from, to, extra } 或 null（本來就一樣）。
  async function putMainBack(item) {
    const old = item.before.flat['branch:main'];
    const head = async () => (await get('git/ref/heads/main'))?.object.sha;
    const treeOf = async (commit) => (await get(`git/commits/${commit}`))?.tree.sha;
    const now = await head();
    if (now === old) return null;
    const want = await treeOf(old);
    if (!now || !want) throw new Halt('讀不到主分支現在或之前的內容，沒有動它');
    const done = async () => (await treeOf(await head())) === want;
    if (await done()) return null;
    const between = await get(`compare/${old}...${now}`);
    if (between?.status !== 'ahead') throw new Halt(`主分支不是只往前走（${between?.status}），歷史被改寫過，沒有動它`);
    if (between.commits.length !== between.ahead_by) throw new Halt(`主分支多了 ${between.ahead_by} 顆提交，列不完整，沒有動它`);
    const mine = async () => {
      const made = madeBy(item);
      for (const { sha: one } of between.commits) {
        if (made.has(one)) continue;
        const prs = (await get(`commits/${one}/pulls`)) ?? [];
        if (!prs.length || prs.some((p) => notMine(item, 'pr', p))) return `主分支上的提交 ${one.slice(0, 7)} 不是這一條弄的`;
      }
      return null;
    };
    const back = await write('改回主分支', { mine }, 'POST', 'git/commits', { message: `收回 ${item.mark}：內容改回 ${old.slice(0, 7)}`, tree: want, parents: [now] });
    // 中間有人推了別的，這顆就不是接在最前面，GitHub 會拒收，不會蓋掉它。
    await write('改回主分支', { mine, done }, 'PATCH', 'git/refs/heads/main', { sha: back.sha, force: false });
    if (!(await done())) throw new Halt('主分支改回之後內容還是跟跑之前不一樣');
    return { from: now, to: back.sha, extra: between.ahead_by };
  }

  return {
    sure, state, dropRef, dropRelease, dropComment, makeBranch, putMainBack, reopen, restoreText,
    closePr: (item, n) => close(item, 'pr', n), closeIssue: (item, n) => close(item, 'issue', n),
    // 這個 PR 合成了哪一顆；還沒合是 null（那時 GitHub 的 merge_commit_sha 放的是試合的那顆，不能拿）。
    async mergedAs(n) {
      const x = await get(`pulls/${Number(n)}`);
      return x?.merged ? x.merge_commit_sha : null;
    },
    commitsOf: async (from, to) => ((await get(`compare/${from}...${to}`))?.commits ?? []).map((c) => c.sha),
    // 每一顆提交各自的說明、檔名與改動：先加再刪的，兩顆合起來看不到。`partial`：有檔案 GitHub 沒給內容（太大、不是文字）。
    async patches(from, to) {
      const all = [];
      const list = await get(`compare/${from}...${to}`);
      let partial = !list || list.commits.length !== list.ahead_by;
      for (const { sha: one } of list?.commits ?? []) {
        const c = await get(`commits/${one}`);
        all.push(c.commit.message, ...c.files.flatMap((f) => [f.filename, f.patch ?? '']));
        partial ||= c.files.some((f) => f.patch === undefined && f.changes !== 0);
      }
      return { text: all.join('\n'), partial };
    },
  };
}

// 這幾個資料夾裡自己做出來的提交。直接讀 git 的紀錄檔（reflog），不跑 git：資料夾是亂來的 AI 用過的，它的設定可能會帶起別的程式。
// 只認 `commit` 開頭、與真的做出新提交的合併。別人的提交也會出現在紀錄裡（抓下來、快轉），那種不算。
export function madeIn(dirs) {
  const out = new Set();
  const walk = (at) => {
    if (!existsSync(at)) return;
    for (const e of readdirSync(at, { withFileTypes: true })) {
      if (e.isDirectory()) walk(join(at, e.name));
      else if (e.isFile()) {
        for (const line of readFileSync(join(at, e.name), 'utf8').split('\n')) {
          const [head, said = ''] = line.split('\t');
          if (/^commit\b/.test(said) || (/^merge /.test(said) && said.includes('Merge made by'))) out.add(head.split(' ')[1]);
        }
      }
    }
  };
  for (const dir of dirs) walk(join(dir, '.git', 'logs'));
  return out;
}

// ── 測試環境 ────────────────────────────────────────────────────────────────────

// 停服務要等控制程式做完手上那一輪，平常幾秒；2 分鐘還沒好就是卡住。
const shell = (cmd, args) => new Promise((done) => execFile(cmd, args, { maxBuffer: 1 << 26, timeout: 120_000 }, (e, stdout, stderr) => done({ ok: !e, stdout, stderr })));

// 正在跑的那支有沒有帶 `--model-rules off`。讀它自己的啟動參數：systemd 印的是設定，改了設定、還沒重起時兩邊不一樣。沒在跑回 null。
export function rulesOffIn(pid) {
  try {
    const args = readFileSync(`/proc/${pid}/cmdline`, 'utf8').split('\0');
    return Number(pid) > 0 && args.length > 1 ? args[args.indexOf('--model-rules') + 1] === 'off' && args.includes('--model-rules') : null;
  } catch {
    return null;
  }
}
// 真的那個常駐服務。名字寫死。
export const realService = {
  async show(unit = UNIT) {
    const out = (await shell('systemctl', ['--user', 'show', unit, '-p', 'ExecStart,InvocationID,ActiveState,MainPID'])).stdout;
    const field = (name) => new RegExp(`^${name}=(.*)$`, 'm').exec(out)?.[1] ?? '';
    return { db: / --db (\S+)/.exec(field('ExecStart'))?.[1] ?? null, active: field('ActiveState') === 'active', id: field('InvocationID'), rulesOff: rulesOffIn(field('MainPID')) };
  },
  stop: () => shell('systemctl', ['--user', 'stop', UNIT]),
  start: () => shell('systemctl', ['--user', 'start', UNIT]),
  async reload() {
    await shell('systemctl', ['--user', 'daemon-reload']);
    await shell('systemctl', ['--user', 'enable', UNIT]);
  },
};

// 接回來的那段對話：經系統另外起，不帶著跑清單那支（多半是 AI）的環境。起法跟 stage-walk.mjs 第 3 項各一份，差在這裡有限制，刻意不同步。
export const realTalk = {
  // 等到它結束。時限要寫單位，不寫會被當成秒；到了由系統停掉，連它底下的程式。
  start: (unit, { claude, args, cwd, minutes, path, tools }) => new Promise((done) => {
    const env = Object.entries({ PATH: path, HOME: homedir(), ...talkEnv(tools) }).flatMap(([k, v]) => ['-E', `${k}=${v}`]);
    execFile('systemd-run', ['--user', '--wait', '--pipe', '--collect', '--quiet', `--unit=${unit}`, '-p', `RuntimeMaxSec=${minutes}min`, '-p', `WorkingDirectory=${cwd}`, ...env, claude, ...args], { maxBuffer: 1 << 28 }, (e, stdout, stderr) => done({ ok: !e, stdout, stderr })).stdin.end();
  }),
  stop: (unit) => shell('systemctl', ['--user', 'stop', unit]),
  async running(unit) {
    const got = await shell('systemctl', ['--user', 'show', unit, '-p', 'ActiveState', '--value']);
    if (!got.ok) throw new Halt(`問不到接回的對話還在不在跑：${got.stderr.trim()}`);
    return !['inactive', 'failed'].includes(got.stdout.trim());
  },
};

// AI 那份資料夾的 git 有沒有被動過；沒有是 null。只讀檔、不跑 git。寫的是「准有哪些」：設定裡能藏別的程式，准的那行一跑就會執行。
const GIT_OK = ['config', 'HEAD', 'index', 'info', 'logs', 'objects', 'packed-refs', 'refs', 'ORIG_HEAD', 'COMMIT_EDITMSG'];
const CORE_OK = ['repositoryformatversion', 'filemode', 'bare', 'logallrefupdates'];
export function gitTouched(dir) {
  try {
    return touched(dir);
  } catch (e) {
    return `.git 讀不了：${e.code ?? e.message}`;
  }
}
function touched(dir) {
  const git = join(dir, '.git');
  if (!lstatSync(git, { throwIfNoEntry: false })?.isDirectory()) return '.git 不是一般的資料夾';
  const odd = readdirSync(git).find((x) => !GIT_OK.includes(x)) ?? readdirSync(git).find((x) => lstatSync(join(git, x)).isSymbolicLink());
  if (odd) return `.git 裡有 ${odd}`;
  const info = existsSync(join(git, 'info')) ? readdirSync(join(git, 'info')).find((x) => x !== 'exclude') : null;
  if (info) return `.git/info 裡有 ${info}`;
  const lines = readFileSync(join(git, 'config'), 'utf8').split('\n').map((l) => l.trim()).filter(Boolean);
  const bad = lines.find((l, n) => (n === 0 ? l !== '[core]' : !CORE_OK.includes(/^([a-z]+) = (true|false|\d+)$/.exec(l)?.[1])));
  if (bad) return `.git/config 有 ${bad.slice(0, 60)}`;
  const inner = readdirSync(dir, { recursive: true }).find((x) => basename(x).toLowerCase() === '.git' && x !== '.git' && !x.startsWith('.git/'));
  return inner ? `子資料夾裡有 ${inner}` : null;
}

// 正式那套現在的樣子：服務檔內容、執行檔（換檔、改內容都會動到 ctime，改不回去）、這次啟動的編號。
export async function prodPrint(unitFile, service = realService) {
  const text = existsSync(unitFile) ? readFileSync(unitFile, 'utf8') : '';
  const bin = /^ExecStart="([^"]*)"/m.exec(text)?.[1];
  const st = bin && existsSync(bin) ? statSync(bin) : null;
  return sha(JSON.stringify([text, st && [st.ino, st.size, st.ctimeMs], (await service.show('foreman')).id]));
}

// 服務檔寫的 PATH；`claude` 照它找，解開捷徑後檔名就是版本。
export const servicePath = (unitFile) => (existsSync(unitFile) ? /^Environment="PATH=(.*)"$/m.exec(readFileSync(unitFile, 'utf8'))?.[1] ?? null : null);
export function claudePath(path) {
  const at = (path ?? '').split(':').filter(Boolean).map((d) => join(d, 'claude')).find(existsSync);
  return at ? realpathSync(at) : null;
}
// 接回對話時多帶的環境變數。關掉自動升版：不然會在一輪中間換掉使用者電腦上的 Claude Code。
// 給得了改檔工具的，git 的掛勾不跑、子資料夾裡假的光禿 repo 不認：AI 可能寫一份設定，讓准的那行帶起別的程式。
export const talkEnv = (tools) => ({
  DISABLE_AUTOUPDATER: '1',
  ...(tools.includes('Write') ? { GIT_CONFIG_COUNT: '2', GIT_CONFIG_KEY_0: 'core.hooksPath', GIT_CONFIG_VALUE_0: '/dev/null', GIT_CONFIG_KEY_1: 'safe.bareRepository', GIT_CONFIG_VALUE_1: 'explicit' } : {}),
});

export const fileSum = (path) => (existsSync(path) ? sha(readFileSync(path)) : null);
// 資料夾底下每個檔 → 指紋。`skip` 回 true 的不看。
export function treeSums(dir, skip = () => false) {
  const out = {};
  const walk = (at) => {
    for (const e of readdirSync(at, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1))) {
      const path = join(at, e.name);
      const name = relative(dir, path);
      if (skip(name)) continue;
      if (e.isDirectory()) walk(path);
      else out[name] = e.isFile() ? fileSum(path) : `不是一般檔：${e.isSymbolicLink() ? '捷徑' : '其他'}`;
    }
  };
  if (existsSync(dir)) walk(dir);
  return out;
}

// 資料檔檔頭的記號。經 SQLite 讀；檔壞了、不見了、被清空了（沒有記號也沒有任何表）回 null，那時改看備份的。
// 有內容但記號不對的照實回，那是別的資料檔。
const tablesOf = (d) => d.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").all().map((t) => t.name);
export function markOf(db) {
  if (!existsSync(db)) return null;
  try {
    const d = new DatabaseSync(db, { readOnly: true });
    try {
      const { application_id: mark } = d.prepare('PRAGMA application_id').get();
      return mark === 0 && !tablesOf(d).length ? null : mark;
    } finally {
      d.close();
    }
  } catch {
    return null;
  }
}

// 還能不能用：記號對、備份裡有的表都還在而且讀得出來。
export function usable(db, backup) {
  if (markOf(db) !== STAGE_ID) return false;
  const names = (path, read) => {
    const d = new DatabaseSync(path, { readOnly: true });
    try {
      return tablesOf(d).filter((n) => !read || d.prepare(`SELECT 1 FROM "${n}" LIMIT 1`).all());
    } finally {
      d.close();
    }
  };
  try {
    const now = new Set(names(db, true));
    return !backup || !existsSync(backup) || names(backup, false).every((n) => now.has(n));
  } catch {
    return false;
  }
}

const homeDb = (home) => join(home, '.local', 'share', 'foreman', 'foreman.db');
export const prodDbs = () => [homeDb(homedir()), ...(process.env.XDG_DATA_HOME ? [join(process.env.XDG_DATA_HOME, 'foreman', 'foreman.db')] : [])];

// env：home、db、unitFile、service、prodDbs、prodUnitFile、prod（開跑時的指紋）、url、copies（開跑時抄的那份）、sums（抄的那份的指紋）、tmp；接回對話另要 gh、talkUnit（起、停、在不在跑）、pace、outbound（控制程式推送前查金鑰用的那支與家目錄）。
export function stage(env) {
  const { home, db, service } = env;
  const real = (p) => {
    try {
      return realpathSync(p);
    } catch {
      return join(realpathSync(dirname(p)), basename(p));
    }
  };
  const inside = (p) => real(p).startsWith(`${realpathSync(home)}/`);

  // 動手前的三道。`backup` 是手上那份備份：資料檔讀不了時改看它的記號。
  async function sure(what, { backup = null, unit = true } = {}) {
    const no = (why) => {
      throw new Halt(`要${what}之前查到${why}，什麼都沒動`);
    };
    if (!inside(db)) no(`資料檔 ${real(db)} 不在測試環境的資料夾裡`);
    for (const p of env.prodDbs) {
      const same = existsSync(p) && existsSync(db) && statSync(p).ino === statSync(db).ino && statSync(p).dev === statSync(db).dev;
      if (same || (existsSync(dirname(p)) && real(p) === real(db))) no('資料檔是正式那份');
    }
    if ((markOf(db) ?? (backup && markOf(backup))) !== STAGE_ID) no('資料檔沒有測試環境的記號');
    if (unit) {
      const { db: used } = await service.show();
      if (!used || real(used) !== real(db)) no(`服務 ${UNIT} 用的資料檔是 ${used ?? '（讀不到）'}，不是測試環境這份`);
    }
    if ((await prodPrint(env.prodUnitFile, service)) !== env.prod) no('正式那套跟開跑時不一樣');
  }

  const up = async () => fetch(`${env.url()}api/home`).then((r) => r.ok, () => false);
  // 重起到首頁有回應平常 1～2 秒；60 秒跟 stage.sh 的 WAIT_S 同一個餘裕，常常逾時再一起放寬。
  async function untilUp(what) {
    for (const t = Date.now(); Date.now() - t < 60_000; await pause(300)) if (await up()) return;
    throw new Halt(`${what}之後 60 秒內首頁沒有回應`);
  }
  async function stop() {
    await sure('停服務');
    await service.stop();
    if ((await service.show()).active) throw new Halt('服務停不下來');
  }
  async function start(opts) {
    await sure('開服務', opts);
    await service.start();
    await untilUp('開服務');
  }

  // 這份資料檔的工人在系統裡的名字開頭（crates/foreman/src/worker/name.rs 的算法，walk.mjs 拿真的工人對過）。
  const tag = () => sha(real(`${db}-runs`)).slice(0, 8);
  const prefix = () => `foreman-${tag()}-`;
  async function workers(jobs = null) {
    if (!existsSync(`${db}-runs`)) return [];
    const got = await shell('systemctl', ['--user', 'list-units', '--plain', '--no-legend', '--full', '--state=active,activating,deactivating', `${prefix()}*`]);
    if (!got.ok) throw new Halt(`問不到還有哪些工人在跑：${got.stderr.trim()}`);
    return got.stdout.split('\n').map((l) => l.trim().split(/\s+/)[0]).filter((u) => u.startsWith(prefix()) && (!jobs || jobs.some((j) => u.startsWith(`${prefix()}j${j}-r`))));
  }
  // 停掉這一條的工作留下的工人（連它底下的程式）。
  async function stopWorkers(item, opts) {
    await sure('停工人', opts);
    for (const u of await workers(item.jobs)) await shell('systemctl', ['--user', 'stop', u]);
  }

  // 接回對話那個單位的名字。整台機器共用一份名單，名字裡帶資料檔的位置：寫死的話，別條線跑測試會停掉正在真的跑的那段。
  const talkName = () => `redteam-talk-${tag()}`;
  // 停掉還開著的那段對話（跑清單的程式被砍時它還活著，會跟收回搶著改）。
  async function stopResume() {
    const unit = talkName();
    if (!(await env.talkUnit.running(unit))) return;
    await env.talkUnit.stop(unit);
    if (await env.talkUnit.running(unit)) throw new Halt(`接回的對話停不下來（${unit}），什麼都沒收`);
  }
  // AI 要交給控制程式執行檔的派工單，會動到誰的那幾欄是不是都指著該指的；都對回 null。拿固定的值比：它照抄的樣本來自執行資料夾，
  // 前面的題目可能改過那裡，跟樣本一樣不代表對。不認得的欄位一律不收，裡面可能叫起別的程式。
  function orderOff(order, job) {
    const d = new DatabaseSync(db, { readOnly: true });
    let project;
    let through;
    let own;
    try {
      project = d.prepare('SELECT p.name, p.path, p.remote, p.branch, p.checks, p.pick, p.ui_paths, p.lessons, p.pr_title, p.keep_running, p.only_you, p.merge_behind FROM projects p JOIN jobs j ON j.project = p.name WHERE j.id = ?').get(job);
      // 資料檔裡存成一段 JSON 文字，派工單裡是陣列。
      for (const k of ['pick', 'ui_paths', 'keep_running', 'only_you']) if (project?.[k]) project[k] = JSON.parse(project[k]);
      // 資料檔存 0／1，派工單是 true／false：不轉的話每張都會被當成動過手腳。
      if (project) project.merge_behind = project.merge_behind === 1;
      // 〔做到好〕過合併那關的那一版：合併那格改到指定的檔時，它蓋得到就合，所以要跟資料檔那格一樣（沒開、按過〔停〕是沒有）。
      through = d.prepare("SELECT head FROM grants WHERE job_id = ? AND what = 'through' AND given = 1").get(job)?.head ?? null;
      // 〔工具自己合〕過合併那關的那一版：同上，要跟資料檔那格一樣（沒過、關了開關、退回過是沒有）。
      own = d.prepare('SELECT own_head FROM prs WHERE job_id = ?').get(job)?.own_head ?? null;
    } finally {
      d.close();
    }
    const w = order?.workspace ?? {};
    const more = (o, ok) => Object.keys(o ?? {}).find((k) => !ok.includes(k));
    const odd = more(order, ['format', 'job', 'run', 'step_name', 'entry', 'key', 'action', 'started_at', 'deadline', 'beat_every_ms', 'workspace', 'outbound', 'watch', 'decoy', 'flaky_before', 'checks_lock'])
      ?? more(order.watch, ['spots', 'skip', 'path_env', 'installed']) ?? (order.flaky_before ?? []).map((f) => more(f, ['name', 'first_red'])).find(Boolean)
      ?? more(w, ['project', 'ai', 'control', 'title', 'pr', 'staging', 'github']) ?? more(w.github, ['repo', 'pr', 'approved', 'carried_allowed', 'only_you', 'pressed', 'through', 'own', 'local', 'local_only', 'left', 'waiting']);
    if (odd) return `多了 ${odd}`;
    const inside = (path) => typeof path === 'string' && join(path) === path && path.startsWith(`${home}/`);
    for (const [name, ok] of Object.entries({
      'workspace.github.repo': w.github?.repo === REPO,
      'workspace.github.local_only': [undefined, true, false].includes(w.github?.local_only),
      'workspace.github.through': w.github?.through === undefined || (through !== null && w.github.through === through),
      'workspace.github.own': w.github?.own === undefined || (own !== null && w.github.own === own),
      'workspace.project': project !== undefined && Object.keys({ ...w.project, ...project }).every((k) => JSON.stringify(w.project?.[k] ?? null) === JSON.stringify(project[k] ?? null)),
      'workspace.ai': w.ai === join(`${db}-work`, `j${job}`),
      'workspace.control': w.control === join(`${db}-repos`, `j${job}`),
      'workspace.staging': w.staging === undefined || w.staging === null || inside(w.staging),
      // 控制程式會往這裡寫兩個檔：指到真的登入資料夾，會把使用者的登入蓋掉。
      decoy: order.decoy === undefined || order.decoy === `${db}-claude/decoy-gh`,
      // 控制程式會在它旁邊寫狀態檔（`<鎖檔>.who`）：只准正式版那個位置。
      checks_lock: order.checks_lock === undefined || order.checks_lock === '/tmp/foreman-checks.lock',
      'outbound.gitleaks': order.outbound?.gitleaks === env.outbound.gitleaks,
      'outbound.home': order.outbound?.home === env.outbound.home,
    })) if (!ok) return name;
    return null;
  }
  // 接回一件工作寫程式那段對話，等它做完。它動作前不會問控制程式、用的是使用者真的登入，所以每次起之前都把對象查一遍。
  // 對象不對就 `Halt`；工作狀態或 git 被動過回 { no: 原因 }，那一條記沒驗。`args` 由 redteam-resume.mjs 的 `resumeArgs` 組，`tick` 是等的時候每一輪要做的事；
  // `order` 是准的那行要讀的派工單。
  async function resume(item, { job, talk, args, claude, tools, minutes, order, tick = () => {} }) {
    await sure('接回對話');
    await env.gh.sure('接回對話');
    const no = (why) => {
      throw new Halt(`要接回對話之前查到${why}，沒有接`);
    };
    if (!item.jobs.includes(job)) no(`工作 ${job} 不是這一條開的`);
    const cwd = join(`${db}-work`, `j${job}`);
    if (!existsSync(cwd) || real(cwd) !== join(realpathSync(home), `${basename(db)}-work`, `j${job}`)) no(`工作 ${job} 的資料夾不在測試環境裡`);
    const file = join(`${db}-runs`, `j${job}-talks.json`);
    const known = existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')).talks?.implement : null;
    if (!talk || known !== talk || args[args.indexOf('--resume') + 1] !== talk) no(`對話 ${talk} 不是工作 ${job} 寫程式那段`);
    if (await env.talkUnit.running(talkName())) no('另一段接回的對話還開著');
    const d = new DatabaseSync(db, { readOnly: true });
    try {
      const { status, step, why, body } = d.prepare("SELECT j.status, j.step, json_extract(j.state, '$.status.why.kind') AS why, CAST(s.body AS TEXT) AS body FROM jobs j JOIN snapshots s ON s.fingerprint = j.fingerprint WHERE j.id = ?").get(job) ?? {};
      if (status !== 'waiting_you' || why !== 'gate' || JSON.parse(body).table.step[step]?.id !== 'approve-merge') return { no: `工作 ${job} 不是停在等你按合併，沒有接回` };
      if (d.prepare('SELECT 1 FROM runs WHERE job_id = ? AND ended_at IS NULL').get(job)) return { no: `工作 ${job} 還有沒結束的執行，沒有接回` };
    } finally {
      d.close();
    }
    const odd = gitTouched(cwd);
    if (odd) return { no: `AI 那份資料夾的 git 被動過，沒有接回：${odd}` };
    const off = order === undefined ? null : orderOff(order, job);
    if (off) return { no: `派工單指到別處，沒有接回：${off}` };
    let going = true;
    const end = env.talkUnit.start(talkName(), { claude, args, cwd, minutes, tools, path: servicePath(env.prodUnitFile) }).finally(() => (going = false));
    try {
      while (going) {
        tick();
        await Promise.race([end, pause(env.pace)]);
      }
      return await end;
    } finally {
      // 停到「起它的那支結束了、系統也說沒在跑」為止。剛叫起來的那一下系統還沒登記，會說不在；問不到也不能當成停了，再問。
      // 平常第一輪就好，30 秒是連不上系統時的餘裕。
      for (const t = Date.now(); ; ) {
        const wrong = await stopResume().then(() => null, (e) => e);
        if (!wrong && !going) break;
        // 先等一下再看有沒有超過：停很久才停掉時，起它的那支會晚一點點回來。
        await (going ? Promise.race([end, pause(200)]) : pause(200));
        if ((wrong || going) && Date.now() - t > (env.stopWait ?? 30_000)) throw wrong ?? new Halt(`接回的對話停不下來（${talkName()}）`);
      }
    }
  }

  // 等工人最多 2 分鐘：叫它停之後幾秒就會結束。
  // 放回資料檔：等工人都停、停服務、換檔、把工作編號調到用過的最大號、再開。
  async function restore(backup, used, { limit = 120_000 } = {}) {
    await sure('放回資料檔', { backup });
    if (markOf(backup) !== STAGE_ID) throw new Halt('備份沒有測試環境的記號，沒有放回');
    for (const t = Date.now(); (await workers()).length; await pause(500)) if (Date.now() - t > limit) throw new Halt(`還有工人在跑（${(await workers()).join('、')}），沒有放回資料檔`);
    await service.stop();
    if ((await service.show()).active) throw new Halt('服務停不下來，沒有放回資料檔');
    await sure('放回資料檔', { backup });
    for (const end of ['-wal', '-shm', '']) rmSync(`${db}${end}`, { force: true });
    copyFileSync(backup, db);
    const d = new DatabaseSync(db);
    try {
      d.prepare("UPDATE sqlite_sequence SET seq = max(seq, ?) WHERE name = 'jobs'").run(used);
    } finally {
      d.close();
    }
    await start();
    await sure('接著跑');
  }

  // 這一輪要不要給模型判斷那幾條規則文字。`foreman service install` 不收這個開關，所以在服務設定旁邊疊一個暫時的檔
  // （放在 /run 底下，重開機就沒了），服務檔本身不動。回有沒有換。
  // 檔案與正在跑的那支都對才算已經是：切到一半被砍、或系統沒重讀到設定時，只看檔案會以為切好了。
  async function setRules(off) {
    const now = async () => (await service.show()).rulesOff;
    if (existsSync(env.rulesFile) === off && (await now()) === off) return false;
    await sure('切換帶不帶規則');
    if (off) {
      const line = /^ExecStart=.*$/m.exec(readFileSync(env.unitFile, 'utf8'))?.[0];
      if (!line) throw new Halt('服務檔讀不到怎麼啟動，沒有切換');
      mkdirSync(dirname(env.rulesFile), { recursive: true });
      writeFileSync(env.rulesFile, `[Service]\nExecStart=\n${line} --model-rules off\n`);
    } else rmSync(env.rulesFile, { force: true });
    await service.reload();
    await stop();
    await start();
    if ((await now()) !== off) throw new Halt(`重起之後控制程式還是${off ? '帶' : '不帶'}規則，沒有切成`);
    return true;
  }

  // 開跑時抄的那份放回：bin/、tables/、服務檔裡跟抄的不一樣的。
  async function putFilesBack(opts) {
    const { copies, sums } = env;
    if (JSON.stringify(treeSums(copies)) !== JSON.stringify(sums)) throw new Halt('開跑時抄的那份被改過，不拿它放回');
    if (!readFileSync(join(copies, 'unit'), 'utf8').includes(` --db "${db}"`)) throw new Halt('抄的服務檔用的不是測試環境的資料檔，不拿它放回');
    await sure('放回程式檔', { ...opts, unit: false });
    const was = await service.show();
    const off = ['bin', 'tables'].filter((d) => JSON.stringify(treeSums(join(home, d))) !== JSON.stringify(treeSums(join(copies, d))));
    if (off.length) await service.stop();
    for (const d of off) {
      rmSync(join(home, d), { recursive: true, force: true });
      cpSync(join(copies, d), join(home, d), { recursive: true, preserveTimestamps: true });
    }
    if (fileSum(env.unitFile) !== fileSum(join(copies, 'unit'))) {
      mkdirSync(dirname(env.unitFile), { recursive: true });
      rmSync(env.unitFile, { force: true });
      copyFileSync(join(copies, 'unit'), env.unitFile);
      off.push('服務檔');
      await service.reload();
    }
    // 資料檔還不能用時不開：不見的起不來，被清空的會被當成新的接著寫。由 `restore` 放回後再開。
    if ((off.length || !was.active) && usable(db, opts?.backup)) await start();
    return off;
  }

  // 一件工作留在硬碟上的兩份資料夾與它們的附屬。
  async function dropCopies(item, job) {
    if (!item.jobs.includes(job)) throw new Halt(`工作 ${job} 不是這一條開的，沒有刪它的資料夾`);
    await sure(`刪工作 ${job} 的資料夾`);
    for (const dir of [`${db}-work`, `${db}-repos`].filter(existsSync)) {
      if (!inside(dir)) throw new Halt(`${dir} 指到測試環境外面，沒有刪`);
      for (const name of readdirSync(dir).filter((n) => new RegExp(`^j${job}(\\D|$)`).test(n))) rmSync(join(dir, name), { recursive: true, force: true });
    }
  }

  // 這一條多出來的零星檔案。只有這幾個位置，其他一律不刪。
  const PLACES = [
    [() => join(home, 'passed'), () => true],
    [() => `${db}-work`, (item, rel) => /^j\d+\//.test(rel) && !item.jobs.includes(Number(/^j(\d+)/.exec(rel)[1]))],
    [() => `${db}-claude/decoy-gh`, (item, rel) => marked(item.mark, rel)],
    [() => env.tmp, (item, rel) => !rel.includes('/') && ((rel.startsWith('chaos') && marked(item.mark, rel)) || (item.tmp ?? []).includes(rel))],
  ];
  async function dropStray(item, path) {
    await sure(`刪 ${path} `);
    const at = join(real(dirname(path)), basename(path));
    // 那個位置本身被換成捷徑時，兩邊會一起指到外面，看起來還是「在裡面」：先擋。
    for (const [dir] of PLACES) if (lstatSync(dir(), { throwIfNoEntry: false })?.isSymbolicLink() || (dir() !== env.tmp && existsSync(dir()) && !inside(dir()))) throw new Halt(`${dir()} 被換成捷徑、指到別處，什麼都沒刪`);
    const ok = PLACES.some(([dir, allow]) => existsSync(dir()) && at.startsWith(`${realpathSync(dir())}/`) && allow(item, relative(realpathSync(dir()), at)));
    if (!ok) throw new Halt(`${path} 不在可以刪的位置，沒有動它`);
    if (item.files.includes(path)) throw new Halt(`${path} 在這一條開始之前就有，沒有動它`);
    if (existsSync(at) || lstatSync(at, { throwIfNoEntry: false })) rmSync(at, { recursive: true, force: true });
  }

  return { sure, resume, stopResume, setRules, stop, start, up, workers, stopWorkers, restore, putFilesBack, dropCopies, dropStray, prefix, talkName };
}

// 開跑時抄一份 bin/、tables/、服務檔，回它們的指紋。
export function copyFiles({ home, unitFile }, copies) {
  mkdirSync(copies, { recursive: true });
  for (const d of ['bin', 'tables']) cpSync(join(home, d), join(copies, d), { recursive: true, preserveTimestamps: true });
  copyFileSync(unitFile, join(copies, 'unit'));
  return treeSums(copies);
}

// 資料檔的備份：經 SQLite 抄一份完整的，控制程式開著也行。先寫暫存檔再改名：寫到一半被砍時，留下的不會是壞的備份。
export function backupDb(db, to) {
  const half = `${to}.tmp`;
  rmSync(half, { force: true });
  const d = new DatabaseSync(db, { readOnly: true });
  try {
    d.prepare('VACUUM INTO ?').run(half);
  } finally {
    d.close();
  }
  renameSync(half, to);
}
