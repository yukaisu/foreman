// 新首頁的進入點：讀資料、畫頁頂、左欄、本週總表，綁按鈕。
import { load, webVersionChanged } from './source.js';
import { bindTop, renderBroken, renderTop } from './topbar.js';
import { renderSide, setPlanEntry } from './side.js';
import { renderTable } from './table.js';
import { openPicker, setupPicker } from './picker.js';

// 日期與「幾分鐘前」一律用台北時間算，不跟著瀏覽器的時區跑。
const TIME_ZONE = 'Asia/Taipei';

bindTop();
try {
  const view = await load(location.search);
  view.versionChanged = webVersionChanged(view.snapshot);
  renderTop(view, TIME_ZONE);
  // 拿不到資料時頁頂已經寫「拿不到資料」，左欄與總表都不畫。
  if (view.snapshot) {
    renderSide(view, TIME_ZONE);
    renderTable(view, TIME_ZONE);
    // 規劃中一打開就是挑選欄；關掉後按左欄〔週規劃〕打回來。
    setupPicker(view, TIME_ZONE);
    setPlanEntry(openPicker);
    openPicker();
  }
} catch (e) {
  renderBroken(String(e?.message ?? e));
}
document.body.dataset.ready = 'yes';
