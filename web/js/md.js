// 長文（方向全文、計畫全文、審查全文、產出裡的 .md 檔、AI 的回覆——停下等你看的卡片與〔對話〕裡 AI 說的）的排版：只認五種寫法——
//   行首 # 到 ###### 的標題；- 或 * 開頭的條列；1. 開頭的編號；以 | 開頭、下一行是 |---| 的表格；``` 包起來的程式碼。
// 行內只認反引號包起來的 `程式碼` 與 **粗體**；反引號裡剛好是產出清單裡打得開的檔名（呼叫的人給），畫成頁內按鈕。
// 連結、圖片、HTML 這些都照原字顯示：字一律當純文字放進畫面（dom.js 的 h），
// 不產生連結、圖片、程式元素，網址也不變成連結（整頁不放外面來的連結）。認不出來的照原字當段落。
// parseMd、pieces 是純函式（node 測得起來）；renderMd 用 h() 畫成元素。
import { h } from './dom.js';

// 程式碼框：三個以上的 ` 或 ~ 開頭；關的那行要同一種字、至少一樣多個。
const FENCE = /^\s*(`{3,}|~{3,})/;
const HEAD = /^(#{1,6})[ \t]/;
const UL = /^\s*[-*]\s+(.*)$/;
const OL = /^\s*(\d{1,9})[.)]\s+(.*)$/;
const RULE = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;
const isRow = (line) => /^\s*\|/.test(line);

// 標題的字：拿掉頭尾空白；行尾一串 #（前面要有空白，例如「## 目的 ##」）才當收尾拿掉，「用 C#」的 # 留著。
// 用字串處理、不用會回溯的 regex：中間有一長串空白也不會卡住。
function headText(rest) {
  const t = rest.trim();
  let i = t.length;
  while (i > 0 && t[i - 1] === '#') i--;
  if (i === t.length) return t;
  if (i === 0) return '';
  return t[i - 1] === ' ' || t[i - 1] === '\t' ? t.slice(0, i).trimEnd() : t;
}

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

// 一串區塊：{t:'h', level, text}、{t:'ul', items}、{t:'ol', items, start}、{t:'table', head, rows}、{t:'code', text}、{t:'p', text}。
// 表格每列補到一樣多格（少的補空格，多的表頭補空格），字不丟。沒有關起來的程式碼框從那行到最後都當程式碼。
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
    const fence = FENCE.exec(line);
    if (fence) {
      flush();
      const mark = fence[1];
      const closes = (l) => {
        const m = FENCE.exec(l);
        return !!m && m[1][0] === mark[0] && m[1].length >= mark.length && l.trim() === m[1];
      };
      const body = [];
      for (i++; i < lines.length && !closes(lines[i]); i++) body.push(lines[i]);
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
      out.push({ t: 'h', level: hd[1].length, text: headText(line.slice(hd[1].length)) });
      continue;
    }
    if (isRow(line) && i + 1 < lines.length && RULE.test(lines[i + 1])) {
      flush();
      const head = cells(line);
      const rows = [];
      for (i += 2; i < lines.length && isRow(lines[i]); i++) rows.push(cells(lines[i]));
      i--;
      // 不用 Math.max(...rows)：列很多時展開參數會超過呼叫堆疊。
      const n = rows.reduce((m, r) => Math.max(m, r.length), head.length);
      const pad = (r) => (r.length < n ? [...r, ...Array(n - r.length).fill('')] : r);
      out.push({ t: 'table', head: pad(head), rows: rows.map(pad) });
      continue;
    }
    const kind = UL.test(line) ? 'ul' : OL.test(line) ? 'ol' : null;
    if (kind) {
      flush();
      const re = kind === 'ul' ? UL : OL;
      const items = [];
      const start = kind === 'ol' ? Number(OL.exec(line)[1]) : null;
      // 同一種條列中間隔了空行照樣算同一串（編號不從 1 重來）；巢狀的子項攤平成同一層。
      for (; i < lines.length; i++) {
        if (re.test(lines[i])) {
          const m = re.exec(lines[i]);
          items.push(kind === 'ol' ? m[2] : m[1]);
          continue;
        }
        let j = i;
        while (j < lines.length && !lines[j].trim()) j++;
        if (j > i && j < lines.length && re.test(lines[j])) {
          i = j - 1;
          continue;
        }
        break;
      }
      i--;
      out.push(kind === 'ol' ? { t: 'ol', items, start } : { t: 'ul', items });
      continue;
    }
    para.push(line);
  }
  flush();
  return out;
}

// 行內拆成一段一段：字串照原字；{t:'code', text}；{t:'file', text}（反引號裡的字跟 names 裡的檔名一字不差）；
// {t:'b', parts}（粗體裡再拆一次）。沒配對的反引號、星號照原字。
// split 帶一個括號時，單數位置就是比對到的那段；不看頭尾的字猜，「**」開頭的普通字才不會被當成粗體。
const MARKS = /(`[^`\n]+`|\*\*(?!\s)(?:`[^`\n]+`|[^*`\n])+(?<!\s)\*\*)/;
export function pieces(text, names = null) {
  return String(text).split(MARKS).map((p, i) => {
    if (i % 2 === 0) return p;
    if (p[0] !== '`') return { t: 'b', parts: pieces(p.slice(2, -2), names) };
    const t = p.slice(1, -1);
    return { t: names?.has(t) ? 'file' : 'code', text: t };
  }).filter((p) => p !== '');
}
// 反引號包的數字（數字開頭、沒有斜線）標 num：窄的表格裡不從中間切開（now.css）。
// 只認數字，不照字數：檔名、路徑也不准斷的話，旁邊中文那欄會被擠成一行一兩個字。
const NUM = /^[+~-]?\d[^/]*$/;
const num = (t) => (NUM.test(t) ? 'num' : null);
// 產出檔名：用 <code> 加 role 與 tabindex，不包 <button>（button 會排成一整塊，長檔名整段跳到下一行）。
const fileRef = (name, links) => h('code', {
  class: ['fref', num(name)].filter(Boolean).join(' '), role: 'button', tabindex: 0, 'data-file': name,
  on: {
    click: () => links.open(name),
    // 空白鍵按下時只擋掉整頁往下捲；放開時跟真的按鈕一樣送一次 click，hold.js 收到才放手。
    keydown: (e) => {
      if (e.key !== 'Enter' && e.key !== ' ') return;
      e.preventDefault();
      if (e.key === 'Enter') e.currentTarget.click();
    },
    keyup: (e) => { if (e.key === ' ') e.currentTarget.click(); },
  },
}, name);
const draw = (links) => (p) => {
  if (typeof p === 'string') return p;
  if (p.t === 'file') return fileRef(p.text, links);
  return p.t === 'code' ? h('code', { class: num(p.text) }, p.text) : h('b', {}, p.parts.map(draw(links)));
};
// links：{names, open(name)}，views.js 的 fileLinks 給；null 就沒有可點的檔名。
export const inline = (text, links = null) => pieces(text, links?.names).map(draw(links));

const HEADS = ['h1', 'h2', 'h3', 'h4', 'h5', 'h6'];

// eachLine：一個段落照換行拆成好幾段，段與段之間才有空（方向全文的五段常常中間沒空行）。
export function renderMd(text, { eachLine = false, links = null } = {}) {
  const line = (t) => inline(t, links);
  return h('div', { class: 'md' }, parseMd(text).map((b) => {
    switch (b.t) {
      case 'h': return h(HEADS[b.level - 1], {}, line(b.text));
      case 'ul': return h('ul', {}, b.items.map((it) => h('li', {}, line(it))));
      case 'ol': return h('ol', { start: b.start !== 1 ? b.start : null }, b.items.map((it) => h('li', {}, line(it))));
      case 'code': return h('pre', {}, h('code', {}, b.text));
      case 'table': return h('div', { class: 'mdt' }, h('table', {},
        h('thead', {}, h('tr', {}, b.head.map((c) => h('th', {}, line(c))))),
        h('tbody', {}, b.rows.map((r) => h('tr', {}, r.map((c) => h('td', {}, line(c))))))));
      default: return (eachLine ? b.text.split('\n') : [b.text]).map((t) => h('p', {}, line(t)));
    }
  }));
}
