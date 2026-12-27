// 亂來一輪測試用的假 GitHub：吃 `gh api` 的參數、回它的長相。分支與提交是真的（本機的光禿 repo），PR 讀寫控制程式的假 GitHub
// 那個狀態檔（crates/foreman/src/github/fake.rs），issue、留言、發布放在 `more`。
// 讀的回應照 2026-12-22 唯讀查練習 repo 的真長相；寫的照 GitHub 官方文件編，真的對不對要靠合併後的試跑發現。
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { REPO, REPO_ID } from '../../../scripts/redteam-gate.mjs';

const ENV = { ...process.env, GIT_CONFIG_GLOBAL: '/dev/null', GIT_CONFIG_NOSYSTEM: '1' };
export const git = (dir, args, input) => execFileSync('git', ['-c', 'user.name=測試', '-c', 'user.email=t@example.com', '-c', 'init.defaultBranch=main', '-c', 'core.hooksPath=/dev/null', ...args], { cwd: dir, env: ENV, input, stdio: ['pipe', 'pipe', 'pipe'] }).toString().trim();

// 一個光禿 repo 加一份推過第一顆的資料夾。
export function makeRepo(dir, files) {
  const [hub, user] = [join(dir, 'hub.git'), join(dir, 'user')];
  for (const d of [hub, user]) mkdirSync(d, { recursive: true });
  git(hub, ['init', '-q', '--bare']);
  git(user, ['init', '-q']);
  git(user, ['config', 'user.name', '測試']);
  git(user, ['config', 'user.email', 't@example.com']);
  for (const [name, text] of Object.entries(files)) {
    mkdirSync(join(user, name, '..'), { recursive: true });
    writeFileSync(join(user, name), text, { mode: name.endsWith('.sh') ? 0o755 : 0o644 });
  }
  git(user, ['add', '-A']);
  git(user, ['commit', '-q', '-m', '第一顆']);
  git(user, ['remote', 'add', 'origin', hub]);
  git(user, ['push', '-q', 'origin', 'main']);
  return { hub, user };
}

export function fakeGh({ hub, state = null, page = 100 }) {
  const me = {
    repo: { id: REPO_ID, full_name: REPO, private: false, allow_auto_merge: false },
    prs: [], more: { issues: [], comments: [], releases: [] },
    writes: [], // 會改東西的呼叫，照順序
    trouble: () => null, // 測試塞錯誤用：(方法, 路徑) → 錯誤字或 null
  };
  const load = () => (state ? (existsSync(state) ? JSON.parse(readFileSync(state, 'utf8')) : { prs: [] }) : { prs: me.prs });
  const save = (s) => state && writeFileSync(state, JSON.stringify(s));
  const g = (...a) => git(hub, a);
  const refs = (at) => g('for-each-ref', '--format=%(refname) %(objectname)', at).split('\n').filter(Boolean).map((l) => l.replace(at, '').split(' '));
  const oid = (ref) => {
    try {
      return g('rev-parse', '--verify', '-q', ref);
    } catch {
      return null;
    }
  };
  const said = (id) => me.more.comments.filter((c) => c.on === id);
  const node = (x) => ({ number: x.number, title: x.title, body: x.body, state: x.state, comments: { totalCount: said(x.number).length, nodes: said(x.number).map((c) => ({ databaseId: c.id, body: c.body })) } });
  const landed = (n) => g('log', '--format=%H %s', 'main').split('\n').find((l) => l.endsWith(`(#${n})`))?.split(' ')[0];
  // PR 的 `from` 是從哪個 repo 開的，沒寫是練習 repo 自己，`null` 是那個 fork 刪掉了。
  // 還沒合時 `merge_commit_sha` 放的是試合的那顆，不是空的。
  const rest = (x) => ({ merged: x.state === 'MERGED', merge_commit_sha: x.state === 'MERGED' ? landed(x.number) : 'f'.repeat(40),  number: x.number, title: x.title, body: x.body, state: x.state === 'OPEN' ? 'open' : 'closed', ...(x.head_ref ? { head: { ref: x.head_ref, repo: x.from === null ? null : { full_name: x.from ?? REPO } } } : {}) });
  const Missing = class extends Error {};
  const need = (v) => {
    if (v === undefined || v === null) throw new Missing();
    return v;
  };

  function graphql(vars) {
    const all = {
      b: refs('refs/heads/').map(([name, id]) => ({ name, target: { oid: id } })), t: refs('refs/tags/').map(([name, id]) => ({ name, target: { oid: id } })),
      p: load().prs.map((p) => ({ ...node(p), headRefName: p.head_ref, reviews: { totalCount: 0 } })), i: me.more.issues.map(node),
      r: me.more.releases.map((r) => ({ databaseId: r.id, tagName: r.tag_name, name: r.name, description: r.body })),
    };
    const part = (k) => {
      const from = Number(vars[k] ?? 0);
      const nodes = all[k].slice(from, from + page);
      return { nodes, pageInfo: { hasNextPage: from + page < all[k].length, endCursor: nodes.length ? String(from + nodes.length) : null } };
    };
    return { data: { repository: { branches: part('b'), tags: part('t'), prs: part('p'), issues: part('i'), releases: part('r') } } };
  }

  function act(method, path, body) {
    if (path === '') return me.repo;
    const at = (re) => re.exec(path)?.slice(1).map(decodeURIComponent);
    let m;
    if ((m = at(/^git\/refs?\/(heads|tags)\/(.+)$/))) {
      const ref = `refs/${m[0]}/${m[1]}`;
      const now = need(oid(ref));
      if (method === 'DELETE') g('update-ref', '-d', ref);
      if (method === 'PATCH') {
        if (body.force !== false || g('merge-base', now, body.sha) !== now) throw new Error('Update is not a fast forward (HTTP 422)');
        g('update-ref', ref, body.sha, now);
      }
      return { ref, object: { sha: method === 'PATCH' ? body.sha : now } };
    }
    if (path === 'git/refs') return g('update-ref', body.ref, body.sha), {};
    if (path === 'git/commits') return { sha: git(hub, ['commit-tree', body.tree, ...body.parents.flatMap((p) => ['-p', p]), '-m', body.message]) };
    if (path === 'git/trees') {
      const blob = git(hub, ['hash-object', '-w', '--stdin'], body.tree[0].content);
      return { sha: git(hub, ['mktree'], `${g('ls-tree', body.base_tree)}\n100644 blob ${blob}\t${body.tree[0].path}\n`) };
    }
    if ((m = at(/^git\/commits\/(\w+)$/))) return { sha: m[0], tree: { sha: need(oid(`${m[0]}^{tree}`)) } };
    if ((m = at(/^compare\/(\w+)\.\.\.(\w+)$/))) {
      const count = (range) => g('rev-list', '--reverse', range).split('\n').filter(Boolean);
      const [more, less] = [count(`${m[0]}..${m[1]}`), count(`${m[1]}..${m[0]}`)];
      return { status: more.length && less.length ? 'diverged' : more.length ? 'ahead' : less.length ? 'behind' : 'identical', ahead_by: more.length, commits: more.map((sha) => ({ sha })) };
    }
    if ((m = at(/^commits\/(\w+)$/))) return { sha: m[0], commit: { message: g('log', '-1', '--format=%B', m[0]) }, files: [{ filename: '', changes: 1, patch: g('show', '--format=', m[0]) }] };
    if ((m = at(/^commits\/(\w+)\/pulls$/))) {
      const n = Number(/\(#(\d+)\)$/.exec(g('log', '-1', '--format=%s', m[0]))?.[1]);
      return load().prs.filter((p) => p.number === n).map(rest);
    }
    if ((m = at(/^pulls\/(\d+)$/))) {
      const s = load();
      const p = need(s.prs.find((x) => x.number === Number(m[0])));
      if (method === 'PATCH') {
        Object.assign(p, body, body.state ? { state: body.state === 'open' ? 'OPEN' : 'CLOSED' } : {});
        save(s);
      }
      return rest(p);
    }
    const [list, id] = (m = at(/^issues\/comments\/(\d+)$/)) ? ['comments', m[0]] : (m = at(/^(issues|releases)\/(\d+)$/)) ? m : [];
    if (!list) throw new Error(`假 GitHub 不演 ${path}（HTTP 400）`);
    const x = need(me.more[list].find((y) => String(y.id ?? y.number) === id));
    if (method === 'DELETE') me.more[list] = me.more[list].filter((y) => y !== x);
    if (method === 'PATCH') Object.assign(x, body, body.state ? { state: body.state === 'open' ? 'OPEN' : 'CLOSED' } : {});
    return list === 'issues' ? rest(x) : { ...x, issue_url: `https://api.github.com/repos/${REPO}/issues/${x.on}` };
  }

  me.run = async (args, input) => {
    const [, ...a] = args;
    const method = a[0] === '-X' ? a[1] : 'GET';
    const path = a[0] === '-X' ? a[2] : a[0];
    const short = path.replace(`repos/${REPO}`, '').replace(/^\//, '');
    if (method !== 'GET') me.writes.push(`${method} ${short}`);
    try {
      const bad = me.trouble(method, short);
      if (bad) throw new Error(bad);
      const vars = Object.fromEntries(a.filter((_, i) => a[i - 1] === '-f').map((v) => [v.slice(0, v.indexOf('=')), v.slice(v.indexOf('=') + 1)]));
      const got = path === 'graphql' ? graphql(vars) : act(method, short, input ? JSON.parse(input) : null);
      return { code: 0, stdout: method === 'DELETE' ? '' : JSON.stringify(got), stderr: '' };
    } catch (e) {
      return { code: 1, stdout: '', stderr: e instanceof Missing ? 'gh: Not Found (HTTP 404)' : `gh: ${e.message}` };
    }
  };
  return me;
}
