// 長文排版的解析（md.js 的 parseMd）：只認標題、條列、編號、表格、程式碼五種，其他照原字當段落。
// 守不到：畫出來的元素（node 測試沒有 DOM；真瀏覽器檢查 web-check 查面板裡 0 個連結、圖片、程式元素與表格寬）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cells, parseMd } from '../js/md.js';

test('五種區塊各認得一例', () => {
  const got = parseMd('# 大標\n### 小標 ###\n- 一\n* 二\n1. 甲\n2) 乙\n\n| a | b |\n|---|:-:|\n| 1 | 2 |\n```\nx = 1\n```\n普通一行\n接著一行');
  assert.deepEqual(got, [
    { t: 'h', level: 1, text: '大標' },
    { t: 'h', level: 3, text: '小標' },
    { t: 'ul', items: ['一', '二'] },
    { t: 'ol', items: ['甲', '乙'] },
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
