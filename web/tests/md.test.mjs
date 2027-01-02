// 長文排版的解析（md.js 的 parseMd）：只認標題、條列、編號、表格、程式碼五種，其他照原字當段落；行內（pieces）只認反引號與粗體，反引號裡的字在產出清單上標成 file；另測 views.js 的 fileLinks（哪些檔算可點）。
// 守不到：畫出來的元素（node 測試沒有 DOM；真瀏覽器檢查 web-check 查面板裡 0 個連結、圖片、程式元素與表格寬）；點了會不會切分頁、打開那個檔也由 web-check 守。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cells, parseMd, pieces } from '../js/md.js';
import { fileLinks } from '../js/views.js';

test('五種區塊各認得一例', () => {
  const got = parseMd('# 大標\n### 小標 ###\n- 一\n* 二\n1. 甲\n2) 乙\n\n| a | b |\n|---|:-:|\n| 1 | 2 |\n```\nx = 1\n```\n普通一行\n接著一行');
  assert.deepEqual(got, [
    { t: 'h', level: 1, text: '大標' },
    { t: 'h', level: 3, text: '小標' },
    { t: 'ul', items: ['一', '二'] },
    { t: 'ol', items: ['甲', '乙'], start: 1 },
    { t: 'table', head: ['a', 'b'], rows: [['1', '2']] },
    { t: 'code', text: 'x = 1' },
    { t: 'p', text: '普通一行\n接著一行' },
  ]);
});

test('表格少一格、多一格：補成一樣多格，字不丟', () => {
  const [t] = parseMd('| a | b |\n|---|---|\n| 1 |\n| 1 | 2 | 3 |');
  assert.deepEqual(t.head, ['a', 'b', '']);
  assert.deepEqual(t.rows, [['1', '', ''], ['1', '2', '3']]);
});

test('管線符號在程式碼裡、前面有反斜線：不切格', () => {
  assert.deepEqual(cells('| `a|b` | c\\|d |'), ['`a|b`', 'c|d']);
});

test('以 | 開頭但下一行不是分隔線：不是表格，照原字當段落', () => {
  assert.deepEqual(parseMd('| 不是表格 |\n下一行'), [{ t: 'p', text: '| 不是表格 |\n下一行' }]);
});

test('沒有關起來的 ```：從那行到最後都當程式碼，不吃掉前面的段落', () => {
  assert.deepEqual(parseMd('前面\n```\n沒關\n# 不是標題'), [{ t: 'p', text: '前面' }, { t: 'code', text: '沒關\n# 不是標題' }]);
});

test('連結、裸網址、圖片語法、<script> 都留在段落原字裡，不被拆成別種區塊', () => {
  const text = '看 [說明](https://example.com/a) 與 https://example.com/b ![圖](x.png) <script>alert(1)</script>';
  assert.deepEqual(parseMd(text), [{ t: 'p', text }]);
});

test('#後面沒空白不是標題；空字串、null 回空陣列', () => {
  assert.deepEqual(parseMd('#412 號'), [{ t: 'p', text: '#412 號' }]);
  assert.deepEqual(parseMd(''), []);
  assert.deepEqual(parseMd(null), []);
});

test('標題行尾的 # 前面有空白才當收尾拿掉：「用 C#」的 # 留著', () => {
  assert.deepEqual(parseMd('## 用 C#\n## 目的 ##\n# #'), [{ t: 'h', level: 2, text: '用 C#' }, { t: 'h', level: 2, text: '目的' }, { t: 'h', level: 1, text: '' }]);
});

test('編號清單中間隔空行照樣是同一串，起始號碼照原文', () => {
  assert.deepEqual(parseMd('1. a\n\n2. b\n\n- c'), [{ t: 'ol', items: ['a', 'b'], start: 1 }, { t: 'ul', items: ['c'] }]);
  assert.deepEqual(parseMd('3. x\n4. y'), [{ t: 'ol', items: ['x', 'y'], start: 3 }]);
});

test('程式碼框認 ~~~ 與四個反引號；關的那行要同一種、至少一樣多', () => {
  assert.deepEqual(parseMd('~~~\na\n~~~\n````\nb\n```\nc\n````'), [{ t: 'code', text: 'a' }, { t: 'code', text: 'b\n```\nc' }]);
});

test('奇怪的大輸入不卡住、不當掉：標題中間兩萬個空白、十五萬列的表格', () => {
  const t0 = performance.now();
  assert.equal(parseMd(`# a${' '.repeat(20000)}x`)[0].text, `a${' '.repeat(20000)}x`);
  assert.equal(parseMd(`| a |\n|---|\n${'| 1 |\n'.repeat(150000)}`)[0].rows.length, 150000);
  assert.ok(performance.now() - t0 < 3000, '超過 3 秒');
});

test('縮排的程式碼框（巢狀清單底下）照樣認得', () => {
  assert.deepEqual(parseMd('- a\n    ```\n    x\n    ```'), [{ t: 'ul', items: ['a'] }, { t: 'code', text: '    x' }]);
});

// 行內：每一例把結果的字接回去，除了粗體的星號與成對的反引號，一個字都不能少。
// 反引號裡剛好是產出清單上的檔名標成 file（畫成點得動的）。
const code = (text) => ({ t: 'code', text });
const bold = (...parts) => ({ t: 'b', parts });
const back = (ps) => ps.map((p) => (typeof p === 'string' ? p : p.t === 'code' || p.t === 'file' ? `\`${p.text}\`` : `**${back(p.parts)}**`)).join('');
test('行內認粗體與反引號，其他星號照原字，字不丟', () => {
  const cases = [
    ['**你要的**：加一個搜尋框', [bold('你要的'), '：加一個搜尋框']],
    ['前 **甲** 中 **乙** 後', ['前 ', bold('甲'), ' 中 ', bold('乙'), ' 後']],
    ['**只改 `web/**`**，別的不動', [bold('只改 ', code('web/**')), '，別的不動']],
    ['反引號裡的 `**星號**` 照原字', ['反引號裡的 ', code('**星號**'), ' 照原字']],
    ['沒配對的 **照原字', ['沒配對的 **照原字']],
    ['**開頭沒關', ['**開頭沒關']],
    ['** 前後有空白 **', ['** 前後有空白 **']],
    ['不動 crates/**、也不動 `web/**`', ['不動 crates/**、也不動 ', code('web/**')]],
    ['3 * 4 * 5', ['3 * 4 * 5']],
    ['沒配對的 ` 反引號', ['沒配對的 ` 反引號']],
    ['****', ['****']],
    ['', []],
  ];
  for (const [text, want] of cases) {
    assert.deepEqual(pieces(text), want, text);
    assert.equal(back(pieces(text)), text, `「${text}」少了字`);
  }
});

test('行內碰到很長的星號、反引號不卡住、不當掉', () => {
  const t0 = performance.now();
  for (const text of ['*'.repeat(20000), `**${'a'.repeat(20000)}`, '**a'.repeat(7000), '** '.repeat(7000), '`'.repeat(20000)]) assert.equal(back(pieces(text)), text);
  assert.ok(performance.now() - t0 < 3000, '超過 3 秒');
});

const file = (text) => ({ t: 'file', text });

test('反引號裡的字跟產出清單上的檔名一字不差才標成 file，粗體與表格格子裡的也算，字不丟', () => {
  const names = new Set(['對照表.md', '2026 圖.png']);
  const cases = [
    ['長表在 `對照表.md`，再看 `對照表.md`', ['長表在 ', file('對照表.md'), '，再看 ', file('對照表.md')]],
    ['**見 `2026 圖.png`**', [bold('見 ', file('2026 圖.png'))]],
    ['`CLAUDE.md` 不在清單', [code('CLAUDE.md'), ' 不在清單']],
    ['`lines/x/對照表.md` 寫成路徑', [code('lines/x/對照表.md'), ' 寫成路徑']],
    ['`對照表.MD` 大小寫不同', [code('對照表.MD'), ' 大小寫不同']],
    ['` 對照表.md` 多一格', [code(' 對照表.md'), ' 多一格']],
    ['對照表.md 沒包反引號', ['對照表.md 沒包反引號']],
  ];
  for (const [text, want] of cases) {
    assert.deepEqual(pieces(text, names), want, text);
    assert.equal(back(pieces(text, names)), text, `「${text}」少了字`);
  }
  assert.deepEqual(cells('| `對照表.md` | 長表 |').map((c) => pieces(c, names)), [[file('對照表.md')], ['長表']]);
  assert.deepEqual(pieces('看 `對照表.md`'), ['看 ', code('對照表.md')], '沒給清單');
});

test('點得動的只收產出清單裡打得開的檔（「其他」不算）；沒有清單、清單空、全是打不開的就沒有可點的', () => {
  const out = (...files) => ({ dir: '/x', files });
  const f = (name, kind) => ({ name, kind });
  const got = fileLinks({ id: 1 }, out(f('a.md', 'text'), f('b.csv', 'table'), f('c.png', 'image'), f('d.zip', 'other')));
  assert.deepEqual([...got.names], ['a.md', 'b.csv', 'c.png']);
  for (const none of [null, undefined, out(), out(f('d.zip', 'other'))]) assert.equal(fileLinks({ id: 1 }, none), null);
});
