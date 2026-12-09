// 讀資料。現在讀 web/fixtures/ 的假資料，控制程式接上網頁後端那一關改成抓後端整包，回傳的形狀不變：
//   {transport: 'up'|'down', now: 毫秒, snapshot: 一包首頁資料或 null, error: null | {kind: 'missing'|'unreachable', name}}
// 網頁程式裡只有這支能讀真的時鐘；畫面算「等多久」一律用這裡回的 now。

const DEFAULT = 'normal';

async function getJson(path) {
  const res = await fetch(path, { cache: 'no-store' });
  if (!res.ok) throw new Error(`${path}：${res.status}`);
  return res.json();
}

export function scenarioOf(search) {
  return new URLSearchParams(search).get('f') || DEFAULT;
}

// 這頁打開時拿到的第一包的網頁版本碼；之後每包拿來比，不同就提示重新整理。
let firstWebVersion;

export function webVersionChanged(snapshot) {
  if (!snapshot || typeof snapshot.web_version !== 'string') return false;
  if (firstWebVersion === undefined) firstWebVersion = snapshot.web_version;
  return snapshot.web_version !== firstWebVersion;
}

export async function load(search) {
  const name = scenarioOf(search);
  const down = (kind) => ({ transport: 'down', now: Date.now(), snapshot: null, error: { kind, name } });
  let names;
  try {
    names = await getJson('fixtures/index.json');
  } catch {
    return down('unreachable');
  }
  if (!Array.isArray(names) || !names.includes(name)) return down('missing');
  let fx;
  try {
    fx = await getJson(`fixtures/${name}.json`);
  } catch {
    return down('unreachable');
  }
  return { transport: fx.transport === 'up' ? 'up' : 'down', now: fx.now, snapshot: fx.snapshot ?? null, error: null };
}
