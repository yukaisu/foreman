// 亂來一輪會用到的埠現在是誰在聽（README「亂來一輪」）。只讀 /proc，不動任何程式、不叫外部指令。
import { readFileSync, readdirSync, readlinkSync } from 'node:fs';
import { basename } from 'node:path';

const quiet = (f, no = '') => {
  try {
    return f();
  } catch {
    return no;
  }
};
const read = (path) => quiet(() => readFileSync(path, 'utf8'));

// 開機到現在幾秒。跟程式的起始時間同一個算法，調時鐘不影響。
export const uptime = () => Number(readFileSync('/proc/uptime', 'utf8').split(' ')[0]);
const TICKS = 100; // /proc 給的起始時間一秒幾格，Linux 對外固定是 100

const sockets = (port) => ['tcp', 'tcp6'].flatMap((f) => read(`/proc/net/${f}`).split('\n').slice(1).map((l) => l.trim().split(/\s+/)))
  .filter((x) => x[3] === '0A' && parseInt(x[1].split(':')[1], 16) === port).map((x) => ({ uid: Number(x[7]), link: `socket:[${x[9]}]` }));
const holders = (link) => readdirSync('/proc').filter((p) => /^\d+$/.test(p) && quiet(() => readdirSync(`/proc/${p}/fd`), []).some((n) => quiet(() => readlinkSync(`/proc/${p}/fd/${n}`)) === link)).map(Number);

// 這支與它的父程式，一路到最上面；中途查不到就停在那裡。
function chainOf(pid) {
  const all = [];
  for (let p = pid; p > 0; ) {
    const stat = read(`/proc/${p}/stat`);
    if (!stat) break;
    const rest = stat.slice(stat.lastIndexOf(')') + 2).split(' ');
    all.push({ name: stat.slice(stat.indexOf('(') + 1, stat.lastIndexOf(')')), line: read(`/proc/${p}/cmdline`).replaceAll('\0', ' ').trim(), up: Number(rest[19]) / TICKS });
    p = Number(rest[1]);
  }
  return all;
}

// 替別人起程式的：由它們起的看不出是誰託的。少了哪個就補在這裡。
const LAUNCHERS = /^(systemd|init|tmux|screen|cron|atd|sshd|dockerd|containerd)/;
const CLAUDE_LAUNCHERS = /^\S*claude (daemon run|bg-)/; // 短名字跟一般對話一樣，要看指令列

// 在聽的那支是誰的：own 測試環境的、other 別人的、unsure 認不出。先看是不是測試環境的，再看是不是別人的。
export function whose({ uid, me, mine = false, group = '', texts = [], chain = [] }, { homes, units, up }) {
  if (uid !== me) return uid === 0 ? 'unsure' : 'other'; // root：容器會用它占埠，而 AI 起得了容器
  if (mine) return 'other'; // 跑清單的這支自己開的
  if (units.some((u) => group.includes(`/${u}`)) || texts.some((t) => homes.some((h) => t.includes(h)))) return 'own';
  const old = chain.findIndex((p) => p.up < up); // 第一支整輪開始前就在跑的
  if (old === 0) return 'other';
  return old < 0 || LAUNCHERS.test(chain[old].name) || CLAUDE_LAUNCHERS.test(chain[old].line) ? 'unsure' : 'other';
}

// 沒人聽回 null，不然回 { whose, name }。好幾支一起聽時取最該管的。
export function whoListens(port, at) {
  const me = process.getuid();
  const look = () => sockets(port).flatMap(({ uid, link }) => {
    if (uid !== me) return [{ whose: whose({ uid, me }, at), name: `帳號 ${uid} 的程式` }];
    const pids = holders(link);
    if (!pids.length) return [{ whose: 'unsure', name: '看不出是哪支程式', lost: true }];
    return pids.map((pid) => {
      const chain = chainOf(pid);
      const texts = [read(`/proc/${pid}/environ`), read(`/proc/${pid}/cmdline`), quiet(() => readlinkSync(`/proc/${pid}/cwd`))];
      return { whose: whose({ uid, me, mine: pid === process.pid, group: read(`/proc/${pid}/cgroup`), texts, chain }, at), name: `${basename(texts[1].split('\0')[0]) || chain[0]?.name || '？'}，行程 ${pid}` };
    });
  });
  let all = look();
  if (all.some((x) => x.lost)) all = look(); // 可能剛好在換手，再看一次
  const got = ['own', 'unsure', 'other'].map((w) => all.find((x) => x.whose === w)).find(Boolean);
  return got ? { whose: got.whose, name: got.name } : null;
}
