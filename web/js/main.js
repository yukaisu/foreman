// 新首頁的進入點：讀資料、畫頁頂、綁按鈕。左欄與總表之後接上。
import { load, webVersionChanged } from './source.js';
import { bindTop, renderBroken, renderTop } from './topbar.js';

// 日期與「幾分鐘前」一律用台北時間算，不跟著瀏覽器的時區跑。
const TIME_ZONE = 'Asia/Taipei';

bindTop();
try {
  const view = await load(location.search);
  view.versionChanged = webVersionChanged(view.snapshot);
  renderTop(view, TIME_ZONE);
} catch (e) {
  renderBroken(String(e?.message ?? e));
}
document.body.dataset.ready = 'yes';
