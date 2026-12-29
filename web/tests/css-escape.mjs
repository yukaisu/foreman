// 測試用的 CSS.escape 與屬性選擇器解析：假的 document 照 CSS 的規則讀，沒跳脫好的字會丟錯，跟真瀏覽器一樣。
// 照 https://drafts.csswg.org/cssom/#serialize-an-identifier 寫；只處理測試用得到的字（沒有 NUL）。
export const cssEscape = (text) => [...String(text)].map((c, i, all) => {
  if (/[\x01-\x1f\x7f]/.test(c) || (/\d/.test(c) && (i === 0 || (i === 1 && all[0] === '-')))) return `\\${c.charCodeAt(0).toString(16)} `;
  if (c === '-' && all.length === 1) return '\\-';
  return /[\w-]/.test(c) || c >= '\x80' ? c : `\\${c}`;
}).join('');

// `[data-a="1"][data-b="2"]` → [['data-a', '1'], ['data-b', '2']]；讀不懂就丟錯。
export function attrsOf(selector) {
  const one = /\[([\w-]+)="((?:[^"\\\n]|\\[0-9a-f]{1,6} ?|\\[^\n0-9a-f])*)"\]/iy;
  const out = [];
  while (one.lastIndex < selector.length) {
    const m = one.exec(selector);
    if (!m) throw new SyntaxError(`'${selector}' is not a valid selector`);
    out.push([m[1], m[2].replace(/\\(?:([0-9a-f]{1,6}) ?|(.))/gi, (_, hex, c) => (hex ? String.fromCodePoint(parseInt(hex, 16)) : c))]);
  }
  return out;
}
