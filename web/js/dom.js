// 全站唯一建元素的地方。字一律當純文字（textNode），不當 HTML 解析；屬性只收白名單。
// h('button', {class: 'btn', disabled: true, on: {click}}, '記下')
// h('svg', {class: 'ic'}, h('use', {href: 'assets/icons.svg#i-menu'}))

const SVG_NS = 'http://www.w3.org/2000/svg';
const SVG_TAGS = new Set(['svg', 'use']);
const PLAIN = new Set(['class', 'id', 'type', 'role', 'title', 'placeholder', 'name', 'value', 'for', 'tabindex', 'alt', 'rows', 'inputmode', 'draggable', 'maxlength', 'autocomplete', 'start']);
const BOOL = new Set(['disabled', 'hidden', 'checked', 'selected']);

function okAttr(name) {
  return PLAIN.has(name) || name.startsWith('aria-') || name.startsWith('data-');
}

// 圖的網址收不收：照格式說明「圖的網址」，同站相對網址、api/ 開頭（開發假資料另收 fixtures/），不帶 ..。
export function okSrc(v) {
  return typeof v === 'string' && /^(fixtures|api)\//.test(v) && !v.includes('..');
}

// 連結只收 GitHub：PR 的網址是後端給的字，其他網域（含 javascript:）一律不做成連結。
export function okLink(v) {
  return typeof v === 'string' && v.startsWith('https://github.com/');
}

// 同站只收新面板（./）、避免再犯（./prevent.html）與原本的首頁（./index.html），後面可以帶 ?參數；別的路徑、別的網域都不收。
export function okHere(v) {
  return typeof v === 'string' && /^\.\/((index|prevent)\.html)?(\?[\w=&%.~+-]*)?$/.test(v);
}

export function h(tag, attrs = {}, ...children) {
  const svg = SVG_TAGS.has(tag);
  const el = svg ? document.createElementNS(SVG_NS, tag) : document.createElement(tag);
  for (const [k, v] of Object.entries(attrs ?? {})) {
    if (v === null || v === undefined || v === false) continue;
    if (k === 'on') {
      for (const [ev, fn] of Object.entries(v)) el.addEventListener(ev, fn);
    } else if (k === 'href') {
      // <use> 引自家的圖示檔；<a> 收同站那三頁（原分頁開）與 GitHub 的網址（在新分頁開、不把這頁的網址與視窗交給對方）。
      const here = tag === 'a' && okHere(v);
      if (tag === 'a' ? !here && !okLink(v) : tag !== 'use' || !String(v).startsWith('assets/')) throw new Error(`不收這個 href：${v}`);
      el.setAttribute('href', String(v));
      if (tag === 'a' && !here) {
        el.setAttribute('target', '_blank');
        el.setAttribute('rel', 'noopener noreferrer');
      }
    } else if (k === 'src') {
      // 只給 <img>，只收同站的假資料圖與後端給的圖（fixtures/、api/ 開頭）；其他網址一律不收。
      if (tag !== 'img' || !okSrc(v)) throw new Error(`不收這個 src：${v}`);
      el.setAttribute('src', String(v));
    } else if (BOOL.has(k)) {
      el.toggleAttribute(k, Boolean(v));
    } else if (okAttr(k)) {
      el.setAttribute(k, String(v));
    } else {
      throw new Error(`不收這個屬性：${k}`);
    }
  }
  append(el, children);
  return el;
}

function append(el, children) {
  for (const c of children) {
    if (c === null || c === undefined || c === false) continue;
    if (Array.isArray(c)) append(el, c);
    else if (typeof c === 'string' || typeof c === 'number') el.append(document.createTextNode(String(c)));
    else el.append(c);
  }
}

export function icon(name, cls = 'plain') {
  return h('svg', { class: `ic ${cls}`, 'aria-hidden': 'true' }, h('use', { href: `assets/icons.svg#i-${name}` }));
}

// 換掉一個容器裡的全部內容。
export function fill(el, ...children) {
  el.replaceChildren();
  append(el, children);
}
