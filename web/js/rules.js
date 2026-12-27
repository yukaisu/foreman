// 會改東西的按鈕能不能按（純函式，不碰畫面）。照格式說明「會改東西的按鈕什麼時候能按」：
// 連得上、paired 是 true、buttons_open 是 true、那顆的 can 是 true，四樣都要。
// 回 null＝這顆沒列、不畫；{can: true}；{can: false, why}，why 是停用原因代號（前三種是全域的，其他照後端給的）。

export function pressable({ up, snapshot, button }) {
  if (!button) return null;
  if (!up) return { can: false, why: 'offline' };
  if (snapshot?.paired !== true) return { can: false, why: 'unpaired' };
  if (snapshot?.buttons_open !== true) return { can: false, why: 'buttons_off' };
  if (button.can !== true) return { can: false, why: button.why ?? 'not_now' };
  return { can: true };
}

// 只在畫面上動、不送後端的按鈕：不問 pressable，連不上、沒配對時照樣能按。
// 格式說明「只在畫面上動、不送後端的按鈕」那段的第二份（format-sync 測試逐項比）；web-check 也 import 這一份。
// 其他按鈕都經 act.js 的 press() 送出。
export const LOCAL_ONLY = new Set(['B02', 'B03', 'B04', 'B05', 'B07', 'B09', 'B10', 'B30', 'B36', 'B50', 'B64', 'B75', 'B79', 'B80', 'B84']);

// 「新的」（整列亮底、左欄黃點）：照格式說明「新的怎麼判」。
// changed_at 晚於「這件的 seen_at 與整包的 last_seen_all_at 較晚那個」；兩個都是 null 也算新的。
export function isNew(job, snapshot) {
  const marks = [job?.seen_at, snapshot?.last_seen_all_at].filter(Number.isFinite);
  if (!marks.length) return true;
  return Number.isFinite(job?.changed_at) && job.changed_at > Math.max(...marks);
}
