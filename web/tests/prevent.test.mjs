// 「避免再犯」那一頁的資料怎麼算：排序、篩選、搜尋、已決定的字、規則那一句查什麼、複製的那句。
// 守不到：畫上畫面的樣子、按鈕送出、重畫後的還原（scripts/web-check-prevent.mjs 守）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { badgeOf, CROSS, decidedOf, groupsOf, hits, lastOf, needsProject, owedOf, pageOf, ruleTrouble, sentence, waitedDays } from '../js/prevent-data.js';

const tz = 'Asia/Taipei';
const read = async (p) => JSON.parse(await readFile(new URL(p, import.meta.url), 'utf8'));
const { now } = await read('../fixtures/prevent.json');
const page = (await read('../fixtures/panels/prevent.json')).prevents['1'];
const pick = (o = {}) => ({ tab: 'open', project: null, query: '', ...o });
const item = (id) => page.items.find((i) => i.id === id);

test('次數多的排前面，同次數的最近發生的在前；檔裡怎麼排都一樣', () => {
  const shuffled = { ...page, items: [...page.items].reverse() };
  const p = pageOf(shuffled, pick());
  assert.deepEqual(p.items.map((i) => i.times), [4, 3, 2, 2, 1, 1]);
  assert.deepEqual(p.items.map((i) => i.id), [1, 2, 4, 3, 6, 5]);
  assert.deepEqual(p.count, { open: 6, decided: 5 });
});

test('專案篩選：件數照現在的分頁，牽涉兩個專案的兩邊都算，跨專案排最後', () => {
  const p = pageOf(page, pick());
  assert.deepEqual(p.projects, [{ name: 'foreman', n: 4 }, { name: 'findmybook', n: 1 }, { name: 'vfa', n: 1 }, { name: CROSS, n: 1 }]);
  assert.deepEqual(pageOf(page, pick({ project: 'findmybook' })).items.map((i) => i.id), [2]);
  assert.deepEqual(pageOf(page, pick({ project: CROSS })).items.map((i) => i.id), [6]);
  assert.deepEqual(pageOf(page, pick({ tab: 'decided' })).projects.map((x) => x.name), ['foreman', 'findmybook', CROSS]);
  // 選著的專案在另一個分頁沒有東西：回到全部。
  const away = pageOf(page, pick({ tab: 'decided', project: 'vfa' }));
  assert.deepEqual([away.project, away.items.length], [null, 5]);
});

test('搜尋比標題、三段內容、專案、工作編號，大小寫都行；只在目前的分頁與專案裡找', () => {
  const ids = (query, o = {}) => pageOf(page, pick({ query, ...o })).items.map((i) => i.id);
  assert.deepEqual(ids('時好時壞'), [2]);
  assert.deepEqual(ids('GitHub 的機器一慢'), [1], '這次發生了什麼');
  assert.deepEqual(ids('比快慢的量測'), [5], '以後哪裡會再犯');
  assert.deepEqual(ids('舊版還開不開得了'), [4], '建議');
  assert.deepEqual(ids('VFA'), [5], '專案');
  assert.deepEqual(ids('c1001'), [1], '工作編號');
  assert.deepEqual(ids('C955'), [2], '舊看板的編號');
  assert.deepEqual(ids('C1006'), [], '別的分頁的');
  assert.deepEqual(ids('C1006', { tab: 'decided' }), [7], '開成的工作');
  assert.deepEqual(ids('時好時壞', { project: 'vfa' }), []);
  assert.ok(hits(item(1), '  '));
  // 件數不跟著搜尋變：看得出還有幾筆沒對上。
  assert.equal(pageOf(page, pick({ query: '時好時壞' })).all, 6);
});

test('已決定的分三段，每一種寫什麼、連到哪件、牌子寫什麼', () => {
  const groups = groupsOf(pageOf(page, pick({ tab: 'decided' })).items);
  assert.deepEqual(groups.map((g) => [g.name, g.items.length]), [['做成檢查', 2], ['寫成規則', 2], ['不要', 1]]);
  const says = (id) => { const [a, job, b] = decidedOf(item(id), tz); return `${a}${job?.code ?? ''}${b}`; };
  assert.equal(says(7), '開成工作 C1006。做完、並證明擋得住才算結案。');
  assert.equal(says(8), '工作 C998 做完了。證明：故意放一段 12px 的字，檢查有紅。');
  assert.equal(says(9), '寫進 findmybook 專案的規則：「付款頁的字先給使用者看過再改。」');
  assert.equal(says(10), '寫進每次派 AI 都附上的那份：「沒跑過就寫沒跑過。」');
  assert.match(says(11), /^你的理由：只有我一個人用，固定用同一種瀏覽器。12-0\d$/);
  const going = { ...item(9), state: 'job' };
  assert.deepEqual(badgeOf(going), ['還在做', 'run']);
  assert.match(decidedOf(going, tz).filter((x) => typeof x === 'string').join(''), /合進去之後 AI 才讀得到/);
  assert.deepEqual([7, 8, 9, 11].map((id) => badgeOf(item(id))[0]), ['還在做', '擋得住，已結案', '寫好了', '不要']);
});

test('規則那一句：空白、換行、太長各說是哪一樣，字跟後端一樣', async () => {
  assert.equal(ruleTrouble('  沒跑過就寫沒跑過。\n'), null, '頭尾的空白與換行不算');
  assert.equal(ruleTrouble(' \n '), '規則是空的，要寫一句');
  assert.equal(ruleTrouble('第一行\n第二行'), '規則有換行，只收一行');
  assert.equal(ruleTrouble('字'.repeat(200)), null);
  assert.equal(ruleTrouble('字'.repeat(201)), '規則有 201 個字，最多 200 字');
  const rust = await readFile(new URL('../../crates/foreman/src/store/prevent_rows.rs', import.meta.url), 'utf8');
  for (const said of ['規則是空的，要寫一句', '規則有換行，只收一行', '規則有 {n} 個字，最多 {RULE_MAX} 字']) assert.ok(rust.includes(said), said);
  assert.match(rust, /RULE_MAX: usize = 200;/);
  assert.equal(page.rule_max, 200);
});

test('放了幾天、最近哪天、沒補答到寫什麼、要不要選專案', () => {
  assert.equal(waitedDays(item(1).waiting_since, now), '放了 9 天');
  assert.equal(waitedDays(now - 3_600_000, now), '今天來的');
  assert.match(lastOf(item(1), tz), /^最近 12-0\d$/);
  assert.match(lastOf(item(5), tz), /^12-0\d$/);
  assert.equal(owedOf(page.owed[0]).join(''), '匯出的欄名寫錯（C1005，findmybook）你放棄之後，AI 補答了兩次都不合格。');
  assert.equal(owedOf({ ...page.owed[0], dropped: false, why: '補答的那件工作被放棄了' })[1], '（C1005，findmybook）結束之後，沒有補答到：補答的那件工作被放棄了。');
  assert.deepEqual([1, 2, 6].map((id) => needsProject(item(id))), [false, true, true]);
});

test('複製的那句：路徑有空白的包起來，資料檔在別處的帶 --db', () => {
  assert.equal(sentence(6, null), '跑 foreman prevent discuss，照它印的帶我把「避免再犯」這 6 筆一次審完');
  assert.equal(sentence(1, { exe: '/a b/foreman', db: "/x'y.db" }), "跑 '/a b/foreman' prevent discuss --db '/x'\\''y.db'，照它印的帶我把「避免再犯」這 1 筆一次審完");
});

test('資料不完整也不會整頁畫不出來', () => {
  assert.deepEqual(pageOf(null, pick()).items, []);
  assert.deepEqual(pageOf({ items: 'x', owed: null }, pick()).owed, []);
});
