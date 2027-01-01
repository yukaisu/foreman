// 新面板排法那排右邊的入口：〔收尾〕〔每日整理〕〔系統通知〕〔尚未建立工作的事項〕，之後再有的往 ENTRIES 加。
// 按了從右邊滑出那一份：外框、〔展開〕〔關閉〕跟「其他要處理的事」同一套（work-other.js 的 renderOther），
// 關掉時焦點回到這顆（work.js 的 on.close）。
import { fill, h } from './dom.js';

export const ENTRIES = [{ key: 'wrap', name: '收尾' }, { key: 'digest', name: '每日整理' }, { key: 'notice', name: '系統通知' }, { key: 'notes', name: '尚未建立工作的事項' }];
export const isEntry = (key) => ENTRIES.some((e) => e.key === key);

// counts：{key: {n, hot, badge}}；n 是 0 時只寫名字、照樣在，hot 是要你處理（金色）；badge 是數字以外的字（每日整理的〔新〕）。
export function renderEntries(counts, env) {
  fill(document.getElementById('entries'), ENTRIES.map((e) => {
    const c = counts[e.key] ?? { n: 0, hot: false };
    return h('button', { type: 'button', class: `go entry${c.hot ? ' hot' : ''}`, 'data-k': `entry:${e.key}`, 'aria-expanded': String(env.other === e.key), on: { click: () => env.on.other(e.key) } },
      e.name, c.badge ? h('span', { class: 'n' }, c.badge) : c.n > 0 ? h('span', { class: 'n' }, String(c.n)) : null);
  }));
}
