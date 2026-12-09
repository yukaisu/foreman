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
