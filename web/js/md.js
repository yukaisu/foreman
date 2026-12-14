// 長文（計畫全文、審查全文、產出裡的 .md 檔）的排版：只認五種寫法——
//   行首 # 到 ###### 的標題；- 或 * 開頭的條列；1. 開頭的編號；以 | 開頭、下一行是 |---| 的表格；``` 包起來的程式碼。
// 行內只認反引號包起來的 `程式碼`。粗體、連結、圖片、HTML 這些都照原字顯示：字一律當純文字放進畫面（dom.js 的 h），
// 不產生連結、圖片、程式元素，網址也不變成連結（整頁不放外面來的連結）。認不出來的照原字當段落。
// parseMd 是純函式（node 測得起來）；renderMd 用 h() 畫成元素。
import { h } from './dom.js';

const FENCE = /^\s*```/;
const HEAD = /^(#{1,6})\s+(.*?)\s*#*\s*$/;
const UL = /^\s*[-*]\s+(.*)$/;
const OL = /^\s*\d+[.)]\s+(.*)$/;
const RULE = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;
const isRow = (line) => /^\s*\|/.test(line);

// 表格一行切成格：頭尾的 | 拿掉，照 | 切；反引號裡的 |、前面有反斜線的 \| 不切。
export function cells(line) {
  let s = line.trim();
  if (s.startsWith('|')) s = s.slice(1);
  if (s.endsWith('|') && !s.endsWith('\\|')) s = s.slice(0, -1);
  const out = [];
  let cur = '';
  let code = false;
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (c === '\\' && s[i + 1] === '|') {
      cur += '|';
      i++;
    } else if (c === '`') {
      code = !code;
      cur += c;
    } else if (c === '|' && !code) {
      out.push(cur.trim());
      cur = '';
    } else cur += c;
  }
  out.push(cur.trim());
  return out;
}

// 一串區塊：{t:'h', level, text}、{t:'ul'|'ol', items}、{t:'table', head, rows}、{t:'code', text}、{t:'p', text}。
// 表格每列補到一樣多格（少的補空格，多的表頭補空格），字不丟。沒有關起來的 ``` 從那行到最後都當程式碼。
export function parseMd(text) {
  const lines = String(text ?? '').replace(/\r\n?/g, '\n').split('\n');
  const out = [];
  let para = [];
  const flush = () => {
    if (para.length) out.push({ t: 'p', text: para.join('\n') });
    para = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (FENCE.test(line)) {
      flush();
      const body = [];
      for (i++; i < lines.length && !FENCE.test(lines[i]); i++) body.push(lines[i]);
      out.push({ t: 'code', text: body.join('\n') });
      continue;
    }
    if (!line.trim()) {
      flush();
      continue;
    }
    const hd = HEAD.exec(line);
    if (hd) {
      flush();
      out.push({ t: 'h', level: hd[1].length, text: hd[2] });
      continue;
    }
    if (isRow(line) && i + 1 < lines.length && RULE.test(lines[i + 1])) {
      flush();
      const head = cells(line);
      const rows = [];
      for (i += 2; i < lines.length && isRow(lines[i]); i++) rows.push(cells(lines[i]));
      i--;
      const n = Math.max(head.length, ...rows.map((r) => r.length));
      const pad = (r) => [...r, ...Array(n - r.length).fill('')];
      out.push({ t: 'table', head: pad(head), rows: rows.map(pad) });
      continue;
    }
    const list = UL.test(line) ? ['ul', UL] : OL.test(line) ? ['ol', OL] : null;
    if (list) {
      const [t, re] = list;
      flush();
      const items = [];
      for (; i < lines.length && re.test(lines[i]); i++) items.push(re.exec(lines[i])[1]);
      i--;
      out.push({ t, items });
      continue;
    }
    para.push(line);
  }
  flush();
  return out;
}

// 行內：反引號包起來的畫成 code，其他照原字。沒配對的反引號照原字。
export function inline(text) {
  const parts = String(text).split(/(`[^`\n]+`)/);
  return parts.filter((p) => p !== '').map((p) => (p.length > 2 && p.startsWith('`') && p.endsWith('`') ? h('code', {}, p.slice(1, -1)) : p));
}

const HEADS = ['h1', 'h2', 'h3', 'h4', 'h5', 'h6'];

export function renderMd(text) {
  return h('div', { class: 'md' }, parseMd(text).map((b) => {
    switch (b.t) {
      case 'h': return h(HEADS[b.level - 1], {}, inline(b.text));
      case 'ul':
      case 'ol': return h(b.t, {}, b.items.map((it) => h('li', {}, inline(it))));
      case 'code': return h('pre', {}, h('code', {}, b.text));
      case 'table': return h('div', { class: 'mdt' }, h('table', {},
        h('thead', {}, h('tr', {}, b.head.map((c) => h('th', {}, inline(c))))),
        h('tbody', {}, b.rows.map((r) => h('tr', {}, r.map((c) => h('td', {}, inline(c))))))));
      default: return h('p', {}, inline(b.text));
    }
  }));
}
