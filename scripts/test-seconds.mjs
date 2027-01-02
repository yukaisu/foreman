#!/usr/bin/env node
// 擋下新寫的「拿秒數判斷測試過不過」：電腦一忙，什麼都變慢，這種測試就會紅，但程式其實沒壞。
//   比時間：拿花掉的時間比大小（assert!(took < 3 秒)、while 還沒超時、Promise.race 的時限）。
//   固定睡：不管事情發生了沒，先睡固定的一段再往下走。
// 現有的列在 scripts/test-seconds.txt，只減不增；不在名單上的要改掉，或在旁邊寫註明（README〈建置與測試〉）。
//
//   node scripts/test-seconds.mjs             有新的就列出來、結束碼 1
//   node scripts/test-seconds.mjs --shrink    名單改短：刪掉程式裡已經沒有的、跟著改檔名、調低第一行的數字；不會加新的
//   加 --root <資料夾>                         掃那個資料夾，不是這個 repo（測試用）
//
// 掃 crates/*/tests 的 .rs，與 web/tests、scripts 的 .mjs、.js、.sh。做法：先把註解與字串換成一樣長的空白、括號配好對，
// 再找睡與比大小的地方，從那裡一層一層往外看它包在什麼裡面。只看單一個檔，看不出跨檔、跨函式的繞彎寫法。
import { existsSync, readFileSync, readdirSync, realpathSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const LIST = 'scripts/test-seconds.txt';
const COMPARE = '比時間';
const SLEEP = '固定睡';
const MIN_REASON = 6;

// ---- 去掉註解與字串 ----

const blank = (s) => s.replace(/[^\n]/g, ' ');
const quoted = (s) => (s.length < 2 ? blank(s) : `"${blank(s.slice(1, -1))}"`);

class Unreadable extends Error {}

// 回 { code, notes }：code 跟原文一樣長；notes 是行尾註解 [{ at, text }]。
export function stripRust(text) {
  const notes = [];
  const token = /\/\/[^\n]*|\/\*|(?<!\w)(?:b|c)?r(#*)"|"[^"\\]*(?:\\[^][^"\\]*)*"|"|'(?:\\(?:u\{[^}]*\}|x[0-9a-fA-F]{2}|[^])|[^\\'\n])'/gu;
  let code = '';
  let from = 0;
  for (let m; (m = token.exec(text)); ) {
    let end = token.lastIndex;
    if (m[0] === '/*') {
      const edge = /\/\*|\*\//g;
      edge.lastIndex = end;
      for (let deep = 1; deep; ) {
        const e = edge.exec(text);
        if (!e) throw new Unreadable('/* 沒有收尾');
        deep += e[0] === '/*' ? 1 : -1;
        end = edge.lastIndex;
      }
    } else if (m[1] !== undefined) {
      end = text.indexOf(`"${m[1]}`, end);
      if (end < 0) throw new Unreadable('字串沒有收尾');
      end += 1 + m[1].length;
    } else if (m[0] === '"') throw new Unreadable('字串沒有收尾');
    const whole = text.slice(m.index, end);
    const note = whole.startsWith('//');
    if (note) notes.push({ at: m.index, text: whole });
    code += text.slice(from, m.index) + (note || m[0] === '/*' ? blank(whole) : quoted(whole));
    from = token.lastIndex = end;
  }
  return { code: code + text.slice(from), notes };
}

// 這些字後面的 / 是正規表示式的開頭，不是除號。
const BEFORE_REGEX = new Set(['return', 'typeof', 'case', 'in', 'of', 'delete', 'void', 'throw', 'new', 'else', 'do', 'await', 'yield', 'instanceof']);

export function stripJs(text) {
  const notes = [];
  const sticky = (re) => (i) => { re.lastIndex = i; return re.exec(text)?.[0]; };
  const word = sticky(/[\p{L}\p{N}_$]+/uy);
  const str = sticky(/'[^'\\\n]*(?:\\[^][^'\\\n]*)*'|"[^"\\\n]*(?:\\[^][^"\\\n]*)*"/y);
  const regex = sticky(/\/(?:[^/\\[\n]|\\.|\[(?:[^\]\\\n]|\\.)*\])+\/[a-z]*/y);
  const plain = sticky(/[^`\\$]*(?:(?:\\[^]|\$(?!\{))[^`\\$]*)*/y);
  const open = []; // 還沒收的括號；`${` 記成 '$'，收掉時回到樣板字串裡
  let code = '';
  let i = 0;
  let regexOk = true;
  let last = ''; // 前一個字
  const template = () => {
    const s = plain(i);
    code += blank(s);
    i += s.length;
    if (text[i] === '`') { code += '`'; i += 1; regexOk = false; } else if (text[i] === '$') { code += ' {'; i += 2; open.push('$'); regexOk = true; } else throw new Unreadable('樣板字串沒有收尾');
  };
  if (text.startsWith('#!')) { i = (text.indexOf('\n') + 1 || text.length + 1) - 1; code = blank(text.slice(0, i)); }
  while (i < text.length) {
    const c = text[i];
    const two = text.slice(i, i + 2);
    let s;
    if (two === '//' || two === '/*') {
      const end = text.indexOf(two === '//' ? '\n' : '*/', i + 2);
      if (end < 0 && two === '/*') throw new Unreadable('/* 沒有收尾');
      s = text.slice(i, end < 0 ? text.length : two === '//' ? end : end + 2);
      if (two === '//') notes.push({ at: i, text: s });
      code += blank(s);
    } else if (c === '`') {
      code += '`';
      i += 1;
      template();
      continue;
    } else if (c === '"' || c === "'") {
      if (!(s = str(i))) throw new Unreadable('字串沒有收尾');
      code += quoted(s);
      regexOk = false;
    } else if (c === '/' && regexOk && (s = regex(i))) {
      code += quoted(s);
      regexOk = false;
    } else if ((s = word(i))) {
      code += s;
      last = s;
      regexOk = BEFORE_REGEX.has(s);
    } else {
      s = c;
      if (c === '(') open.push(['if', 'while', 'for', 'with'].includes(last) ? 'if(' : '('); // if (…) 後面的 / 是正規表示式
      else if (c === '{') open.push('{');
      code += c;
      if (c === '}' && open.pop() === '$') { i += 1; template(); continue; }
      if (/\S/.test(c)) { regexOk = c === ')' ? open.pop() === 'if(' : c !== ']'; last = ''; }
    }
    i += s.length;
  }
  return { code, notes };
}

// Shell 的 code 連雙引號裡的字也去掉；loose 留著，因為 [ "$SECONDS" -lt … ] 寫在引號裡。
function stripShell(text) {
  const notes = [];
  const inside = []; // '"' 在雙引號裡；'$(' 在 $( … ) 裡；'(' 是普通的括號
  let docs = [];
  let code = '';
  let loose = '';
  let i = 0;
  const put = (n, c, l = c) => { const s = text.slice(i, i + n); code += c ? s : blank(s); loose += l ? s : blank(s); i += n; };
  while (i < text.length) {
    const rest = text.slice(i, i + 200);
    const c = text[i];
    const dq = inside.at(-1) === '"';
    if (c === '\\') put(2, !dq, true);
    else if (c === '"') { if (dq) inside.pop(); else inside.push('"'); put(1, true); } else if (rest.startsWith('$(')) { inside.push('$('); put(2, true); } else if (dq) put(1, c === '\n', true);
    else if (c === "'") {
      const end = text.indexOf("'", i + 1);
      if (end < 0) throw new Unreadable('單引號沒有收尾');
      put(end + 1 - i, false);
    } else if (c === '#' && (i === 0 || /[\s;(]/.test(text[i - 1]))) {
      const end = text.indexOf('\n', i);
      const s = text.slice(i, end < 0 ? text.length : end);
      notes.push({ at: i, text: s });
      put(s.length, false);
    } else if (rest.startsWith('<<<')) put(3, true);
    else if (rest.startsWith('<<') && /^<<-?\s*["'\\]?([A-Za-z_]\w*)/.test(rest)) {
      const m = /^<<(-?)\s*["'\\]?([A-Za-z_]\w*)["']?/.exec(rest);
      docs.push({ tabs: !!m[1], end: m[2] });
      put(m[0].length, true);
    } else if (c === '\n' && docs.length) {
      put(1, true);
      for (const d of docs) {
        for (;;) {
          if (i >= text.length) throw new Unreadable(`<<${d.end} 沒有收尾`);
          const nl = text.indexOf('\n', i);
          const line = text.slice(i, nl < 0 ? text.length : nl);
          put(line.length + (nl < 0 ? 0 : 1), false);
          if ((d.tabs ? line.replace(/^\t+/, '') : line) === d.end) break;
        }
      }
      docs = [];
    } else {
      if (c === '(') inside.push('(');
      if (c === ')' && inside.length) inside.pop(); // case 的「樣子)」沒有左括號
      put(1, true);
    }
  }
  if (inside.includes('"')) throw new Unreadable('雙引號沒有收尾');
  return { code, loose, notes };
}

// ---- 一個檔：括號配對與「這裡包在什麼裡面」 ----

const CLOSER = { '(': ')', '[': ']', '{': '}' };
// 交出去的一段程式：假磁碟這類存起來給別人叫的，與另外起一段程式的。
const HANDED = /(?:^|[.:])(?:spawn|pre_exec)$|(?:^|:)(?:Box|Arc|Rc)::new$/;
// 收一段程式、試到成立為止的：(0..50).any(|_| …) 是等待迴圈。
const TRIES = /\.(?:any|all|find|find_map|position|try_for_each|try_fold)$/;

class Source {
  constructor(file, text) {
    this.file = file;
    this.text = text;
    this.lang = file.endsWith('.rs') ? 'rs' : file.endsWith('.sh') ? 'sh' : 'js';
    Object.assign(this, { rs: stripRust, sh: stripShell, js: stripJs }[this.lang](text));
    this.starts = [0];
    for (let i = text.indexOf('\n'); i >= 0; i = text.indexOf('\n', i + 1)) this.starts.push(i + 1);
    this.noteOn = new Map(this.notes.map((n) => [this.line(n.at), n]));
    if (this.lang !== 'sh') this.match();
  }

  match() {
    const { code } = this;
    this.pair = new Map();
    this.up = new Int32Array(code.length + 1).fill(-1); // 每個字外面最近的左括號
    const open = [];
    for (let i = 0; i < code.length; i += 1) {
      const c = code[i];
      if (c === ')' || c === ']' || c === '}') {
        const o = open.pop();
        if (o === undefined || CLOSER[code[o]] !== c) throw new Unreadable(`第 ${this.line(i) + 1} 行的 ${c} 配不到左括號`);
        this.pair.set(o, i).set(i, o);
      }
      this.up[i] = open.at(-1) ?? -1;
      if (CLOSER[c]) open.push(i);
    }
    if (open.length) throw new Unreadable(`第 ${this.line(open.at(-1)) + 1} 行的 ${code[open.at(-1)]} 沒有收尾`);
  }

  line(pos) {
    let [a, b] = [0, this.starts.length - 1];
    while (a < b) { const m = (a + b + 1) >> 1; if (this.starts[m] <= pos) a = m; else b = m - 1; }
    return a;
  }

  // 名單上記的那一行：去掉縮排與行尾註解。
  shown(n) {
    const from = this.starts[n];
    const end = this.noteOn.get(n)?.at ?? (this.starts[n + 1] ?? this.text.length + 1) - 1;
    return this.text.slice(from, end).trim().replace(/\s+/g, ' ');
  }

  before(pos, n = 200) { return this.code.slice(Math.max(0, pos - n), pos); }

  // 往左走到同一層裡第一個 stop 說停的字，回它的後一個位置；遇到成對的括號整段跳過。
  back(pos, stop) {
    const o = this.up[pos];
    let i = pos - 1;
    for (; i > o; i -= 1) {
      if (stop(this.code[i], i)) break;
      if (/[)\]}]/.test(this.code[i])) i = this.pair.get(i);
    }
    return i + 1;
  }

  // 往右，同上，回停下的那個位置。
  on(pos, stop) {
    const end = this.closeOf(this.up[pos]);
    let i = pos;
    for (; i < end; i += 1) {
      if (stop(this.code[i], i)) break;
      if (CLOSER[this.code[i]]) i = this.pair.get(i);
    }
    return Math.min(i, end);
  }

  closeOf(o) { return o < 0 ? this.code.length : this.pair.get(o); }

  // 這一句從哪裡開始：包在小括號裡就算外面那一句，所以 for (…; …; …) 裡的分號不會切斷它。
  statement(pos) {
    let at = pos;
    while (this.up[at] >= 0 && this.code[this.up[at]] !== '{') at = this.up[at];
    const s = this.back(at, (c) => c === ';' || c === '}' || (c === ',' && this.up[at] >= 0));
    return s + /^\s*/.exec(this.code.slice(s, pos + 1))[0].length;
  }

  args(open) { return this.split(open + 1, this.pair.get(open)); }

  // 照同一層的逗號切開。
  split(from, end) {
    const out = [];
    for (let a = from; a < end; ) { const b = Math.min(end, this.on(a, (c) => c === ',')); out.push([a, b]); a = b + 1; }
    if (out.length && !this.code.slice(...out.at(-1)).trim()) out.pop();
    return out;
  }

  // 括號前面叫的是誰，例如 page.route、std::boxed::Box::new。
  callee(open) { return open >= 0 && this.code[open] === '(' ? (/[\w$.:]+$/.exec(this.before(open).trimEnd())?.[0] ?? '') : ''; }

  // 一段函式：start 是它（含 async、move、參數）的開頭，body 是內容的範圍。
  fn(start, body, params, name = '') {
    const { code } = this;
    const pre = this.before(start);
    const open = this.up[start];
    const direct = /[(,]\s*(?:&mut\s*)?$/.test(pre);
    return {
      type: 'fn', start, body, params, open,
      name: name || (/(?:\b(?:let|mut|const|var)\s+|[,{]\s*)([\w$]+)\s*(?::[^=;]*)?=\s*$/.exec(pre) ?? /([\w$]+)\s*:\s*$/.exec(pre))?.[1] || '',
      given: direct ? this.callee(open) : '',
      lent: /&mut\s*$/.test(pre),
      replaces: /[\w$\])]\.([\w$]+)\s*=\s*$/.test(pre),
      asserts: (pos) => (this.lang === 'rs' ? /\b(?:debug_)?assert\w*!|\bpanic!/ : /\bassert\b/).test(code.slice(pos, body[1])),
    };
  }

  // Rust：closing 是參數收尾的那個 |，回整段 closure 的開頭；不是 closure 就回 -1。
  closure(closing) {
    const { code } = this;
    const starts = (i) => /(?:^|[(,=;{}[&:>]|\bmove|\breturn|\bmut|\belse|\basync)\s*$/.test(this.before(i, 40));
    let first = -1;
    if (code[closing - 1] === '|') { if (starts(closing - 1)) first = closing - 1; } else {
      for (let i = closing - 1; i > this.up[closing]; i -= 1) {
        if (/[;{}]/.test(code[i])) break;
        if (/[)\]]/.test(code[i])) i = this.pair.get(i);
        else if (code[i] === '|') { if (starts(i)) first = i; break; }
      }
    }
    return first < 0 ? -1 : first - (/(?:\b(?:async|move)\s+)*$/.exec(this.before(first, 30))[0].length);
  }

  // JS：arrow 是 => 的位置，回參數的範圍與整段的開頭。
  arrow(arrow) {
    const end = this.before(arrow).trimEnd().length + Math.max(0, arrow - 200);
    const from = this.code[end - 1] === ')' ? this.pair.get(end - 1) : end - /[\w$]+$/.exec(this.before(end))[0].length;
    return { start: from - /(?:\basync\s*)?$/.exec(this.before(from, 20))[0].length, params: this.code[from] === '(' ? [from + 1, end - 1] : [from, end] };
  }

  // 從 pos 往外，一層一層回它包在什麼裡面：fn（函式、closure）、loop、call（小括號）、impl、object、block。
  * layers(pos) {
    const { code } = this;
    for (let cur = pos; ; ) {
      const o = this.up[cur];
      for (let i = cur - 1; i > o; i -= 1) {
        const c = code[i];
        if (c === ';' || c === '}') break;
        if (this.lang === 'js') {
          if (c === ',') break;
          if (c === ')') {
            const from = this.pair.get(i);
            const kw = /(?<![\w$.])(for|while)(?:\s+await)?\s*$/.exec(this.before(from, 20))?.[1];
            if (kw) yield this.loop(kw, from, i);
            i = from;
          } else if (c === '>' && code[i - 1] === '=') {
            const { start, params } = this.arrow(i - 1);
            yield this.fn(start, [i + 1, this.on(cur, (x) => x === ',' || x === ';')], params);
            i = start;
          } else if (c === ']') i = this.pair.get(i);
        } else if (c === ')' || c === ']') i = this.pair.get(i);
        else if (c === '>' && code[i - 1] === '=') break; // match 的一條
        else if (c === '|') {
          const start = this.closure(i);
          if (start >= 0) { yield this.fn(start, [i + 1, this.on(cur, (x) => x === ',' || x === ';')], [start, i]); i = start; }
        } else if (c === ',') break; // closure 參數裡的逗號上面整段跳過了，這裡是兩個參數之間的
      }
      if (o < 0) return;
      const layer = this.lang === 'js' ? this.jsBracket(o) : this.rustBracket(o);
      yield layer;
      cur = Math.min(o, layer.start ?? o);
    }
  }

  loop(kw, from, to) {
    const next = to + 1 + /^\s*/.exec(this.code.slice(to + 1, to + 400))[0].length;
    const end = this.code[next] === '{' ? this.pair.get(next) : this.on(next, (c) => c === ';');
    return { type: 'loop', kw, head: this.code.slice(from + 1, to), body: [from, end], at: from };
  }

  jsBracket(o) {
    const { code } = this;
    const pre = this.before(o);
    if (code[o] !== '{') {
      const kw = code[o] === '(' && /(?<![\w$.])(for|while)(?:\s+await)?\s*$/.exec(pre)?.[1];
      return kw ? this.loop(kw, o, this.pair.get(o)) : { type: 'call', callee: this.callee(o), open: o };
    }
    const body = [o + 1, this.pair.get(o)];
    const t = pre.trimEnd();
    const at = o - pre.length + t.length; // t 收尾的位置
    if (t.endsWith('=>')) { const { start, params } = this.arrow(at - 2); return this.fn(start, body, params); }
    if (t.endsWith(')')) {
      const from = this.pair.get(at - 1);
      const word = /([\w$]*)(?:(?<=\bfor)\s+await)?\s*$/.exec(this.before(from))[1];
      if (word === 'for' || word === 'while') return this.loop(word, from, at - 1);
      if (['if', 'switch', 'catch', 'with'].includes(word)) return { type: 'block' };
      const m = /(?:\b(?:async\s+)?function\b\s*\*?\s*|\basync\s+)?[\w$]*\s*$/.exec(this.before(from));
      return this.fn(from - m[0].length, body, [from + 1, at - 1], word === 'function' ? '' : word);
    }
    if (/\bdo$/.test(t)) return { type: 'loop', kw: 'do', body, at: o };
    const cls = /\bclass\b\s*([\w$]*)[^;{}()]*$/.exec(t);
    if (cls) return { type: 'object', name: cls[1], open: this.up[o] };
    if (!/[=(,:[?&|]$|\breturn$/.test(t)) return { type: 'block' };
    const name = (/([\w$]+)\s*=$/.exec(t) ?? /([\w$]+)\s*:$/.exec(t))?.[1] ?? '';
    return { type: 'object', name, open: this.up[o], given: /[(,]$/.test(t) ? this.up[o] : -1 };
  }

  rustBracket(o) {
    const { code } = this;
    if (code[o] !== '{') return { type: 'call', callee: this.callee(o), open: o };
    const body = [o + 1, this.pair.get(o)];
    const t = this.before(o).trimEnd().replace(/\|\s*->[^|{};]*$/, '|');
    if (t.endsWith('|')) {
      const closing = code.lastIndexOf('|', o);
      const start = this.closure(closing);
      if (start >= 0) return this.fn(start, body, [start, closing]);
    }
    const head = code.slice(this.back(o, (c) => c === ';' || c === '}'), o);
    if (/=>\s*$/.test(head)) return { type: 'block' };
    const fn = /\bfn\s+(\w+)/.exec(head);
    if (fn) {
      const start = o - head.length + fn.index;
      const from = code.indexOf('(', start);
      return { ...this.fn(start, body, [from + 1, this.pair.get(from)], fn[1]), test: /#\[\s*(?:\w+::)*test\b/.test(head) };
    }
    const impl = /\bimpl\b([^]*)$/.exec(head)?.[1];
    if (impl !== undefined) {
      const m = /^\s*(?:<[^]*?>\s)?([^]+?)\sfor\s([^]+)$/.exec(impl);
      return { type: 'impl', trait: m ? /(\w+)\s*(?:<[^]*)?$/.exec(m[1].trim())?.[1] : '', name: m?.[2] ?? impl };
    }
    const kw = [...head.matchAll(/(?<![\w.])(while|loop|for|if|match|else|unsafe)\b/g)].at(-1);
    if (kw && /while|loop|for/.test(kw[1])) return { type: 'loop', kw: kw[1], head: head.slice(kw.index + kw[1].length), body, at: o };
    return { type: kw ? 'block' : 'object', name: /(\w+)\s*$/.exec(head)?.[1] ?? '', open: this.up[o] };
  }

  // 包著 pos 的那段函式從哪裡開始；不在函式裡是 -1。
  owner(pos) {
    for (const l of this.layers(pos)) if (l.type === 'fn') return l.start;
    return -1;
  }

  // 這個迴圈是不是在等事情發生：每圈看一次，看到就走。只跑固定幾圈的不是。
  waits(l) {
    if (l.kw === 'while') return true;
    if (l.kw === 'for') {
      if (this.lang === 'rs' && !/\bin\s[\s(]*[\w.:()]*?\.\./.test(l.head)) return false;
      if (this.lang === 'js') {
        const parts = l.head.split(';');
        if (parts.length < 3) return false;
        const cond = parts[1].trim();
        if (cond && !/^[\w$.]+(?:\s*(?:<=?|>=?|!==?)\s*[\w$.\s*+/-]+|--)?$/.test(cond)) return true;
      }
    }
    const mine = this.owner(l.at);
    return [...this.code.slice(...l.body).matchAll(/(?<![\w$.])(?:break|return)\b/g)].some((m) => this.owner(l.body[0] + m.index) === mine);
  }

  waiting(pos) {
    for (const l of this.layers(pos)) {
      if (l.type === 'loop' && this.waits(l)) return true;
      if (l.type === 'fn') return this.lang === 'rs' && TRIES.test(l.given) && /\.\.|\brepeat/.test(this.code.slice(this.statement(l.open), l.open));
    }
    return false;
  }

  // 假的東西故意演慢，或另外一段程式晚點才動：不是測試自己在睡。
  acting(pos) {
    const fake = (name) => /fake/i.test(name ?? '');
    for (const l of this.layers(pos)) {
      if (l.type === 'fn') {
        if (l.asserts(pos)) return false; // 睡完自己接著檢查的，就是測試自己在睡
        if (fake(l.name) && !l.test) return true;
        if (this.lang === 'rs' ? l.lent || HANDED.test(l.given) : l.replaces || /\.route$/.test(l.given)) return true;
      } else if (l.type === 'impl') {
        if (fake(l.name) || (l.trait && l.trait !== 'Drop')) return true;
      } else if (l.type === 'object') {
        if (fake(l.name)) return true;
        // Object.assign(a.b, {…}) 換掉現成物件的方法
        if (l.given >= 0 && this.callee(l.given) === 'Object.assign' && this.code.slice(...this.args(l.given)[0]).includes('.')) return true;
      }
    }
    return false;
  }

  // ---- 固定睡 ----

  // 回 [{ pos, start, end, limit }]：pos 是要列的那一行，start 到 end 是整個睡的算式，limit 是「等太久就放棄」的時限。
  sleeps() {
    let found = this.lang === 'rs' ? this.rustSleeps() : this.jsSleeps();
    // 只有睡的小函式：睡算在叫它的那一行。小函式再包小函式也一樣，所以做到沒有新的為止。
    const done = new Set();
    for (let more = true; more; ) {
      more = false;
      for (const h of this.helpers()) {
        if (done.has(h.start) || h.shared) continue;
        const inner = found.find((s) => !s.limit && s.start >= h.body[0] && s.end <= h.body[1] && this.only(h.body, s));
        if (!inner) continue;
        done.add(h.start);
        const calls = this.calls(h, inner);
        if (!calls.length) continue;
        found = found.filter((s) => s !== inner).concat(calls);
        more = true;
      }
    }
    return found;
  }

  only([a, b], s) {
    return /^\s*(?:return\s*)?(?:await\s*)?$/.test(this.code.slice(a, s.start)) && /^[\s;]*$/.test(this.code.slice(s.end, b));
  }

  helpers() {
    if (this.defs) return this.defs;
    const { code } = this;
    const defs = [];
    const add = (nameAt, name, layer, shared) => defs.push({ ...layer, name, nameAt, shared, scope: [this.up[nameAt] + 1, this.closeOf(this.up[nameAt])] });
    if (this.lang === 'rs') {
      for (const m of code.matchAll(/(\bpub(?:\([^)]*\))?\s+)?\bfn\s+(\w+)/g)) {
        const at = m.index + m[0].length;
        const o = this.on(at, (c) => c === '{' || c === ';');
        if (code[o] !== '{') continue;
        // 掛在型別上的（impl 裡的）叫法不一樣，從定義那裡看就好。
        const outer = this.up[at] >= 0 && this.rustBracket(this.up[at]).type === 'impl';
        add(at - m[2].length, m[2], this.rustBracket(o), !!m[1] || outer);
      }
      for (const m of code.matchAll(/\blet\s+(?:mut\s+)?(\w+)\s*=\s*(?:move\s*)?\|/g)) this.addValue(add, m, m.index + m[0].length - 1);
    } else {
      for (const m of code.matchAll(/(\bexport\s+(?:default\s+)?)?(?:\basync\s+)?\bfunction\s+([\w$]+)\s*\(/g)) {
        const to = this.pair.get(m.index + m[0].length - 1);
        const o = code.indexOf('{', to);
        add(m.index + m[0].lastIndexOf(m[2]), m[2], this.jsBracket(o), !!m[1]);
      }
      for (const m of code.matchAll(/(\bexport\s+)?\b(?:const|let|var)\s+([\w$]+)\s*=\s*(?:async\s*)?(?=\(|[\w$]+\s*=>)/g)) {
        const at = m.index + m[0].length;
        const arrow = this.on(at, (c, i) => c === ';' || (c === '=' && code[i + 1] === '>'));
        if (code[arrow] !== '=' || (code[at] === '(' && code.slice(this.pair.get(at) + 1, arrow).trim())) continue;
        const from = arrow + 2 + /^\s*/.exec(code.slice(arrow + 2, arrow + 400))[0].length;
        const body = code[from] === '{' ? [from + 1, this.pair.get(from)] : [from, this.on(from, (c) => c === ';' || c === ',')];
        const { start, params } = this.arrow(arrow);
        add(m.index + m[0].indexOf(m[2], m[0].search(/(?:const|let|var)\s/) + 4), m[2], this.fn(start, body, params), !!m[1]);
      }
    }
    return (this.defs = defs);
  }

  addValue(add, m, first) {
    const { code } = this;
    const last = code[first + 1] === '|' ? first + 1 : code.indexOf('|', first + 1);
    const from = last + 1 + /^\s*(?:->[^{]*)?/.exec(code.slice(last + 1, last + 200))[0].length;
    const body = code[from] === '{' ? [from + 1, this.pair.get(from)] : [from, this.on(from, (c) => c === ';')];
    add(m.index + m[0].indexOf(m[1], 4), m[1], this.fn(first, body, [first, last], m[1]), false);
  }

  calls(h, inner) {
    const { code } = this;
    const params = this.lang === 'js' ? this.split(...h.params) : [];
    const out = [];
    for (const m of code.slice(...h.scope).matchAll(new RegExp(`(?<![\\w$.])${h.name.replaceAll('$', '\\$')}\\s*\\(`, 'g'))) {
      const start = h.scope[0] + m.index;
      if (start === h.nameAt) continue;
      const open = start + m[0].length - 1;
      if (this.lang === 'js') {
        const n = this.args(open).length;
        if (n > params.length || params.slice(n).some(([a, b]) => !code.slice(a, b).includes('='))) continue;
        // 同名、但不是拿來等的不算；原地睡的（Atomics.wait）不用 await。
        if (!inner.still && !/(?:\bawait|\breturn|=>)\s*$/.test(this.before(start, 20)) && !/^Promise\.\w+$/.test(this.callee(this.up[this.up[start]] ?? -1))) continue;
      }
      out.push({ pos: start, start, end: this.pair.get(open) + 1, still: inner.still, ...this.raced(start) });
    }
    return out;
  }

  rustSleeps() {
    const out = [];
    for (const m of this.code.matchAll(/(?<![\w.])(?:\w+\s*::\s*)*(?:sleep|park_timeout)\s*\(/g)) {
      if (/\bfn\s+$/.test(this.before(m.index, 20))) continue;
      const open = m.index + m[0].length - 1;
      const end = this.pair.get(open) + 1;
      if (/^\s*(?:\w+::)*(?:ZERO|from_\w+\(0(?:\.0*)?\))\s*$/.test(this.code.slice(open + 1, end - 1))) continue;
      out.push({ pos: open - 1, start: m.index, end });
    }
    return out;
  }

  jsSleeps() {
    const { code, text } = this;
    const out = [];
    const add = (start, open, delay, more = {}) => {
      const arg = this.args(open)[delay];
      if (!arg || /^\s*0\s*$/.test(code.slice(...arg))) return; // 等 0 毫秒只是讓別人先跑
      out.push({ pos: open - 1, start, end: this.pair.get(open) + 1, ...this.raced(start), ...more });
    };
    const each = (re, go) => { for (const m of code.matchAll(re)) go(m, m.index + m[0].length - 1); };
    each(/\.waitForTimeout\s*\(/g, (m, open) => add(m.index - /[\w$.]*$/.exec(this.before(m.index))[0].length, open, 0));
    each(/(?<![\w$.])Atomics\.wait\s*\(/g, (m, open) => add(m.index, open, 3, { still: true }));
    each(/(?<![\w$.])(?:util\s*\.\s*)?promisify\s*\(\s*(?:globalThis\s*\.\s*)?setTimeout\s*\)\s*\(/g, (m, open) => add(m.index, open, 0));
    // 別的名字：promisify(setTimeout) 存成的，與 node:timers/promises 引進的。
    const names = [];
    each(/\b(?:const|let|var)\s+([\w$]+)\s*=\s*(?:util\s*\.\s*)?promisify\s*\(\s*(?:globalThis\s*\.\s*)?setTimeout\s*\)/g, (m) => names.push(m[1]));
    for (const m of text.matchAll(/(?<![\w$.])(?:import|const|let|var)\s+([^;'"=]+?)\s*(?:from|=\s*(?:await\s+import|require)\s*\()\s*(['"])(?:node:)?timers\/promises\2/g)) {
      if (!code.startsWith(m[0].slice(0, 5), m.index)) continue; // 寫在註解或字串裡的
      for (const part of m[1].replace(/[{}]/g, ',').split(',').map((s) => s.trim()).filter(Boolean)) {
        const [from, to] = part.split(/\s+as\s+|\s*:\s*/);
        if (from === 'setTimeout') names.push(to ?? from);
        else if (from === 'scheduler') names.push(`${to ?? from}.wait`);
        else if (from === '*' || !m[1].includes('{')) names.push(`${to ?? from}.setTimeout`);
      }
    }
    for (const n of names) each(new RegExp(`(?<![\\w$.])${n.replace(/[$.]/g, '\\$&')}\\s*\\(`, 'g'), (m, open) => add(m.index, open, 0));
    // new Promise((ok) => setTimeout(ok, …))
    each(/(?<![\w$.])new\s+Promise\s*\(/g, (made, open) => {
      const run = this.args(open)[0];
      if (!run) return;
      const whole = code.slice(...run);
      const params = /^\s*(?:async\s*)?(?:function\b[^(]*)?(?:\(([^)]*)\)|([\w$]+)\s*=>)/.exec(whole);
      const settle = (params?.[1] ?? params?.[2] ?? '').split(',').map((s) => s.trim()).filter((s) => /^[\w$]+$/.test(s));
      if (!settle.length) return;
      const uses = (s) => settle.some((n) => new RegExp(`(?<![\\w$.])${n.replaceAll('$', '\\$')}(?![\\w$])`).test(s));
      const inner = params[0].length + run[0];
      for (const m of code.slice(inner, run[1]).matchAll(/(?<![\w$.])(?:(?:globalThis|window)\.)?setTimeout\s*\(/g)) {
        const start = inner + m.index;
        const o = start + m[0].length - 1;
        const end = this.pair.get(o) + 1;
        const given = this.args(o);
        if (this.owner(start) !== this.owner(inner + /^[\s={>]*/.exec(code.slice(inner, run[1]))[0].length)) continue; // 別的事發生了才開始算的
        if (!given.length || !uses(code.slice(...given[0]))) continue;
        const other = uses(code.slice(inner, start) + code.slice(end, run[1])); // 還有別的事會讓它結束：這是等待的上限
        if (!given[1] || /^\s*0\s*$/.test(code.slice(...given[1]))) continue;
        out.push({ pos: o - 1, start: made.index, end: this.pair.get(open) + 1, ...(other ? { limit: true } : this.raced(made.index)) });
      }
    });
    return out;
  }

  // 放在 Promise.race( 裡的是「等太久就放棄」；等待迴圈裡的只是每圈最多停多久，不算。
  raced(pos) {
    if (this.lang === 'js') {
      for (const l of this.layers(pos)) {
        if (l.type === 'fn') break;
        if (l.type === 'call' && l.callee === 'Promise.race') return { limit: !this.waiting(pos) };
      }
    }
    return { limit: false };
  }

  // ---- 比時間 ----

  // 從現在幾點、過了多久算出來、存進變數的名字；只在宣告它的那個大括號裡有效。
  clocks() {
    const { code } = this;
    const js = this.lang === 'js';
    const decl = js ? /(?<![\w$.])(?:const|let|var)\s+([\w$]+)\s*(=(?![=>])|;)/g : /\blet\s+(?:mut\s+)?(\w+)\s*(?::[^=;]+)?(=(?!=)|;)/g;
    this.names = new Map();
    const add = (name, at, from) => {
      const o = this.up[at];
      const inFor = js && code[o] === '(' && /\bfor\s*$/.test(this.before(o, 20));
      const end = inFor ? this.loop('for', o, this.pair.get(o)).body[1] : this.closeOf(o);
      const v = { from, end, time: false, values: [] };
      this.names.set(name, [...(this.names.get(name) ?? []), v]);
      return v;
    };
    const value = (at) => {
      const from = at + /^\s*/.exec(code.slice(at, at + 400))[0].length;
      const fn = js ? /^(?:async\s*)?(?:function\b|[\w$]+\s*=>|\((?:[^()]|\([^()]*\))*\)\s*=>)/ : /^(?:move\s*)?\|/;
      return fn.test(code.slice(from, from + 200)) ? null : [from, this.on(from, (c) => c === ';' || (js && c === ','))];
    };
    const all = [];
    const put = (v, at) => { const r = value(at); if (r) { v.values.push(r); all.push(v); } };
    for (const m of code.matchAll(decl)) {
      const end = m.index + m[0].length;
      const v = add(m[1], m.index, end);
      if (m[2] === '=') put(v, end);
    }
    for (const m of code.matchAll(/(?<![\w$.]|\b(?:let|mut|const|var)\s+)([\w$]+)\s*=(?![=>])/g)) {
      const v = this.names.has(m[1]) && this.nameAt(m[1], m.index);
      if (v) put(v, m.index + m[0].length);
    }
    for (let more = true; more; ) {
      more = false;
      for (const v of all) if (!v.time && v.values.some((r) => this.timed(...r))) more = v.time = true;
    }
  }

  nameAt(name, pos) { return this.names.get(name)?.findLast((v) => v.from <= pos && pos < v.end); }

  timed(from, to) {
    const s = this.code.slice(from, to);
    if ((this.lang === 'js' ? /\bDate\.now\(\)|\bperformance\.now\(\)|\bhrtime\b/ : /\.elapsed\(\)|\bInstant::now\(\)/).test(s)) return true;
    for (const m of s.matchAll(/(?<![\w$.])[A-Za-z_$][\w$]*(?!\s*\()/g)) if (this.names.has(m[0]) && this.nameAt(m[0], from + m.index)?.time) return true;
    return false;
  }

  compares() {
    const { code } = this;
    const js = this.lang === 'js';
    this.clocks();
    const out = [];
    const edge = (c, i) => /[;{}]/.test(c) || c === ',' || (js && (c === '?' || c === ':')) || ((c === '&' || c === '|') && (code[i + 1] === c || code[i - 1] === c))
      || (c === '=' && !/[=<>!]/.test(code[i - 1]) && code[i + 1] !== '=') || (c === '>' && code[i - 1] === '=');
    for (const m of code.matchAll(js ? /(?<![<>=])(?:<|>)=?(?![<>=])/g : /(?<=\s)(?:<|>)=?(?=\s)/g)) {
      const end = m.index + m[0].length;
      if (this.timed(this.back(m.index, edge), m.index) || this.timed(end, this.on(end, edge))) out.push(m.index);
    }
    return out;
  }

  // ---- 註明 ----

  // null 是沒寫；ok 是寫對了；其他是差在哪。
  note(pos, start, kind) {
    const line = this.line(pos);
    const first = this.lang === 'sh' ? line : this.line(this.statement(start));
    const near = [];
    for (let n = Math.min(first, line); n <= line; n += 1) near.push(n);
    for (const from of [first, line]) for (let n = from - 1; n >= 0 && this.noteOn.has(n) && !this.shown(n); n -= 1) near.push(n);
    let wrong = null;
    for (const n of near) {
      const m = /^(?:\/\/|#)\s*秒數(只防卡死|證明沒發生)\s*[：:]?(.*)$/.exec(this.noteOn.get(n)?.text ?? '');
      if (!m) continue;
      const why = m[2].trim();
      const size = why.match(/[\p{L}\p{N}]/gu)?.length ?? 0;
      if (kind === SLEEP && m[1] === '只防卡死') wrong ??= '固定睡不能用「秒數只防卡死」，只能用「秒數證明沒發生」';
      else if (!size || /^<.*>$/.test(why)) wrong ??= '註明沒寫原因';
      else if (size < MIN_REASON) wrong ??= `註明的原因不到 ${MIN_REASON} 個字`;
      else return 'ok';
    }
    return wrong;
  }

  // ---- 全部 ----

  hits() {
    const found = this.lang === 'sh' ? this.shellHits() : [
      ...this.compares().map((pos) => ({ pos, start: pos, kind: COMPARE })),
      ...this.sleeps().filter((s) => s.limit || !(this.waiting(s.start) || this.acting(s.start))).map((s) => ({ ...s, kind: s.limit ? COMPARE : SLEEP })),
    ];
    const seen = new Map();
    for (const { pos, start, kind } of found.sort((a, b) => a.pos - b.pos)) {
      const note = this.note(pos, start, kind);
      const n = this.line(pos);
      if (note !== 'ok' && !seen.has(`${n} ${kind}`)) seen.set(`${n} ${kind}`, { file: this.file, line: n + 1, kind, text: this.shown(n), wrong: note });
    }
    return [...seen.values()];
  }

  shellHits() {
    const { code, loose } = this;
    const out = [];
    const named = [...loose.matchAll(/(?<![\w$])(\w+)=[^\n;]*\bSECONDS\b/g)].map((m) => m[1]);
    const clock = new RegExp(`(?<!\\w)(?:SECONDS|${named.map((n) => `\\$\\{?${n}`).join('|') || 'SECONDS'})\\b`);
    for (const m of loose.matchAll(/\[\[?\s[^\n]*?\s\]\]?|\(\([^\n]*?\)\)/g)) {
      const op = /\s-(?:lt|gt|le|ge)\s/.exec(m[0]) ?? (m[0].startsWith('((') ? /[<>]/.exec(m[0]) : null);
      if (op && clock.test(m[0])) out.push({ pos: m.index, start: m.index, kind: COMPARE });
    }
    // 迴圈：do 到 done。while、until 一定是在等；for 要裡面有 break、return、exit。
    const loops = [];
    const open = [];
    for (const m of code.matchAll(/(?<![\w$./-])(while|until|for|do|done|break|return|exit)(?![\w./=-])/g)) {
      const [w] = m;
      if (/while|until|for/.test(w)) open.push({ from: m.index, waits: w !== 'for' });
      else if (w === 'done' && open.length) loops.push({ ...open.pop(), to: m.index });
      else if (w !== 'do') for (const l of open) l.waits = true;
    }
    for (const m of code.matchAll(/(?:^|[;&|(){]|\b(?:do|then|else|exec|command)\s|!\s)[ \t]*(sleep)[ \t]+(\S+)/gm)) {
      const pos = m.index + m[0].lastIndexOf('sleep');
      if (/^0+(?:\.0+)?[smh]?;?$/.test(m[2]) || loops.some((l) => l.waits && l.from < pos && pos < l.to)) continue;
      out.push({ pos, start: pos, kind: SLEEP });
    }
    return out;
  }
}

// ---- 掃整個 repo ----

function files(root) {
  const out = [];
  const walk = (dir, ext) => {
    if (!existsSync(join(root, dir))) return;
    for (const e of readdirSync(join(root, dir), { withFileTypes: true })) {
      const path = `${dir}/${e.name}`;
      if (e.isDirectory() && e.name !== 'node_modules') walk(path, ext);
      else if (e.isFile() && ext.test(e.name)) out.push(path);
    }
  };
  if (existsSync(join(root, 'crates'))) for (const c of readdirSync(join(root, 'crates'))) walk(`crates/${c}/tests`, /\.rs$/);
  for (const dir of ['web/tests', 'scripts']) walk(dir, /\.(?:mjs|js|sh)$/);
  return out.sort();
}

// 回 { hits: [{ file, line, kind, text, wrong }], broken: [{ file, why }] }；broken 是看不懂的檔。
export function scan(root) {
  const [hits, broken] = [[], []];
  for (const file of files(root)) {
    try {
      hits.push(...new Source(file, readFileSync(join(root, file), 'utf8')).hits());
    } catch (e) {
      if (!(e instanceof Unreadable)) throw new Error(`${file}：檢查自己出錯：${e.message}`, { cause: e });
      broken.push({ file, why: e.message });
    }
  }
  return { hits, broken };
}

// ---- 名單 ----

const keyOf = (r) => [r.file, r.kind, r.text].join('\t');
const order = (a, b) => (keyOf(a) < keyOf(b) ? -1 : keyOf(a) > keyOf(b) ? 1 : 0);

export function readList(text) {
  const [first, ...rest] = text.replace(/\n+$/, '').split('\n');
  const max = /^最多 (\d+) 筆$/.exec(first)?.[1];
  if (max === undefined) throw new Error('第一行要寫「最多 N 筆」');
  const rows = rest.map((line, i) => {
    const [file, kind, code, ...more] = line.split('\t');
    if (!code || more.length || ![COMPARE, SLEEP].includes(kind)) throw new Error(`第 ${i + 2} 行要寫「檔<TAB>${COMPARE}或${SLEEP}<TAB>那一行的程式」`);
    return { file, kind, text: code };
  });
  return { max: Number(max), rows };
}

export const writeList = ({ max, rows }) => [`最多 ${max} 筆`, ...[...rows].sort(order).map(keyOf)].join('\n') + '\n';

// 拿掃到的跟名單比。回 { fresh: 新的, gone: 名單上有、程式裡完全沒有了的, fewer: 同樣的寫法少了幾處、還有剩的,
// moved: 像是換了檔名的, over: 名單超過第一行的數字幾筆 }。
// fewer 只提醒、不紅：GitHub 檢查的是分支跟主分支合起來的內容，同樣的寫法在兩邊的處數可以不一樣，規定剛好的話總有一邊會紅。
export function compare({ hits, broken }, list) {
  const groups = new Map();
  const group = (r) => groups.get(keyOf(r)) ?? groups.set(keyOf(r), { file: r.file, kind: r.kind, text: r.text, hits: [], listed: 0 }).get(keyOf(r));
  for (const h of hits) group(h).hits.push(h);
  for (const r of list.rows) group(r).listed += 1;
  const skip = new Set(broken.map((b) => b.file)); // 看不懂的檔不知道裡面還有沒有，名單先不動
  const all = [...groups.values()].filter((g) => !skip.has(g.file));
  let fresh = all.filter((g) => g.hits.length > g.listed).map((g) => ({ ...g, extra: g.hits.length - g.listed }));
  let gone = all.filter((g) => g.hits.length < g.listed).map((g) => ({ ...g, extra: g.listed - g.hits.length }));
  const moved = [];
  for (const g of gone) {
    const to = fresh.find((f) => f.extra && f.kind === g.kind && f.text === g.text);
    if (!to) continue;
    const n = Math.min(to.extra, g.extra);
    moved.push({ from: g.file, to: to.file, kind: g.kind, text: g.text, lines: to.hits.map((h) => h.line), n });
    to.extra -= n;
    g.extra -= n;
  }
  fresh = fresh.filter((f) => f.extra);
  gone = gone.filter((g) => g.extra);
  const fewer = gone.filter((g) => g.hits.length);
  gone = gone.filter((g) => !g.hits.length);
  return { fresh, gone, fewer, moved, over: Math.max(0, list.rows.length - list.max) };
}

// 名單改短：不在了的刪掉、換了檔名的跟著改、數字調低。不會加新的。
export function shrink(list, { gone, fewer, moved }) {
  const rows = [...list.rows];
  const take = (r) => rows.splice(rows.findIndex((x) => keyOf(x) === keyOf(r)), 1);
  for (const g of [...gone, ...fewer]) for (let i = 0; i < g.extra; i += 1) take(g);
  for (const m of moved) for (let i = 0; i < m.n; i += 1) { take({ ...m, file: m.from }); rows.push({ file: m.to, kind: m.kind, text: m.text }); }
  return { max: Math.min(list.max, rows.length), rows };
}

// ---- 印出來 ----

// foreman 只把紅的那一步最後 16 行交給 AI：每種最多列這幾處，全部的訊息要放得下。
const SHOWN = 4;
const SHRINK = 'node scripts/test-seconds.mjs --shrink';
const short = (s, n = 160) => (s.length > n ? `${s.slice(0, n)}…` : s);
const sum = (rows, of) => rows.reduce((n, r) => n + r[of], 0);

function told({ fresh, gone, moved, over }, broken, list, all) {
  const out = [];
  const some = (rows, n, line) => {
    out.push(...(all ? rows : rows.slice(0, n)).map(line));
    if (!all && rows.length > n) out.push(`還有 ${rows.length - n} 處，跑 node scripts/test-seconds.mjs 看全部`);
  };
  if (broken.length) some(broken, 1, (b) => `${b.file} 看不懂，沒辦法檢查：${b.why}（去掉字串與註解後要成對）`);
  if (over) out.push(`名單 ${LIST} 有 ${list.rows.length} 筆，第一行寫最多 ${list.max} 筆：名單只減不增，不要把新的加進去`);
  if (gone.length) {
    out.push(`名單上有 ${sum(gone, 'extra')} 筆在程式裡已經沒有了，跑 ${SHRINK} 改短；例如 ${gone[0].file} ${short(gone[0].text, 80)}`);
  }
  if (moved.length) {
    out.push(`有 ${sum(moved, 'n')} 處像是搬過來的，跑 ${SHRINK} 改名單上的檔名；例如 ${moved[0].to}:${moved[0].lines.join('、')} 從 ${moved[0].from}`);
  }
  if (!fresh.length) return out;
  out.push(`有 ${sum(fresh, 'extra')} 處新的秒數判斷，電腦一忙就會誤報：`);
  some(fresh, SHOWN, (f) => {
    const wrong = f.hits.find((h) => h.wrong)?.wrong;
    const lines = f.hits.map((h) => h.line);
    return `${f.file}:${lines.join('、')} ${f.kind}：${short(f.text)}${f.listed ? `（名單上只有 ${f.listed} 處）` : ''}${wrong ? `　← ${wrong}` : ''}`;
  });
  const sh = fresh.some((f) => f.file.endsWith('.sh'));
  out.push(
    '改法：改成等到事情發生（每隔一下看一次，看到就往下走），或改成數次數；秒數要留就只印出來。',
    `真的只能等的，在上一行寫原因${sh ? '（.sh 用 # 開頭）' : ''}：`,
    '  // 秒數只防卡死：<在等什麼>（放在比時間的旁邊）',
    '  // 秒數證明沒發生：<什麼事不會發生>（固定睡只能用這種）',
  );
  if (fresh.some((f) => f.kind === SLEEP && !f.file.endsWith('.sh'))) out.push('假的東西故意演慢：把它的名字取成有 fake，就不會被擋。');
  out.push(`名單 ${LIST} 只減不增，不要把新的加進去。`);
  return out;
}

// 回 { problems: 要印的每一行（空的就是過）, note: 過的時候印的一句, found, list, diff }。
export function check(root, { all = false } = {}) {
  let list;
  try {
    list = readList(readFileSync(join(root, LIST), 'utf8'));
  } catch (e) {
    return { problems: [`名單 ${LIST} 讀不到或看不懂：${e.message}`] };
  }
  const found = scan(root);
  const diff = compare(found, list);
  const old = list.rows.length - sum(diff.fewer, 'extra');
  const note = `沒有新的秒數判斷；名單上還有 ${old} 處舊的${list.max > old ? `，第一行可以從 ${list.max} 調成 ${old}：跑 ${SHRINK}` : ''}`;
  return { problems: told(diff, found.broken, list, all), note, found, list, diff };
}

function main(argv) {
  const args = [...argv];
  let root = REPO;
  let cut = false;
  while (args.length) {
    const a = args.shift();
    if (a === '--shrink') cut = true;
    else if (a === '--root' && args.length) root = resolve(args.shift());
    else {
      console.error(`看不懂的參數：${a}\n用法：node scripts/test-seconds.mjs [--shrink] [--root <資料夾>]`);
      return 2;
    }
  }
  let got = check(root, { all: true });
  if (cut && got.list) {
    const next = shrink(got.list, got.diff);
    writeFileSync(join(root, LIST), writeList(next));
    console.log(`名單從 ${got.list.rows.length} 筆改成 ${next.rows.length} 筆，第一行從最多 ${got.list.max} 筆改成 ${next.max} 筆`);
    got = check(root, { all: true });
  }
  if (got.problems.length) {
    console.error(got.problems.join('\n'));
    return 1;
  }
  console.log(got.note);
  return 0;
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) process.exitCode = main(process.argv.slice(2));
