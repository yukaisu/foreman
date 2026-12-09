// 畫面上的句子怎麼組（純函式，不碰畫面、不讀真的時鐘；時間與時區都由呼叫端給）。

const WEEKDAY = { Sun: '日', Mon: '一', Tue: '二', Wed: '三', Thu: '四', Fri: '五', Sat: '六' };

// 12/9（三）
export function dayLabel(ms, timeZone) {
  const parts = new Intl.DateTimeFormat('en-US', { timeZone, month: 'numeric', day: 'numeric', weekday: 'short' }).formatToParts(new Date(ms));
  const get = (t) => parts.find((p) => p.type === t)?.value;
  return `${get('month')}/${get('day')}（${WEEKDAY[get('weekday')] ?? '?'}）`;
}

// 「3 分鐘前」「2 小時前」「4 天前」；from 比 now 晚時當 0 分鐘，不寫負數；不是數字就寫「不知道多久前」。
export function ago(from, now) {
  if (!Number.isFinite(from) || !Number.isFinite(now)) return '不知道多久前';
  const min = Math.max(0, Math.floor((now - from) / 60000));
  if (min < 60) return `${min} 分鐘前`;
  const hr = Math.floor(min / 60);
  if (hr < 24) return `${hr} 小時前`;
  return `${Math.floor(hr / 24)} 天前`;
}

// 停用原因。WHY 是格式說明「按鈕」那節 `why` 表的第二份（format-sync 測試逐項比）；
// GLOBAL_WHY 是畫面自己判的三種（連不上、沒配對、按鈕沒開），不在格式裡。
export const WHY = {
  not_now: '這件現在不收這個動作',
  finished: '這件已經做完或放棄',
  in_progress: '這件有別的動作還在做',
  needs_pick: '還有沒選去處的',
  checks_running: '檢查還沒跑完',
};
export const GLOBAL_WHY = {
  offline: '連不上，先不能按',
  unpaired: '還沒配對，先不能按',
  buttons_off: '網頁按鈕沒開，先不能按',
};

export function whyText(code) {
  return WHY[code] ?? GLOBAL_WHY[code] ?? `現在不能按（${code}）`;
}

// 系統橫條（頁頂下面，一則一行，由上往下）。每行 {kind, bold, text, refresh}：
// refresh 是右邊要不要放〔重新整理〕。view 是 source.load() 回的東西加上 versionChanged。
export function sysLines(view) {
  const { transport, now, snapshot: s, error, versionChanged } = view;
  if (!s) {
    const why = error?.kind === 'missing' ? `找不到「${error.name}」這份資料。` : '連不上。';
    return [{ kind: 'no_data', bold: '拿不到資料。', text: why, refresh: true }];
  }
  const lines = [];
  if (transport !== 'up') {
    lines.push({ kind: 'stale', bold: `資料停在 ${ago(s.at, now)}。`, text: '剛才那段時間按的鈕可能沒送到。', refresh: true });
  }
  if (s.buttons_open !== true) {
    lines.push({ kind: 'buttons_off', bold: '網頁按鈕沒開。', text: s.buttons_off_raw ?? '', refresh: false });
  }
  if (s.upgrade_raw !== null && s.upgrade_raw !== undefined) {
    lines.push({ kind: 'upgrade', bold: '換新版沒換成。', text: s.upgrade_raw, refresh: false });
  }
  // 格式外的那筆（不是物件、沒有 raw 原文）略過，不讓整排橫條畫不出來。
  const health = (Array.isArray(s.health) ? s.health : []).filter((x) => typeof x?.raw === 'string');
  for (const item of health) {
    lines.push({ kind: 'health', bold: '系統提醒：', text: `${item.raw}（${ago(item.since, now).replace('前', '前開始')}）`, refresh: false });
  }
  if (versionChanged) {
    lines.push({ kind: 'web_version', bold: '網頁換新版了。', text: '重新整理才會用新的。', refresh: true });
  }
  return lines;
}
