// 畫面句子怎麼組：日期、幾分鐘前、停用原因、系統橫條。
// 假的部分：snap() 手寫一包只有頁頂用到的欄位；最後一個測試另讀 web/fixtures/ 四份真的假資料。
// 守不到：句子放上畫面的樣子（web-check 守）、讀資料與網頁版本碼怎麼比（source.test.mjs 守）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { ago, dayLabel, sysLines, whyText } from '../js/text.js';

const TZ = 'Asia/Taipei';
const MIN = 60000;
const NOW = 1796781600000; // 假資料的「現在」：2026-12-09（三）台北時間

function snap(over = {}) {
  return {
    at: NOW,
    paired: true,
    buttons_open: true,
    buttons_off_raw: null,
    buttons: { B01: { can: true } },
    web_version: 'w1',
    upgrade_raw: null,
    health: [],
    ...over,
  };
}
const view = (over = {}) => ({ transport: 'up', now: NOW, snapshot: snap(), error: null, versionChanged: false, ...over });
const kinds = (v) => sysLines(v).map((l) => l.kind);

test('日期照台北時間寫成 12/9（三），不跟機器的時區跑', () => {
  assert.equal(dayLabel(NOW, TZ), '12/9（三）');
  // 台北 12/10 00:30 ＝ UTC 12/9 16:30：用 UTC 算會寫成 12/9
  assert.equal(dayLabel(Date.UTC(2026, 11, 9, 16, 30), TZ), '12/10（四）');
  assert.equal(dayLabel(Date.UTC(2026, 11, 13, 4), TZ), '12/13（日）');
});

test('幾分鐘前：分鐘、小時、天，晚於現在的給 0 分鐘', () => {
  assert.equal(ago(NOW - 3 * MIN, NOW), '3 分鐘前');
  assert.equal(ago(NOW - 59 * MIN - 59000, NOW), '59 分鐘前');
  assert.equal(ago(NOW - 60 * MIN, NOW), '1 小時前');
  assert.equal(ago(NOW - 49 * 60 * MIN, NOW), '2 天前');
  assert.equal(ago(NOW + 5 * MIN, NOW), '0 分鐘前');
});

test('停用原因：格式裡的、畫面自己判的、不認得的', () => {
  assert.equal(whyText('needs_pick'), '還有沒選去處的');
  assert.equal(whyText('unpaired'), '還沒配對，先不能按');
  assert.equal(whyText('brand_new_code'), '現在不能按（brand_new_code）');
});

test('平常沒有系統橫條', () => {
  assert.deepEqual(sysLines(view()), []);
});

test('系統橫條五種條件各自出得來', () => {
  const stale = sysLines(view({ transport: 'down', snapshot: snap({ at: NOW - 3 * MIN }) }));
  assert.deepEqual(stale.map((l) => [l.kind, l.bold, l.refresh]), [['stale', '資料停在 3 分鐘前。', true]]);
  assert.deepEqual(kinds(view({ snapshot: snap({ buttons_open: false, buttons_off_raw: '從終端機起後端時沒帶 --buttons' }) })), ['buttons_off']);
  assert.deepEqual(kinds(view({ snapshot: snap({ upgrade_raw: '試跑沒過' }) })), ['upgrade']);
  const health = sysLines(view({ snapshot: snap({ health: [{ raw: '磁碟只剩 4%', since: NOW - 30 * MIN }] }) }));
  assert.equal(health[0].text, '磁碟只剩 4%（30 分鐘前開始）');
  assert.deepEqual(kinds(view({ versionChanged: true })), ['web_version']);
});

test('全出時照連線、按鈕、換版、提醒、網頁版本的順序，提醒一筆一行', () => {
  const v = view({
    transport: 'down',
    versionChanged: true,
    snapshot: snap({ buttons_open: false, upgrade_raw: 'x', health: [{ raw: 'a', since: NOW }, { raw: 'b', since: NOW }] }),
  });
  assert.deepEqual(kinds(v), ['stale', 'buttons_off', 'upgrade', 'health', 'health', 'web_version']);
});

test('按鈕沒開但沒給原因：只寫粗體那句', () => {
  const [line] = sysLines(view({ snapshot: snap({ buttons_open: false, buttons_off_raw: null }) }));
  assert.equal(line.text, '');
});

test('後端的時間比現在晚：寫 0 分鐘，不寫負數', () => {
  const [line] = sysLines(view({ transport: 'down', snapshot: snap({ at: NOW + 2 * MIN }) }));
  assert.equal(line.bold, '資料停在 0 分鐘前。');
});

test('一份資料都沒拿到：只出一行並寫原因', () => {
  const missing = sysLines({ transport: 'down', now: NOW, snapshot: null, error: { kind: 'missing', name: 'nope' } });
  assert.deepEqual(missing.map((l) => [l.kind, l.text, l.refresh]), [['no_data', '找不到「nope」這份資料。', true]]);
  const down = sysLines({ transport: 'down', now: NOW, snapshot: null, error: { kind: 'unreachable', name: 'normal' } });
  assert.equal(down[0].text, '連不上。');
});

test('格式外的值不讓頁面當掉：提醒那筆不是物件就略過、時間不是數字就寫不知道多久前', () => {
  const lines = sysLines(view({ snapshot: snap({ health: [null, 'x', { raw: '磁碟只剩 4%', since: NOW }] }) }));
  assert.deepEqual(lines.map((l) => l.text), ['磁碟只剩 4%（0 分鐘前開始）']);
  const [stale] = sysLines(view({ transport: 'down', snapshot: snap({ at: '2026-12-09T07:00:00Z' }) }));
  assert.equal(stale.bold, '資料停在 不知道多久前。');
});

test('每份假資料都畫得出系統橫條，trouble 有換版與提醒兩行、offline 寫 3 分鐘前', async () => {
  for (const name of ['normal', 'trouble', 'offline', 'unpaired']) {
    const fx = JSON.parse(await readFile(new URL(`../fixtures/${name}.json`, import.meta.url), 'utf8'));
    const lines = sysLines({ transport: fx.transport, now: fx.now, snapshot: fx.snapshot, error: null, versionChanged: false });
    const want = { normal: [], unpaired: [], trouble: ['upgrade', 'health'], offline: ['stale'] }[name];
    assert.deepEqual(lines.map((l) => l.kind), want, name);
    if (name === 'offline') assert.equal(lines[0].bold, '資料停在 3 分鐘前。');
  }
});
