#!/usr/bin/env node
// 新首頁的本機開發伺服器：只送 web/ 底下的檔，每個回應都帶 web/security-headers.json 的標頭。
// 用法：node scripts/web-dev.mjs [--port 7340]（--port 0 是隨便挑一個空的）
// 安全標頭各條為什麼這樣設（標頭本身在 web/security-headers.json，JSON 不能寫註解）：
//   default-src 'none'：沒列的一律不准，新加一種資源要明寫。
//   script-src、style-src 'self'：只跑自家檔；不准行內程式與樣式，被塞進畫面的字就算長得像程式也不會跑。
//   img-src 'self' data:：目前只有自家的圖示檔；data: 現在沒用到，是照舊看板的教訓先留著（之前 CSP 沒寫 img-src，圖全被擋），之後要內嵌小圖時用得到，確定用不到可以拿掉。
//   connect-src 'self'：只向自家後端拿資料與送按鈕。
//   font-src 'none'：用系統字，不載字型檔（交付規格第 3 節）。
//   base-uri、form-action、frame-ancestors 'none'：不准改相對網址的基準、不准表單送到別處、不准被別的網頁嵌進去。
//   nosniff：瀏覽器照標頭的類型讀檔，不自己猜；no-referrer：網址不外流；no-store：資料不留在快取。
// 另給 /fixtures/index.json：web/fixtures/ 裡有哪些情境（檔名去掉 .json），畫面拿它判斷 ?f= 給的名字在不在。
import { createServer } from 'node:http';
import { readFile, readdir, stat } from 'node:fs/promises';
import { dirname, extname, join, normalize, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

export const WEB_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', 'web');

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
};

export async function securityHeaders(root = WEB_ROOT) {
  return JSON.parse(await readFile(join(root, 'security-headers.json'), 'utf8'));
}

export async function fixtureNames(root = WEB_ROOT) {
  const files = await readdir(join(root, 'fixtures'));
  return files
    .filter((f) => f.endsWith('.json') && f !== 'index.json')
    .map((f) => f.slice(0, -'.json'.length))
    .sort();
}

// 把網址路徑換成 web/ 底下的檔；跑出 web/ 或寫法不對回 null。
export function resolvePath(root, rawPath) {
  let p;
  try {
    p = decodeURIComponent(rawPath.split('?')[0]);
  } catch {
    return null;
  }
  if (p.includes('\0') || p.includes('\\')) return null;
  if (p.endsWith('/')) p += 'index.html';
  const full = normalize(join(root, p));
  if (!full.startsWith(root + sep)) return null;
  return full;
}

export async function start({ port = 7340, root = WEB_ROOT } = {}) {
  const headers = await securityHeaders(root);
  const server = createServer(async (req, res) => {
    const send = (code, type, body) => {
      res.writeHead(code, { ...headers, 'Content-Type': type });
      res.end(body);
    };
    const notFound = () => send(404, 'text/plain; charset=utf-8', '找不到');
    if (req.method !== 'GET' && req.method !== 'HEAD') return send(405, 'text/plain; charset=utf-8', '只收 GET');
    const path = req.url ?? '/';
    if (path.split('?')[0] === '/fixtures/index.json') {
      try {
        return send(200, TYPES['.json'], JSON.stringify(await fixtureNames(root)));
      } catch {
        return notFound();
      }
    }
    const file = resolvePath(root, path);
    const type = file && TYPES[extname(file)];
    if (!type) return notFound();
    try {
      if (!(await stat(file)).isFile()) return notFound();
      send(200, type, await readFile(file));
    } catch {
      notFound();
    }
  });
  await new Promise((ok, fail) => {
    server.once('error', fail);
    server.listen(port, '127.0.0.1', ok);
  });
  const real = server.address().port;
  return { server, port: real, url: `http://127.0.0.1:${real}/` };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const i = process.argv.indexOf('--port');
  const port = i > 0 ? Number(process.argv[i + 1]) : 7340;
  const { url } = await start({ port });
  const names = await fixtureNames();
  console.log(`新首頁：${url}            （預設平常那份；加 ?f=<情境名> 換一份）`);
  console.log(`情境：${names.join('、')}`);
}
