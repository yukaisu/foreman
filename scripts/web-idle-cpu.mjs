#!/usr/bin/env node
// 開著新首頁、什麼都沒變時，控制程式用掉多少處理器：先量 2 分鐘不開網頁的當對照，再用無頭瀏覽器開著首頁量 --minutes 分鐘。
// 只算控制程式自己（/proc/<pid>/stat 的使用者＋系統時間，前後相減除以經過的秒數），不含瀏覽器。
// 開著時超過一顆處理器的 2% 就結束碼 1（舊的看板網頁每 2 秒問一次，開著就一直吃半顆，這條線要把它拿掉）。
//
//   node scripts/web-idle-cpu.mjs --foreman target/debug/foreman --minutes 10
//
// CI 不跑它：要真瀏覽器、一跑十幾分鐘，又會被同一台機器上別的程式干擾。改到通知、網頁後端或首頁會定時做的事
// （重拿整包、換時間的字）的那條線，標可合併前在本機跑一次，把數字寫進 PR 的驗證。
import { readFile } from 'node:fs/promises';
import { execFileSync } from 'node:child_process';
import { loadPlaywright, startForeman } from './web-check.mjs';

const LIMIT = 2; // 一顆處理器的百分之幾
const QUIET_MINUTES = 2;

const arg = (name) => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : undefined;
};
const bin = arg('--foreman');
const minutes = Number(arg('--minutes') ?? 10);
if (!bin || !(minutes > 0)) {
  console.error('用法：node scripts/web-idle-cpu.mjs --foreman <執行檔> [--minutes 10]');
  process.exit(2);
}
const TICKS = Number(execFileSync('getconf', ['CLK_TCK'], { encoding: 'utf8' }));

// 到現在為止用掉的處理器秒數。行程名可能有空白，從最後一個 ) 後面數：使用者時間是第 14 欄、系統時間第 15 欄。
async function used(pid) {
  const stat = await readFile(`/proc/${pid}/stat`, 'utf8');
  const rest = stat.slice(stat.lastIndexOf(')') + 2).split(' ');
  return (Number(rest[11]) + Number(rest[12])) / TICKS;
}
async function percent(pid, mins) {
  const [cpu, at] = [await used(pid), performance.now()];
  await new Promise((ok) => setTimeout(ok, mins * 60_000));
  return (100 * ((await used(pid)) - cpu)) / ((performance.now() - at) / 1000);
}

const f = await startForeman(bin);
let open;
try {
  const quiet = await percent(f.child.pid, QUIET_MINUTES);
  console.log(`沒開網頁 ${QUIET_MINUTES} 分鐘：平均 ${quiet.toFixed(2)}%`);
  const { chromium } = await loadPlaywright();
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({ viewport: { width: 1000, height: 900 } });
    await page.goto(f.url, { waitUntil: 'load' });
    await page.waitForSelector('body[data-ready="yes"]');
    open = await percent(f.child.pid, minutes);
  } finally {
    await browser.close();
  }
} finally {
  await f.stop();
}
console.log(`開著網頁 ${minutes} 分鐘：平均 ${open.toFixed(2)}%（上限 ${LIMIT}%）`);
process.exit(open <= LIMIT ? 0 : 1);
